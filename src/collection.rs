//! Searches, orders, and paginates application-defined rows in memory.

use std::{cmp::Ordering, fmt::Display};

use laravel::axum::{
    Json,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{Column, DataTables, Page, buttons::CsvExport, page_window, search_terms};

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
            search_text: Box::new(move |row| field(row).to_string().to_lowercase()),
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

    pub fn json(self) -> laravel::Result<Json<Page<T>>> {
        let (request, total, mut rows) = self.filter_and_order()?;
        let filtered = rows.len();
        if let Some((offset, limit)) = page_window(request.start, request.length, filtered as u64) {
            let offset = usize::try_from(offset).unwrap_or(usize::MAX);
            let limit = usize::try_from(limit).unwrap_or(usize::MAX);
            rows = rows.into_iter().skip(offset).take(limit).collect();
        }
        Ok(Json(request.page(total, filtered, rows)))
    }

    /// Return the requested JSON page or CSV attachment.
    ///
    /// For CSV, use collection columns backed by a shared HTML definition.
    pub fn respond(self) -> laravel::Result<Response> {
        if !self.request.csv {
            return Ok(self.json()?.into_response());
        }

        let definitions: Vec<_> = self
            .columns
            .iter()
            .filter_map(|column| column.definition.clone())
            .collect();
        let service = CsvExport::new(&definitions)?;
        let (_, _, rows) = self.filter_and_order()?;
        service.csv(rows)
    }

    fn filter_and_order(self) -> laravel::Result<(DataTables, usize, Vec<T>)> {
        let Self {
            request,
            mut rows,
            columns,
        } = self;
        let order = request.ordered_column(&columns, |column| column.orderable)?;
        let total = rows.len();
        let terms: Vec<_> = search_terms(&request.search)
            .map(str::to_lowercase)
            .collect();
        let searchable: Vec<_> = columns.iter().filter(|column| column.searchable).collect();

        if !terms.is_empty() && !searchable.is_empty() {
            rows.retain(|row| {
                let values: Vec<_> = searchable
                    .iter()
                    .map(|column| (column.search_text)(row))
                    .collect();
                terms
                    .iter()
                    .all(|term| values.iter().any(|value| value.contains(term)))
            });
        }
        if let Some((column, ascending)) = order {
            rows.sort_by(|left, right| {
                let order = (column.compare)(left, right);
                if ascending { order } else { order.reverse() }
            });
        }

        Ok((request, total, rows))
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
    fn searches_caller_defined_fields_and_counts_before_paging() -> laravel::Result<()> {
        let request = DataTables {
            draw: 7,
            start: 0,
            length: 1,
            search: "3 HAT".into(),
            order: Some((1, true)),
            csv: false,
            draw_requested: false,
            parameters: Default::default(),
            columns: Vec::new(),
        };
        let Json(page) = request
            .collection(products())
            .columns([
                CollectionColumn::new(|product: &Product| &product.title),
                CollectionColumn::new(|product: &Product| &product.price),
            ])
            .json()?;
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
            length: 1,
            search: "red".into(),
            order: Some((1, false)),
            csv: false,
            draw_requested: false,
            parameters: Default::default(),
            columns: Vec::new(),
        };
        let Json(page) = request
            .collection(products())
            .columns([
                CollectionColumn::new(|product: &Product| &product.title),
                CollectionColumn::new(|product: &Product| &product.price),
            ])
            .json()?;
        assert_eq!(page.records_filtered, 2);
        assert_eq!(page.data[0].price, 10);
        Ok(())
    }
}
