//! DataTables JSON responses for Laravel Rust models, query builders, and collections.
#![forbid(unsafe_code)]

mod collection;
mod database;
pub mod html;

use std::collections::HashMap;

pub use collection::{CollectionColumn, CollectionDataTable};
pub use database::{EloquentDataTable, QueryDataTable};
pub use html::Column;
use laravel::axum::{
    extract::{FromRequestParts, Query},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use laravel::db::Builder;
use serde::Serialize;

/// DataTables parameters extracted from the current HTTP request.
pub struct DataTables {
    draw: i64,
    start: i64,
    length: i64,
    search: String,
    order: Option<(usize, bool)>,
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
        let order = query
            .get("order[0][column]")
            .map(|index| {
                let index = index.parse::<usize>().map_err(|_| {
                    (StatusCode::BAD_REQUEST, "Invalid column index").into_response()
                })?;
                let ascending = query
                    .get("order[0][dir]")
                    .is_some_and(|direction| direction.eq_ignore_ascii_case("asc"));
                Ok((index, ascending))
            })
            .transpose()?;

        Ok(Self {
            draw: integer("draw", 0),
            start: integer("start", 0),
            length,
            search: query.get("search[value]").cloned().unwrap_or_default(),
            order,
        })
    }
}

/// A server-side DataTables response containing rows of the caller's type.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub draw: i64,
    pub records_total: usize,
    pub records_filtered: usize,
    pub data: Vec<T>,
}

impl DataTables {
    /// Process a SQL query and decode its page into a caller-selected row type.
    pub fn query<M>(self, query: Builder<M>) -> QueryDataTable<M> {
        QueryDataTable::new(self, query)
    }

    /// Process a typed model query and return the models on the requested page.
    pub fn eloquent<M>(self, query: Builder<M>) -> EloquentDataTable<M> {
        EloquentDataTable::new(self, query)
    }

    /// Process rows already loaded in memory.
    pub fn collection<T: Serialize>(self, rows: Vec<T>) -> CollectionDataTable<T> {
        CollectionDataTable::new(self, rows)
    }

    fn ordered_column<'a, T>(
        &self,
        columns: &'a [T],
        orderable: impl FnOnce(&T) -> bool,
    ) -> laravel::Result<Option<(&'a T, bool)>> {
        self.order
            .map(|(index, ascending)| {
                let column = columns
                    .get(index)
                    .filter(|column| orderable(column))
                    .ok_or_else(|| {
                        laravel::abort_with(400, "The requested column is not orderable")
                    })?;
                Ok((column, ascending))
            })
            .transpose()
    }

    fn page<T>(&self, total: usize, filtered: usize, data: Vec<T>) -> Page<T> {
        Page {
            draw: self.draw,
            records_total: total,
            records_filtered: filtered,
            data,
        }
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
