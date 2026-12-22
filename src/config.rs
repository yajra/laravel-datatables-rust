//! The `datatables` Laravel configuration section.
use laravel::config::Section;

#[derive(Debug, Clone)]
pub struct SearchConfig {
    pub smart: bool,
    pub multi_term: bool,
    pub case_insensitive: bool,
    pub starts_with: bool,
    pub use_wildcards: bool,
}
impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            smart: true,
            multi_term: true,
            case_insensitive: true,
            starts_with: false,
            use_wildcards: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub enum ColumnList {
    #[default]
    All,
    Only(Vec<String>),
}
impl ColumnList {
    pub fn contains(&self, name: &str) -> bool {
        match self {
            Self::All => true,
            Self::Only(list) => list.iter().any(|s| s == name),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ColumnsConfig {
    pub blacklist: Vec<String>,
    pub whitelist: ColumnList,
    pub raw: Vec<String>,
    pub escape: ColumnList,
    pub excess: Vec<String>,
}
impl Default for ColumnsConfig {
    fn default() -> Self {
        Self {
            blacklist: vec!["password".into(), "remember_token".into()],
            whitelist: ColumnList::All,
            raw: vec!["action".into()],
            escape: ColumnList::All,
            excess: vec!["rn".into(), "row_num".into()],
        }
    }
}

pub const JSON_PRETTY_PRINT: u32 = 128;
#[derive(Debug, Clone, Default)]
pub struct JsonConfig {
    pub header: Vec<(String, String)>,
    pub options: u32,
}

#[derive(Debug, Clone, Section)]
pub struct DataTablesConfig {
    #[section(default = SearchConfig::default())]
    pub search: SearchConfig,
    #[section(default = ColumnsConfig::default())]
    pub columns: ColumnsConfig,
    #[section(default = JsonConfig::default())]
    pub json: JsonConfig,
    #[section(default = 100)]
    pub max_length: Option<u64>,
    #[section(default = "DT_RowIndex")]
    pub index_column: String,
    #[env("DATATABLES_ERROR")]
    pub error: Option<String>,
}

impl DataTablesConfig {
    pub(crate) fn current() -> Self {
        if laravel::context::Context::current().is_some() {
            laravel::config().get::<Self>().cloned().unwrap_or_default()
        } else {
            Self::default()
        }
    }
}

impl ColumnsConfig {
    pub(crate) fn allows(&self, name: &str) -> bool {
        let leaf = name.rsplit('.').next().unwrap_or(name);
        !self.blacklist.iter().any(|s| s == name || s == leaf)
            && (self.whitelist.contains(name) || self.whitelist.contains(leaf))
    }
}

impl SearchConfig {
    pub(crate) fn normalize(&self, s: &str) -> String {
        if self.case_insensitive {
            s.to_lowercase()
        } else {
            s.to_owned()
        }
    }

    pub(crate) fn pattern(&self, term: &str) -> String {
        if self.starts_with {
            return format!("{term}%");
        }
        let term = if self.use_wildcards {
            term.chars()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join("%")
        } else {
            term.to_owned()
        };
        if self.smart {
            format!("%{term}%")
        } else {
            term
        }
    }
}
