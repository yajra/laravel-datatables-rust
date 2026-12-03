use laravel::{Application, foundation::ApplicationBuilder};

use super::{html_script, index, options, users, users_collection, users_query};

pub(super) fn configure() -> ApplicationBuilder {
    Application::configure().with_routing(|routing, _| {
        routing.api_prefix("").api(|routes| {
            routes.get("/", index);
            routes.get("/users/options", options);
            routes.get("/assets/datatables-rust.js", html_script);
            routes.get("/users/data", users);
            routes.get("/users/query", users_query);
            routes.get("/users/collection", users_collection);
        });
    })
}
