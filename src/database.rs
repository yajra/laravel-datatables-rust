use laravel::{
    axum::Json,
    db::{Builder, col},
    model::Model,
};

use crate::{
    DataTables, IdOrder, Page, UserRow, collection::escape_html, page_window, search_terms,
};

pub struct QueryDataTable<M> {
    request: DataTables,
    query: Builder<M>,
}

impl<M> QueryDataTable<M> {
    pub(crate) fn new(request: DataTables, query: Builder<M>) -> Self {
        Self { request, query }
    }

    /// Read the requested page directly into display rows.
    pub async fn json(self) -> laravel::Result<Json<Page>> {
        let (query, mut page) = paginate(&self.request, self.query).await?;
        page.data = query.into_query().select_as::<UserRow>().await?;
        escape_names(&mut page.data);
        Ok(Json(page))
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
}

impl<M: Model + Into<UserRow>> EloquentDataTable<M> {
    /// Fetch the requested page as models, applying the builder's eager loading.
    pub async fn json(self) -> laravel::Result<Json<Page>> {
        let (query, mut page) = paginate(&self.request, self.query).await?;
        page.data = query.get().await?.into_iter().map(Into::into).collect();
        escape_names(&mut page.data);
        Ok(Json(page))
    }
}

async fn paginate<M>(
    request: &DataTables,
    mut query: Builder<M>,
) -> laravel::Result<(Builder<M>, Page)> {
    let total = query.count().await?;
    let mut terms = search_terms(&request.search).peekable();
    let filtered = if terms.peek().is_some() {
        for term in terms {
            query = query.filter(col("id").contains(term) | col("name").contains(term));
        }
        query.count().await?
    } else {
        total
    };

    query = match request.order {
        IdOrder::Input => query,
        IdOrder::Ascending => query.unordered().order_by(col("id").asc()),
        IdOrder::Descending => query.unordered().order_by(col("id").desc()),
    };
    if let Some((offset, limit)) = page_window(request.start, request.length, filtered) {
        query = query.offset(offset).limit(limit);
    }

    Ok((
        query,
        Page {
            draw: request.draw,
            records_total: total.try_into()?,
            records_filtered: filtered.try_into()?,
            data: Vec::new(),
        },
    ))
}

fn escape_names(rows: &mut [UserRow]) {
    for row in rows {
        row.name = escape_html(&row.name);
    }
}
