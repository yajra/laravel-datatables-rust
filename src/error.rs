//! Errors a caller can identify when a table request fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataTablesError {
    InvalidColumnName(String),
    MinSearchLength(usize),
    RegexNotSupported,
    TemplateNotSupported,
}
impl std::fmt::Display for DataTablesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidColumnName(name) => write!(f, "Invalid column name: {name}"),
            Self::MinSearchLength(n) => {
                write!(f, "Please enter at least {n} characters to search.")
            }
            Self::RegexNotSupported => f.write_str(
                "Regular expression search requires a collection or a custom SQL filter",
            ),
            Self::TemplateNotSupported => f.write_str("Use a closure for computed row templates"),
        }
    }
}
impl std::error::Error for DataTablesError {}

impl DataTablesError {
    pub(crate) fn into_error(self) -> laravel::Error {
        let status = if self == Self::TemplateNotSupported {
            500
        } else {
            400
        };
        laravel::Error::new(status, self)
    }
}
