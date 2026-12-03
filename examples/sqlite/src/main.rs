use std::{collections::HashMap, process::ExitCode};

use laravel::{
    axum::{
        Json,
        extract::Query,
        http::header,
        response::{IntoResponse, Response},
    },
    view::{Html, View, view},
};
mod buttons_demo;
mod routes;
mod users_table;

use laravel_datatables::html::{HtmlBuilder, SCRIPT};

async fn index() -> View {
    view("users", ()).with_html(
        "datatable_table",
        Html::raw(users_table::demo_html(None).table()),
    )
}

async fn options(Query(query): Query<HashMap<String, String>>) -> Json<HtmlBuilder> {
    Json(users_table::demo_html(
        query.get("source").map(String::as_str),
    ))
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

fn main() -> ExitCode {
    routes::configure().run()
}

#[cfg(test)]
mod tests;
