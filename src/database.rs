use laravel::{
    axum::{
        Json,
        response::{IntoResponse, Response},
    },
    db::{Builder, Condition, Direction, FromRow, col},
    model::Model,
};
use serde::Serialize;

#[cfg(feature = "buttons")]
use crate::buttons::CsvExport;
use crate::{Column, DataTables, Page};

pub struct QueryEngine;
pub struct ModelEngine;
pub type QueryDataTable<M> = DatabaseTable<M, QueryEngine>;
/// A table backed by a Laravel model query.
pub type ModelDataTable<M> = DatabaseTable<M, ModelEngine>;
/// Compatibility alias for [`ModelDataTable`].
pub type EloquentDataTable<M> = ModelDataTable<M>;

type FilterColumn = Box<dyn Fn(&str) -> Condition + Send + Sync>;
type OrderColumn<M> = Box<dyn Fn(Builder<M>, Direction) -> Builder<M> + Send + Sync>;
type Modify<M> = Box<dyn FnOnce(Builder<M>) -> Builder<M> + Send>;

struct Callbacks<M> {
    filters: std::collections::HashMap<String, FilterColumn>,
    orders: std::collections::HashMap<String, OrderColumn<M>>,
    filter: Option<Modify<M>>,
    order: Option<Modify<M>>,
}

pub struct DatabaseTable<M, E> {
    request: DataTables,
    query: Builder<M>,
    callbacks: Callbacks<M>,
    engine: std::marker::PhantomData<E>,
}
impl<M, E> DatabaseTable<M, E> {
    pub(crate) fn new(request: DataTables, query: Builder<M>) -> Self {
        Self {
            request,
            query,
            callbacks: Callbacks {
                filters: Default::default(),
                orders: Default::default(),
                filter: None,
                order: None,
            },
            engine: Default::default(),
        }
    }
    pub fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.request.columns = columns.into_iter().collect();
        self
    }
    pub fn query(&self) -> &Builder<M> {
        &self.query
    }
    pub fn filter_column(
        mut self,
        name: impl Into<String>,
        filter: impl Fn(&str) -> Condition + Send + Sync + 'static,
    ) -> Self {
        self.callbacks.filters.insert(name.into(), Box::new(filter));
        self
    }
    pub fn order_column(
        mut self,
        name: impl Into<String>,
        order: impl Fn(Builder<M>, Direction) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        self.callbacks.orders.insert(name.into(), Box::new(order));
        self
    }
    pub fn filter(
        mut self,
        filter: impl FnOnce(Builder<M>) -> Builder<M> + Send + 'static,
        global_search: bool,
    ) -> Self {
        self.callbacks.filter = Some(Box::new(filter));
        self.request.options.skip_auto_filter = !global_search;
        self
    }
    pub fn order(mut self, order: impl FnOnce(Builder<M>) -> Builder<M> + Send + 'static) -> Self {
        self.callbacks.order = Some(Box::new(order));
        self
    }
}
impl<M> QueryDataTable<M> {
    /// Format computed columns, row attributes, or extra response data for a typed SQL result.
    pub fn format<T: FromRow + Serialize + Send + 'static>(self) -> crate::FormattedTable<T>
    where
        M: Send + 'static,
    {
        crate::FormattedTable::new(
            self.request,
            move |request| {
                Self {
                    request,
                    query: self.query,
                    callbacks: self.callbacks,
                    engine: Default::default(),
                }
                .to_json::<T>()
            },
            crate::output::SourceKind::Database,
        )
    }

    /// Return the requested JSON page or CSV attachment.
    pub async fn respond<T: FromRow + Serialize>(self) -> laravel::Result<Response> {
        #[cfg(feature = "buttons")]
        if self.request.wants_csv() {
            let service = CsvExport::new(&self.request.columns)?;
            let (query, _) =
                filter_and_order(&self.request, self.query, self.callbacks, |_| true, "id")?;
            return service.csv(query.into_query().select_as::<T>().await?);
        }
        Ok(self.to_json::<T>().await?.into_response())
    }

    /// Decode the requested page into a struct supplied by the caller.
    #[expect(
        clippy::wrong_self_convention,
        reason = "to_json consumes the query and its one-shot callbacks"
    )]
    pub async fn to_json<T: FromRow + Serialize>(self) -> laravel::Result<Json<Page<T>>> {
        let (query, total, filtered) =
            paginate(&self.request, self.query, self.callbacks, |_| true, "id").await?;
        let rows = query.into_query().select_as::<T>().await?;
        Ok(Json(self.request.page(total, filtered, rows)))
    }
}

impl<M: Model + Serialize> ModelDataTable<M> {
    // SQLite accepts mixed-case table qualifiers. Resolve browser names
    // before checking model metadata, restricted columns and custom filters.
    fn resolve_qualifiers(&mut self) {
        if !self.request.columns.is_empty() {
            return;
        }
        let table = M::META.table;
        // Only the effective column name can select a callback. A data alias
        // must not reassign a callback for a different name.
        let mut renames = Vec::new();
        let blacklist = &self.request.options.config.columns.blacklist;
        for (index, field) in self.request.client_columns() {
            let name = field.name;
            if let Some((qualifier, column)) = name.split_once('.')
                && qualifier != table
                && qualifier.eq_ignore_ascii_case(table)
                && !blacklist.iter().any(|s| s == name)
                && laravel::db::default_connection()
                    .is_ok_and(|c| c.driver() == laravel::db::Driver::Sqlite)
            {
                renames.push((index, name.to_owned(), format!("{table}.{column}")));
            }
        }
        for (index, original, canonical) in renames {
            if let Some(filter) = self.callbacks.filters.remove(&original) {
                self.callbacks.filters.insert(canonical.clone(), filter);
            }
            if let Some(order) = self.callbacks.orders.remove(&original) {
                self.callbacks.orders.insert(canonical.clone(), order);
            }
            self.request
                .parameters
                .insert(format!("columns[{index}][name]"), canonical);
        }
    }

    /// Format the model rows after the database has selected the page.
    pub fn format(self) -> crate::FormattedTable<M> {
        crate::FormattedTable::new(
            self.request,
            move |request| {
                Self {
                    request,
                    query: self.query,
                    callbacks: self.callbacks,
                    engine: Default::default(),
                }
                .to_json()
            },
            crate::output::SourceKind::Database,
        )
    }

    /// Return the requested JSON page or CSV attachment.
    pub async fn respond(self) -> laravel::Result<Response> {
        #[cfg(feature = "buttons")]
        if self.request.wants_csv() {
            let mut table = self;
            table.resolve_qualifiers();
            let service = CsvExport::new(&table.request.columns)?;
            let (query, _) = filter_and_order(
                &table.request,
                table.query,
                table.callbacks,
                model_column::<M>,
                M::META.key.name(),
            )?;
            return service.csv(query.get().await?);
        }
        Ok(self.to_json().await?.into_response())
    }

    /// Fetch the requested page as models, applying the builder's eager loading.
    #[expect(
        clippy::wrong_self_convention,
        reason = "to_json consumes the query and its one-shot callbacks"
    )]
    pub async fn to_json(mut self) -> laravel::Result<Json<Page<M>>> {
        self.resolve_qualifiers();
        let (query, total, filtered) = paginate(
            &self.request,
            self.query,
            self.callbacks,
            model_column::<M>,
            M::META.key.name(),
        )
        .await?;
        let rows = query.get().await?;
        Ok(Json(self.request.page(total, filtered, rows)))
    }
}

async fn paginate<M>(
    request: &DataTables,
    query: Builder<M>,
    callbacks: Callbacks<M>,
    known: impl Fn(&str) -> bool,
    primary_key: &str,
) -> laravel::Result<(Builder<M>, usize, usize)> {
    let total = match (request.options.total, request.options.skip_total) {
        (Some(count), _) => count as u64,
        (None, true) => 0,
        (None, false) => query.count().await?,
    };
    request.record_total(total.try_into()?);
    let (mut filtered_query, has_filter) =
        filter_and_order(request, query.clone(), callbacks, known, primary_key)?;
    let filtered = match request.options.filtered {
        Some(count) => count as u64,
        None if has_filter || request.options.skip_total => filtered_query.count().await?,
        None => total,
    };
    let total = if request.options.skip_total {
        filtered
    } else {
        total
    };
    if let Some((offset, limit)) = request.window(request.start, filtered) {
        filtered_query = filtered_query.offset(offset).limit(limit);
    }

    Ok((filtered_query, total.try_into()?, filtered.try_into()?))
}

fn filter_and_order<M>(
    request: &DataTables,
    mut query: Builder<M>,
    callbacks: Callbacks<M>,
    known: impl Fn(&str) -> bool,
    primary_key: &str,
) -> laravel::Result<(Builder<M>, bool)> {
    let columns = &request.columns;
    let mut fields = request.client_columns();
    if !columns.is_empty() {
        fields = columns
            .iter()
            .enumerate()
            .map(|(i, column)| {
                let mut field = request.client_column(i);
                field.name = column.name;
                field.searchable &= column.searchable;
                field.orderable &= column.orderable;
                (i, field)
            })
            .collect();
    }
    for field in fields.values_mut() {
        if field.name.parse::<usize>().is_ok() {
            field.name = primary_key;
        }
        if field.searchable || field.orderable {
            sql_identifier(field.name)?;
        }
        let allowed = request.options.config.columns.allows(field.name);
        let real = (!columns.is_empty() || known(field.name))
            && !request.options.computed.iter().any(|s| s == field.name);
        field.searchable &= allowed && (real || callbacks.filters.contains_key(field.name));
        field.orderable &= allowed && (real || callbacks.orders.contains_key(field.name));
    }

    let searchable: Vec<_> = fields.values().filter(|field| field.searchable).collect();
    let mut filtered_query = false;
    let condition_for = |field: &str, term: &str| {
        if let Some(filter) = callbacks.filters.get(field) {
            return filter(term);
        }
        let pattern = request.options.config.search.pattern(term);
        if request.options.config.search.case_insensitive {
            col(field).like(pattern)
        } else {
            col(field).like_case_sensitive(pattern)
        }
    };
    for term in request.terms()? {
        let condition = searchable
            .iter()
            .map(|field| condition_for(field.name, term))
            .reduce(|left, right| left | right);
        if let Some(condition) = condition {
            query = query.filter(condition);
            filtered_query = true;
        }
    }
    for field in searchable {
        if !field.keyword.is_empty() {
            if field.regex && !callbacks.filters.contains_key(field.name) {
                return Err(crate::DataTablesError::RegexNotSupported.into_error());
            }
            query = query.filter(condition_for(field.name, field.keyword));
            filtered_query = true;
        }
    }

    if let Some(filter) = callbacks.filter {
        query = filter(query);
        filtered_query = true;
    }
    if let Some(order) = callbacks.order {
        return Ok((order(query.unordered()), filtered_query));
    }
    let mut ordered = false;
    for &(index, ascending) in &request.order {
        if let Some(field) = fields.get(&index).filter(|field| field.orderable) {
            if !ordered {
                query = query.unordered();
                ordered = true;
            }
            if let Some(order) = callbacks.orders.get(field.name) {
                query = order(
                    query,
                    if ascending {
                        Direction::Asc
                    } else {
                        Direction::Desc
                    },
                );
                continue;
            }
            let column = col(field.name);
            query = query.order_by(if ascending {
                column.asc()
            } else {
                column.desc()
            });
        }
    }
    Ok((query, filtered_query))
}

fn model_column<M: Model>(name: &str) -> bool {
    let field = match name.split_once('.') {
        Some((table, field)) if table == M::META.table => field,
        Some(_) => return false,
        None => name,
    };
    M::META.columns.iter().any(|column| column.name == field)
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
        Err(crate::DataTablesError::InvalidColumnName(name.to_owned()).into_error())
    }
}
