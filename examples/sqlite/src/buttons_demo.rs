use laravel::axum::response::Response;
use laravel_datatables::{
    Column, DataTable, Table, TableSource,
    html::{Button, Direction, HtmlBuilder},
};

use super::users_table::User;

pub(super) async fn show() -> laravel::Result<Response> {
    UsersDataTable::render("buttons").await
}

#[derive(Default)]
struct UsersDataTable;

impl DataTable for UsersDataTable {
    fn html(&self) -> HtmlBuilder {
        HtmlBuilder::new("users")
            .label("Users")
            .class("display striped")
            .ajax("/buttons")
            .columns([
                Column::new("id").name("users.id").title("ID"),
                Column::new("name")
                    .name("users.name")
                    .orderable(false)
                    .render_text(),
            ])
            .order_by(0, Direction::Asc)
            .page_length(25)
            .paging_type("simple_numbers")
            .buttons([Button::reload(), Button::reset(), Button::csv("users.csv")])
    }

    fn table(&self) -> impl TableSource {
        Table::eloquent(User::query())
    }
}
