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
    Duplicate,
    DuplicateSingle,
    Restore,
    ForceDelete,
    ForceDeleteSingle,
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

    #[cfg(feature = "html")]
    pub(crate) fn csv_filename(&self) -> Option<&str> {
        self.filename.as_deref()
    }

    pub const fn duplicate() -> Self {
        Self {
            kind: ButtonKind::Duplicate,
            text: "Duplicate",
            filename: None,
        }
    }

    pub const fn duplicate_single() -> Self {
        let mut button = Self::duplicate();
        button.kind = ButtonKind::DuplicateSingle;
        button
    }

    pub const fn force_delete_single() -> Self {
        let mut button = Self::force_delete();
        button.kind = ButtonKind::ForceDeleteSingle;
        button
    }

    pub const fn restore() -> Self {
        Self {
            kind: ButtonKind::Restore,
            text: "Restore",
            filename: None,
        }
    }

    pub const fn force_delete() -> Self {
        Self {
            kind: ButtonKind::ForceDelete,
            text: "Delete permanently",
            filename: None,
        }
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
