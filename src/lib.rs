//! DataTables JSON responses for Laravel Rust model queries.
#![forbid(unsafe_code)]

mod collection;

use std::collections::HashMap;

use collection::{IdOrder, user_page};
pub use collection::{Page, UserRow};
use laravel::axum::{
    Json,
    extract::{FromRequestParts, Query},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use laravel::{db::Builder, model::Model};

/// DataTables parameters extracted from the current HTTP request.
pub struct DataTables {
    draw: i64,
    start: i64,
    length: i64,
    search: String,
    order: IdOrder,
}

impl<S: Send + Sync> FromRequestParts<S> for DataTables {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(query) = Query::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let integer = |key: &str, default| {
            query
                .get(key)
                .and_then(|value| value.trim().parse::<i64>().ok())
                .unwrap_or(default)
        };
        let length = if query.contains_key("start") && query.contains_key("length") {
            integer("length", 10)
        } else {
            -1
        };
        let order = match query.get("order[0][column]").map(String::as_str) {
            None => IdOrder::Input,
            Some("0") => {
                if query
                    .get("order[0][dir]")
                    .is_some_and(|direction| direction.eq_ignore_ascii_case("asc"))
                {
                    IdOrder::Ascending
                } else {
                    IdOrder::Descending
                }
            }
            Some(_) => {
                return Err(
                    (StatusCode::BAD_REQUEST, "Only order by id is supported").into_response()
                );
            }
        };

        Ok(Self {
            draw: integer("draw", 0),
            start: integer("start", 0),
            length,
            search: query.get("search[value]").cloned().unwrap_or_default(),
            order,
        })
    }
}

impl DataTables {
    /// Attach a Laravel Rust model query. The query executes when the response is awaited.
    pub fn query<M: Model + Into<UserRow>>(self, query: Builder<M>) -> DataTableQuery<M> {
        DataTableQuery {
            request: self,
            query,
        }
    }
}

pub struct DataTableQuery<M> {
    request: DataTables,
    query: Builder<M>,
}

impl<M: Model + Into<UserRow>> DataTableQuery<M> {
    /// Run the model query and render the DataTables JSON response.
    pub async fn json(self) -> laravel::Result<Json<Page>> {
        let rows: Vec<_> = self
            .query
            .get()
            .await?
            .into_iter()
            .map(Into::into)
            .collect();
        let DataTables {
            draw,
            start,
            length,
            search,
            order,
        } = self.request;
        Ok(Json(user_page(&rows, draw, start, length, &search, order)))
    }
}
