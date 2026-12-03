use laravel::{axum::response::Response, db, model::model};
use laravel_datatables::{
    CollectionColumn, Column, DataTables,
    html::{Direction, HtmlBuilder},
};

pub(super) fn demo_html(source: Option<&str>) -> HtmlBuilder {
    table(match source_name(source) {
        "query" => "/users/query",
        "collection" => "/users/collection",
        _ => "/users/data",
    })
}

fn query() -> db::Builder<User> {
    User::query()
}

fn table(endpoint: impl Into<String>) -> HtmlBuilder {
    HtmlBuilder::new("users")
        .label("Users")
        .class("display striped")
        .ajax(endpoint)
        .columns([
            Column::new("id").name("users.id").title("ID"),
            Column::new("name")
                .name("users.name")
                .orderable(false)
                .render_text(),
        ])
        .order_by(0, Direction::Asc)
        .page_length(25)
        .paging_type("simple_numbers")
}

pub(super) async fn users(datatables: DataTables) -> laravel::Result<Response> {
    datatables
        .eloquent(query())
        .columns([
            Column::new("id").name("users.id").title("ID"),
            Column::new("name").name("users.name").orderable(false),
        ])
        .respond()
        .await
}

pub(super) async fn users_query(datatables: DataTables) -> laravel::Result<Response> {
    datatables
        .query(db::table("users"))
        .columns([
            Column::new("id").name("users.id").title("ID"),
            Column::new("name").name("users.name").orderable(false),
        ])
        .respond::<User>()
        .await
}

pub(super) async fn users_collection(datatables: DataTables) -> laravel::Result<Response> {
    datatables
        .collection(query().get().await?)
        .columns([
            CollectionColumn::from_column(Column::new("id").title("ID"), |user: &User| &user.id),
            CollectionColumn::from_column(Column::new("name").orderable(false), |user: &User| {
                &user.name
            }),
        ])
        .respond()
}

pub(super) fn source_name(source: Option<&str>) -> &'static str {
    match source {
        Some("query") => "query",
        Some("collection") => "collection",
        _ => "eloquent",
    }
}

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
}
