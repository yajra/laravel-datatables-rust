//! Server-side protocol for DataTables Editor mutations.

mod permissions;
mod request;
mod upload;

use std::{collections::BTreeMap, fmt, future::Future, str::FromStr};

use laravel::{
    axum::{
        Json,
        handler::Handler as _,
        http::StatusCode,
        response::{IntoResponse, Response},
        routing::{MethodFilter, MethodRouter},
    },
    db,
    model::{__delete, __query, Assignments, Column, Fill, Model, UpdateBuilder},
    routing::Handler,
    validation::{Rule, Rules, ValidationError},
};
use serde::Serialize;

pub use permissions::{EditorAbility, EditorPolicy, Permission};
pub use request::EditorRequest;
use request::{RowAction, Submission};

pub type EditorFields = BTreeMap<String, String>;

/// Named custom handlers for one Editor. Each accepts the same extractors and responses as a Laravel route.
#[derive(Default)]
pub struct EditorActions {
    handlers: BTreeMap<&'static str, MethodRouter>,
}

impl EditorActions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn action<T: 'static>(mut self, name: &'static str, handler: impl Handler<T>) -> Self {
        let (router, _) = handler.into_method_router(MethodFilter::POST);
        self.handlers.insert(name, router);
        self
    }
}

/// A validation or business error that can be shown in the Editor form.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorError {
    #[serde(skip)]
    denial: Option<(StatusCode, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    field_errors: Vec<FieldError>,
}

#[derive(Clone, Debug, Serialize)]
struct FieldError {
    name: String,
    status: String,
}

impl EditorError {
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            denial: None,
            error: Some(message.into()),
            field_errors: Vec::new(),
        }
    }

    pub fn field(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            denial: None,
            error: None,
            field_errors: vec![FieldError {
                name: name.into(),
                status: message.into(),
            }],
        }
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.error.as_deref().unwrap_or("Editor validation failed"))
    }
}

impl std::error::Error for EditorError {}

impl IntoResponse for EditorError {
    fn into_response(self) -> Response {
        if let Some((status, action)) = self.denial {
            #[derive(Serialize)]
            struct Denial {
                action: String,
                data: [(); 0],
                error: Option<String>,
            }
            return (
                status,
                Json(Denial {
                    action,
                    data: [],
                    error: self.error,
                }),
            )
                .into_response();
        }
        Json(self).into_response()
    }
}

#[derive(Serialize)]
struct EditorResponse<T> {
    action: &'static str,
    data: Vec<T>,
}

#[derive(Serialize)]
struct EditorRow<M> {
    #[serde(flatten)]
    model: M,
    #[serde(rename = "DT_RowId")]
    id: String,
}

impl<M: Model> From<M> for EditorRow<M> {
    fn from(model: M) -> Self {
        let id = M::META.key.get(&model).to_string();
        Self { model, id }
    }
}

type AssignColumn<M> = dyn Fn(&mut Assignments<M>, &str) -> Result<(), EditorError> + Send + Sync;

/// A model column that may be written from an Editor form.
pub struct EditorColumn<M: Model> {
    name: &'static str,
    assign: Box<AssignColumn<M>>,
}

impl<M: Model> EditorColumn<M> {
    pub fn new<T>(column: Column<M, T>) -> Self
    where
        T: FromStr + db::IntoExpr + Clone + Send + Sync + 'static,
    {
        Self {
            name: column.name(),
            assign: Box::new(move |values, value| {
                let value = value
                    .parse::<T>()
                    .map_err(|_| EditorError::field(column.name(), "Invalid value"))?;
                values.__set::<Column<M, T>, T>(column, value);
                Ok(())
            }),
        }
    }
}

struct EditorValues<M: Model>(Assignments<M>);

impl<M: Model> Fill<M> for EditorValues<M> {
    fn __fill(self, values: &mut Assignments<M>) {
        *values = self.0;
    }
}

/// Configure a model-backed Editor. The package writes and validates each batch.
pub trait Editor {
    type Model: Model<Key: FromStr> + Serialize;

    fn columns() -> impl IntoIterator<Item = EditorColumn<Self::Model>>;

    fn query() -> db::Builder<Self::Model> {
        __query::<Self::Model>()
    }

    /// Set this to the nullable timestamp column to enable soft deletion on this editor.
    const DELETED_AT: Option<&'static str> = None;

    fn active_query() -> db::Builder<Self::Model> {
        let query = Self::query();
        match Self::DELETED_AT {
            Some(column) => query.filter(db::col(column).is_null()),
            None => query,
        }
    }

    const UPLOAD_DISK: &'static str = "public";
    const UPLOAD_DIRECTORY: &'static str = "editor";

    /// Return the file rules for an accepted uploadField.
    fn upload_rules(_field: &str) -> Option<Vec<Rule>> {
        None
    }

    fn authorize() -> laravel::Result<()> {
        Ok(())
    }

    /// Opt in to a policy for this editor. Missing abilities deny access.
    fn policy() -> Option<EditorPolicy<Self::Model>> {
        None
    }

    /// Override an action's default permission, even if no policy is configured.
    fn action_permission(_action: &str) -> Option<Permission> {
        None
    }

    /// Only explicit ability overrides may fall back to these named gates.
    fn gates() -> EditorPolicy<Self::Model> {
        EditorPolicy::new()
    }

    fn custom_actions() -> EditorActions {
        EditorActions::new()
    }

    fn create_rules() -> Rules {
        Rules::new()
    }

    fn edit_rules(_model: &Self::Model) -> Rules {
        Rules::new()
    }

    fn remove_rules(_model: &Self::Model) -> Rules {
        Rules::new()
    }

    fn process(request: EditorRequest) -> impl Future<Output = laravel::Result<Response>> + Send {
        async move {
            Self::authorize()?;
            match dispatch::<Self>(request).await {
                Ok(response) => Ok(response),
                Err(error) => {
                    if let Some(error) = error.downcast_ref::<EditorError>() {
                        return Ok(error.clone().into_response());
                    }
                    Err(error)
                }
            }
        }
    }
}

async fn dispatch<E: Editor + ?Sized>(
    EditorRequest(submission, context): EditorRequest,
) -> laravel::Result<Response> {
    let (action, rows) = match submission {
        Submission::Rows(action, rows) => (action, rows),
        Submission::Upload(request) => {
            permissions::resolve::<E>("upload")
                .check(&context, None)
                .await?;
            return upload::handle::<E>(request).await;
        }
        Submission::Read(ids) => {
            let rule = permissions::resolve::<E>("read");
            if matches!(rule, permissions::Rule::Disabled(_)) {
                rule.check(&context, None).await?;
            }
            let keys = ids
                .iter()
                .map(|id| row_key::<E::Model>(id))
                .collect::<Result<Vec<_>, _>>()?;
            let mut data = Vec::new();
            if !keys.is_empty() {
                let models = E::active_query()
                    .filter(db::col(E::Model::META.key.name()).is_in(keys))
                    .get()
                    .await?;
                for model in models {
                    rule.check(&context, Some(&model)).await?;
                    data.push(EditorRow::from(model));
                }
            }
            return Ok(Json(EditorResponse {
                action: "read",
                data,
            })
            .into_response());
        }
        Submission::Custom(name, request) => {
            let handler = E::custom_actions()
                .handlers
                .remove(name.as_str())
                .ok_or_else(|| EditorError::message("Unsupported Editor action"))?;
            permissions::resolve::<E>(&name)
                .check(&context, None)
                .await?;
            return Ok(handler.call(request, ()).await);
        }
    };
    let rule = permissions::resolve::<E>(action.name());
    if action == RowAction::Create || matches!(rule, permissions::Rule::Disabled(_)) {
        rule.check(&context, None).await?;
    }
    if rows.is_empty() {
        return Err(EditorError::message("No Editor rows were submitted").into());
    }
    let connection = match E::Model::META.connection {
        Some(name) => db::connection(name)?,
        None => db::default_connection()?,
    };
    let columns: Vec<_> = E::columns().into_iter().collect();
    let data = connection
        .transaction(async |_| {
            let mut data = Vec::new();
            for (id, mut fields) in rows {
                for value in fields.values_mut() {
                    *value = value.trim().to_owned();
                }
                if let Some(model) =
                    change_row::<E>(action, &id, &fields, &columns, &rule, &context).await?
                {
                    data.push(EditorRow::from(model));
                }
            }
            Ok(data)
        })
        .await?;
    Ok(Json(EditorResponse {
        action: action.name(),
        data,
    })
    .into_response())
}

fn by_key<M: Model>(query: db::Builder<M>, key: M::Key) -> db::Builder<M> {
    query.filter(db::col(M::META.key.name()).eq(db::IntoExpr::into_expr(key)))
}

fn deletion_column<E: Editor + ?Sized>() -> Result<&'static str, EditorError> {
    E::DELETED_AT.ok_or_else(|| EditorError::message("This editor does not use soft deletes"))
}

async fn change_row<E: Editor + ?Sized>(
    action: RowAction,
    id: &str,
    fields: &EditorFields,
    columns: &[EditorColumn<E::Model>],
    rule: &permissions::Rule<'_, E::Model>,
    context: &laravel::http::Request,
) -> laravel::Result<Option<E::Model>> {
    let key = match action {
        RowAction::Create => {
            let values = writable_values(columns, fields, E::DELETED_AT)?;
            validate(E::create_rules(), fields).await?;
            let builder: laravel::model::CreateBuilder<E::Model> = E::query().create().into();
            let model = builder.fill(values).await?;
            E::Model::META.key.get(&model).clone()
        }
        RowAction::Edit => {
            let key = row_key::<E::Model>(id)?;
            let mut model = by_key(E::active_query(), key.clone())
                .lock_for_update()
                .first()
                .await?
                .ok_or_else(unavailable)?;
            rule.check(context, Some(&model)).await?;
            let values = writable_values(columns, fields, E::DELETED_AT)?;
            validate(E::edit_rules(&model), fields).await?;
            UpdateBuilder::new(&mut model).fill(values).await?;
            key
        }
        RowAction::Restore => {
            let column = deletion_column::<E>()?;
            let key = row_key::<E::Model>(id)?;
            let trashed = E::query().filter(db::col(column).is_not_null());
            let model = by_key(trashed, key.clone())
                .lock_for_update()
                .first()
                .await?
                .ok_or_else(unavailable)?;
            rule.check(context, Some(&model)).await?;
            validate(E::edit_rules(&model), fields).await?;
            laravel::model::__update_values(
                &model,
                db::Values::new().set(column, db::raw!("NULL")),
            )
            .await?;
            key
        }
        RowAction::Remove | RowAction::ForceDelete => {
            let query = if action == RowAction::ForceDelete {
                deletion_column::<E>()?;
                E::query()
            } else {
                E::active_query()
            };
            let model = by_key(query, row_key::<E::Model>(id)?)
                .lock_for_update()
                .first()
                .await?
                .ok_or_else(unavailable)?;
            rule.check(context, Some(&model)).await?;
            validate(E::remove_rules(&model), fields).await?;
            if let (RowAction::Remove, Some(column)) = (action, E::DELETED_AT) {
                laravel::model::__update_values(
                    &model,
                    db::Values::new().set(column, db::raw!("CURRENT_TIMESTAMP")),
                )
                .await?;
            } else {
                __delete(model).await?;
            }
            return Ok(None);
        }
    };
    let model = by_key(E::active_query(), key)
        .first()
        .await?
        .ok_or_else(unavailable)?;
    Ok(Some(model))
}

fn row_key<M: Model<Key: FromStr>>(id: &str) -> Result<M::Key, EditorError> {
    let key = id
        .parse::<M::Key>()
        .map_err(|_| EditorError::message("Invalid row ID"))?;
    if key.to_string() != id {
        return Err(EditorError::message("Invalid row ID"));
    }
    Ok(key)
}

fn unavailable() -> EditorError {
    EditorError::message("This row is unavailable")
}

fn writable_values<M: Model>(
    columns: &[EditorColumn<M>],
    fields: &EditorFields,
    deleted_at: Option<&str>,
) -> Result<EditorValues<M>, EditorError> {
    let mut values = Assignments::default();
    for (name, value) in fields {
        let column = columns
            .iter()
            .find(|column| {
                column.name == name
                    && column.name != M::META.key.name()
                    && Some(column.name) != deleted_at
            })
            .ok_or_else(|| EditorError::message("This field cannot be edited"))?;
        (column.assign)(&mut values, value)?;
    }
    Ok(EditorValues(values))
}

async fn validate(rules: Rules, fields: &EditorFields) -> laravel::Result<()> {
    let input = fields
        .iter()
        .map(|(name, value)| (name.clone(), value.clone().into()))
        .collect();
    match rules.validate(&input).await {
        Ok(()) => Ok(()),
        Err(ValidationError::Failed(error)) => Err(error),
        Err(ValidationError::Invalid(errors)) => Err(EditorError {
            denial: None,
            error: None,
            field_errors: errors
                .errors()
                .iter()
                .filter_map(|(name, messages)| {
                    Some(FieldError {
                        name: name.clone(),
                        status: messages.first()?.clone(),
                    })
                })
                .collect(),
        }
        .into()),
    }
}
