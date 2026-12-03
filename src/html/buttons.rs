use serde::Serialize;

/// A toolbar action for tables mounted with the supplied browser module.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Button {
    kind: ButtonKind,
    text: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    filename: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum ButtonKind {
    Csv,
    Reload,
    Reset,
}

impl Button {
    pub fn csv(filename: impl Into<String>) -> Self {
        Self {
            kind: ButtonKind::Csv,
            text: "Export CSV",
            filename: Some(filename.into()),
        }
    }

    pub(super) fn csv_filename(&self) -> Option<&str> {
        self.filename.as_deref()
    }

    pub const fn reload() -> Self {
        Self {
            kind: ButtonKind::Reload,
            text: "Reload",
            filename: None,
        }
    }

    pub const fn reset() -> Self {
        Self {
            kind: ButtonKind::Reset,
            text: "Reset search",
            filename: None,
        }
    }

    pub const fn text(mut self, text: &'static str) -> Self {
        self.text = text;
        self
    }
}
