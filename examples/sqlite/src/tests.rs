use std::sync::{Arc, Mutex};

use laravel::testing::MakesHttpRequests;

use super::*;

fn test_app() -> Application {
    configure()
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
            .assert_json_path("data.0.name", "Alpha &amp; Beta");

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
