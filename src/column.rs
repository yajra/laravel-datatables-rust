use serde::{Serialize, Serializer};

/// Shared column definition for DataTables and the SQL engines.
///
/// `data` names a field in the JSON response. `name` names the server-side SQL column.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub(crate) data: &'static str,
    pub(crate) name: &'static str,
    #[serde(serialize_with = "serialize_text")]
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title_attr: Option<&'static str>,
    #[serde(skip)]
    pub(crate) footer: Option<&'static str>,
    pub(crate) searchable: bool,
    pub(crate) orderable: bool,
    pub(crate) exportable: bool,
    printable: bool,
    pub(crate) visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    class_name: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_content: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    render: Option<[&'static str; 1]>,
}

impl Column {
    pub fn new(data: &'static str) -> Self {
        Self {
            data,
            name: data,
            title: title_from_data(data),
            title_attr: None,
            footer: None,
            searchable: true,
            orderable: true,
            exportable: true,
            printable: true,
            visible: true,
            class_name: None,
            width: None,
            default_content: None,
            render: None,
        }
    }

    /// Create a response-only column, such as actions or a computed display value.
    pub fn computed(data: &'static str) -> Self {
        Self::new(data).searchable(false).orderable(false)
    }

    pub const fn data(mut self, data: &'static str) -> Self {
        self.data = data;
        self
    }

    pub const fn name(mut self, name: &'static str) -> Self {
        self.name = name;
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub const fn title_attr(mut self, title: &'static str) -> Self {
        self.title_attr = Some(title);
        self
    }

    pub const fn footer(mut self, footer: &'static str) -> Self {
        self.footer = Some(footer);
        self
    }

    pub const fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    pub const fn orderable(mut self, orderable: bool) -> Self {
        self.orderable = orderable;
        self
    }

    pub const fn exportable(mut self, exportable: bool) -> Self {
        self.exportable = exportable;
        self
    }

    pub const fn printable(mut self, printable: bool) -> Self {
        self.printable = printable;
        self
    }

    pub const fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub const fn class_name(mut self, class_name: &'static str) -> Self {
        self.class_name = Some(class_name);
        self
    }

    pub const fn width(mut self, width: &'static str) -> Self {
        self.width = Some(width);
        self
    }

    pub const fn default_content(mut self, content: &'static str) -> Self {
        self.default_content = Some(content);
        self
    }

    /// Use the DataTables text renderer for untrusted text fields.
    pub const fn render_text(mut self) -> Self {
        self.render = Some(["text"]);
        self
    }

    #[cfg(feature = "html")]
    pub(crate) fn header_title_attr(&self) -> Option<&str> {
        self.title_attr
    }
}

fn serialize_text<S: Serializer>(text: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&escape_html(text))
}

fn title_from_data(data: &str) -> String {
    let mut title = String::new();
    let mut start_of_word = true;
    let mut previous_lowercase = false;
    for character in data.chars() {
        if matches!(character, '.' | '_' | '-' | ' ') {
            start_of_word = true;
            previous_lowercase = false;
            continue;
        }
        if start_of_word || (previous_lowercase && character.is_uppercase()) {
            if !title.is_empty() {
                title.push(' ');
            }
            title.extend(character.to_uppercase());
        } else {
            title.push(character);
        }
        start_of_word = false;
        previous_lowercase = character.is_lowercase() || character.is_numeric();
    }
    title
}

pub fn escape_html(text: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_nested_fields_with_literal_dots() {
        assert_eq!(data_path("orders.0.total"), ["orders", "0", "total"]);
        assert_eq!(data_path(r"person.first\.name"), ["person", "first.name"]);
    }
}
