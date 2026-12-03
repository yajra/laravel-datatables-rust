use std::sync::{Arc, Mutex};

use laravel::{foundation::ApplicationBuilder, testing::MakesHttpRequests};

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
    let sql = statements.lock().unwrap();
    assert_eq!(sql.len(), 1, "{sql:?}");
    assert!(!sql[0].contains(" limit "), "{sql:?}");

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
async fn demo_options_keep_display_data_and_sql_names_separate(app: Application) {
    app.get("/users/options?source=query")
        .await
        .assert_ok()
        .assert_json_path("ajax", "/users/query")
        .assert_json_path("columns.0.data", "id")
        .assert_json_path("columns.0.name", "users.id")
        .assert_json_path("columns.0.title", "ID")
        .assert_json_path("columns.1.orderable", false)
        .assert_json_path("columns.1.render.0", "text")
        .assert_json_path("pageLength", 25)
        .assert_json_path("buttons.2.kind", "csv");

    app.get("/")
        .await
        .assert_ok()
        .assert_see("<th scope=\"col\">ID</th>")
        .assert_see("<code id=\"html-example\">{{ users_table }}</code>")
        .assert_see("<code id=\"routes-example\">use laravel::")
        .assert_see("/users/collection");
}
