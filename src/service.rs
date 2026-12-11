//! Render a DataTables page and serve its data from the same route.

use std::future::Future;

use laravel::{
    axum::response::{Html as HtmlResponse, IntoResponse, Response},
    view::{Html, ViewData, view},
};

#[cfg(feature = "buttons")]
use laravel::axum::http::{HeaderValue, header};

use crate::{DataTables, TableSource, html::HtmlBuilder};

/// A request-scoped service that owns the HTML, query, and table configuration.
pub trait DataTable: Default + Send {
    /// Construct the service. Override this when the application needs request parameters.
    fn from_request(_request: &DataTables) -> laravel::Result<Self> {
        Ok(Self::default())
    }

    fn html(&self) -> HtmlBuilder;

    fn view_data(&self) -> ViewData {
        ViewData::new()
    }

    /// Select the query and table engine. The package supplies its request and columns.
    fn table(&self) -> impl TableSource;

    /// Render the view for a page visit, or return the table's JSON or export response.
    fn render(view_path: &str) -> impl Future<Output = laravel::Result<Response>> + Send {
        async move {
            let mut request = DataTables::current()?;
            let service = Self::from_request(&request)?;
            let html = service.html();
            if request.parameter("draw").is_some() || request.wants_csv() {
                #[cfg(feature = "buttons")]
                let disposition = if request.wants_csv() {
                    html.csv_filename().map(csv_attachment).transpose()?
                } else {
                    None
                };
                request.columns = html.into_columns();
                let response = service.table().respond(request).await?;
                #[cfg(feature = "buttons")]
                if let Some(disposition) = disposition
                    && response.status().is_success()
                    && response
                        .headers()
                        .get(header::CONTENT_TYPE)
                        .and_then(|value| value.to_str().ok())
                        .is_some_and(|value| value.starts_with("text/csv"))
                {
                    let mut response = response;
                    response
                        .headers_mut()
                        .insert(header::CONTENT_DISPOSITION, disposition);
                    return Ok(response);
                }
                return Ok(response);
            }

            let table = Html::raw(html.table());
            let mut data = service.view_data();
            data.insert("datatable_options", html);

            let markup = view(view_path, data)
                .with_html("datatable_table", table)
                .render()?;
            Ok(HtmlResponse(markup.into_string()).into_response())
        }
    }
}

#[cfg(feature = "buttons")]
fn csv_attachment(filename: &str) -> laravel::Result<HeaderValue> {
    if filename.trim().is_empty()
        || !filename
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._- ".contains(&byte))
    {
        return Err(laravel::abort_with(500, "Invalid export filename"));
    }

    Ok(HeaderValue::from_str(&format!(
        "attachment; filename=\"{filename}\""
    ))?)
}
