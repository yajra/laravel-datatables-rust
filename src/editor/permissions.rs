use std::{collections::BTreeMap, future::Future, pin::Pin};

use laravel::{auth::Access, http::Request};

use super::{Editor, EditorError};

/// Per-action overrides take precedence over the editor's policy.
pub enum Permission {
    Allow,
    Deny,
    Ability(&'static str),
}

/// A check receives the route's request context and the original scoped row.
/// Create, upload and registered custom actions receive no row.
pub type EditorAbility<M> =
    for<'a> fn(
        &'a Request,
        Option<&'a M>,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Access>> + Send + 'a>>;

/// Named abilities local to one Editor.
pub struct EditorPolicy<M> {
    abilities: BTreeMap<&'static str, EditorAbility<M>>,
}

impl<M> Default for EditorPolicy<M> {
    fn default() -> Self {
        Self {
            abilities: BTreeMap::new(),
        }
    }
}

impl<M> EditorPolicy<M> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ability(mut self, name: &'static str, check: EditorAbility<M>) -> Self {
        self.abilities.insert(name, check);
        self
    }
}

pub(super) enum Rule<'a, M> {
    Allow,
    Disabled(&'a str),
    Check(&'a str, Option<EditorAbility<M>>),
}

pub(super) fn resolve<E: Editor + ?Sized>(action: &str) -> Rule<'_, E::Model> {
    let (name, explicit) = match E::action_permission(action) {
        Some(Permission::Allow) => return Rule::Allow,
        Some(Permission::Deny | Permission::Ability("")) => return Rule::Disabled(action),
        Some(Permission::Ability(name)) => (name, true),
        None => (
            match action {
                "read" => "view",
                "edit" => "update",
                "remove" => "delete",
                other => other,
            },
            false,
        ),
    };
    if let Some(policy) = E::policy() {
        if let Some(check) = policy.abilities.get(name) {
            return Rule::Check(action, Some(*check));
        }
        if !explicit {
            return Rule::Check(action, None);
        }
    } else if !explicit {
        return Rule::Allow;
    }
    Rule::Check(action, E::gates().abilities.get(name).copied())
}

impl<M> Rule<'_, M> {
    pub(super) async fn check(&self, request: &Request, row: Option<&M>) -> laravel::Result<()> {
        let (action, access) = match *self {
            Self::Allow => return Ok(()),
            Self::Disabled(action) | Self::Check(action, None) => (action, Access::from(false)),
            Self::Check(action, Some(check)) => (action, check(request, row).await?),
        };
        // Only explicit denials are safe to display. Other errors propagate.
        if let Err(error) = access.authorize() {
            let message = error.to_string();
            let message = if message.is_empty() {
                "This action is unauthorized.".to_owned()
            } else {
                crate::escape(&message)
            };
            let mut denied = EditorError::message(format!(
                r#"<div class="DTE_Form_Error_Item">{message}</div>"#
            ));
            denied.denial = Some((error.status(), action.to_owned()));
            return Err(denied.into());
        }
        Ok(())
    }
}
