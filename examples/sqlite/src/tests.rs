mod permissions;
mod relations;

use std::sync::{Arc, Mutex};

use laravel::{
    Application, db,
    foundation::ApplicationBuilder,
    model::model,
    testing::{MakesHttpRequests, prelude::json},
};
use laravel_datatables::{Column, DataTables};

use super::*;

fn test_app() -> Application {
    database_test_app(routes::configure())
}

fn database_test_app(builder: ApplicationBuilder) -> Application {
    let url =
        std::env::var("DATATABLES_TEST_DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".into());
    builder
        .with_env("DB_CONNECTION", "testing")
        .with_env("DATABASE_URL", url)
        // Temporary tables live on the connection that created them.
        .with_env("DB_MAX_CONNECTIONS", "1")
        .with_env("SESSION_DRIVER", "memory")
        .create()
}

async fn create_users() -> laravel::Result<()> {
    db::default_connection()?
        .schema()
        .create("users", |table| {
            table.temporary();
            table.id();
            table.string("name");
        })
        .await
}

async fn create_products() -> laravel::Result<()> {
    db::default_connection()?
        .schema()
        .create("products", |table| {
            table.temporary();
            table.id();
            table.string("sku");
            table.big_integer("stock");
        })
        .await
}

async fn create_editor_users() -> laravel::Result<()> {
    db::default_connection()?
        .schema()
        .create("editor_users", |table| {
            table.temporary();
            table.id();
            table.string("name");
            table.string("team");
            table.string("attachment").default("");
            table.string("deleted_at").nullable();
        })
        .await
}

#[laravel::test(app = test_app)]
async fn database_sources_count_filter_and_page_in_sql(app: Application) -> laravel::Result<()> {
    create_users().await?;
    db::query!("INSERT INTO users VALUES (1, 'Alpha & Beta'), (2, 'Alpha'), (3, 'Other')")
        .statement()
        .await?;

    let statements = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&statements);
    db::listen(move |query| {
        recorded
            .lock()
            .unwrap()
            .push(query.sql.to_ascii_lowercase())
    });

    let params = "?draw=4&start=1&length=1&search%5Bvalue%5D=alpha&order%5B0%5D%5Bcolumn%5D=0&order%5B0%5D%5Bdir%5D=desc";
    let columns = "&columns%5B0%5D%5Bdata%5D=display_id&columns%5B0%5D%5Bname%5D=id&columns%5B0%5D%5Borderable%5D=true&columns%5B1%5D%5Bdata%5D=name&columns%5B1%5D%5Bsearchable%5D=true";
    let params = format!("{params}{columns}");
    for endpoint in ["/users/data", "/users/query"] {
        statements.lock().unwrap().clear();
        app.get(format!("{endpoint}{params}"))
            .await
            .assert_ok()
            .assert_json_path("draw", 4)
            .assert_json_path("recordsTotal", 3)
            .assert_json_path("recordsFiltered", 2)
            .assert_json_count_at("data", 1)
            .assert_json_path("data.0.name", "Alpha & Beta");

        let sql = statements.lock().unwrap();
        assert_eq!(sql.len(), 3, "{endpoint}: {sql:?}");
        assert!(
            sql[0].contains("count(") && !sql[0].contains(" where "),
            "{sql:?}"
        );
        assert!(
            sql[1].contains("count(") && sql[1].contains("like "),
            "{sql:?}"
        );
        assert!(
            ["like ", " order by ", " desc", " limit ", " offset "]
                .into_iter()
                .all(|clause| sql[2].contains(clause)),
            "{sql:?}"
        );
    }

    statements.lock().unwrap().clear();
    app.get(format!("/users/collection{params}"))
        .await
        .assert_ok()
        .assert_json_path("recordsFiltered", 2)
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.id", 1);
    {
        let sql = statements.lock().unwrap();
        assert_eq!(sql.len(), 1, "{sql:?}");
        assert!(!sql[0].contains(" limit "), "{sql:?}");
    }

    app.get("/users/data?columns%5B0%5D%5Bdata%5D=id%28%29&columns%5B0%5D%5Borderable%5D=true&order%5B0%5D%5Bcolumn%5D=0")
        .await
        .assert_status(400);

    Ok(())
}

#[model]
pub struct Product {
    pub id: i64,
    pub sku: String,
    pub stock: i64,
}

fn product_columns() -> [Column; 2] {
    [Column::new("sku"), Column::new("stock").searchable(false)]
}

fn products_app() -> Application {
    database_test_app(Application::configure().with_routing(|routing, _| {
        routing.api_prefix("").api(|routes| {
            routes.get("/products/query", |table: DataTables| async move {
                table
                    .query(db::table("products"))
                    .columns(product_columns())
                    .to_json::<Product>()
                    .await
            });
            routes.get("/products/model", |table: DataTables| async move {
                table
                    .model(Product::query())
                    .columns(product_columns())
                    .to_json()
                    .await
            });
        });
    }))
}

#[laravel::test(app = products_app)]
async fn database_paths_accept_other_models_and_columns(app: Application) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1, 'AX-1', 4), (2, 'AX-2', 2), (3, 'BY-1', 1)")
        .statement()
        .await?;

    for endpoint in ["/products/query", "/products/model"] {
        app.get(format!("{endpoint}?start=0&length=1&search%5Bvalue%5D=AX&order%5B0%5D%5Bcolumn%5D=1&order%5B0%5D%5Bdir%5D=asc"))
            .await
            .assert_ok()
            .assert_json_path("recordsTotal", 3)
            .assert_json_path("recordsFiltered", 2)
            .assert_json_count_at("data", 1)
            .assert_json_path("data.0.sku", "AX-2")
            .assert_json_path("data.0.stock", 2);
    }

    Ok(())
}

#[laravel::test(app = test_app)]
async fn demo_options_include_client_column_definitions(app: Application) {
    for source in ["model", "eloquent"] {
        app.get(format!("/users/options?source={source}"))
            .await
            .assert_ok()
            .assert_json_path("ajax", "/users/data");
    }

    app.get("/users/options?source=query")
        .await
        .assert_ok()
        .assert_json_path("ajax", "/users/query")
        .assert_json_path("columns.0.data", "id")
        .assert_json_path("columns.0.name", "id")
        .assert_json_path("columns.0.title", "ID")
        .assert_json_path("columns.0.searchable", true)
        .assert_json_path("columns.0.orderable", true)
        .assert_json_path("columns.1.searchable", true)
        .assert_json_path("columns.1.orderable", true)
        .assert_json_path("columns.1.render.0", "text")
        .assert_json_path("orderMulti", true)
        .assert_json_path("pageLength", 25);

    app.get("/")
        .await
        .assert_ok()
        .assert_see("href=\"/?source=model\"")
        .assert_see("<th scope=\"col\">ID</th>")
        .assert_see("<code id=\"html-example\">{{ datatable_table }}</code>")
        .assert_see("<a href=\"/buttons\">Buttons Service</a>");

    app.get("/buttons")
        .await
        .assert_ok()
        .assert_see("<h1>Buttons Service</h1>")
        .assert_see("GET /buttons?action=csv")
        .assert_see("Button::csv");
}

#[laravel::test(app = test_app)]
async fn csv_exports_filtered_rows_beyond_the_current_page(
    app: Application,
) -> laravel::Result<()> {
    create_users().await?;
    db::query!("INSERT INTO users VALUES (1, 'Alpha, Beta'), (2, '=Alpha'), (3, 'Other')")
        .statement()
        .await?;

    let statements = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&statements);
    db::listen(move |query| {
        recorded
            .lock()
            .unwrap()
            .push(query.sql.to_ascii_lowercase());
    });

    let params = "?action=csv&draw=4&start=1&length=1&search%5Bvalue%5D=alpha&order%5B0%5D%5Bcolumn%5D=0&order%5B0%5D%5Bdir%5D=desc";
    let response = app.get(format!("/buttons{params}")).await;
    response
        .assert_ok()
        .assert_header("content-type", "text/csv; charset=utf-8")
        .assert_header("content-disposition", "attachment; filename=\"users.csv\"")
        .assert_header("cache-control", "private, no-store");
    assert_eq!(
        response.text(),
        "\u{feff}\"ID\",\"Name\"\r\n\"2\",\"'=Alpha\"\r\n\"1\",\"Alpha, Beta\"\r\n"
    );

    let sql = statements.lock().unwrap();
    assert_eq!(sql.len(), 1, "{sql:?}");
    assert!(
        !sql[0].contains("count(") && !sql[0].contains(" limit "),
        "{sql:?}"
    );
    assert!(
        sql[0].contains("like ") && sql[0].contains(" order by "),
        "{sql:?}"
    );

    Ok(())
}

#[laravel::test(app = test_app)]
async fn service_renders_view_json_and_csv_from_one_route(app: Application) -> laravel::Result<()> {
    create_users().await?;
    db::query!("INSERT INTO users VALUES (1, 'Ada'), (2, 'Grace')")
        .statement()
        .await?;

    app.get("/buttons")
        .await
        .assert_ok()
        .assert_see("<h1>Buttons Service</h1>")
        .assert_see("id=\"datatable-options\"")
        .assert_see("UsersDataTable::render(\"buttons\").await");

    app.get("/buttons?draw=7&start=0&length=1&search%5Bvalue%5D=Grace&order%5B0%5D%5Bcolumn%5D=0&order%5B0%5D%5Bdir%5D=desc")
        .await
        .assert_ok()
        .assert_json_path("draw", 7)
        .assert_json_path("recordsTotal", 2)
        .assert_json_path("recordsFiltered", 1)
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.name", "Grace");

    app.get("/buttons?draw=8&order%5B0%5D%5Bcolumn%5D=1&order%5B0%5D%5Bdir%5D=desc")
        .await
        .assert_ok()
        .assert_json_path("data.0.name", "Grace");

    let csv = app.get("/buttons?action=csv").await;
    csv.assert_ok()
        .assert_header("content-type", "text/csv; charset=utf-8")
        .assert_header("content-disposition", "attachment; filename=\"users.csv\"");
    assert!(csv.text().contains("\"1\",\"Ada\""));
    assert!(csv.text().contains("\"2\",\"Grace\""));
    Ok(())
}

fn editor_test_app() -> Application {
    database_test_app(routes::configure().with_env("APP_ENV", "testing").with_env(
        "APP_KEY",
        "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    ))
}

#[laravel::test(app = editor_test_app)]
async fn editor_count_action_accepts_a_form_or_json_without_rows(
    app: Application,
) -> laravel::Result<()> {
    create_editor_users().await?;
    db::query!("INSERT INTO editor_users (id, name, team) VALUES (1, 'Ada', 'Engineering'), (2, 'Grace', 'Research')")
        .statement()
        .await?;
    let page = app.get("/editor").await;
    let token = page
        .text()
        .split_once("data-csrf=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let post = || {
        app.post("/editor")
            .with_cookies_from(&page)
            .header("Sec-Fetch-Site", "cross-site")
            .header("X-CSRF-TOKEN", &token)
    };

    app.post("/editor")
        .header("Sec-Fetch-Site", "cross-site")
        .form([("action", "countUsers")])
        .await
        .assert_status(403)
        .assert_header("X-CSRF-Error", "token-mismatch");
    assert_eq!(
        post()
            .form([("action", "countUsers")])
            .await
            .assert_ok()
            .json(),
        2
    );
    assert_eq!(
        post()
            .json(json!({"action": "countUsers", "data": []}))
            .await
            .assert_ok()
            .json(),
        2
    );
    post()
        .form([("action", "countUsers"), ("action", "edit")])
        .await
        .assert_json_path("error", "Expected one Editor action");
    post()
        .form([("action", "create")])
        .await
        .assert_json_path("error", "No Editor rows were submitted");
    post()
        .form([("action", "unregistered")])
        .await
        .assert_json_path("error", "Unsupported Editor action");
    Ok(())
}

fn custom_actions_app() -> Application {
    use laravel::axum::{Form, Json};
    use laravel_datatables::editor::{Editor, EditorActions, EditorColumn};

    struct TestEditor;
    impl Editor for TestEditor {
        type Model = Product;

        fn query() -> db::Builder<Product> {
            Product::query().filter(Product::stock.gt(0))
        }

        fn columns() -> impl IntoIterator<Item = EditorColumn<Product>> {
            []
        }

        fn custom_actions() -> EditorActions {
            EditorActions::new()
                .action(
                    "fromForm",
                    |Form(input): Form<HashMap<String, String>>| async move { Json(input) },
                )
                .action(
                    "fromJson",
                    |Json(input): Json<HashMap<String, String>>| async move { Json(input) },
                )
                .action("edit", || async { "must use built-in edit" })
        }
    }
    database_test_app(Application::configure().with_routing(|routing, _| {
        routing.api(|routes| {
            routes.post("/actions", TestEditor::process);
        });
    }))
}

#[laravel::test(app = custom_actions_app)]
async fn editor_respects_model_scope_and_plain_delete(app: Application) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'Visible',1), (2,'Hidden',0)")
        .statement()
        .await?;
    for action in ["restore", "forceDelete"] {
        app.post("/api/actions")
            .json(json!({"action":action, "data":{"1":{}}}))
            .await
            .assert_json_path("error", "This editor does not use soft deletes");
    }
    app.post("/api/actions")
        .json(json!({"action":"read","ids":[1,2]}))
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.id", 1);
    app.post("/api/actions")
        .json(json!({"action":"remove","data":{"1":{}, "2":{}}}))
        .await
        .assert_json_path("error", "This row is unavailable");
    assert_eq!(db::table("products").count().await?, 2);
    app.post("/api/actions")
        .json(json!({"action":"remove","data":{"1":{}}}))
        .await
        .assert_json_path("action", "remove");
    assert_eq!(db::table("products").count().await?, 1);
    Ok(())
}

#[laravel::test(app = custom_actions_app)]
async fn named_handlers_receive_the_original_payload(app: Application) {
    app.post("/api/actions")
        .form([("action", "fromForm"), ("reason", "A & B")])
        .await
        .assert_ok()
        .assert_json_path("reason", "A & B");
    app.post("/api/actions")
        .json(json!({"action": "fromJson", "reason": "A & B"}))
        .await
        .assert_ok()
        .assert_json_path("reason", "A & B");
    app.post("/api/actions")
        .form([("action", "edit")])
        .await
        .assert_json_path("error", "No Editor rows were submitted");
}

#[laravel::test(app = editor_test_app)]
async fn editor_posts_create_edit_remove_with_csrf_and_atomic_batches(
    app: Application,
) -> laravel::Result<()> {
    create_editor_users().await?;

    let page = app.get("/editor").await;
    page.assert_ok().assert_see("Editor setup");
    let token = page
        .text()
        .split_once("data-csrf=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let form = || {
        app.post("/editor")
            .with_cookies_from(&page)
            .header("Sec-Fetch-Site", "cross-site")
            .header("X-CSRF-TOKEN", &token)
            .header("Accept", "application/json")
    };

    app.post("/editor")
        .header("Sec-Fetch-Site", "cross-site")
        .form([("action", "create")])
        .await
        .assert_status(403)
        .assert_header("X-CSRF-Error", "token-mismatch");

    form()
        .form([
            ("action", "create"),
            ("data[0][name]", "Ada & Grace"),
            ("data[0][team]", "Research"),
        ])
        .await
        .assert_ok()
        .assert_json_path("data.0.id", 1)
        .assert_json_path("data.0.name", "Ada & Grace");

    form()
        .form([("action", "create"), ("data[0][team]", "Research")])
        .await
        .assert_ok()
        .assert_json_path("fieldErrors.0.name", "name");

    form()
        .form([("action", "edit"), ("data[1][name]", "Ada")])
        .await
        .assert_ok()
        .assert_json_path("data.0.name", "Ada")
        .assert_json_path("data.0.team", "Research");

    form()
        .form([("action", "edit"), ("data[1][name]", "  ")])
        .await
        .assert_ok()
        .assert_json_path("fieldErrors.0.name", "name");

    form()
        .form([("action", "edit"), ("data[1][id]", "100")])
        .await
        .assert_ok()
        .assert_json_path("error", "This field cannot be edited");

    form()
        .form([
            ("action", "create"),
            ("data[0][name]", "Valid"),
            ("data[0][team]", "Research"),
            ("data[1][name]", ""),
            ("data[1][team]", "Research"),
        ])
        .await
        .assert_ok()
        .assert_json_path("fieldErrors.0.name", "name");

    form()
        .form([
            ("action", "edit"),
            ("data[1][name]", "Would be rolled back"),
            ("data[2][name]", "Missing"),
        ])
        .await
        .assert_ok()
        .assert_json_path("error", "This row is unavailable");

    form()
        .form([
            ("action", "remove"),
            ("data[1][id]", "100"),
            ("data[2][id]", "2"),
        ])
        .await
        .assert_ok()
        .assert_json_path("error", "This row is unavailable");

    app.get("/editor?draw=9")
        .await
        .assert_ok()
        .assert_json_path("recordsTotal", 1)
        .assert_json_path("data.0.name", "Ada");

    form()
        .form([("action", "remove"), ("data[1][id]", "100")])
        .await
        .assert_ok()
        .assert_json_count_at("data", 0);

    app.get("/editor?draw=10")
        .await
        .assert_ok()
        .assert_json_path("recordsTotal", 0);

    let created = form()
        .form([
            ("action", "create"),
            ("data[0][name]", "Ada"),
            ("data[0][team]", "Research"),
            ("data[1][name]", "Grace"),
            ("data[1][team]", "Engineering"),
        ])
        .await
        .assert_ok()
        .assert_json_path("data.0.name", "Ada")
        .assert_json_path("data.1.name", "Grace")
        .json();
    // A rolled-back insert can still consume a sequence value.
    let ada = created["data"][0]["id"].as_i64().unwrap();
    let grace = created["data"][1]["id"].as_i64().unwrap();
    assert_ne!(ada, grace);

    form()
        .form([
            ("action", "edit"),
            (&format!("data[{ada}][team]"), "Platform"),
            (&format!("data[{grace}][team]"), "Platform"),
        ])
        .await
        .assert_ok()
        .assert_json_path("data.0.team", "Platform")
        .assert_json_path("data.1.team", "Platform");

    form()
        .form([
            ("action", "remove"),
            (&format!("data[{ada}][id]"), &ada.to_string()),
            (&format!("data[{grace}][id]"), &grace.to_string()),
        ])
        .await
        .assert_ok()
        .assert_json_count_at("data", 0);

    app.get("/editor?draw=11")
        .await
        .assert_ok()
        .assert_json_path("recordsTotal", 0);
    Ok(())
}

#[laravel::test(app = editor_test_app)]
async fn editor_reads_restores_and_permanently_deletes_scoped_batches(
    app: Application,
) -> laravel::Result<()> {
    create_editor_users().await?;
    db::query!("INSERT INTO editor_users (id, name, team, deleted_at) VALUES (1, 'Ada', 'Engineering', NULL), (2, 'Grace', 'Research', '2026-01-01')").statement().await?;
    let page = app.get("/editor").await;
    let token = page
        .text()
        .split_once("data-csrf=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let post = || {
        app.post("/editor")
            .with_cookies_from(&page)
            .header("X-CSRF-TOKEN", &token)
    };
    post()
        .form([("action", "read"), ("ids[]", "1"), ("ids[]", "2")])
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.DT_RowId", "1");
    post()
        .json(json!({"action":"read","ids":[2,1]}))
        .await
        .assert_json_count_at("data", 1);
    app.get("/editor?draw=1&trash=1")
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.name", "Grace");
    for action in ["restore", "forceDelete"] {
        post()
            .json(json!({"action":action,"data":{"2":{"id":2}, "3":{"id":3}}}))
            .await
            .assert_json_path("error", "This row is unavailable");
        app.get("/editor?draw=1&trash=1")
            .await
            .assert_json_count_at("data", 1);
    }
    post()
        .json(json!({"action":"restore","data":{"2":{"name":""}}}))
        .await
        .assert_json_path("fieldErrors.0.name", "name");
    post()
        .json(json!({"action":"restore","data":{"2":{"id":2,"team":"ignored"}}}))
        .await
        .assert_json_path("data.0.team", "Research")
        .assert_json_path("data.0.DT_RowId", "2");
    app.get("/editor?draw=2")
        .await
        .assert_json_count_at("data", 2);
    post()
        .form([("action", "remove"), ("data[2][id]", "2")])
        .await
        .assert_ok();
    post()
        .form([("action", "forceDelete"), ("data[2][id]", "2")])
        .await
        .assert_json_path("action", "forceDelete");
    assert_eq!(db::table("editor_users").count().await?, 1);
    Ok(())
}

#[laravel::test(app = editor_test_app)]
async fn editor_upload_attaches_a_file_to_a_user_and_can_clear_it(
    app: Application,
) -> laravel::Result<()> {
    use laravel::http::client::Attachment;
    create_editor_users().await?;
    let disk = laravel::storage::fake("public")?;
    let page = app.get("/editor").await;
    let token = page
        .text()
        .split_once("data-csrf=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let post = || {
        app.post("/editor")
            .with_cookies_from(&page)
            .header("X-CSRF-TOKEN", &token)
    };
    let png: &[u8] = b"\x89PNG\r\n\x1a\n";
    for (field, bytes) in [("unknown", png), ("attachment", b"just text".as_slice())] {
        post()
            .attach("upload", Attachment::from_data(bytes, "avatar.png"))
            .form([("action", "upload"), ("uploadField", field)])
            .await
            .assert_json_path("fieldErrors.0.name", field);
    }
    let response = post()
        .attach("upload", Attachment::from_data(png, "avatar.png"))
        .form([("action", "upload"), ("uploadField", "attachment")])
        .await;
    response.assert_ok().assert_json_path("action", "upload");
    let json = response.json();
    let id = json["upload"]["id"].as_str().unwrap();
    assert!(id.starts_with("editor/"));
    assert_eq!(json["files"]["files"][id]["original_name"], "avatar.png");
    assert!(disk.exists(id).await?);

    post()
        .form([
            ("action", "create"),
            ("data[0][name]", "Ada"),
            ("data[0][team]", "Research"),
            ("data[0][attachment]", id),
        ])
        .await
        .assert_json_path("data.0.attachment", id);
    app.get("/editor?draw=1")
        .await
        .assert_json_path("data.0.attachment", id);
    for invalid in ["editor/missing.png", "../elsewhere.png"] {
        post()
            .form([("action", "edit"), ("data[1][attachment]", invalid)])
            .await
            .assert_json_path("fieldErrors.0.name", "attachment");
    }
    post()
        .form([("action", "edit"), ("data[1][team]", "New team")])
        .await
        .assert_json_path("data.0.attachment", id);
    post()
        .form([("action", "edit"), ("data[1][attachment]", "")])
        .await
        .assert_json_path("data.0.attachment", "");
    app.get("/editor?draw=2")
        .await
        .assert_json_path("data.0.attachment", "");
    Ok(())
}

#[laravel::test(app = editor_test_app)]
async fn editor_rejects_invalid_form_actions_and_duplicate_fields(app: Application) {
    let page = app.get("/editor").await;
    let token = page
        .text()
        .split_once("data-csrf=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let form = || {
        app.post("/editor")
            .with_cookies_from(&page)
            .header("Sec-Fetch-Site", "cross-site")
            .header("X-CSRF-TOKEN", &token)
    };
    form()
        .form([("action", "notRegistered"), ("data[0][name]", "Ada")])
        .await
        .assert_json_path("error", "Unsupported Editor action");
    form()
        .form([
            ("action", "create"),
            ("data[0][name]", "Ada"),
            ("data[0][name]", "Grace"),
        ])
        .await
        .assert_json_path("error", "Duplicate Editor field");
    form()
        .form([("action", "create"), ("data[0][name][0]", "Ada")])
        .await
        .assert_json_path("error", "Invalid Editor row or field");
    form()
        .form([
            ("action", "create".to_owned()),
            ("data[0][name]", "a".repeat(65_536)),
        ])
        .await
        .assert_json_path(
            "error",
            "Editor submission exceeds the body limit or could not be read",
        );
}

#[laravel::test(app = products_app)]
async fn a_draw_combines_column_filters_and_secondary_ordering(
    app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX2',5),(2,'AX2',3),(3,'AX1',8),(4,'BX1',1)")
        .statement()
        .await?;
    let params = "?draw=6&start=1&length=1&columns[0][data]=sku&columns[0][search][value]=A&columns[1][data]=stock&order[0][column]=0&order[0][dir]=asc&order[1][column]=1&order[1][dir]=asc";
    for endpoint in ["/products/query", "/products/model"] {
        app.get(format!("{endpoint}{params}"))
            .await
            .assert_ok()
            .assert_json_path("recordsTotal", 4)
            .assert_json_path("recordsFiltered", 3)
            .assert_json_path("data.0.id", 2);
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn formatted_sql_uses_typed_callbacks_and_preserves_the_original_model(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'A&B',1),(2,'Z',4)")
        .statement()
        .await?;
    let request = || {
        DataTables::from_input(
            json!({"draw": 5, "start":0, "length":1, "columns":[{"data":"label","search":{"value":"A"}},{"data":"action"}], "order":[{"column":0,"dir":"asc"}]}),
        )
    };
    let output = request()?
        .set_total_records(100)
        .model(Product::query())
        .filter_column("label", |s| db::col("sku").contains(s))
        .order_column("label", |q, dir| q.order_by(db::col("sku").order(dir)))
        .format()
        .add_index_column()
        .add_column_at("label", |row| row.sku.clone(), Some(1))
        .add_column("action", |_| "<b>Edit</b>")
        .edit_column("details.stock", |row| row.stock)
        .set_row_id("id")
        .set_row_class_using(|_| "active")
        .set_row_data([("source", "products")])
        .add_row_attr("title", |row| row.sku.clone())
        .remove_column(["stock"])
        .with("currency", "PHP")
        .to_array()
        .await?;
    assert_eq!(output.get("recordsTotal"), Some(&json!(100)));
    assert_eq!(output.get("recordsFiltered"), Some(&json!(1)));
    let row = &output.get("data").unwrap()[0];
    assert_eq!(row["sku"], "A&amp;B");
    assert_eq!(row["action"], "<b>Edit</b>");
    assert_eq!(row["label"], "A&amp;B");
    assert_eq!(row["DT_RowIndex"], 1);
    assert_eq!(row["DT_RowId"], 1);
    assert_eq!(row["DT_RowClass"], "active");
    assert_eq!(row["DT_RowAttr"]["title"], "A&amp;B");
    assert_eq!(row["DT_RowData"]["source"], "products");
    assert_eq!(row["details"]["stock"], 1);
    assert!(row.get("stock").is_none());
    assert_eq!(output.get("currency"), Some(&json!("PHP")));
    let output = request()?
        .query(db::table("products"))
        .filter(|q| q.filter(db::col("stock").gt(2)), false)
        .format::<Product>()
        .add_column("label", |row| if row.stock > 1 { "high" } else { "low" })
        .only(["label"])
        .to_array()
        .await?;
    assert_eq!(output.get("data"), Some(&json!([{"label":"high"}])));
    Ok(())
}

#[laravel::test(app = products_app)]
async fn collection_formats_before_regex_search_and_natural_order(
    _app: Application,
) -> laravel::Result<()> {
    let input = json!({"start":0,"length":-1,"columns":[{"data":"label","search":{"regex":true,"value":"^item[0-9]+$"}},{"data":"id"}],"order":[{"column":0,"dir":"asc"},{"column":1,"dir":"desc"}]});
    let output = DataTables::from_input(input)?
        .configure(|c| c.max_length = Some(2))
        .allow_regex(["label"])
        .of(
            vec![("item20", 1), ("Item2", 3), ("Item2", 4), ("other", 5)]
                .into_iter()
                .map(|(label, id)| json!({"source":label,"id":id}))
                .collect::<Vec<_>>(),
        )
        .add_column("label", |r| r["source"].clone())
        .add_index_column()
        .remove_column(["source"])
        .to_array()
        .await?;
    assert_eq!(output.get("recordsFiltered"), Some(&json!(3)));
    let rows = output.get("data").unwrap().as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], 4);
    assert_eq!(rows[1]["id"], 3);
    assert_eq!(rows[0]["DT_RowIndex"], 1);
    Ok(())
}

fn post_draw_app() -> Application {
    database_test_app(Application::configure().with_routing(|routing, _| {
        routing.api_prefix("").api(|routes| {
            routes.post("/draw", |mut request: laravel::http::Request| async move {
                DataTables::from_http(&mut request)
                    .await?
                    .of(vec![json!({"id":1,"sku":"A"}), json!({"id":2,"sku":"B"})])
                    .only(["sku"])
                    .make(false)
                    .await
            });
        });
    }))
}
#[laravel::test(app = post_draw_app)]
async fn post_draw_reads_json_and_form_with_body_precedence(app: Application) {
    app.post("/draw?draw=1").json(json!({"draw":3,"start":0,"length":1,"columns":[{"data":"sku","search":{"value":"B"}}]}))
        .await.assert_ok().assert_json_path("draw",3).assert_json_path("recordsFiltered",1).assert_json_path("data.0.0","B");
    app.post("/draw?draw=1")
        .form([
            ("draw", "4"),
            ("columns[0][data]", "sku"),
            ("columns[0][search][value]", "B"),
        ])
        .await
        .assert_ok()
        .assert_json_path("draw", 4)
        .assert_json_path("data.0.0", "B");
}

#[laravel::test(app = products_app)]
async fn count_overrides_skip_database_counts_and_config_controls_search(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'sku-1',8),(2,'SKU-2',1),(3,'Xsku',8)")
        .statement()
        .await?;
    let queries = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&queries);
    db::listen(move |query| {
        captured
            .lock()
            .unwrap()
            .push(query.sql.to_ascii_lowercase())
    });
    let request = || {
        DataTables::from_input(
            json!({"start":0,"length":-1,"columns":[{"data":"sku"}], "search":{"value":"sku"}}),
        )
    };
    let page = request()?
        .configure(|c| {
            c.search.case_insensitive = false;
            c.max_length = Some(1);
        })
        .starts_with_search(true)
        .set_total_records(30)
        .set_filtered_records(10)
        .model(Product::query().order_by(Product::id.desc()))
        .to_json()
        .await?
        .0;
    assert_eq!(
        (page.records_total, page.records_filtered, page.data.len()),
        (30, 10, 1)
    );
    assert_eq!(page.data[0].id, 1);
    assert_eq!(queries.lock().unwrap().len(), 1);
    queries.lock().unwrap().clear();
    let page = request()?
        .whitelist(["id"])
        .skip_total_records()
        .model(Product::query())
        .to_json()
        .await?
        .0;
    assert_eq!((page.records_total, page.records_filtered), (3, 3));
    assert_eq!(queries.lock().unwrap().len(), 2);
    let short = request()?
        .min_search_length(5)
        .configure(|c| c.error = Some("Enter a longer SKU".into()))
        .of(Product::query())
        .to_array()
        .await?;
    assert_eq!(short.get("error"), Some(&json!("Enter a longer SKU")));
    let regex = DataTables::from_input(
        json!({"columns":[{"data":"sku","search":{"value":"^SKU","regex":true}}]}),
    )?
    .eloquent(Product::query())
    .to_json()
    .await;
    assert_eq!(regex.err().unwrap().status(), 400);
    Ok(())
}

#[laravel::test(app = products_app)]
async fn formatted_rows_keep_column_positions_and_row_variables(
    _app: Application,
) -> laravel::Result<()> {
    let response = DataTables::from_input(json!({}))?
        .configure(|c| {
            c.json.header.push(("x-table".into(), "products".into()));
            c.json.options = laravel_datatables::JSON_PRETTY_PRINT;
        })
        .of(vec![
            json!({"id":7,"sku":"<b>A</b>","details":{"stock":2,"hidden":"x"}}),
        ])
        .add_column_at("currency", |_| "PHP", Some(1))
        .only(["sku", "currency", "details.stock"])
        .set_row_id("id")
        .set_row_class("product")
        .escape_columns(["sku"])
        .make(false)
        .await?;
    assert_eq!(response.headers()["x-table"], "products");
    let body = laravel::axum::body::to_bytes(response.into_body(), 8192).await?;
    let body = std::str::from_utf8(&body)?;
    assert!(body.contains("\n  "));
    assert!(body.contains("\"0\": \"&lt;b&gt;A&lt;/b&gt;\""));
    assert!(body.contains("\"DT_RowId\": 7"));
    assert!(!body.contains("hidden"));
    Ok(())
}

#[laravel::test(app = products_app)]
async fn sqlite_model_qualifiers_use_declared_case(_app: Application) -> laravel::Result<()> {
    if db::default_connection()?.driver() != db::Driver::Sqlite {
        return Ok(());
    }
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    let request = || {
        DataTables::from_input(
            json!({"columns":[{"data":"sku","name":"PrOdUcTs.sku"}],"search":{"value":"AX"}}),
        )
    };
    let filtered = request()?.model(Product::query()).to_json().await?.0;
    assert_eq!(filtered.records_filtered, 1);
    let restricted = request()?
        .blacklist(["products.sku"])
        .model(Product::query())
        .to_json()
        .await?
        .0;
    assert_eq!(restricted.records_filtered, 2);
    Ok(())
}

#[laravel::test(app = products_app)]
async fn sqlite_model_qualifiers_preserve_callbacks(_app: Application) -> laravel::Result<()> {
    if db::default_connection()?.driver() != db::Driver::Sqlite {
        return Ok(());
    }
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2),(3,'CZ',8)")
        .statement()
        .await?;
    let name = "PrOdUcTs.sku";
    let page = DataTables::from_input(json!({
        "columns":[{"data":"sku","name":name,"search":{"value":"4","regex":true}}],
        "order":[{"column":0,"dir":"asc"}]
    }))?
    .model(Product::query())
    .filter_column(name, |term| {
        db::col("stock").le(term.parse::<i64>().unwrap())
    })
    .order_column(name, |q, dir| q.order_by(db::col("stock").order(dir)))
    .to_json()
    .await?
    .0;
    assert_eq!(page.records_filtered, 2);
    assert_eq!(page.data[0].sku, "BY");
    Ok(())
}

#[laravel::test(app = products_app)]
async fn sql_draws_preserve_full_counts_at_the_default_limit(
    app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    for _ in 0..101 {
        db::query!("INSERT INTO products (sku, stock) VALUES ('entry', 1)")
            .statement()
            .await?;
    }
    for endpoint in ["/products/query", "/products/model"] {
        for params in ["", "?start=1&length=-1"] {
            app.get(format!("{endpoint}{params}"))
                .await
                .assert_ok()
                .assert_json_path("recordsTotal", 101)
                .assert_json_path("recordsFiltered", 101)
                .assert_json_count_at("data", 100);
        }
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn collection_search_is_literal_and_raw_paths_are_exact(
    _app: Application,
) -> laravel::Result<()> {
    let input = json!({"columns":[{"data":"name","search":{"regex":true,"value":"Record-[12]"}}]});
    let result = DataTables::from_input(input)?
        .of(vec![
            json!({"name":"Record-1"}),
            json!({"name":"Record-[12]","posts":[{"title":"<b>first</b>","body":"<p>body</p>"},{"title":"<b>second</b>"}]}),
        ])
        .raw_columns(["posts", "posts.0.title"])
        .to_array().await?;
    assert_eq!(result.get("recordsFiltered"), Some(&json!(1)));
    let row = &result.get("data").unwrap()[0];
    assert_eq!(row["name"], "Record-[12]");
    assert_eq!(row["posts"][0]["title"], "<b>first</b>");
    assert_eq!(row["posts"][0]["body"], "&lt;p&gt;body&lt;/p&gt;");
    assert_eq!(row["posts"][1]["title"], "&lt;b&gt;second&lt;/b&gt;");
    Ok(())
}

#[laravel::test(app = products_app)]
async fn qualified_blacklist_covers_bare_search_and_order(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    let page = DataTables::from_input(json!({
        "columns":[{"data":"sku","search":{"value":"BY"}}],
        "search":{"value":"BY"},"order":[{"column":0,"dir":"desc"}]
    }))?
    .blacklist(["PrOdUcTs.SkU"])
    .model(Product::query().order_by(Product::id.asc()))
    .to_json()
    .await?
    .0;
    assert_eq!(page.records_filtered, 2);
    assert_eq!(page.data[0].id, 1);
    Ok(())
}

#[laravel::test(app = products_app)]
async fn column_control_passes_a_normalized_keyword_to_filters(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'Red Hat',4),(2,'Blue Hat',2)")
        .statement()
        .await?;
    let page = DataTables::from_input(json!({
        "columns":[{"data":"sku","columnControl":{"search":{"value":["Red","Hat"],"logic":"starts"}}}]
    }))?.model(Product::query()).filter_column("sku", |term| {
        assert_eq!(term,"Red Hat%");
        db::col("sku").like(term)
    }).to_json().await?.0;
    assert_eq!(page.records_filtered, 1);
    assert_eq!(page.data[0].id, 1);
    Ok(())
}

#[laravel::test(app = products_app)]
async fn sql_aliases_follow_their_source(_app: Application) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    for (deny, count, id) in [
        ("products.sku", 2, 1),
        ("SkU", 2, 1),
        ("NAME", 2, 1),
        ("other.sku", 1, 2),
    ] {
        let page = DataTables::from_input(json!({
            "columns":[{"data":"name","search":{"value":"BY"},"columnControl":{"search":{"value":"BY"}}}],
            "search":{"value":"BY"},"order":[{"column":0,"dir":"desc"}]
        }))?.blacklist([deny])
            .query(db::table("products").select(("products.id",db::col("products.sku").alias("name"))).order_by(db::col("products.id").asc()))
            .to_json::<users_table::User>().await?.0;
        assert_eq!(
            (page.records_filtered, page.data[0].id),
            (count, id),
            "{deny}"
        );
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn literal_selected_alias_precedes_array_notation(_app: Application) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    let query = db::table("products").select((
        "products.*",
        db::col("products.stock").alias("label"),
        db::col("products.sku").alias("label[0]"),
    ));
    let page = DataTables::from_input(json!({
        "columns":[{"data":"label[0]","search":{"value":"BY"}}],
        "order":[{"column":0,"dir":"desc"}]
    }))?
    .push_to_blacklist("stock")
    .query(query)
    .to_json::<Product>()
    .await?
    .0;
    assert_eq!((page.records_filtered, page.data[0].id), (1, 2));
    Ok(())
}

#[laravel::test(app = products_app)]
async fn sql_column_control_respects_lists_types_and_column_settings(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'Red Hat',4),(2,'Blue Hat',2),(3,'Red Bag',1)")
        .statement()
        .await?;
    for (field, control, ids) in [
        ("sku", json!({"search":{"value":["Red","Hat"]}}), vec![1]),
        (
            "sku",
            json!({"search":{"value":"Hat","logic":"ends"}}),
            vec![1, 2],
        ),
        (
            "sku",
            json!({"search":{"value":"Hat","logic":"notContains"}}),
            vec![3],
        ),
        (
            "sku",
            json!({"search":{"value":"ignored"},"list":["Blue Hat","Red Bag"]}),
            vec![2, 3],
        ),
        (
            "stock",
            json!({"search":{"logic":"greaterOrEqual","type":"num","value":2}}),
            vec![1, 2],
        ),
        (
            "stock",
            json!({"search":{"logic":"notEqual","type":"num"},"list":[1,4]}),
            vec![2],
        ),
        ("stock", json!({"search":{"logic":"empty"}}), vec![]),
        (
            "stock",
            json!({"search":{"logic":"notEmpty"}}),
            vec![1, 2, 3],
        ),
    ] {
        let page =
            DataTables::from_input(json!({"columns":[{"data":field,"columnControl":control}]}))?
                .query(db::table("products").order_by(db::col("id").asc()))
                .to_json::<Product>()
                .await?
                .0;
        assert_eq!(
            page.data.iter().map(|p| p.id).collect::<Vec<_>>(),
            ids,
            "{control}"
        );
    }
    let page = DataTables::from_input(
        json!({"columns":[{"data":"sku","columnControl":{"search":{"value":"never"}}}]}),
    )?
    .model(Product::query())
    .columns([Column::computed("sku")])
    .to_json()
    .await?
    .0;
    assert_eq!(page.records_filtered, 3);
    let page = DataTables::from_parameters(
        [
            ("columns[0][data]".into(), "sku".into()),
            (
                "columns[0][columnControl][search][value][1]".into(),
                "Hat".into(),
            ),
            (
                "columns[0][columnControl][search][value][0]".into(),
                "Blue".into(),
            ),
        ]
        .into(),
    )
    .unwrap()
    .model(Product::query())
    .to_json()
    .await?
    .0;
    assert_eq!(page.records_filtered, 1);
    assert_eq!(page.data[0].id, 2);
    Ok(())
}

#[laravel::test(app = products_app)]
async fn custom_ordering_for_blocked_alias_preserves_default_restrictions(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    let page = DataTables::from_input(json!({
        "columns":[{"data":"name","name":"products.sku AS name","search":{"value":"AX"}},{"data":"password"},{"data":"products.remember_token"}],
        "search":{"value":"AX"},"order":[{"column":0,"dir":"desc"}]
    }))?.push_to_blacklist("name").push_to_blacklist("sku")
        .query(db::table("products").select(("products.id",db::col("products.sku").alias("name"))))
        .order_column("name", |q,dir| q.order_by(db::col("products.id").order(dir)))
        .to_json::<users_table::User>().await?.0;
    assert_eq!((page.records_filtered, page.data[0].id), (2, 2));
    Ok(())
}

#[laravel::test(app = products_app)]
async fn column_control_list_precedes_keyword_and_preserves_form_order(
    _app: Application,
) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    let request = DataTables::from_input(json!({
        "columns":[{"data":"label","columnControl":{"search":{"value":["ignored"]},"list":["BY","AX"]}}]
    }))?;
    let page = request
        .model(Product::query())
        .filter_column("label", |term| {
            assert_eq!(term, "BY, AX");
            db::col("sku").eq("BY")
        })
        .to_json()
        .await?
        .0;
    assert_eq!((page.records_filtered, page.data[0].id), (1, 2));
    Ok(())
}

#[cfg(feature = "sqlite")]
fn joined_sqlite_app() -> Application {
    Application::configure()
        .with_env("DB_CONNECTION", "testing")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("DB_MAX_CONNECTIONS", "1")
        .create()
}

#[cfg(feature = "sqlite")]
#[laravel::test(app = joined_sqlite_app)]
async fn joined_wildcards_qualify_shared_columns_only(_app: Application) -> laravel::Result<()> {
    db::query!("CREATE TABLE products (id INTEGER, sku TEXT, stock INTEGER)")
        .statement()
        .await?;
    db::query!("CREATE TABLE prices (id INTEGER, product_id INTEGER, currency TEXT)")
        .statement()
        .await?;
    db::query!("INSERT INTO products VALUES (1,'AX',4),(2,'BY',2)")
        .statement()
        .await?;
    db::query!("INSERT INTO prices VALUES (8,1,'PHP'), (9,2,'EUR')")
        .statement()
        .await?;
    for both in [false, true] {
        let mut query = db::table("products").join(
            "prices",
            db::col("products.id").eq(db::col("prices.product_id")),
        );
        if both {
            query = query.select(["products.*", "prices.*"]);
        }
        let page = DataTables::from_input(json!({
            "columns":[{"data":"id","search":{"value":"2"}},{"data":"currency","search":{"value":"EUR"}}],
            "order":[{"column":0,"dir":"asc"}]
        }))?.query(query).to_json::<Product>().await?.0;
        assert_eq!(
            (page.records_filtered, page.data[0].sku.as_str()),
            (1, "BY")
        );
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn qualified_sql_names_accept_leaf_whitelists(_app: Application) -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'AX-1',4),(2,'AX-2',2),(3,'BY',8)")
        .statement()
        .await?;

    for (name, allowed, blocked, expected) in [
        ("products.sku", "sku", None, (2, 2)),
        ("products.sku", "products.sku", None, (2, 2)),
        ("products.sku", "other.sku", None, (3, 1)),
        ("products.sku", "sku", Some("products.sku"), (3, 1)),
        ("products.stock", "sku", None, (3, 1)),
    ] {
        let request = || {
            DataTables::from_input(json!({
                "columns": [{"data": "sku", "name": name, "search": {"value": "AX"}}],
                "order": [{"column": 0, "dir": "desc"}]
            }))
            .map(|table| table.whitelist([allowed]).blacklist(blocked))
        };
        let query = request()?
            .query(db::table("products").order_by(db::col("id").asc()))
            .to_json::<Product>()
            .await?
            .0;
        let model = request()?
            .model(Product::query().order_by(Product::id.asc()))
            .to_json()
            .await?
            .0;
        for page in [query, model] {
            assert_eq!(
                (page.records_filtered, page.data[0].id),
                expected,
                "{name} with {allowed} and {blocked:?}"
            );
        }
    }
    Ok(())
}
