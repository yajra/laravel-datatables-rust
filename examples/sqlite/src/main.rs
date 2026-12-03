use std::{collections::HashMap, process::ExitCode};

use laravel::{
    axum::{
        Json,
        extract::Query,
        http::header,
        response::{IntoResponse, Response},
    },
    db,
    model::model,
    prelude::*,
    view::{Html, View, view},
};
mod routes;

use laravel_datatables::{
    CollectionColumn, Column, DataTables, Page,
    html::{Button, Direction, HtmlBuilder, SCRIPT},
};

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
}

fn user_columns() -> [Column; 2] {
    [
        Column::new("id").name("users.id").title("ID"),
        Column::new("name")
            .name("users.name")
            .orderable(false)
            .render_text(),
    ]
}

fn demo_table(source: Option<&str>) -> HtmlBuilder {
    let endpoint = match source {
        Some("query") => "/users/query",
        Some("collection") => "/users/collection",
        _ => "/users/data",
    };

    HtmlBuilder::new("users")
        .label("Users")
        .class("display striped")
        .ajax(endpoint)
        .columns(user_columns())
        .order_by(0, Direction::Asc)
        .page_length(25)
        .paging_type("simple_numbers")
        .buttons([Button::reload(), Button::reset(), Button::csv("users.csv")])
}

async fn index() -> View {
    view(
        "users",
        data! { routes_example => include_str!("routes.rs").trim_end() },
    )
    .with_html("users_table", Html::raw(demo_table(None).table()))
}

async fn options(Query(query): Query<HashMap<String, String>>) -> Json<HtmlBuilder> {
    Json(demo_table(query.get("source").map(String::as_str)))
}

async fn html_script() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        SCRIPT,
    )
        .into_response()
}

async fn users(datatables: DataTables) -> laravel::Result<Json<Page<User>>> {
    datatables
        .eloquent(User::query())
        .columns(user_columns())
        .json()
        .await
}

async fn users_query(datatables: DataTables) -> laravel::Result<Json<Page<User>>> {
    datatables
        .query(db::table("users"))
        .columns(user_columns())
        .json()
        .await
}

async fn users_collection(datatables: DataTables) -> laravel::Result<Json<Page<User>>> {
    let rows = User::query().get().await?;
    datatables
        .collection(rows)
        .columns([
            CollectionColumn::new(|user: &User| &user.id),
            CollectionColumn::new(|user: &User| &user.name).orderable(false),
        ])
        .json()
}

fn main() -> ExitCode {
    routes::configure().run()
}

#[cfg(test)]
mod tests;
