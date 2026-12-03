use laravel::{
    axum::Json,
    db::{Builder, FromRow, col},
    model::Model,
};
use serde::Serialize;

use crate::{DataTables, Page, page_window, search_terms};

/// A server-selected SQL column in the same position as its client-side column.
pub struct Column {
    name: &'static str,
    searchable: bool,
    orderable: bool,
}

impl Column {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            searchable: true,
            orderable: true,
        }
    }

    pub const fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    pub const fn orderable(mut self, orderable: bool) -> Self {
        self.orderable = orderable;
        self
    }
}

pub struct QueryDataTable<M> {
    request: DataTables,
    query: Builder<M>,
    columns: Vec<Column>,
}

impl<M> QueryDataTable<M> {
    pub(crate) fn new(request: DataTables, query: Builder<M>) -> Self {
        Self {
            request,
            query,
            columns: Vec::new(),
        }
    }

    pub fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.columns = columns.into_iter().collect();
        self
    }

    /// Decode the requested page into a struct supplied by the caller.
    pub async fn json<T: FromRow + Serialize>(self) -> laravel::Result<Json<Page<T>>> {
        let (query, total, filtered) = paginate(&self.request, self.query, &self.columns).await?;
        let rows = query.into_query().select_as::<T>().await?;
        Ok(Json(self.request.page(total, filtered, rows)))
    }
}

pub struct EloquentDataTable<M> {
    request: DataTables,
    query: Builder<M>,
    columns: Vec<Column>,
}

impl<M> EloquentDataTable<M> {
    pub(crate) fn new(request: DataTables, query: Builder<M>) -> Self {
        Self {
            request,
            query,
            columns: Vec::new(),
        }
    }

    pub fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.columns = columns.into_iter().collect();
        self
    }
}

impl<M: Model + Serialize> EloquentDataTable<M> {
    /// Fetch the requested page as models, applying the builder's eager loading.
    pub async fn json(self) -> laravel::Result<Json<Page<M>>> {
        let (query, total, filtered) = paginate(&self.request, self.query, &self.columns).await?;
        let rows = query.get().await?;
        Ok(Json(self.request.page(total, filtered, rows)))
    }
}

async fn paginate<M>(
    request: &DataTables,
    mut query: Builder<M>,
    columns: &[Column],
) -> laravel::Result<(Builder<M>, usize, usize)> {
    let order = request.ordered_column(columns, |column| column.orderable)?;
    let total = query.count().await?;
    let mut filtered_query = false;
    for term in search_terms(&request.search) {
        let condition = columns
            .iter()
            .filter(|column| column.searchable)
            .map(|column| col(column.name).contains(term))
            .reduce(|left, right| left | right);
        if let Some(condition) = condition {
            query = query.filter(condition);
            filtered_query = true;
        }
    }
    let filtered = if filtered_query {
        query.count().await?
    } else {
        total
    };

    if let Some((column, ascending)) = order {
        let column = col(column.name);
        query = query.unordered().order_by(if ascending {
            column.asc()
        } else {
            column.desc()
        });
    }
    if let Some((offset, limit)) = page_window(request.start, request.length, filtered) {
        query = query.offset(offset).limit(limit);
    }

    Ok((query, total.try_into()?, filtered.try_into()?))
}
