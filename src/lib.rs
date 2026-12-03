//! DataTables JSON responses for Laravel Rust models, query builders, and collections.
#![forbid(unsafe_code)]

mod collection;
mod database;

use std::collections::HashMap;

use collection::{IdOrder, user_page};
pub use collection::{Page, UserRow};
pub use database::{EloquentDataTable, QueryDataTable};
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
    /// Process a SQL query that selects an integer `id` and text `name`.
    pub fn query<M>(self, query: Builder<M>) -> QueryDataTable<M> {
        QueryDataTable::new(self, query)
    }

    /// Process a typed model query and convert the resulting page to display rows.
    pub fn eloquent<M: Model + Into<UserRow>>(self, query: Builder<M>) -> EloquentDataTable<M> {
        EloquentDataTable::new(self, query)
    }

    /// Process rows already loaded in memory.
    pub fn collection(self, rows: Vec<UserRow>) -> CollectionDataTable {
        CollectionDataTable {
            request: self,
            rows,
        }
    }
}

pub struct CollectionDataTable {
    request: DataTables,
    rows: Vec<UserRow>,
}

impl CollectionDataTable {
    pub fn json(self) -> Json<Page> {
        let DataTables {
            draw,
            start,
            length,
            search,
            order,
        } = self.request;
        Json(user_page(&self.rows, draw, start, length, &search, order))
    }
}

fn search_terms(search: &str) -> impl Iterator<Item = &str> {
    search.split(' ').filter(|term| {
        !term
            .trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
            .is_empty()
    })
}

fn page_window(start: i64, length: i64, filtered_count: u64) -> Option<(u64, u64)> {
    if length == -1 {
        return None;
    }
    let offset = if start < 0 {
        filtered_count.saturating_sub(start.unsigned_abs())
    } else {
        start.unsigned_abs()
    };
    let limit = if length > 0 {
        length.unsigned_abs()
    } else {
        10
    };
    Some((offset, limit))
}
