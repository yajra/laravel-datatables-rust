//! CSV output for the DataTables response methods.

use laravel::{
    axum::{
        http::{HeaderValue, header},
        response::{IntoResponse, Response},
    },
    view::ViewData,
};
use serde::Serialize;

use crate::Column;

pub(crate) struct CsvExport<'a> {
    columns: Vec<(&'a Column, Vec<String>)>,
}

impl<'a> CsvExport<'a> {
    pub(crate) fn new(columns: impl IntoIterator<Item = &'a Column>) -> laravel::Result<Self> {
        let columns: Vec<_> = columns
            .into_iter()
            .filter(|column| column.exportable && column.visible)
            .map(|column| (column, data_path(column.data)))
            .collect();
        if columns.is_empty() {
            return Err(laravel::abort_with(
                422,
                "There are no visible columns to export",
            ));
        }

        Ok(Self { columns })
    }

    pub(crate) fn csv<T: Serialize>(&self, rows: Vec<T>) -> laravel::Result<Response> {
        let mut csv = String::from("\u{feff}");
        for (index, (column, _)) in self.columns.iter().enumerate() {
            write_field(&mut csv, index, &column.title, true);
        }
        csv.push_str("\r\n");

        for row in rows {
            let mut data = ViewData::new();
            data.insert("row", row);
            let row = data
                .get("row")
                .ok_or_else(|| laravel::abort_with(500, "Could not serialize a CSV row"))?;

            for (index, (_, path)) in self.columns.iter().enumerate() {
                let value = path.iter().try_fold(row, |value, key| {
                    if value.is_array() {
                        key.parse::<usize>().ok().and_then(|index| value.get(index))
                    } else {
                        value.get(key)
                    }
                });

                match value {
                    Some(value) if !value.is_null() => {
                        if let Some(text) = value.as_str() {
                            write_field(&mut csv, index, text, true);
                        } else {
                            write_field(&mut csv, index, &value.to_string(), false);
                        }
                    }
                    _ => write_field(&mut csv, index, "", false),
                }
            }
            csv.push_str("\r\n");
        }

        Ok((
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/csv; charset=utf-8"),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_static("attachment; filename=\"export.csv\""),
                ),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("private, no-store"),
                ),
            ],
            csv,
        )
            .into_response())
    }
}

// DataTables uses dots for nested fields and `\\.` for a literal dot in a key.
pub(crate) fn data_path(data: &str) -> Vec<String> {
    let mut path = Vec::new();
    let mut part = String::new();
    let mut chars = data.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\\' if chars.next_if_eq(&'.').is_some() => part.push('.'),
            '.' => path.push(std::mem::take(&mut part)),
            _ => part.push(character),
        }
    }
    path.push(part);
    path
}

fn write_field(csv: &mut String, index: usize, text: &str, is_text: bool) {
    if index > 0 {
        csv.push(',');
    }
    csv.push('"');
    if is_text
        && (text.starts_with(['\t', '\r', '\n'])
            || text
                .trim_start()
                .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']))
    {
        csv.push('\'');
    }
    for character in text.chars() {
        if character == '"' {
            csv.push('"');
        }
        csv.push(character);
    }
    csv.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_text_fields_and_protects_formula_prefixes() {
        let mut csv = String::new();
        write_field(&mut csv, 0, "a, \"quoted\"\nline", true);
        write_field(&mut csv, 1, " =1+1", true);
        write_field(&mut csv, 2, "-12", false);
        write_field(&mut csv, 3, "", false);
        assert_eq!(csv, "\"a, \"\"quoted\"\"\nline\",\"' =1+1\",\"-12\",\"\"");
    }

    #[laravel::test]
    async fn csv_uses_serialized_field_paths_and_visible_exportable_columns() -> laravel::Result<()>
    {
        #[derive(Serialize)]
        struct Product {
            details: Details,
            hidden: &'static str,
            secret: &'static str,
        }

        #[derive(Serialize)]
        struct Details {
            #[serde(rename = "sku")]
            code: &'static str,
        }

        let columns = [
            Column::new("details.sku")
                .name("products.product_code")
                .title("SKU"),
            Column::new("hidden").visible(false),
            Column::new("secret").exportable(false),
        ];
        let service = CsvExport::new(&columns)?;
        let response = service.csv(vec![Product {
            details: Details { code: "=A1" },
            hidden: "Hidden",
            secret: "Secret",
        }])?;
        let body = laravel::axum::body::to_bytes(response.into_body(), 1024).await?;
        assert_eq!(
            std::str::from_utf8(&body)?,
            "\u{feff}\"SKU\"\r\n\"'=A1\"\r\n"
        );
        Ok(())
    }

    #[test]
    fn parses_nested_fields_with_literal_dots() {
        assert_eq!(data_path("orders.0.total"), ["orders", "0", "total"]);
        assert_eq!(data_path(r"person.first\.name"), ["person", "first.name"]);
    }
}
