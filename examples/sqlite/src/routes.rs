use laravel::{Application, foundation::ApplicationBuilder};
use laravel_datatables::{DataTablesServiceProvider, editor::Editor};

use super::{buttons_demo, editor_demo, index, options, users_table};

pub(super) fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(DataTablesServiceProvider);
            providers.add(debugbar::DebugbarServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|routes| {
                routes.get("/editor", editor_demo::show);
                routes.post("/editor", editor_demo::UsersEditor::process);
            });
            routing.api_prefix("").api(|routes| {
                routes.get("/", index);
                routes.get("/buttons", buttons_demo::show);
                routes.get("/users/options", options);
                routes.get("/users/data", users_table::users);
                routes.get("/users/query", users_table::users_query);
                routes.get("/users/collection", users_table::users_collection);
            });
        })
}
