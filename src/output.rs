//! Format a typed page after the source has searched, sorted, and paged its rows.
use std::future::Future;

use laravel::{
    axum::response::{IntoResponse, Response},
    view::ViewData,
};
use serde::Serialize;

use crate::{DataTables, Page, html::escape_html};

#[derive(PartialEq, Eq)]
pub(crate) enum SourceKind {
    Database,
    Collection,
    TypedCollection,
}

const ROW_VARIABLES: &[&str] = &["DT_RowId", "DT_RowClass", "DT_RowData", "DT_RowAttr"];

type PageFuture<T> =
    std::pin::Pin<Box<dyn Future<Output = laravel::Result<laravel::axum::Json<Page<T>>>> + Send>>;
type Fetch<T> = Box<dyn FnOnce(DataTables) -> PageFuture<T> + Send>;
type Compute<T> = Box<dyn Fn(&T, &mut ViewData) + Send + Sync>;

struct Field<T> {
    path: String,
    compute: Compute<T>,
    position: Option<usize>,
    template: bool,
}

/// A table with PHP-style response formatting. Callbacks receive the original row.
pub struct FormattedTable<T> {
    request: DataTables,
    fetch: Fetch<T>,
    start: i64,
    draw: i64,
    fields: Vec<Field<T>>,
    index_column: String,
    index: bool,
    raw: Vec<String>,
    escape: crate::ColumnList,
    remove: Vec<String>,
    only: Option<Vec<String>>,
    extra: ViewData,
    error: Option<String>,
    input: Option<ViewData>,
    headers: Vec<(String, String)>,
    pretty: bool,
    kind: SourceKind,
}

impl<T> FormattedTable<T> {
    pub(crate) fn new<
        F: Future<Output = laravel::Result<laravel::axum::Json<Page<T>>>> + Send + 'static,
    >(
        request: DataTables,
        fetch: impl FnOnce(DataTables) -> F + Send + 'static,
        kind: SourceKind,
    ) -> Self {
        let config = &request.options.config;
        let debug = laravel::context::Context::current().is_some() && laravel::config().app.debug;
        Self {
            start: request.start,
            draw: request.draw,
            fields: Vec::new(),
            index_column: config.index_column.clone(),
            index: false,
            raw: config.columns.raw.clone(),
            escape: config.columns.escape.clone(),
            remove: config.columns.excess.clone(),
            only: None,
            extra: ViewData::new(),
            error: config.error.clone(),
            input: debug.then(|| request.input()),
            headers: config.json.header.clone(),
            pretty: config.json.options & crate::JSON_PRETTY_PRINT != 0,
            kind,
            fetch: Box::new(move |request| Box::pin(fetch(request))),
            request,
        }
    }

    pub fn add_column_at<R: Serialize>(
        mut self,
        name: impl Into<String>,
        compute: impl Fn(&T) -> R + Send + Sync + 'static,
        position: Option<usize>,
    ) -> Self {
        let name = name.into();
        if self.kind == SourceKind::Database {
            self.request.options.computed.push(name.clone());
        }
        self.fields.push(Field {
            path: name,
            position,
            template: false,
            compute: Box::new(move |row, value| value.insert("value", compute(row))),
        });
        self
    }
    pub fn add_column<R: Serialize>(
        self,
        name: impl Into<String>,
        compute: impl Fn(&T) -> R + Send + Sync + 'static,
    ) -> Self {
        self.add_column_at(name, compute, None)
    }
    pub fn edit_column<R: Serialize>(
        self,
        name: impl Into<String>,
        compute: impl Fn(&T) -> R + Send + Sync + 'static,
    ) -> Self {
        let mut table = self;
        table.fields.push(Field {
            path: name.into(),
            position: None,
            template: false,
            compute: Box::new(move |row, data| data.insert("value", compute(row))),
        });
        table
    }
    pub fn add_index_column(mut self) -> Self {
        self.index = true;
        self
    }
    pub fn remove_column(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.remove.extend(names.into_iter().map(Into::into));
        self
    }
    pub fn only(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.only = Some(names.into_iter().map(Into::into).collect());
        self
    }
    pub fn raw_columns(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.raw = names.into_iter().map(Into::into).collect();
        self
    }
    pub fn merge_raw_columns(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.raw.extend(names.into_iter().map(Into::into));
        self
    }
    pub fn escape_columns(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.escape = crate::ColumnList::Only(names.into_iter().map(Into::into).collect());
        self
    }
    pub fn with(mut self, key: impl Into<String>, value: impl Serialize) -> Self {
        self.extra.insert(key, value);
        self
    }
    fn template(mut self, path: String, text: String) -> Self {
        self.fields.push(Field {
            path,
            position: None,
            template: true,
            compute: Box::new(move |_, value| value.insert("value", &text)),
        });
        self
    }
    pub fn set_row_id(self, text: impl Into<String>) -> Self {
        self.template("DT_RowId".into(), text.into())
    }
    pub fn set_row_class(self, text: impl Into<String>) -> Self {
        self.template("DT_RowClass".into(), text.into())
    }
    pub fn set_row_id_using<R: Serialize>(
        self,
        f: impl Fn(&T) -> R + Send + Sync + 'static,
    ) -> Self {
        self.add_column("DT_RowId", f)
    }
    pub fn set_row_class_using<R: Serialize>(
        self,
        f: impl Fn(&T) -> R + Send + Sync + 'static,
    ) -> Self {
        self.add_column("DT_RowClass", f)
    }
    pub fn set_row_data(
        mut self,
        entries: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        self.fields.retain(|f| !f.path.starts_with("DT_RowData."));
        for (key, value) in entries {
            self = self.template(format!("DT_RowData.{}", key.into()), value.into());
        }
        self
    }
    pub fn set_row_attr(
        mut self,
        entries: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        self.fields.retain(|f| !f.path.starts_with("DT_RowAttr."));
        for (key, value) in entries {
            self = self.template(format!("DT_RowAttr.{}", key.into()), value.into());
        }
        self
    }
    pub fn add_row_data<R: Serialize>(
        self,
        key: impl AsRef<str>,
        f: impl Fn(&T) -> R + Send + Sync + 'static,
    ) -> Self {
        self.add_column(format!("DT_RowData.{}", key.as_ref()), f)
    }
    pub fn add_row_attr<R: Serialize>(
        self,
        key: impl AsRef<str>,
        f: impl Fn(&T) -> R + Send + Sync + 'static,
    ) -> Self {
        self.add_column(format!("DT_RowAttr.{}", key.as_ref()), f)
    }
}

impl<T: Serialize> FormattedTable<T> {
    /// Return the formatted object rows, counts, and extra response fields.
    pub async fn to_array(self) -> laravel::Result<ViewData> {
        self.output(true).await
    }

    pub async fn to_json(self) -> laravel::Result<Response> {
        self.json().await
    }

    pub async fn json(self) -> laravel::Result<Response> {
        self.make(true).await
    }

    pub async fn make(self, objects: bool) -> laravel::Result<Response> {
        let headers = self.headers.clone();
        let pretty = self.pretty;
        let output = self.output(objects).await?;
        let mut response = if pretty {
            let mut data = ViewData::new();
            data.insert("page", output);
            let value = data
                .get("page")
                .ok_or_else(|| laravel::abort_with(500, "Could not serialize the response"))?;
            (
                [(
                    laravel::axum::http::header::CONTENT_TYPE,
                    "application/json",
                )],
                format!("{value:#}"),
            )
                .into_response()
        } else {
            laravel::axum::Json(output).into_response()
        };
        for (name, value) in headers {
            response.headers_mut().insert(
                laravel::axum::http::HeaderName::from_bytes(name.as_bytes())?,
                value.parse()?,
            );
        }
        Ok(response)
    }

    async fn output(mut self, objects: bool) -> laravel::Result<ViewData> {
        let mut output = self.extra;
        output.insert("draw", self.draw);
        if let Some(input) = self.input.as_ref() {
            output.insert("input", input);
        }
        let total_on_error = std::sync::Arc::new(std::sync::OnceLock::new());
        self.request.options.observed_total = Some(total_on_error.clone());
        let below_minimum = !self.request.search.is_empty()
            && self.request.search.chars().count() < self.request.options.minimum;
        let formatted = async {
            let (fetch_request, collection_request) = if self.kind == SourceKind::Collection {
                (
                    DataTables::from_parameters(Default::default())
                        .expect("empty parameters are valid")
                        .skip_paging(),
                    Some(self.request),
                )
            } else {
                (self.request, None)
            };
            let page = (self.fetch)(fetch_request).await?.0;
            let mut rows = Vec::with_capacity(page.data.len());
            for (offset, row) in page.data.iter().enumerate() {
                let mut original = ViewData::new();
                original.insert("row", row);
                let original = original
                    .get("row")
                    .ok_or_else(|| laravel::abort_with(500, "Could not serialize a table row"))?;
                let mut value = original.clone();
                if let Some(map) = value.as_object_mut() {
                    if self.index {
                        map.insert(
                            self.index_column.clone(),
                            self.start
                                .saturating_add(offset as i64)
                                .saturating_add(1)
                                .into(),
                        );
                    }
                    for field in &self.fields {
                        let mut data = ViewData::new();
                        (field.compute)(row, &mut data);
                        let mut replacement = data.get("value").cloned().ok_or_else(|| {
                            laravel::abort_with(500, "Could not serialize a computed column")
                        })?;
                        if field.template
                            && let Some(text) = replacement.as_str()
                        {
                            if text.contains("{{") || text.contains("{!!") {
                                return Err(
                                    crate::DataTablesError::TemplateNotSupported.into_error()
                                );
                            }
                            if let Some(v) = text.split('.').try_fold(original, |v, k| v.get(k)) {
                                replacement = v.clone();
                            }
                        }
                        let path = crate::buttons::data_path(&field.path);
                        let (key, parents) =
                            path.split_last().expect("data_path has at least one part");
                        let mut target = &mut *map;
                        for part in parents {
                            let child = target.entry(part).or_insert_with(Default::default);
                            if !child.is_object() {
                                *child = std::iter::empty::<(String, String)>().collect();
                            }
                            target = child.as_object_mut().expect("created object");
                        }
                        if let Some(at) = field.position {
                            target.shift_remove(key);
                            target.shift_insert(at.min(target.len()), key.clone(), replacement);
                        } else {
                            target.insert(key.clone(), replacement);
                        }
                    }
                    for path in &self.remove {
                        let parts = crate::buttons::data_path(path);
                        let (key, parents) =
                            parts.split_last().expect("data_path has at least one part");
                        if let Some(target) = parents
                            .iter()
                            .try_fold(&mut *map, |m, k| m.get_mut(k)?.as_object_mut())
                        {
                            target.shift_remove(key);
                        }
                    }
                    if let Some(only) = self.only.as_ref().filter(|list| !list.is_empty()) {
                        let full = std::mem::take(map);
                        for path in only.iter().map(String::as_str).chain(
                            ROW_VARIABLES
                                .iter()
                                .copied()
                                .filter(|k| full.contains_key(*k)),
                        ) {
                            let parts = crate::buttons::data_path(path);
                            let mut source = full.get(&parts[0]);
                            let mut target = map.entry(&parts[0]).or_insert_with(Default::default);
                            for part in &parts[1..] {
                                source = source.and_then(|v| v.get(part));
                                if !target.is_object() {
                                    *target = std::iter::empty::<(String, String)>().collect();
                                }
                                target = &mut target[part];
                            }
                            *target = source.cloned().unwrap_or_default();
                        }
                    }
                }
                let mut stack = vec![(
                    String::new(),
                    &mut value,
                    matches!(self.escape, crate::ColumnList::All),
                )];
                while let Some((path, value, inherited)) = stack.pop() {
                    if !path.is_empty() && self.raw.contains(&path) {
                        continue;
                    }
                    let escape = inherited || self.escape.contains(&path);
                    if let Some(text) = value.as_str() {
                        if escape {
                            *value = escape_html(text).into();
                        }
                    } else if value.is_object() {
                        for (key, child) in value.as_object_mut().unwrap() {
                            stack.push((
                                if path.is_empty() {
                                    key.clone()
                                } else {
                                    format!("{path}.{key}")
                                },
                                child,
                                escape,
                            ));
                        }
                    } else if let Some(list) = value.as_array_mut() {
                        for (i, child) in list.iter_mut().enumerate() {
                            stack.push((format!("{path}.{i}"), child, escape));
                        }
                    }
                }
                rows.push(value);
            }
            let (total, filtered, mut rows) = if let Some(request) = collection_request {
                let page = request.collection(rows).json()?.0;
                let mut rows = page.data;
                if self.index
                    && !self
                        .fields
                        .iter()
                        .any(|field| field.path == self.index_column)
                {
                    for (offset, row) in rows.iter_mut().enumerate() {
                        if let Some(map) = row.as_object_mut() {
                            map.insert(
                                self.index_column.clone(),
                                self.start
                                    .saturating_add(offset as i64)
                                    .saturating_add(1)
                                    .into(),
                            );
                        }
                    }
                }
                (page.records_total, page.records_filtered, rows)
            } else {
                (page.records_total, page.records_filtered, rows)
            };
            if !objects {
                for row in &mut rows {
                    if let Some(map) = row.as_object_mut() {
                        let fields = std::mem::take(map);
                        if fields
                            .keys()
                            .any(|key| ROW_VARIABLES.contains(&key.as_str()))
                        {
                            let mut i = 0;
                            for (key, value) in fields {
                                let key = if ROW_VARIABLES.contains(&key.as_str()) {
                                    key
                                } else {
                                    i += 1;
                                    (i - 1).to_string()
                                };
                                map.insert(key, value);
                            }
                        } else {
                            *row = fields
                                .into_iter()
                                .map(|(_, v)| v)
                                .collect::<Vec<_>>()
                                .into();
                        }
                    }
                }
            }
            Ok::<_, laravel::Error>((total, filtered, rows))
        }
        .await;
        match formatted {
            Ok((total, filtered, rows)) => {
                output.insert("recordsTotal", total);
                output.insert("recordsFiltered", filtered);
                output.insert("data", rows);
                if self.kind == SourceKind::Database {
                    output.insert("disableOrdering", false);
                }
            }
            Err(error) => {
                let message = match self.error.as_deref() {
                    Some("throw") => return Err(error),
                    Some(text) if !text.is_empty() => text.to_owned(),
                    _ if self.input.is_some() => format!("Exception Message:\n\n{error}"),
                    _ => return Err(error),
                };
                output.insert(
                    "recordsTotal",
                    if below_minimum {
                        Some(0)
                    } else {
                        total_on_error.get().copied()
                    },
                );
                output.insert("recordsFiltered", 0);
                output.insert("data", Vec::<()>::new());
                output.insert("error", message);
            }
        }
        Ok(output)
    }
}
