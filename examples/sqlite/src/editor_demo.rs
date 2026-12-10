use laravel::{
    axum::response::Response,
    model::model,
    validation::{Rule, Rules},
    view::ViewData,
};
use laravel_datatables::{
    Column, DataTable, Table, TableSource,
    editor::{Editor, EditorColumn},
    html::{Direction, HtmlBuilder},
};

#[model]
pub struct EditorUser {
    pub id: i64,
    pub name: String,
    pub team: String,
}

#[derive(Default)]
struct EditorUsersTable;

impl DataTable for EditorUsersTable {
    fn html(&self) -> HtmlBuilder {
        HtmlBuilder::new("users")
            .ajax("/editor")
            .columns([
                Column::new("id").title("ID"),
                Column::new("name").render_text(),
                Column::new("team").render_text(),
            ])
            .order_by(0, Direction::Asc)
            .page_length(10)
    }

    fn view_data(&self) -> ViewData {
        let mut data = ViewData::new();
        let app = &laravel::config().app;
        data.insert(
            "editor_assets",
            app.public_path("editor/dataTables.editor.js").is_file()
                && app.public_path("editor/editor.dataTables.css").is_file(),
        );
        data
    }

    fn table(&self) -> impl TableSource {
        Table::eloquent(UsersEditor::query())
    }
}

pub(super) async fn show() -> laravel::Result<Response> {
    require_demo()?;
    EditorUsersTable::render("editor").await
}

pub(super) struct UsersEditor;

impl Editor for UsersEditor {
    type Model = EditorUser;

    fn columns() -> impl IntoIterator<Item = EditorColumn<EditorUser>> {
        [
            EditorColumn::new(EditorUser::name),
            EditorColumn::new(EditorUser::team),
        ]
    }

    fn authorize() -> laravel::Result<()> {
        require_demo()
    }

    fn create_rules() -> Rules {
        let required = || Rule::required().message("Enter between 1 and 100 characters");
        let max = || Rule::max_length(100).message("Enter between 1 and 100 characters");
        Rules::new()
            .field("name", [required(), max()])
            .field("team", [required(), max()])
    }

    fn edit_rules(_user: &EditorUser) -> Rules {
        Self::create_rules().sometimes("name").sometimes("team")
    }
}

fn require_demo() -> laravel::Result<()> {
    let env = &laravel::config().app.env;
    if env.is_local() || env.as_str() == "testing" {
        Ok(())
    } else {
        Err(laravel::abort(404))
    }
}
