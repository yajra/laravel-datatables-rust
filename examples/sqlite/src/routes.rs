use laravel::{Application, foundation::ApplicationBuilder};
use laravel_datatables::datatable_request;

use super::{buttons_demo, html_script, index, options, users_table};

pub(super) fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(debugbar::DebugbarServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api_prefix("").api(|routes| {
                routes.get("/", index);
                routes
                    .get("/buttons", buttons_demo::show)
                    .middleware(datatable_request);
                routes.get("/users/options", options);
                routes.get("/assets/datatables-rust.js", html_script);
                routes.get("/users/data", users_table::users);
                routes.get("/users/query", users_table::users_query);
                routes.get("/users/collection", users_table::users_collection);
            });
        })
}
