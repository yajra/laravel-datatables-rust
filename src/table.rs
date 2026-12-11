//! Data sources that receive their request from a DataTable service.

use std::future::Future;

use laravel::{
    axum::response::Response,
    db::{Builder, FromRow},
    model::Model,
};
use serde::Serialize;

use crate::{CollectionColumn, DataTables};

/// A table source awaiting the request and columns supplied by the package.
pub trait TableSource: Send {
    fn respond(self, request: DataTables)
    -> impl Future<Output = laravel::Result<Response>> + Send;
}

/// Select an engine in a service's `table()` method.
pub struct Table;

impl Table {
    /// Resolve a table source asynchronously when the data response is requested.
    pub fn deferred<F, S>(source: F) -> impl TableSource
    where
        F: Future<Output = laravel::Result<S>> + Send,
        S: TableSource,
    {
        DeferredTable(
            move |request: DataTables| async move { source.await?.respond(request).await },
        )
    }

    /// Use a typed model query as the service's table source.
    pub fn model<M: Model + Serialize>(query: Builder<M>) -> impl TableSource {
        DeferredTable(
            move |request: DataTables| async move { request.model(query).respond().await },
        )
    }

    /// Compatibility alias for [`Table::model`].
    pub fn eloquent<M: Model + Serialize>(query: Builder<M>) -> impl TableSource {
        Self::model(query)
    }

    pub fn query<T: FromRow + Serialize, M: Send>(query: Builder<M>) -> impl TableSource {
        DeferredTable(move |request: DataTables| async move {
            request.query(query).respond::<T>().await
        })
    }

    pub fn collection<T: Serialize + Send>(
        rows: Vec<T>,
        columns: impl IntoIterator<Item = CollectionColumn<T>>,
    ) -> impl TableSource {
        let columns: Vec<_> = columns.into_iter().collect();
        DeferredTable(move |request: DataTables| async move {
            request.collection(rows).columns(columns).respond()
        })
    }
}

struct DeferredTable<F>(F);

impl<F, R> TableSource for DeferredTable<F>
where
    F: FnOnce(DataTables) -> R + Send,
    R: Future<Output = laravel::Result<Response>> + Send,
{
    fn respond(
        self,
        request: DataTables,
    ) -> impl Future<Output = laravel::Result<Response>> + Send {
        (self.0)(request)
    }
}
