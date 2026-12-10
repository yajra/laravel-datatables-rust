//! HTML and client configuration for a DataTables table.

mod buttons;
mod column;

pub use buttons::Button;
pub use column::Column;
use serde::Serialize;

/// JavaScript module that mounts the table and its optional toolbar.
pub const SCRIPT: &str = include_str!("../public/datatables.js");

/// Registers the bundled JavaScript and captures the current request for table services.
pub struct DataTablesServiceProvider;

impl laravel::foundation::ServiceProvider for DataTablesServiceProvider {
    fn config(&self, config: &mut laravel::config::Config, env: &laravel::config::Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut laravel::container::Registrar) {
        app.routing()
            .assets("datatables", laravel::embed!("public"));
        app.middleware().append(crate::service::datatable_request);
    }
}

/// Builds the table markup and the serializable DataTables options.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlBuilder {
    #[serde(skip)]
    id: String,
    #[serde(skip)]
    class: String,
    #[serde(skip)]
    label: Option<String>,
    ajax: String,
    columns: Vec<Column>,
    server_side: bool,
    processing: bool,
    searching: bool,
    paging: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    paging_type: Option<&'static str>,
    page_length: i32,
    length_menu: Vec<i32>,
    order: Vec<(usize, Direction)>,
    order_multi: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buttons: Vec<Button>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Asc,
    Desc,
}

impl HtmlBuilder {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            class: "display".into(),
            label: None,
            ajax: String::new(),
            columns: Vec::new(),
            server_side: true,
            processing: true,
            searching: true,
            paging: true,
            paging_type: None,
            page_length: 10,
            length_menu: vec![10, 25, 50, 100],
            order: Vec::new(),
            order_multi: false,
            buttons: Vec::new(),
        }
    }

    pub fn ajax(mut self, url: impl Into<String>) -> Self {
        self.ajax = url.into();
        self
    }

    pub fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.columns = columns.into_iter().collect();
        self
    }

    pub(crate) fn csv_filename(&self) -> Option<&str> {
        self.buttons.iter().find_map(Button::csv_filename)
    }

    pub(crate) fn into_columns(self) -> Vec<Column> {
        self.columns
    }

    pub fn class(mut self, class: impl Into<String>) -> Self {
        self.class = class.into();
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn buttons(mut self, buttons: impl IntoIterator<Item = Button>) -> Self {
        self.buttons = buttons.into_iter().collect();
        self
    }

    pub const fn server_side(mut self, enabled: bool) -> Self {
        self.server_side = enabled;
        self
    }

    pub const fn processing(mut self, enabled: bool) -> Self {
        self.processing = enabled;
        self
    }

    pub const fn searching(mut self, enabled: bool) -> Self {
        self.searching = enabled;
        self
    }

    pub const fn paging(mut self, enabled: bool) -> Self {
        self.paging = enabled;
        self
    }

    pub const fn paging_type(mut self, paging_type: &'static str) -> Self {
        self.paging_type = Some(paging_type);
        self
    }

    pub const fn page_length(mut self, length: i32) -> Self {
        self.page_length = length;
        self
    }

    pub fn length_menu(mut self, lengths: impl IntoIterator<Item = i32>) -> Self {
        self.length_menu = lengths.into_iter().collect();
        self
    }

    /// Allow the user to Shift-click additional column headings to extend the sort.
    pub fn order_multi(mut self, enabled: bool) -> Self {
        self.order_multi = enabled;
        self
    }

    pub fn order_by(mut self, index: usize, direction: Direction) -> Self {
        self.order = vec![(index, direction)];
        self
    }

    /// Render a table with escaped labels and attributes, ready for DataTables.
    pub fn table(&self) -> String {
        let mut html = format!(
            "<table id=\"{}\" class=\"{}\"",
            escape_html(&self.id),
            escape_html(&self.class)
        );
        if let Some(label) = &self.label {
            html.push_str(" aria-label=\"");
            html.push_str(&escape_html(label));
            html.push('"');
        }
        html.push_str("><thead><tr>");
        for column in &self.columns {
            html.push_str("<th scope=\"col\"");
            if let Some(title) = column.header_title_attr() {
                html.push_str(" title=\"");
                html.push_str(&escape_html(title));
                html.push('"');
            }
            html.push('>');
            html.push_str(&escape_html(&column.title));
            html.push_str("</th>");
        }
        html.push_str("</tr></thead><tbody></tbody>");
        if self.columns.iter().any(|column| column.footer.is_some()) {
            html.push_str("<tfoot><tr>");
            for column in &self.columns {
                html.push_str("<th>");
                html.push_str(&escape_html(column.footer.unwrap_or_default()));
                html.push_str("</th>");
            }
            html.push_str("</tr></tfoot>");
        }
        html.push_str("</table>");
        html
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_escapes_markup_and_renders_column_headings_and_footers() {
        let table = HtmlBuilder::new("items\"")
            .columns([
                Column::new("productName").title_attr("Product \"name\""),
                Column::new("stock").title("In <stock>").footer("A & B"),
            ])
            .table();

        assert!(table.contains("id=\"items&quot;\""));
        assert!(table.contains("title=\"Product &quot;name&quot;\">Product Name</th>"));
        assert!(table.contains("In &lt;stock&gt;"));
        assert!(table.contains("<tfoot><tr><th></th><th>A &amp; B</th></tr></tfoot>"));
    }
}
