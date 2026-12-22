//! DataTables ColumnControl filters for query and model draws.
use std::collections::BTreeMap;

use laravel::{
    db::{Condition, Expr, IntoExpr, col},
    time::civil::Date,
};

use super::{DataTables, FilterColumn};

#[derive(Default)]
pub(super) struct Control<'a> {
    value: &'a str,
    parts: BTreeMap<usize, &'a str>,
    list: BTreeMap<usize, &'a str>,
    logic: &'a str,
    kind: &'a str,
    mask: &'a str,
}

// JSON arrays and bracketed form values share the same numeric ordering.
pub(super) fn from_request(request: &DataTables) -> BTreeMap<usize, Control<'_>> {
    let mut controls = BTreeMap::<usize, Control>::new();
    for (key, value) in &request.parameters {
        let Some((index, key)) = key
            .strip_prefix("columns[")
            .and_then(|key| key.split_once("][columnControl]["))
        else {
            continue;
        };
        let Ok(index) = index.parse() else { continue };
        let control = controls.entry(index).or_default();
        match key {
            "search][value]" => control.value = value,
            "search][logic]" => control.logic = value,
            "search][type]" => control.kind = value,
            "search][mask]" => control.mask = value,
            _ => {
                if let Some(i) = crate::field_index(key, "search][value][", "]") {
                    control.parts.insert(i, value);
                } else if let Some(i) = crate::field_index(key, "list][", "]") {
                    control.list.insert(i, value);
                }
            }
        }
    }
    controls
}

impl Control<'_> {
    pub(super) fn matches_null(&self) -> bool {
        self.list.is_empty()
            && (self.logic == "empty" || self.kind == "date" && self.logic == "notEqual")
    }

    pub(super) fn condition(
        self,
        name: &str,
        filter: Option<&FilterColumn>,
        case_insensitive: bool,
    ) -> Option<Condition> {
        let field = col(name);
        if !self.list.is_empty() {
            let values: Vec<_> = self.list.into_values().collect();
            return Some(if let Some(filter) = filter {
                filter(&values.join(", "))
            } else if self.logic.starts_with("not") {
                field.is_not_in(values)
            } else {
                field.is_in(values)
            });
        }
        let mut value = if self.parts.is_empty() {
            self.value.to_owned()
        } else {
            self.parts.into_values().collect::<Vec<_>>().join(" ")
        };
        if value.is_empty() && !matches!(self.logic, "empty" | "notEmpty") {
            return None;
        }
        match self.logic {
            "contains" | "notContains" => value = format!("%{value}%"),
            "starts" => value.push('%'),
            "ends" => value.insert(0, '%'),
            _ => {}
        }
        if let Some(filter) = filter {
            return Some(filter(&value));
        }
        Some(match self.logic {
            "empty" => field.is_null(),
            "notEmpty" => field.is_not_null(),
            "contains" | "notContains" | "starts" | "ends" => {
                let condition = if case_insensitive {
                    field.like(value)
                } else {
                    field.like_case_sensitive(value)
                };
                if self.logic == "notContains" {
                    !condition
                } else {
                    condition
                }
            }
            _ if self.kind == "date" => {
                let date = parse_date(&value, self.mask)?;
                let condition = compare(field.date(), self.logic, date);
                if self.logic == "notEqual" {
                    condition | col(name).is_null()
                } else {
                    condition
                }
            }
            _ => compare(field, self.logic, value),
        })
    }
}

fn compare(field: Expr, logic: &str, value: impl IntoExpr) -> Condition {
    match logic {
        "notEqual" => field.ne(value),
        "greater" => field.gt(value),
        "greaterOrEqual" => field.ge(value),
        "less" => field.lt(value),
        "lessOrEqual" => field.le(value),
        _ => field.eq(value),
    }
}

fn parse_date(value: &str, mask: &str) -> Option<Date> {
    if mask.is_empty() {
        return value.parse().ok();
    }
    // ColumnControl sends dash separators even for slash-separated date masks.
    let mut format = String::new();
    for character in mask.chars() {
        match character {
            'Y' => format.push_str("%Y"),
            'y' => format.push_str("%y"),
            'm' | 'n' => format.push_str("%m"),
            'd' | 'j' => format.push_str("%d"),
            'H' => format.push_str("%H"),
            'i' => format.push_str("%M"),
            's' => format.push_str("%S"),
            '/' => format.push('-'),
            '%' => return None,
            c => format.push(c),
        }
    }
    Date::strptime(&format, value.replace('/', "-")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_iso_and_masked_dates_with_datatables_separators() {
        let date = Date::new(2025, 2, 4).unwrap();
        for (value, mask) in [
            ("2025-02-04", ""),
            ("04-02-2025", "d/m/Y"),
            ("02/04/2025", "m/d/Y"),
        ] {
            assert_eq!(parse_date(value, mask), Some(date));
        }
        assert_eq!(parse_date("not-a-date", ""), None);
        assert_eq!(parse_date("2025-02-30", "Y-m-d"), None);
    }
}
