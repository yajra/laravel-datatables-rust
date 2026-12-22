//! Scoped to-many columns use correlated queries so a match cannot duplicate
//! parent records or replace any of their selected fields.
use std::collections::HashMap;

use laravel::db::{self, Builder, Condition, col};

use super::DatabaseTable;

#[derive(Default)]
pub(super) struct Relations(HashMap<String, Relation>);

pub(super) struct Relation {
    rows: Builder,
    pub(super) parent_key: String,
    columns: HashMap<String, String>,
    matching: Option<Condition>,
}

impl<M, E> DatabaseTable<M, E> {
    /// Register a to-many path with the same constraints as its eager load.
    /// Give qualified keys, a unique parent key and the allowed column names.
    /// For example, path "posts" with [("title", "p.title")] exposes "posts.title".
    /// The query may include joins for nested paths or pivots.
    pub fn relation(
        mut self,
        path: impl Into<String>,
        rows: Builder,
        foreign_key: &str,
        parent_key: &str,
        columns: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        let rows = rows
            .unordered()
            .select([foreign_key])
            .filter(col(foreign_key).eq(col(parent_key)));
        self.callbacks.relations.0.insert(
            path.into(),
            Relation {
                rows,
                parent_key: parent_key.into(),
                columns: columns
                    .into_iter()
                    .map(|(field, source)| (field.into(), source.into()))
                    .collect(),
                matching: None,
            },
        );
        self
    }
}

impl Relations {
    pub(super) fn get(&self, name: &str) -> Option<&Relation> {
        self.0.get(name.rsplit_once('.')?.0)
    }

    /// A global term restricts parents, while a column search also restricts
    /// which rows may determine the sort value of any column on this path.
    pub(super) fn condition(
        &mut self,
        name: &str,
        condition: Condition,
        column: bool,
        matches_null: bool,
    ) -> Condition {
        let Some(relation) = name
            .rsplit_once('.')
            .and_then(|(path, _)| self.0.get_mut(path))
        else {
            return condition;
        };
        if column {
            relation.matching = Some(match relation.matching.take() {
                Some(previous) => previous & condition.clone(),
                None => condition.clone(),
            });
        }
        let matches = db::exists(relation.rows.clone().filter(condition));
        if matches_null {
            matches | !db::exists(relation.rows.clone())
        } else {
            matches
        }
    }
}

impl Relation {
    pub(super) fn source(&self, name: &str) -> Option<String> {
        self.columns.get(name.rsplit_once('.')?.1).cloned()
    }

    pub(super) fn first(&self, source: &str, ascending: bool) -> Builder {
        let mut rows = self
            .rows
            .clone()
            .select([source])
            .filter(col(source).is_not_null());
        if let Some(condition) = &self.matching {
            rows = rows.filter(condition.clone());
        }
        rows.order_by(if ascending {
            col(source).asc()
        } else {
            col(source).desc()
        })
        .limit(1)
    }
}
