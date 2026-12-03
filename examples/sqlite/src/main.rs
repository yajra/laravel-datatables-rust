use std::process::ExitCode;

use laravel::{
    axum::{Json, response::Html},
    model::model,
    prelude::*,
};
use laravel_datatables_rust::{DataTables, Page, UserRow as TableUser};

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
    datatables.query(User::query()).json().await
}

fn main() -> ExitCode {
    Application::configure()
        .with_routing(|routing, _| {
            routing.api_prefix("").api(|routes| {
                routes.get("/", index);
                routes.get("/users/data", users);
            });
        })
        .run()
}
