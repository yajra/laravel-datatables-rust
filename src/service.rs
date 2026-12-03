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

/// Make the current request available to a table service on this route.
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
        "DataTable service requires datatable_request middleware",
    ))
}

/// A request-scoped service that owns the HTML, query, and table configuration.
pub trait DataTable: Default + Send {
    type Query: Send;
    /// Construct the service. Override this when the application needs request parameters.
    fn from_request(_request: &DataTables) -> laravel::Result<Self> {
        Ok(Self::default())
    }

    fn html(&self) -> HtmlBuilder;

    fn view_data(&self) -> ViewData {
        ViewData::new()
    }

    /// Get the application-defined source for this request.
    fn query(&self) -> impl Future<Output = laravel::Result<Self::Query>> + Send;

    /// Select the table engine. The package supplies its request and columns.
    fn table(self, query: Self::Query) -> impl TableSource;

    /// The download filename stem. CSV exports append `.csv`.
    fn filename(&self) -> &str {
        "export"
    }

    /// Render the view for a page visit, or return the table's JSON or export response.
    fn render(view_path: &str) -> impl Future<Output = laravel::Result<Response>> + Send {
        async move {
            let mut request = DataTables::current()?;
            let service = Self::from_request(&request)?;
            let html = service.html();
            if request.expects_data() {
                let disposition = request
                    .csv
                    .then(|| csv_attachment(service.filename()))
                    .transpose()?;
                request.columns = html.into_columns();
                let query = service.query().await?;
                let mut response = service.table(query).respond(request).await?;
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
        "attachment; filename=\"{filename}.csv\""
    ))?)
}
