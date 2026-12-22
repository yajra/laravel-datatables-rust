//! DataTables JSON responses for Laravel Rust models, query builders, and collections.
#![forbid(unsafe_code)]

#[cfg(feature = "buttons")]
pub mod buttons;
mod collection;
mod column;
mod config;
pub use config::{
    ColumnList, ColumnsConfig, DataTablesConfig, JSON_PRETTY_PRINT, JsonConfig, SearchConfig,
};
mod database;
mod error;
pub use error::DataTablesError;
mod output;
mod request;
pub use output::FormattedTable;
#[cfg(feature = "editor")]
pub mod editor;
#[cfg(feature = "html")]
pub mod html;
mod provider;
#[cfg(feature = "html")]
mod service;
mod table;
pub use provider::{DataTablesServiceProvider, datatable_request};
#[cfg(feature = "html")]
pub use service::DataTable;
pub use table::{Table, TableSource};

use std::collections::{BTreeMap, HashMap};

pub use collection::{CollectionColumn, CollectionDataTable};
pub use column::{Column, escape_html as escape};
pub use database::{EloquentDataTable, ModelDataTable, QueryDataTable};
use laravel::axum::{
    extract::{FromRequestParts, Query},
    http::{StatusCode, Uri, request::Parts},
    response::{IntoResponse, Response},
};
use laravel::db::Builder;
use serde::Serialize;

/// DataTables parameters extracted from the current HTTP request.
pub struct DataTables {
    draw: i64,
    start: i64,
    length: Option<i64>,
    search: String,
    order: Vec<(usize, bool)>,
    parameters: HashMap<String, String>,
    columns: Vec<Column>,
    options: Options,
    original_input: Option<laravel::view::ViewData>,
}

impl<S: Send + Sync> FromRequestParts<S> for DataTables {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(query) = Query::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        Self::from_parameters(query)
            .map_err(|message| (StatusCode::BAD_REQUEST, message).into_response())
    }
}

impl DataTables {
    /// Read the current HTTP request captured by `DataTablesServiceProvider`.
    pub fn current() -> laravel::Result<Self> {
        let uri = provider::request_uri()?
            .parse::<Uri>()
            .map_err(|_| laravel::abort_with(400, "Invalid request URI"))?;
        let Query(query) = Query::<HashMap<String, String>>::try_from_uri(&uri)
            .map_err(|error| laravel::abort_with(400, error.to_string()))?;
        Self::from_parameters(query).map_err(|message| laravel::abort_with(400, message))
    }

    /// Read a request parameter used by an application-defined table.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.parameters.get(name).map(String::as_str)
    }

    /// Build a table from decoded DataTables parameters, for use outside an HTTP handler.
    pub fn from_parameters(query: HashMap<String, String>) -> Result<Self, &'static str> {
        let integer = |key: &str, default| {
            query
                .get(key)
                .and_then(|value| value.trim().parse::<i64>().ok())
                .unwrap_or(default)
        };
        let length = query.contains_key("length").then(|| integer("length", 10));
        let mut order = BTreeMap::new();
        for (key, value) in &query {
            let Some(position) = field_index(key, "order[", "][column]") else {
                continue;
            };
            let column = value.parse::<usize>().map_err(|_| "Invalid column index")?;
            let ascending = query
                .get(&format!("order[{position}][dir]"))
                .is_some_and(|dir| dir.eq_ignore_ascii_case("asc"));
            order.insert(position, (column, ascending));
        }

        Ok(Self {
            draw: integer("draw", 0),
            start: integer("start", 0),
            length,
            search: query.get("search[value]").cloned().unwrap_or_default(),
            order: order.into_values().collect(),
            parameters: query,
            columns: Vec::new(),
            options: Options::default(),
            original_input: None,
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
    pub fn configure(mut self, configure: impl FnOnce(&mut DataTablesConfig)) -> Self {
        configure(&mut self.options.config);
        self
    }

    pub fn smart(self, enabled: bool) -> Self {
        self.configure(|c| c.search.smart = enabled)
    }
    pub fn starts_with_search(self, enabled: bool) -> Self {
        self.configure(|c| c.search.starts_with = enabled)
    }
    pub fn set_multi_term(self, enabled: bool) -> Self {
        self.configure(|c| c.search.multi_term = enabled)
    }
    pub fn ignore_max_length(self) -> Self {
        self.configure(|c| c.max_length = None)
    }
    pub fn skip_paging(mut self) -> Self {
        self.options.skip_paging = true;
        self
    }
    pub fn skip_auto_filter(mut self) -> Self {
        self.options.skip_auto_filter = true;
        self
    }
    pub fn min_search_length(mut self, minimum: usize) -> Self {
        self.options.minimum = minimum;
        self
    }
    pub fn set_total_records(mut self, count: usize) -> Self {
        self.options.total = Some(count);
        self
    }
    pub fn set_filtered_records(mut self, count: usize) -> Self {
        self.options.filtered = Some(count);
        self
    }
    pub fn skip_total_records(mut self) -> Self {
        self.options.skip_total = true;
        self
    }
    pub fn set_offset(mut self, offset: i64) -> Self {
        self.options.collection_offset = offset;
        self
    }
    pub fn blacklist(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.options.config.columns.blacklist = names.into_iter().map(Into::into).collect();
        self
    }
    /// Add a restriction while retaining the configured blacklist.
    pub fn push_to_blacklist(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        let blacklist = &mut self.options.config.columns.blacklist;
        if !blacklist.contains(&name) {
            blacklist.push(name);
        }
        self
    }
    /// Allow bounded client regex searches on specific collection fields.
    pub fn allow_regex(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.options
            .regex_columns
            .extend(names.into_iter().map(Into::into));
        self
    }
    pub fn whitelist(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.options.config.columns.whitelist =
            ColumnList::Only(names.into_iter().map(Into::into).collect());
        self
    }

    fn terms(&self) -> laravel::Result<Vec<&str>> {
        if !self.search.is_empty() && self.search.chars().count() < self.options.minimum {
            return Err(DataTablesError::MinSearchLength(self.options.minimum).into_error());
        }
        if self.options.skip_auto_filter || self.search.is_empty() {
            return Ok(Vec::new());
        }
        Ok(if self.options.config.search.multi_term {
            search_terms(&self.search).collect()
        } else {
            vec![&self.search]
        })
    }

    fn window(&self, start: i64, filtered: u64) -> Option<(u64, u64)> {
        if self.options.skip_paging {
            return None;
        }
        let length = if let Some(cap) = self.options.config.max_length.filter(|cap| *cap > 0) {
            let cap = i64::try_from(cap).unwrap_or(i64::MAX);
            self.length.filter(|n| (1..=cap).contains(n)).unwrap_or(cap)
        } else {
            self.parameter("start")?;
            self.length?
        };
        page_window(start, length, filtered)
    }

    fn record_total(&self, count: usize) {
        if let Some(total) = &self.options.observed_total {
            let _ = total.set(count);
        }
    }

    #[cfg(any(feature = "buttons", feature = "html"))]
    fn wants_csv(&self) -> bool {
        cfg!(feature = "buttons") && self.parameter("action") == Some("csv")
    }

    /// Select the model or collection engine from its source type.
    pub fn of<S: IntoDataTable>(self, source: S) -> FormattedTable<S::Row> {
        let kind = if S::DATABASE {
            output::SourceKind::Database
        } else {
            output::SourceKind::Collection
        };
        FormattedTable::new(self, move |request| source.fetch(request), kind)
    }

    pub fn draw(&self) -> i64 {
        self.draw
    }
    pub fn start(&self) -> i64 {
        self.start
    }
    pub fn column_name(&self, index: usize) -> Option<&str> {
        let name = self.client_column(index).name;
        (!name.is_empty()).then_some(name)
    }
    pub fn column_keyword(&self, index: usize) -> &str {
        self.client_column(index).keyword
    }
    pub fn is_regex(&self, index: usize) -> bool {
        self.client_column(index).regex
    }
    pub fn is_column_searchable(&self, index: usize, require_keyword: bool) -> bool {
        let field = self.client_column(index);
        field.searchable && (!require_keyword || !field.keyword.is_empty())
    }
    pub fn is_column_orderable(&self, index: usize) -> bool {
        self.client_column(index).orderable
    }
    pub fn orderable_columns(&self) -> impl Iterator<Item = (usize, bool)> + '_ {
        self.order
            .iter()
            .copied()
            .filter(|(i, _)| self.is_column_orderable(*i))
    }
    pub fn searchable_column_index(&self) -> Vec<usize> {
        self.client_columns()
            .into_iter()
            .filter_map(|(i, c)| c.searchable.then_some(i))
            .collect()
    }

    pub fn keyword(&self) -> &str {
        &self.search
    }

    /// Process a SQL query and decode its page into a caller-selected row type.
    pub fn query<M>(self, query: Builder<M>) -> QueryDataTable<M> {
        QueryDataTable::new(self, query)
    }

    /// Process a typed model query and return the models on the requested page.
    pub fn model<M>(self, query: Builder<M>) -> ModelDataTable<M> {
        ModelDataTable::new(self, query)
    }

    /// Compatibility alias for [`DataTables::model`].
    pub fn eloquent<M>(self, query: Builder<M>) -> EloquentDataTable<M> {
        self.model(query)
    }

    /// Process rows already loaded in memory.
    pub fn collection<T: Serialize>(self, rows: Vec<T>) -> CollectionDataTable<T> {
        CollectionDataTable::new(self, rows)
    }

    fn client_columns(&self) -> BTreeMap<usize, ClientColumn<'_>> {
        self.parameters
            .keys()
            .filter_map(|key| {
                let index = field_index(key, "columns[", "][data]")?;
                Some((index, self.client_column(index)))
            })
            .collect()
    }

    fn client_column(&self, index: usize) -> ClientColumn<'_> {
        let field = |part: &str| self.parameter(&format!("columns[{index}][{part}]"));
        let data = field("data").unwrap_or_default();
        ClientColumn {
            data,
            name: field("name")
                .filter(|name| !name.is_empty())
                .unwrap_or(data),
            searchable: field("searchable").is_none_or(|v| v == "true"),
            orderable: field("orderable").is_none_or(|v| v == "true"),
            keyword: field("search][value").unwrap_or_default(),
            regex: field("search][regex") == Some("true"),
        }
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

/// A source the formatted table can fetch as model or collection rows.
pub trait IntoDataTable: Send + 'static {
    type Row: Serialize;
    const DATABASE: bool;
    fn fetch(
        self,
        request: DataTables,
    ) -> impl Future<Output = laravel::Result<laravel::axum::Json<Page<Self::Row>>>> + Send;
}

impl<M: laravel::model::Model + Serialize> IntoDataTable for Builder<M> {
    type Row = M;
    const DATABASE: bool = true;
    fn fetch(
        self,
        request: DataTables,
    ) -> impl Future<Output = laravel::Result<laravel::axum::Json<Page<M>>>> + Send {
        request.model(self).to_json()
    }
}
impl<T: Serialize + Send + 'static> IntoDataTable for Vec<T> {
    type Row = T;
    const DATABASE: bool = false;
    async fn fetch(self, request: DataTables) -> laravel::Result<laravel::axum::Json<Page<T>>> {
        request.collection(self).to_json()
    }
}

struct Options {
    config: DataTablesConfig,
    minimum: usize,
    skip_paging: bool,
    skip_auto_filter: bool,
    skip_total: bool,
    total: Option<usize>,
    filtered: Option<usize>,
    collection_offset: i64,
    computed: Vec<String>,
    regex_columns: std::collections::HashSet<String>,
    observed_total: Option<std::sync::Arc<std::sync::OnceLock<usize>>>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            config: DataTablesConfig::current(),
            minimum: 0,
            skip_paging: false,
            skip_auto_filter: false,
            skip_total: false,
            total: None,
            filtered: None,
            collection_offset: 0,
            computed: Vec::new(),
            regex_columns: Default::default(),
            observed_total: None,
        }
    }
}

struct ClientColumn<'a> {
    data: &'a str,
    name: &'a str,
    keyword: &'a str,
    regex: bool,
    searchable: bool,
    orderable: bool,
}

fn field_index(key: &str, prefix: &str, suffix: &str) -> Option<usize> {
    key.strip_prefix(prefix)?.strip_suffix(suffix)?.parse().ok()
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
