//! Register package configuration, request middleware, and browser assets.
use laravel::{
    context::{self, Context},
    http::{Next, Request, middleware},
};

/// Registers the bundled JavaScript and captures the current request for table services.
pub struct DataTablesServiceProvider;

impl laravel::foundation::ServiceProvider for DataTablesServiceProvider {
    fn config(&self, config: &mut laravel::config::Config, env: &laravel::config::Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut laravel::container::Registrar) {
        #[cfg(any(feature = "html", feature = "buttons", feature = "editor"))]
        app.routing()
            .assets("datatables", laravel::embed!("public"));
        app.middleware().append(datatable_request);
    }
}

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
