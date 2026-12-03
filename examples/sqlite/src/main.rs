use std::process::ExitCode;

use laravel::{
    axum::{Json, response::Html},
    db,
    foundation::ApplicationBuilder,
    model::model,
    prelude::*,
};
use laravel_datatables::{CollectionColumn, Column, DataTables, Page};

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
}

fn user_columns() -> [Column; 2] {
    [Column::new("id"), Column::new("name").orderable(false)]
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../users.html"))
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

fn configure() -> ApplicationBuilder {
    Application::configure().with_routing(|routing, _| {
        routing.api_prefix("").api(|routes| {
            routes.get("/", index);
            routes.get("/users/data", users);
            routes.get("/users/query", users_query);
            routes.get("/users/collection", users_collection);
        });
    })
}

fn main() -> ExitCode {
    configure().run()
}

#[cfg(test)]
mod tests;
