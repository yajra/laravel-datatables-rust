use laravel::{
    auth::{Access, Authenticatable, RememberToken},
    hash::PasswordHash,
    http::client::Attachment,
};
use laravel_datatables::editor::{Editor, EditorActions, EditorColumn, EditorPolicy, Permission};

use super::{Application, MakesHttpRequests, create_editor_users, database_test_app, db, json};
use crate::editor_demo::EditorUser;

#[derive(Clone, Authenticatable)]
struct Actor {
    id: i64,
    password: Option<PasswordHash>,
    remember_token: Option<RememberToken>,
}

struct Restricted;

impl Editor for Restricted {
    type Model = EditorUser;
    const DELETED_AT: Option<&'static str> = Some("deleted_at");

    fn columns() -> impl IntoIterator<Item = EditorColumn<EditorUser>> {
        [EditorColumn::new(EditorUser::name)]
    }

    fn query() -> db::Builder<EditorUser> {
        EditorUser::query().filter(EditorUser::id.lt(3))
    }

    fn policy() -> Option<EditorPolicy<EditorUser>> {
        let mut policy = EditorPolicy::<EditorUser>::new();
        for name in ["view", "update", "delete", "restore", "forceDelete"] {
            policy = policy.ability(name, |request, row| {
                Box::pin(async move {
                    let row = row.unwrap();
                    assert_ne!(row.name, "Changed");
                    assert!(row.id < 3);
                    let user = request.user::<Actor>().await?.unwrap();
                    Ok(if user.id == row.id {
                        Access::allow()
                    } else {
                        Access::deny_as_not_found()
                    })
                })
            });
        }
        Some(
            policy
                .ability("create", |_, row| {
                    Box::pin(async move {
                        assert!(row.is_none());
                        Ok(Access::deny("No <create> & save"))
                    })
                })
                .ability("preview", |_, _| Box::pin(async { Ok(Access::deny("")) })),
        )
    }

    fn gates() -> EditorPolicy<EditorUser> {
        EditorPolicy::new()
            .ability("upload", |_, _| Box::pin(async { Ok(Access::allow()) }))
            .ability("preview", |_, _| Box::pin(async { Ok(Access::allow()) }))
            .ability("export", |_, row| {
                Box::pin(async move { Ok(row.is_none().into()) })
            })
    }

    fn action_permission(action: &str) -> Option<Permission> {
        match action {
            "show" => Some(Permission::Ability("preview")),
            "download" => Some(Permission::Ability("export")),
            "missing" => Some(Permission::Ability("undefined")),
            "public" => Some(Permission::Allow),
            _ => None,
        }
    }

    fn custom_actions() -> EditorActions {
        EditorActions::new()
            .action("preview", || async { "private" })
            .action("show", || async { "private" })
            .action("missing", || async { "private" })
            .action("download", || async { "report" })
            .action("public", || async { "visible" })
    }
}

struct Selective;

impl Editor for Selective {
    type Model = EditorUser;

    fn columns() -> impl IntoIterator<Item = EditorColumn<EditorUser>> {
        []
    }

    fn action_permission(action: &str) -> Option<Permission> {
        match action {
            "remove" => Some(Permission::Deny),
            "edit" => Some(Permission::Ability("change")),
            "create" => Some(Permission::Ability("new")),
            _ => None,
        }
    }

    fn gates() -> EditorPolicy<EditorUser> {
        EditorPolicy::new()
            .ability("view", |_, _| Box::pin(async { Ok(false.into()) }))
            .ability("change", |_, _| {
                Box::pin(async { Ok(Access::deny("Blocked")) })
            })
            .ability("new", |_, _| Box::pin(async { Err(laravel::abort(401)) }))
    }
}

fn policy_app() -> Application {
    database_test_app(Application::configure().with_routing(|routing, _| {
        routing.api(|routes| {
            routes.post("/restricted", Restricted::process);
            routes.post("/selective", Selective::process);
        });
    }))
}

#[laravel::test(app = policy_app)]
async fn editor_checks_scoped_rows_before_changes_and_rolls_back_denied_batches(
    app: Application,
) -> laravel::Result<()> {
    create_editor_users().await?;
    db::query!("INSERT INTO editor_users (id, name, team) VALUES (1, 'Ada', 'Red'), (2, 'Grace', 'Blue'), (3, 'Outside', 'Red')")
        .statement().await?;
    let actor = Actor {
        id: 1,
        password: None,
        remember_token: None,
    };
    let post = || app.post("/api/restricted").acting_as(&actor);
    post()
        .json(json!({"action":"read", "ids":[1,2,3]}))
        .await
        .assert_status(404)
        .assert_json_count_at("data", 0);
    post()
        .json(json!({"action":"read", "ids":[1,3]}))
        .await
        .assert_ok()
        .assert_json_count_at("data", 1);
    for action in ["edit", "remove", "restore", "forceDelete"] {
        if action == "restore" {
            db::query!("UPDATE editor_users SET deleted_at = '2026-01-01'")
                .statement()
                .await?;
        }
        let data = if action == "edit" {
            json!({"1":{"name":"Changed"}, "2":{"name":"Changed"}})
        } else {
            json!({"1":[], "2":[]})
        };
        post()
            .json(json!({"action":action,"data":data}))
            .await
            .assert_status(404)
            .assert_json_path("action", action)
            .assert_json_count_at("data", 0);
        let rows = EditorUser::query()
            .order_by(EditorUser::id.asc())
            .get()
            .await?;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "Ada");
        assert_eq!(
            rows[0].deleted_at.is_some(),
            matches!(action, "restore" | "forceDelete")
        );
    }
    post()
        .json(json!({"action":"restore","data":{"1":[]}}))
        .await
        .assert_ok()
        .assert_json_path("data.0.name", "Ada");
    Ok(())
}

#[laravel::test(app = policy_app)]
async fn editor_policy_precedes_validation_storage_and_custom_handlers(
    app: Application,
) -> laravel::Result<()> {
    let post = || app.post("/api/restricted");
    let result = post()
        .json(json!({"action":"create", "data":[{"invalid":"x"}]}))
        .await;
    assert_eq!(
        result.assert_status(403).json(),
        json!({"action":"create","error":r#"<div class="DTE_Form_Error_Item">No &lt;create&gt; &amp; save</div>"#, "data":[]})
    );
    post()
        .attach("upload", Attachment::from_data(b"file".as_slice(), "a.txt"))
        .form([("action", "upload"), ("uploadField", "attachment")])
        .await
        .assert_status(403)
        .assert_json_count_at("data", 0);
    for action in ["preview", "show", "missing"] {
        post()
            .form([("action", action)])
            .await
            .assert_status(403)
            .assert_json_path("action", action)
            .assert_json_path(
                "error",
                r#"<div class="DTE_Form_Error_Item">This action is unauthorized.</div>"#,
            );
    }
    post()
        .form([("action", "other")])
        .await
        .assert_ok()
        .assert_json_path("error", "Unsupported Editor action");
    assert_eq!(
        post()
            .form([("action", "download")])
            .await
            .assert_ok()
            .text(),
        "report"
    );
    assert_eq!(
        post().form([("action", "public")]).await.assert_ok().text(),
        "visible"
    );
    Ok(())
}

#[laravel::test(app = policy_app)]
async fn editor_only_checks_selected_gates_without_a_policy(
    app: Application,
) -> laravel::Result<()> {
    create_editor_users().await?;
    db::query!("INSERT INTO editor_users (id, name, team) VALUES (1, 'Ada', 'Red')")
        .statement()
        .await?;
    let post = || app.post("/api/selective");
    post()
        .json(json!({"action":"read", "ids":[1]}))
        .await
        .assert_ok()
        .assert_json_count_at("data", 1);
    post()
        .json(json!({"action":"edit","data":{"1":{}}}))
        .await
        .assert_status(403)
        .assert_json_path("error", r#"<div class="DTE_Form_Error_Item">Blocked</div>"#);
    for data in [json!({}), json!({"999":{}}), json!({"1":[]})] {
        post()
            .json(json!({"action":"remove","data":data}))
            .await
            .assert_status(403)
            .assert_json_count_at("data", 0);
    }
    for (action, data) in [
        ("edit", json!({"1":[]})),
        ("remove", json!({"1":["invalid"]})),
    ] {
        post()
            .json(json!({"action":action, "data":data}))
            .await
            .assert_ok()
            .assert_json_path("error", "Invalid Editor rows");
    }
    post()
        .json(json!({"action":"create","data":[{}]}))
        .await
        .assert_status(401);
    Ok(())
}
