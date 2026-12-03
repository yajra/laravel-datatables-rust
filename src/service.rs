//! Render a DataTables page and serve its data from the same route.

use std::future::Future;

use laravel::{
    axum::http::{HeaderValue, header},
    axum::response::{Html as HtmlResponse, IntoResponse, Response},
    context::{self, Context},
    http::{Next, Request, middleware},
    view::{Html, ViewData, view},
};

use crate::{DataTables, TableSource, html::HtmlBuilder};

const REQUEST_URI: &str = "laravel_datatables.request_uri";

/// Capture the current request. `DataTablesServiceProvider` registers this automatically.
#[middleware]
pub async fn datatable_request(request: Request, next: Next) -> laravel::http::Response {
    context::add_hidden(REQUEST_URI, request.uri().to_string());
    next.run(request).await
}

pub(crate) fn request_uri() -> laravel::Result<String> {
    if Context::current().is_some_and(|context| context.is_request())
        && let Some(uri) = context::get_hidden(REQUEST_URI)
    {
        return Ok(uri);
    }
    Err(laravel::abort_with(
        500,
        "Register DataTablesServiceProvider to use DataTable services",
    ))
}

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
            if request.expects_data() {
                let disposition = if request.csv {
                    html.csv_filename().map(csv_attachment).transpose()?
                } else {
                    None
                };
                request.columns = html.into_columns();
                let mut response = service.table().respond(request).await?;
                if let Some(disposition) = disposition
                    && response.status().is_success()
                    && response
                        .headers()
                        .get(header::CONTENT_TYPE)
                        .and_then(|value| value.to_str().ok())
                        .is_some_and(|value| value.starts_with("text/csv"))
                {
                    response
                        .headers_mut()
                        .insert(header::CONTENT_DISPOSITION, disposition);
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
