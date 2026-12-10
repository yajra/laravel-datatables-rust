use laravel::{axum::Json, db, model::model};
use laravel_datatables::{
    Column, DataTables, Page,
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
            Column::new("id").title("ID"),
            Column::new("name").render_text(),
        ])
        .order_by(0, Direction::Asc)
        .order_multi(true)
        .page_length(25)
        .paging_type("simple_numbers")
}

pub(super) async fn users(datatables: DataTables) -> laravel::Result<Json<Page<User>>> {
    datatables.eloquent(query()).to_json().await
}

pub(super) async fn users_query(datatables: DataTables) -> laravel::Result<Json<Page<User>>> {
    datatables.query(db::table("users")).to_json::<User>().await
}

pub(super) async fn users_collection(datatables: DataTables) -> laravel::Result<Json<Page<User>>> {
    datatables.collection(query().get().await?).to_json()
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
