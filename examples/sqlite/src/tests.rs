use std::sync::{Arc, Mutex};

use laravel::{
    Application, db, foundation::ApplicationBuilder, model::model, testing::MakesHttpRequests,
};
use laravel_datatables::{Column, DataTables};

use super::*;

fn test_app() -> Application {
    sqlite_test_app(routes::configure())
}

fn sqlite_test_app(builder: ApplicationBuilder) -> Application {
    builder
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("DB_MAX_CONNECTIONS", "1")
        .with_env("SESSION_DRIVER", "memory")
        .create()
}

#[laravel::test(app = test_app)]
async fn database_sources_count_filter_and_page_in_sql(app: Application) -> laravel::Result<()> {
    db::query!("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .statement()
        .await?;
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
            sql[1].contains("count(") && sql[1].contains(" like "),
            "{sql:?}"
        );
        assert!(
            [" like ", " order by ", " desc", " limit ", " offset "]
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
    sqlite_test_app(Application::configure().with_routing(|routing, _| {
        routing.api_prefix("").api(|routes| {
            routes.get("/products/query", |table: DataTables| async move {
                table
                    .query(db::table("products"))
                    .columns(product_columns())
                    .json::<Product>()
                    .await
            });
            routes.get("/products/model", |table: DataTables| async move {
                table
                    .eloquent(Product::query())
                    .columns(product_columns())
                    .json()
                    .await
            });
        });
    }))
}

#[laravel::test(app = products_app)]
async fn database_paths_accept_other_models_and_columns(app: Application) -> laravel::Result<()> {
    db::query!("CREATE TABLE products (id INTEGER PRIMARY KEY, sku TEXT, stock INTEGER)")
        .statement()
        .await?;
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
        .assert_json_path("pageLength", 25);

    app.get("/")
        .await
        .assert_ok()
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
    db::query!("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .statement()
        .await?;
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
        sql[0].contains(" like ") && sql[0].contains(" order by "),
        "{sql:?}"
    );

    Ok(())
}

#[laravel::test(app = test_app)]
async fn service_renders_view_json_and_csv_from_one_route(app: Application) -> laravel::Result<()> {
    db::query!("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .statement()
        .await?;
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
    sqlite_test_app(routes::configure().with_env("APP_ENV", "testing").with_env(
        "APP_KEY",
        "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    ))
}

#[laravel::test(app = editor_test_app)]
async fn editor_posts_create_edit_remove_with_csrf_and_atomic_batches(
    app: Application,
) -> laravel::Result<()> {
    db::query!("CREATE TABLE editor_users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, team TEXT NOT NULL)")
        .statement()
        .await?;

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
        .assert_status(419);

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

    form()
        .form([
            ("action", "create"),
            ("data[0][name]", "Ada"),
            ("data[0][team]", "Research"),
            ("data[1][name]", "Grace"),
            ("data[1][team]", "Engineering"),
        ])
        .await
        .assert_ok()
        .assert_json_path("data.0.id", 2)
        .assert_json_path("data.1.id", 3);

    form()
        .form([
            ("action", "edit"),
            ("data[2][team]", "Platform"),
            ("data[3][team]", "Platform"),
        ])
        .await
        .assert_ok()
        .assert_json_path("data.0.team", "Platform")
        .assert_json_path("data.1.team", "Platform");

    form()
        .form([
            ("action", "remove"),
            ("data[2][id]", "2"),
            ("data[3][id]", "3"),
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
        .form([("action", "upload"), ("data[0][name]", "Ada")])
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
