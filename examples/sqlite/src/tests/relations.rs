use super::{Application, DataTables, Product, create_products, db, json, products_app};

// A derived table can be read by both EXISTS and ORDER BY on MySQL, where a
// temporary table may only be referenced once in a statement.
fn posts() -> db::Builder {
    db::table(db::raw!(
        "(select 1 as product_id, 'Apple' as title, 9 as priority, 'public' as kind
        union all select 1, 'Match Z', 1, 'editor'
        union all select 2, 'Match B', 3, 'public'
        union all select 2, 'Zulu', 0, 'editor'
        union all select 3, 'Match B', 2, 'public'
        union all select 3, 'Archived', 1, 'private'
        union all select 4, null, 5, 'public'
        union all select 6, 'Match A', 0, 'public') as p"
    ))
    .filter(db::col("p.kind").eq("public") | db::col("p.kind").eq("editor"))
    .select(["p.priority"])
}

async fn seed() -> laravel::Result<()> {
    create_products().await?;
    db::query!("INSERT INTO products VALUES (1,'Ada',4),(2,'Grace',2),(3,'Lin',1),(4,'Alan',2),(5,'Adam',0),(6,'Outside',1)")
        .statement().await?;
    Ok(())
}

async fn draw(input: DataTables, model: bool, distinct: bool) -> laravel::Result<Vec<i64>> {
    let columns = [
        ("title", "p.title"),
        ("priority", "p.priority"),
        ("hidden", "p.password"),
    ];
    let page = if model {
        let q = Product::query().filter(Product::id.le(5));
        input
            .model(if distinct { q.distinct() } else { q })
            .relation("posts", posts(), "p.product_id", "products.id", columns)
            .to_json()
            .await?
            .0
    } else {
        let q = db::table("products as t")
            .select(["t.*"])
            .filter(db::col("t.id").le(5));
        input
            .query(if distinct { q.distinct() } else { q })
            .relation("posts", posts(), "p.product_id", "t.id", columns)
            .to_json::<Product>()
            .await?
            .0
    };
    assert_eq!(page.records_total, 5);
    if distinct {
        assert_eq!(page.records_filtered, 3);
    } else {
        assert_eq!(page.records_filtered, page.data.len());
    }
    Ok(page.data.into_iter().map(|row| row.id).collect())
}

#[laravel::test(app = products_app)]
async fn relation_filters_keep_parent_cardinality_and_order_only_matching_rows(
    _app: Application,
) -> laravel::Result<()> {
    seed().await?;
    for model in [true, false] {
        for (column, order, expected) in [
            (
                json!({"search":{"value":"Match"}}),
                json!([{"column":0,"dir":"asc"}]),
                vec![2, 3, 1],
            ),
            (
                json!({"columnControl":{"search":{"value":"Match","logic":"contains"}}}),
                json!([{"column":0,"dir":"desc"}]),
                vec![1, 2, 3],
            ),
            (
                json!({"columnControl":{"list":["Apple","Match B","Match Z"]}}),
                json!([{"column":0,"dir":"asc"}]),
                vec![1, 2, 3],
            ),
            (
                json!({"columnControl":{"search":{"logic":"empty"}}}),
                json!([{"column":2,"dir":"asc"}]),
                vec![4, 5],
            ),
            (
                json!({"columnControl":{"search":{"logic":"notEmpty"}}}),
                json!([{"column":0,"dir":"desc"}]),
                vec![2, 1, 3],
            ),
            (
                json!({"search":{"value":"Match"}}),
                json!([{"column":1,"dir":"asc"}]),
                vec![1, 3, 2],
            ),
            (
                json!({"search":{"value":"Match"}}),
                json!([{"column":0,"dir":"asc"},{"column":2,"dir":"desc"}]),
                vec![3, 2, 1],
            ),
        ] {
            let mut first = column;
            first["data"] = json!("posts.title");
            let input = DataTables::from_input(
                json!({"columns":[first,{"data":"posts.priority"},{"data":"id"}],"order":order}),
            )?;
            assert_eq!(draw(input, model, false).await?, expected);
        }
        for (field, keyword, expected) in [
            ("posts.title", "Archived", vec![]),
            ("posts.title", "Grace", vec![2]),
            ("posts.title", "Match", vec![1, 2, 3]),
        ] {
            let input = DataTables::from_input(
                json!({"columns":[{"data":field},{"data":"sku"},{"data":"id","searchable":false}],"search":{"value":keyword},"order":[{"column":2,"dir":"asc"}]}),
            )?;
            assert_eq!(draw(input, model, false).await?, expected);
        }
        for field in ["posts.hidden", "posts.not_exposed"] {
            let input = DataTables::from_input(
                json!({"columns":[{"data":field}],"search":{"value":"missing"},"order":[{"column":0,"dir":"asc"}]}),
            )?;
            assert_eq!(draw(input, model, false).await?.len(), 5);
        }
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn computed_relation_columns_require_explicit_sql_callbacks(
    _app: Application,
) -> laravel::Result<()> {
    seed().await?;
    for (custom, expected) in [(false, vec![1, 2, 3, 4, 5]), (true, vec![5, 1])] {
        let mut table = DataTables::from_input(json!({
            "columns": [{"data":"posts.title","search":{"value":"Ad"}}],
            "order": [{"column":0,"dir":"desc"}]
        }))?
        .model(
            Product::query()
                .filter(Product::id.le(5))
                .order_by(Product::id.asc()),
        )
        .relation(
            "posts",
            posts(),
            "p.product_id",
            "products.id",
            [("title", "p.title")],
        );
        if custom {
            table = table
                .filter_column("posts.title", |term| db::col("sku").contains(term))
                .order_column("posts.title", |q, dir| q.order_by(db::col("id").order(dir)));
        }
        let output = table
            .format()
            .add_column("posts.title", |row| row.sku.clone())
            .to_array()
            .await?;
        let rows = output.get("data").unwrap().as_array().unwrap();
        let ids: Vec<_> = rows.iter().map(|row| row["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, expected);
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn distinct_relation_pages_break_ties_with_the_parent_key(
    _app: Application,
) -> laravel::Result<()> {
    seed().await?;
    for model in [true, false] {
        for (start, id) in [2, 3, 1].into_iter().enumerate() {
            let input = DataTables::from_input(json!({
                "columns":[{"data":"posts.title","search":{"value":"Match"}}],
                "order":[{"column":0,"dir":"asc"}],"start":start,"length":1
            }))?;
            assert_eq!(draw(input, model, true).await?, [id]);
        }
    }
    Ok(())
}

#[laravel::test(app = products_app)]
async fn scoped_pivot_and_nested_paths_sort_independently(
    _app: Application,
) -> laravel::Result<()> {
    seed().await?;
    db::query!("CREATE TEMPORARY TABLE assignments (product_id integer, role_id integer, kind varchar(20), deleted_at timestamp null)").statement().await?;
    db::query!("CREATE TEMPORARY TABLE roles (id integer, label varchar(100))")
        .statement()
        .await?;
    db::query!("CREATE TEMPORARY TABLE notes (product_id integer, body varchar(100))")
        .statement()
        .await?;
    db::query!("INSERT INTO roles VALUES (1,'Admin'),(2,'Member'),(3,'Archived')")
        .statement()
        .await?;
    db::query!("INSERT INTO assignments VALUES (1,1,'other',null),(1,3,'product',CURRENT_TIMESTAMP),(1,2,'product',null),(2,1,'product',null),(2,2,'product',null),(3,1,'product',null)").statement().await?;
    db::query!("INSERT INTO notes VALUES (1,'A'),(2,'Z'),(3,'B')")
        .statement()
        .await?;

    let table = |input: DataTables| {
        let roles = db::table("assignments as a")
            .join("roles as r", db::col("r.id").eq(db::col("a.role_id")))
            .filter(db::col("a.kind").eq("product") & db::col("a.deleted_at").is_null());
        input
            .model(Product::query().filter(Product::id.le(3)))
            .relation(
                "teams.roles",
                roles,
                "a.product_id",
                "products.id",
                [("name", "r.label")],
            )
            .relation(
                "notes",
                db::table("notes"),
                "notes.product_id",
                "products.id",
                [("body", "notes.body")],
            )
    };
    let page = table(DataTables::from_input(json!({
        "columns":[{"data":"teams.roles.name"},{"data":"notes.body"}],
        "order":[{"column":0,"dir":"asc"},{"column":1,"dir":"asc"}]
    }))?)
    .to_json()
    .await?
    .0;
    assert_eq!(
        page.data.iter().map(|row| row.id).collect::<Vec<_>>(),
        [3, 2, 1]
    );
    for (term, count) in [("Admin", 2), ("Archived", 0)] {
        let page = table(DataTables::from_input(json!({
            "columns":[{"data":"teams.roles.name"}], "search":{"value":term}
        }))?)
        .to_json()
        .await?
        .0;
        assert_eq!(page.records_filtered, count);
    }
    Ok(())
}
