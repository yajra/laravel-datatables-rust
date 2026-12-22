//! Searches, orders, and paginates application-defined rows in memory.

use std::{cmp::Ordering, fmt::Display};

use laravel::axum::{
    Json,
    response::{IntoResponse, Response},
};
use laravel::validation::regex::{Regex, RegexBuilder};
use serde::Serialize;

#[cfg(feature = "buttons")]
use crate::buttons::CsvExport;
use crate::{Column, DataTables, Page};

type Compare<T> = dyn Fn(&T, &T) -> Ordering + Send + Sync;
type SearchText<T> = dyn Fn(&T) -> String + Send + Sync;

/// A typed field accessor in the same position as its client-side column.
pub struct CollectionColumn<T> {
    compare: Box<Compare<T>>,
    search_text: Box<SearchText<T>>,
    searchable: bool,
    orderable: bool,
    definition: Option<Column>,
}

impl<T: 'static> CollectionColumn<T> {
    pub fn new<V: Display + Ord + ?Sized + 'static>(field: fn(&T) -> &V) -> Self {
        Self {
            compare: Box::new(move |left, right| field(left).cmp(field(right))),
            search_text: Box::new(move |row| field(row).to_string()),
            searchable: true,
            orderable: true,
            definition: None,
        }
    }

    /// Reuse a client column definition with a typed collection field accessor.
    pub fn from_column<V: Display + Ord + ?Sized + 'static>(
        column: Column,
        field: fn(&T) -> &V,
    ) -> Self {
        let mut accessor = Self::new(field);
        accessor.set_definition(column);
        accessor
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

impl<T> CollectionColumn<T> {
    fn set_definition(&mut self, column: Column) {
        self.searchable = column.searchable;
        self.orderable = column.orderable;
        self.definition = Some(column);
    }
}

pub struct CollectionDataTable<T> {
    request: DataTables,
    rows: Vec<T>,
    columns: Vec<CollectionColumn<T>>,
}

impl<T: Serialize> CollectionDataTable<T> {
    pub(crate) fn new(request: DataTables, rows: Vec<T>) -> Self {
        Self {
            request,
            rows,
            columns: Vec::new(),
        }
    }

    pub fn columns(mut self, columns: impl IntoIterator<Item = CollectionColumn<T>>) -> Self {
        self.columns = columns.into_iter().collect();
        for (accessor, definition) in self.columns.iter_mut().zip(&self.request.columns) {
            if accessor.definition.is_none() {
                accessor.set_definition(definition.clone());
            }
        }
        self
    }

    pub fn format(self) -> crate::FormattedTable<T>
    where
        T: Send + 'static,
    {
        let kind = if self.columns.is_empty() {
            crate::output::SourceKind::Collection
        } else {
            crate::output::SourceKind::TypedCollection
        };
        crate::FormattedTable::new(
            self.request,
            move |request| async move {
                Self {
                    request,
                    rows: self.rows,
                    columns: self.columns,
                }
                .to_json()
            },
            kind,
        )
    }

    pub fn to_json(self) -> laravel::Result<Json<Page<T>>> {
        let (request, total, mut rows) = self.filter_and_order()?;
        let filtered = rows.len();
        if let Some((offset, limit)) = request.window(
            request
                .start
                .saturating_sub(request.options.collection_offset),
            filtered as u64,
        ) {
            let offset = usize::try_from(offset).unwrap_or(usize::MAX);
            let limit = usize::try_from(limit).unwrap_or(usize::MAX);
            rows = rows.into_iter().skip(offset).take(limit).collect();
        }
        let filtered = request.options.filtered.unwrap_or(filtered);
        let total = if request.options.skip_total {
            filtered
        } else {
            request.options.total.unwrap_or(total)
        };
        Ok(Json(request.page(total, filtered, rows)))
    }

    /// Return the requested JSON page or CSV attachment.
    ///
    /// For CSV, use collection columns backed by a shared HTML definition.
    pub fn respond(self) -> laravel::Result<Response> {
        #[cfg(feature = "buttons")]
        if self.request.wants_csv() {
            let definitions: Vec<_> = self
                .columns
                .iter()
                .filter_map(|column| column.definition.clone())
                .collect();
            let definitions = if self.columns.is_empty() {
                self.request.columns.clone()
            } else {
                definitions
            };
            let service = CsvExport::new(&definitions)?;
            let (_, _, rows) = self.filter_and_order()?;
            return service.csv(rows);
        }
        Ok(self.to_json()?.into_response())
    }

    fn filter_and_order(self) -> laravel::Result<(DataTables, usize, Vec<T>)> {
        let Self {
            request,
            mut rows,
            columns,
        } = self;
        let total = rows.len();
        request.record_total(request.options.total.unwrap_or(total));
        if columns.is_empty() {
            let rows = filter_client_columns(&request, rows)?;
            return Ok((request, total, rows));
        }
        let fields: Vec<_> = columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let mut client = request.client_column(index);
                if let Some(definition) = &column.definition {
                    client.name = definition.name;
                    client.data = definition.data;
                }
                (column, client)
            })
            .collect();
        let order = request
            .order
            .iter()
            .filter_map(|&(i, ascending)| {
                let (column, client) = fields.get(i)?;
                (column.orderable
                    && client.orderable
                    && request.options.config.columns.allows(client.name))
                .then_some((*column, ascending))
            })
            .collect::<Vec<_>>();
        let searchable = fields
            .iter()
            .filter(|(column, client)| {
                column.searchable
                    && client.searchable
                    && request.options.config.columns.allows(client.name)
            })
            .map(|(column, client)| {
                Ok((*column, ColumnSearch::new(client, &request.options.config)?))
            })
            .collect::<laravel::Result<Vec<_>>>()?;
        let terms: Vec<_> = request
            .terms()?
            .into_iter()
            .map(|term| request.options.config.search.normalize(term))
            .collect();
        if !searchable.is_empty()
            && (!terms.is_empty() || searchable.iter().any(|(_, s)| s.is_some()))
        {
            rows.retain(|row| {
                let values: Vec<_> = searchable
                    .iter()
                    .map(|(c, _)| (c.search_text)(row))
                    .collect();
                searchable
                    .iter()
                    .zip(&values)
                    .all(|((_, s), v)| s.as_ref().is_none_or(|s| s.matches(v)))
                    && terms.iter().all(|term| {
                        values.iter().any(|value| {
                            request
                                .options
                                .config
                                .search
                                .normalize(value)
                                .contains(term)
                        })
                    })
            });
        }
        if !order.is_empty() {
            rows.sort_by(|left, right| {
                order
                    .iter()
                    .map(|(column, asc)| {
                        let cmp = (column.compare)(left, right);
                        if *asc { cmp } else { cmp.reverse() }
                    })
                    .find(|cmp| !cmp.is_eq())
                    .unwrap_or(Ordering::Equal)
            });
        }

        Ok((request, total, rows))
    }
}

fn filter_client_columns<T: Serialize>(
    request: &DataTables,
    rows: Vec<T>,
) -> laravel::Result<Vec<T>> {
    let mut columns = request.client_columns();
    if !request.columns.is_empty() {
        columns = request
            .columns
            .iter()
            .enumerate()
            .map(|(i, def)| {
                let mut field = request.client_column(i);
                field.data = def.data;
                field.name = def.name;
                field.searchable &= def.searchable;
                field.orderable &= def.orderable;
                (i, field)
            })
            .collect();
    }
    let paths = |column: &crate::ClientColumn<'_>| {
        (
            crate::column::data_path(column.data),
            crate::column::data_path(column.name),
        )
    };
    for column in columns.values_mut() {
        if ![column.name, column.data]
            .into_iter()
            .all(|s| request.options.config.columns.allows(s))
        {
            column.orderable = false;
            column.searchable = false;
        }
        if (column.orderable || column.searchable)
            && !column
                .name
                .chars()
                .all(|c| c.is_alphanumeric() || "_.- \\[]".contains(c))
        {
            return Err(crate::DataTablesError::InvalidColumnName(column.name.into()).into_error());
        }
    }
    let order = request
        .order
        .iter()
        .filter_map(|&(index, ascending)| {
            let column = columns
                .get(&index)
                .filter(|c| c.orderable && request.options.config.columns.allows(c.name))?;
            Some((paths(column), ascending))
        })
        .collect::<Vec<_>>();
    let terms: Vec<_> = request
        .terms()?
        .into_iter()
        .map(|term| request.options.config.search.normalize(term))
        .collect();
    let searchable = columns
        .values()
        .filter(|column| column.searchable && request.options.config.columns.allows(column.name))
        .map(|column| {
            Ok((
                paths(column),
                ColumnSearch::new(column, &request.options.config)?,
            ))
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    if order.is_empty()
        && (searchable.is_empty()
            || (terms.is_empty() && searchable.iter().all(|(_, s)| s.is_none())))
    {
        return Ok(rows);
    }

    let mut matched = Vec::new();
    for row in rows {
        let mut data = laravel::view::ViewData::new();
        data.insert("row", &row);
        let value = data
            .get("row")
            .ok_or_else(|| laravel::abort_with(500, "Could not serialize a collection row"))?;
        let lookup = |path: &[String]| {
            path.iter()
                .try_fold(value, |value, part| {
                    if value.is_array() {
                        part.parse::<usize>()
                            .ok()
                            .and_then(|index| value.get(index))
                    } else if let Some(value) = value.get(part) {
                        Some(value)
                    } else {
                        part.parse::<usize>()
                            .ok()
                            .and_then(|i| value.as_object()?.values().nth(i))
                    }
                })
                .filter(|value| !value.is_null())
        };
        let field =
            |paths: &(Vec<String>, Vec<String>)| lookup(&paths.0).or_else(|| lookup(&paths.1));
        let values: Vec<_> = searchable
            .iter()
            .map(|(path, _)| {
                field(path)
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| value.to_string())
                    })
                    .unwrap_or_default()
            })
            .collect();
        if searchable
            .iter()
            .zip(&values)
            .any(|((_, search), value)| search.as_ref().is_some_and(|s| !s.matches(value)))
            || !searchable.is_empty()
                && !terms.iter().all(|term| {
                    values.iter().any(|value| {
                        request
                            .options
                            .config
                            .search
                            .normalize(value)
                            .contains(term)
                    })
                })
        {
            continue;
        }
        let keys: Vec<_> = order
            .iter()
            .map(|(path, _)| {
                field(path).map(|value| {
                    (
                        value
                            .as_i64()
                            .map(i128::from)
                            .or_else(|| value.as_u64().map(i128::from))
                            .or_else(|| value.as_str()?.parse::<i128>().ok()),
                        value.as_f64().or_else(|| {
                            value
                                .as_str()?
                                .parse::<f64>()
                                .ok()
                                .filter(|n| n.is_finite())
                        }),
                        value
                            .as_str()
                            .map(|s| request.options.config.search.normalize(s))
                            .unwrap_or_else(|| value.to_string()),
                    )
                })
            })
            .collect();
        matched.push((keys, row));
    }
    if !order.is_empty() {
        matched.sort_by(|(left, _), (right, _)| {
            for ((left, right), (_, ascending)) in left.iter().zip(right).zip(&order) {
                let comparison = match (left, right) {
                    (Some((Some(left), _, _)), Some((Some(right), _, _))) => left.cmp(right),
                    (Some((_, Some(left), _)), Some((_, Some(right), _))) => left.total_cmp(right),
                    (Some((_, Some(_), _)), Some((_, None, _))) => Ordering::Less,
                    (Some((_, None, _)), Some((_, Some(_), _))) => Ordering::Greater,
                    (Some((_, _, left)), Some((_, _, right))) => natural_cmp(left, right),
                    _ => left.is_some().cmp(&right.is_some()),
                };
                if !comparison.is_eq() {
                    return if *ascending {
                        comparison
                    } else {
                        comparison.reverse()
                    };
                }
            }
            Ordering::Equal
        });
    }
    Ok(matched.into_iter().map(|(_, row)| row).collect())
}

/// Compare digit runs by magnitude without converting them to a fixed-width integer.
fn natural_cmp(mut left: &str, mut right: &str) -> Ordering {
    while !left.is_empty() && !right.is_empty() {
        if left.as_bytes()[0].is_ascii_digit() && right.as_bytes()[0].is_ascii_digit() {
            let l = left.bytes().take_while(u8::is_ascii_digit).count();
            let r = right.bytes().take_while(u8::is_ascii_digit).count();
            let a = left[..l].trim_start_matches('0');
            let b = right[..r].trim_start_matches('0');
            let cmp = a.len().cmp(&b.len()).then_with(|| a.cmp(b));
            if !cmp.is_eq() {
                return cmp;
            }
            left = &left[l..];
            right = &right[r..];
        } else {
            let a = left.chars().next().unwrap();
            let b = right.chars().next().unwrap();
            if a != b {
                return a.cmp(&b);
            }
            left = &left[a.len_utf8()..];
            right = &right[b.len_utf8()..];
        }
    }
    left.len().cmp(&right.len())
}

enum ColumnSearch {
    Text(String, bool),
    Regex(Option<Regex>),
}

impl ColumnSearch {
    fn new(
        column: &crate::ClientColumn<'_>,
        config: &crate::DataTablesConfig,
    ) -> laravel::Result<Option<Self>> {
        if column.keyword.is_empty() {
            return Ok(None);
        }
        if column.regex {
            let regex = RegexBuilder::new(column.keyword)
                .case_insensitive(config.search.case_insensitive)
                .build()
                .ok();
            Ok(Some(Self::Regex(regex)))
        } else {
            Ok(Some(Self::Text(
                config.search.normalize(column.keyword),
                config.search.case_insensitive,
            )))
        }
    }

    fn matches(&self, value: &str) -> bool {
        match self {
            Self::Text(text, true) => value.to_lowercase().contains(text),
            Self::Text(text, false) => value.contains(text),
            Self::Regex(regex) => regex
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct Product {
        title: &'static str,
        price: u32,
    }

    fn products() -> Vec<Product> {
        vec![
            Product {
                title: "Red Hat",
                price: 20,
            },
            Product {
                title: "Blue Hat",
                price: 3,
            },
            Product {
                title: "Red Bag",
                price: 10,
            },
        ]
    }

    #[test]
    fn default_limit_preserves_counts_and_respects_overrides() -> laravel::Result<()> {
        use laravel::testing::prelude::json;
        let page = |request: DataTables| {
            request
                .collection((0..101).collect::<Vec<_>>())
                .to_json()
                .map(|page| page.0)
        };
        for input in [
            json!({}),
            json!({"length":null}),
            json!({"length":-1}),
            json!({"start":0,"length":0}),
            json!({"length":-2}),
            json!({"length":101}),
        ] {
            let draw = page(DataTables::from_input(input)?)?;
            assert_eq!(
                (draw.records_total, draw.records_filtered, draw.data.len()),
                (101, 101, 100)
            );
        }
        let request = || DataTables::from_input(json!({"start":1}));
        assert_eq!(page(request()?)?.data, (1..101).collect::<Vec<_>>());
        assert_eq!(
            page(request()?.configure(|c| c.max_length = Some(25)))?
                .data
                .len(),
            25
        );
        assert_eq!(page(request()?.ignore_max_length())?.data.len(), 101);
        assert_eq!(
            page(DataTables::from_input(json!({"length":2}))?)?
                .data
                .len(),
            2
        );
        assert_eq!(
            page(DataTables::from_input(json!({"length":"bad"}))?)?
                .data
                .len(),
            10
        );
        assert_eq!(
            page(DataTables::from_input(json!({"start":0,"length":-1}))?.ignore_max_length())?
                .data
                .len(),
            101
        );
        Ok(())
    }

    #[cfg(feature = "buttons")]
    #[laravel::test]
    async fn csv_includes_matches_beyond_the_default_page() -> laravel::Result<()> {
        let request = DataTables::from_input(laravel::testing::prelude::json!({
            "action":"csv", "start":5, "length":-1, "search":{"value":"Red"}
        }))?;
        let rows = (0..51).flat_map(|_| products()).collect::<Vec<_>>();
        let response = request
            .collection(rows)
            .columns([CollectionColumn::from_column(
                Column::new("title"),
                |p: &Product| &p.title,
            )])
            .respond()?;
        let body = laravel::axum::body::to_bytes(response.into_body(), 4096).await?;
        let text = std::str::from_utf8(&body)?;
        assert_eq!(text.lines().count(), 103);
        assert!(!text.contains("Blue"));
        Ok(())
    }

    #[laravel::test]
    async fn csv_requests_export_only_with_buttons() -> laravel::Result<()> {
        let request = DataTables::from_input(laravel::testing::prelude::json!({"action": "csv"}))?;
        let response = request
            .collection(products())
            .columns([CollectionColumn::from_column(
                Column::new("title"),
                |product: &Product| &product.title,
            )])
            .respond()?;
        let content_type = &response.headers()[laravel::axum::http::header::CONTENT_TYPE];
        if cfg!(feature = "buttons") {
            assert_eq!(content_type, "text/csv; charset=utf-8");
        } else {
            assert_eq!(content_type, "application/json");
        }
        Ok(())
    }

    #[test]
    fn searches_caller_defined_fields_and_counts_before_paging() -> laravel::Result<()> {
        let request = DataTables {
            draw: 7,
            start: 0,
            length: Some(1),
            search: "3 HAT".into(),
            order: vec![(1, true)],
            parameters: Default::default(),
            columns: Vec::new(),
            options: Default::default(),
            original_input: None,
        };
        let Json(page) = request
            .collection(products())
            .columns([
                CollectionColumn::new(|product: &Product| &product.title),
                CollectionColumn::new(|product: &Product| &product.price),
            ])
            .to_json()?;
        assert_eq!(page.draw, 7);
        assert_eq!(page.records_total, 3);
        assert_eq!(page.records_filtered, 1);
        assert_eq!(page.data[0].title, "Blue Hat");
        Ok(())
    }

    #[test]
    fn negative_start_is_relative_to_filtered_results() -> laravel::Result<()> {
        let request = DataTables {
            draw: 8,
            start: -1,
            length: Some(1),
            search: "red".into(),
            order: vec![(1, false)],
            parameters: Default::default(),
            columns: Vec::new(),
            options: Default::default(),
            original_input: None,
        };
        let Json(page) = request
            .collection(products())
            .columns([
                CollectionColumn::new(|product: &Product| &product.title),
                CollectionColumn::new(|product: &Product| &product.price),
            ])
            .to_json()?;
        assert_eq!(page.records_filtered, 2);
        assert_eq!(page.data[0].price, 10);
        Ok(())
    }
}
