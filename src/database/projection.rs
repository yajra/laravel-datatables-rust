//! The builder exposes its compiled SELECT. Resolve direct column references
//! once per draw, before Count removes aliases. Never reuse raw SQL as a name.
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use laravel::{
    db::{Connection, Driver},
    validation::regex::Regex,
};

use crate::ColumnsConfig;

// Quoted text and comments may contain commas, parentheses or FROM.
fn select_tokens(extra: &str) -> Regex {
    let common = r#""(?:""|[^"])*"|`(?:``|[^`])*`|\[(?:\]\]|[^\]])*\]|'(?:''|[^'])*'|/\*.*?\*/|->>?|[\p{L}\p{N}_$]+|[^\s]"#;
    Regex::new(&format!("(?s){extra}|{common}")).expect("valid SELECT token pattern")
}
static TOKEN: LazyLock<Regex> = LazyLock::new(|| select_tokens(r"--[^\r\n]*"));
static JOINED_ROOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^\s*["`]?(\w+)["`]?(?:\s+as\s+["`]?(\w+)["`]?)?\s+(?:(?:inner|left|right|cross|full)(?:\s+outer)?\s+)?join\b"#)
        .expect("valid joined table pattern")
});
static MYSQL_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    select_tokens(r#"(?:--[\x00-\x20]|#)[^\r\n]*|'(?:\\.|''|[^'\\])*'|"(?:\\.|""|[^"\\])*""#)
});
static POSTGRES_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    select_tokens(
        r"--[^\r\n]*|\$\w*\$.*?\$\w*\$|[Ee]'(?:\\.|''|[^'\\])*'|/\*(?:[^*/]|/[^*]|\*[^/]|/\*.*?\*/)*\*/",
    )
});

fn mysql_modifier(token: &str) -> bool {
    matches!(
        token.to_ascii_uppercase().as_str(),
        "DISTINCTROW"
            | "HIGH_PRIORITY"
            | "STRAIGHT_JOIN"
            | "SQL_SMALL_RESULT"
            | "SQL_BIG_RESULT"
            | "SQL_BUFFER_RESULT"
            | "SQL_CACHE"
            | "SQL_NO_CACHE"
            | "SQL_CALC_FOUND_ROWS"
    )
}

struct Source {
    name: String,
    direct: bool,
}

#[derive(Default)]
pub(super) struct Projection {
    pub(super) distinct: bool,
    sources: HashMap<String, Vec<Source>>,
    wildcards: HashSet<String>,
    root: Option<(String, String)>,
}

impl Projection {
    pub(super) fn parse(sql: &str, driver: Driver) -> Self {
        let mysql = matches!(driver, Driver::MySql | Driver::MariaDb);
        let lexer = match driver {
            Driver::MySql | Driver::MariaDb => &MYSQL_TOKEN,
            Driver::Postgres => &POSTGRES_TOKEN,
            _ => &TOKEN,
        };
        let mut projection = Self::default();
        let mut item = Vec::new();
        let mut depth = 0;
        for matched in lexer.find_iter(sql) {
            let token = matched.as_str();
            if token.starts_with("/*")
                || token.starts_with("--")
                || (mysql && token.starts_with('#'))
            {
                continue;
            }
            if depth == 0 {
                if token.eq_ignore_ascii_case("from") {
                    projection.add(&item);
                    if (projection.wildcards.contains("*") || projection.wildcards.len() > 1)
                        && let Some(parts) = JOINED_ROOT.captures(&sql[matched.end()..])
                    {
                        let table = &parts[1];
                        let qualifier = parts.get(2).map_or(table, |m| m.as_str());
                        if projection.wildcards.contains("*")
                            || projection.wildcards.contains(qualifier)
                        {
                            projection.root = Some((table.to_owned(), qualifier.to_owned()));
                        }
                    }
                    break;
                }
                if token == "," {
                    projection.add(&item);
                    item.clear();
                    continue;
                }
                if item.is_empty()
                    && (["select", "distinct", "all"]
                        .iter()
                        .any(|s| token.eq_ignore_ascii_case(s))
                        || mysql && mysql_modifier(token))
                {
                    if token.eq_ignore_ascii_case("distinct")
                        || token.eq_ignore_ascii_case("distinctrow")
                    {
                        projection.distinct = true;
                    }
                    continue;
                }
            }
            match token {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth == 0
                        && matches!(&item[..], [on, "(", ..] if on.eq_ignore_ascii_case("on"))
                    {
                        // PostgreSQL DISTINCT ON (...) precedes the first selected column.
                        item.clear();
                        continue;
                    }
                }
                _ => {}
            }
            item.push(token);
        }
        projection
    }

    fn add(&mut self, mut item: &[&str]) {
        let mut alias = None;
        if let [.., previous, last] = item
            && *previous != "."
            && !matches!(*last, ")" | "*")
        {
            let key = unquote(last).to_lowercase();
            // A computed alias must not inherit a wildcard's table qualifier.
            self.sources.entry(key.clone()).or_default();
            alias = Some(key);
            item = &item[..item.len()
                - if previous.eq_ignore_ascii_case("as") {
                    2
                } else {
                    1
                }];
        }
        while let ["(", inner @ .., ")"] = item {
            item = inner;
        }
        if item.len().is_multiple_of(2) {
            return;
        }
        let mut parts = Vec::new();
        let mut json_path = false;
        for (i, &token) in item.iter().enumerate() {
            if i % 2 == 1 {
                match token {
                    "." => {}
                    "->" | "->>" => json_path = true,
                    _ => return, // Calculated expressions require an application-defined callback.
                }
            } else if !json_path {
                if token.starts_with('\'') || matches!(token, "(" | ")" | ",") {
                    return;
                }
                parts.push(unquote(token));
            }
        }
        let Some(name) = parts.last() else { return };
        if name == "*" {
            parts.pop();
            let table = parts.join(".");
            self.wildcards
                .insert(if table.is_empty() { "*".into() } else { table });
            return;
        }
        let key = alias.unwrap_or_else(|| name.to_lowercase());
        self.sources.entry(key).or_default().push(Source {
            name: parts.join("."),
            direct: !json_path,
        });
    }

    // With multiple wildcards, qualify shared columns against the root
    // table while leaving fields found only on the joined table unqualified.
    pub(super) async fn qualify_root<'a>(
        &mut self,
        connection: &Connection,
        mut names: impl Iterator<Item = &'a str>,
    ) -> laravel::Result<()> {
        if let Some((table, qualifier)) = &self.root
            && names
                .any(|name| !name.contains('.') && !self.sources.contains_key(&name.to_lowercase()))
        {
            for column in connection.schema().columns(table.as_str()).await? {
                self.sources
                    .entry(column.name.to_lowercase())
                    .or_insert_with(|| {
                        vec![Source {
                            name: format!("{qualifier}.{}", column.name),
                            direct: true,
                        }]
                    });
            }
        }
        Ok(())
    }

    // Accept "source AS alias" only for a matching selection on the server.
    pub(super) fn key<'a>(&self, name: &'a str) -> &'a str {
        let mut words = name.split_whitespace();
        if let (Some(source), Some(keyword), Some(alias), None) =
            (words.next(), words.next(), words.next(), words.next())
            && keyword.eq_ignore_ascii_case("as")
            && self
                .sources
                .get(&alias.to_lowercase())
                .is_some_and(|columns| {
                    columns
                        .iter()
                        .any(|s| s.direct && s.name.eq_ignore_ascii_case(source))
                })
        {
            return alias;
        }
        name
    }

    pub(super) fn resolve(&self, name: &str, policy: &ColumnsConfig) -> Option<String> {
        if !name.contains('.') {
            let exact = self.sources.get(&name.to_lowercase());
            if let Some(sources) =
                exact.or_else(|| self.sources.get(&crate::config::policy_name(name)))
            {
                if sources
                    .iter()
                    .any(|source| policy.denied_source(&source.name.to_lowercase()))
                {
                    return None;
                }
                if exact.is_some()
                    && let [source] = sources.as_slice()
                    && source.direct
                    && super::valid_identifier(&source.name)
                {
                    return Some(source.name.clone());
                }
            } else if self.wildcards.len() == 1
                && let Some(table) = self.wildcards.iter().next()
                && super::valid_identifier(table)
            {
                return Some(format!("{table}.{name}"));
            }
        }
        Some(name.to_owned())
    }
}

fn unquote(token: &str) -> String {
    if token.len() >= 2 && token.starts_with(['"', '`', '[', '\'']) {
        let end = &token[token.len() - 1..];
        token[1..token.len() - 1].replace(&end.repeat(2), end)
    } else {
        token.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_use_all_sources_and_keep_distinct_qualifiers() {
        let policy = ColumnsConfig {
            blacklist: vec!["users.password".into()],
            ..Default::default()
        };
        for (driver, list, expected) in [
            (
                Driver::Sqlite,
                r#""users"."password" AS label, users.name AS LABEL"#,
                None,
            ),
            (
                Driver::Sqlite,
                "users.name AS label, ((users.password)) AS Label",
                None,
            ),
            (
                Driver::Sqlite,
                "users.name AS label, posts.password AS other",
                Some("users.name"),
            ),
            (
                Driver::Sqlite,
                "posts.password AS label",
                Some("posts.password"),
            ),
            (Driver::Sqlite, "users.password ->> 'a,b' AS label", None),
            (
                Driver::Sqlite,
                "coalesce(users.name, '(from,x)') AS title, users.password/**/AS/**/label",
                None,
            ),
            (
                Driver::Sqlite,
                "COUNT(users.password) AS label, users.*",
                Some("label"),
            ),
            (Driver::Sqlite, "posts.*", Some("posts.label")),
            (Driver::Sqlite, "users.*, posts.label", Some("posts.label")),
            (Driver::Sqlite, "users.*, posts.*", Some("label")),
            (
                Driver::Postgres,
                "DISTINCT ON (coalesce(users.name, 'a,b'), users.id) users.password AS label",
                None,
            ),
            (
                Driver::Postgres,
                "$tag$-- ( /* $tag$ AS title, users.password AS label",
                None,
            ),
            (
                Driver::Postgres,
                "users.password /* a /* nested */ ( */ AS label",
                None,
            ),
            (
                Driver::MySql,
                "DISTINCTROW HIGH_PRIORITY SQL_BUFFER_RESULT `users`.`password` AS label",
                None,
            ),
            (
                Driver::MariaDb,
                "users.id--1 AS number, # description (\nusers.password label",
                None,
            ),
        ] {
            let selected = Projection::parse(&format!("select {list} from users"), driver);
            assert_eq!(
                selected.resolve("label", &policy).as_deref(),
                expected,
                "{list}"
            );
        }
    }
}
