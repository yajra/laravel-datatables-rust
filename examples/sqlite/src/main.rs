use std::process::ExitCode;

use laravel::{
    axum::{Json, response::Html},
    db,
    foundation::ApplicationBuilder,
    model::model,
    prelude::*,
};
use laravel_datatables::{DataTables, Page, UserRow as TableUser};

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
}

impl From<User> for TableUser {
    fn from(user: User) -> Self {
        Self {
            id: user.id,
            name: user.name,
        }
    }
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../users.html"))
}

async fn users(datatables: DataTables) -> laravel::Result<Json<Page>> {
    datatables.eloquent(User::query()).json().await
}

async fn users_query(datatables: DataTables) -> laravel::Result<Json<Page>> {
    datatables.query(db::table("users")).json().await
}

async fn users_collection(datatables: DataTables) -> laravel::Result<Json<Page>> {
    let rows = db::table("users").get::<TableUser>().await?;
    Ok(datatables.collection(rows).json())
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
