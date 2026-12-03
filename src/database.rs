use laravel::{
    axum::{
        Json,
        response::{IntoResponse, Response},
    },
    db::{Builder, FromRow, col},
    model::Model,
};
use serde::Serialize;

use crate::{Column, DataTables, Page, buttons::CsvExport, page_window, search_terms};

pub struct QueryDataTable<M> {
    request: DataTables,
    query: Builder<M>,
}

impl<M> QueryDataTable<M> {
    pub(crate) fn new(request: DataTables, query: Builder<M>) -> Self {
        Self { request, query }
    }

    pub fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.request.columns = columns.into_iter().collect();
        self
    }

    /// Return the requested JSON page or CSV attachment.
    pub async fn respond<T: FromRow + Serialize>(self) -> laravel::Result<Response> {
        if !self.request.csv {
            return Ok(self.json::<T>().await?.into_response());
        }

        let service = CsvExport::new(&self.request.columns)?;
        let (query, _) = filter_and_order(&self.request, self.query, &self.request.columns)?;
        service.csv(query.into_query().select_as::<T>().await?)
    }

    /// Decode the requested page into a struct supplied by the caller.
    pub async fn json<T: FromRow + Serialize>(self) -> laravel::Result<Json<Page<T>>> {
        let (query, total, filtered) =
            paginate(&self.request, self.query, &self.request.columns).await?;
        let rows = query.into_query().select_as::<T>().await?;
        Ok(Json(self.request.page(total, filtered, rows)))
    }
}

pub struct EloquentDataTable<M> {
    request: DataTables,
    query: Builder<M>,
}

impl<M> EloquentDataTable<M> {
    pub(crate) fn new(request: DataTables, query: Builder<M>) -> Self {
        Self { request, query }
    }

    pub fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.request.columns = columns.into_iter().collect();
        self
    }
}

impl<M: Model + Serialize> EloquentDataTable<M> {
    /// Return the requested JSON page or CSV attachment.
    pub async fn respond(self) -> laravel::Result<Response> {
        if !self.request.csv {
            return Ok(self.json().await?.into_response());
        }

        let service = CsvExport::new(&self.request.columns)?;
        let (query, _) = filter_and_order(&self.request, self.query, &self.request.columns)?;
        service.csv(query.get().await?)
    }

    /// Fetch the requested page as models, applying the builder's eager loading.
    pub async fn json(self) -> laravel::Result<Json<Page<M>>> {
        let (query, total, filtered) =
            paginate(&self.request, self.query, &self.request.columns).await?;
        let rows = query.get().await?;
        Ok(Json(self.request.page(total, filtered, rows)))
    }
}

async fn paginate<M>(
    request: &DataTables,
    query: Builder<M>,
    columns: &[Column],
) -> laravel::Result<(Builder<M>, usize, usize)> {
    let (mut filtered_query, has_filter) = filter_and_order(request, query.clone(), columns)?;
    let total = query.count().await?;
    let filtered = if has_filter {
        filtered_query.count().await?
    } else {
        total
    };
    if let Some((offset, limit)) = page_window(request.start, request.length, filtered) {
        filtered_query = filtered_query.offset(offset).limit(limit);
    }

    Ok((filtered_query, total.try_into()?, filtered.try_into()?))
}

fn filter_and_order<M>(
    request: &DataTables,
    mut query: Builder<M>,
    columns: &[Column],
) -> laravel::Result<(Builder<M>, bool)> {
    let client_columns = if columns.is_empty() {
        request.client_columns()
    } else {
        Default::default()
    };
    let mut searchable: Vec<_> = columns
        .iter()
        .filter(|column| column.searchable)
        .map(|column| column.name)
        .collect();
    let order = if columns.is_empty() {
        for column in client_columns.values().filter(|column| column.searchable) {
            searchable.push(sql_identifier(column.name)?);
        }
        request
            .order
            .map(|(index, ascending)| {
                let column = client_columns
                    .get(&index)
                    .filter(|column| column.orderable)
                    .ok_or_else(|| {
                        laravel::abort_with(400, "The requested column is not orderable")
                    })?;
                Ok::<_, laravel::Error>((sql_identifier(column.name)?, ascending))
            })
            .transpose()?
    } else {
        request
            .ordered_column(columns, |column| column.orderable)?
            .map(|(column, ascending)| (column.name, ascending))
    };
    let mut filtered_query = false;
    for term in search_terms(&request.search) {
        let condition = searchable
            .iter()
            .map(|name| col(name).contains(term))
            .reduce(|left, right| left | right);
        if let Some(condition) = condition {
            query = query.filter(condition);
            filtered_query = true;
        }
    }
    if let Some((column, ascending)) = order {
        let column = col(column);
        query = query.unordered().order_by(if ascending {
            column.asc()
        } else {
            column.desc()
        });
    }
    Ok((query, filtered_query))
}

fn sql_identifier(name: &str) -> laravel::Result<&str> {
    if name.split('.').all(|part| {
        let mut chars = part.chars();
        chars
            .next()
            .is_some_and(|character| character.is_alphabetic() || character == '_')
            && chars.all(|character| character.is_alphanumeric() || character == '_')
    }) {
        Ok(name)
    } else {
        Err(laravel::abort_with(400, "Invalid column name"))
    }
}
