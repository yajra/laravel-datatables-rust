//! Searches, orders, and paginates user rows.

use serde::Serialize;

#[derive(Serialize)]
pub struct UserRow {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdOrder {
    Input,
    Ascending,
    Descending,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub draw: i64,
    pub records_total: usize,
    pub records_filtered: usize,
    pub data: Vec<UserRow>,
}

pub(crate) fn user_page(
    rows: &[UserRow],
    draw: i64,
    start: i64,
    length: i64,
    search: &str,
    order: IdOrder,
) -> Page {
    let terms: Vec<_> = search
        .split(' ')
        .filter(|term| {
            !term
                .trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
                .is_empty()
        })
        .map(str::to_lowercase)
        .collect();
    let mut data: Vec<_> = rows
        .iter()
        .map(|row| UserRow {
            id: row.id,
            name: escape_html(&row.name),
        })
        .filter(|row| {
            if terms.is_empty() {
                return true;
            }
            let name = row.name.to_lowercase();
            let id = row.id.to_string();
            terms
                .iter()
                .all(|term| id.contains(term) || name.contains(term))
        })
        .collect();

    match order {
        IdOrder::Input => {}
        IdOrder::Ascending => data.sort_by_key(|row| row.id),
        IdOrder::Descending => data.sort_by_key(|row| std::cmp::Reverse(row.id)),
    }

    let records_filtered = data.len();
    if length != -1 {
        let offset = usize::try_from(start.unsigned_abs()).unwrap_or(usize::MAX);
        let offset = if start < 0 {
            records_filtered.saturating_sub(offset)
        } else {
            offset
        };
        let limit = if length > 0 {
            usize::try_from(length).unwrap_or(usize::MAX)
        } else {
            10
        };
        data = data.into_iter().skip(offset).take(limit).collect();
    }

    Page {
        draw,
        records_total: rows.len(),
        records_filtered,
        data,
    }
}

fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#039;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<UserRow> {
        [
            (5, "Grace Hopper"),
            (2, "Alan Turing"),
            (1, "Ada Lovelace"),
            (8, "Émilie du Châtelet"),
        ]
        .into_iter()
        .map(|(id, name)| UserRow {
            id,
            name: name.into(),
        })
        .collect()
    }

    #[test]
    fn filters_terms_across_columns_and_counts_before_paging() {
        let page = user_page(&rows(), 7, 0, 1, "2 TURING", IdOrder::Ascending);
        assert_eq!(page.draw, 7);
        assert_eq!(page.records_total, 4);
        assert_eq!(page.records_filtered, 1);
        assert_eq!(page.data[0].name, "Alan Turing");
    }

    #[test]
    fn negative_start_is_relative_to_filtered_results() {
        let page = user_page(&rows(), 8, -1, 1, "a", IdOrder::Descending);
        assert_eq!(page.records_filtered, 3);
        assert_eq!(page.data[0].id, 1);
    }
}
