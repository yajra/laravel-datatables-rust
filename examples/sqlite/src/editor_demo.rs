use laravel::{
    axum::{Json, response::Response},
    model::model,
    storage,
    validation::{Field, Rule, RuleError, Rules, ValidationRule},
    view::ViewData,
};
use laravel_datatables::{
    Column, DataTable, DataTables, Table, TableSource,
    editor::{Editor, EditorActions, EditorColumn},
    html::{Button, Direction, HtmlBuilder},
};

#[model]
pub struct EditorUser {
    pub id: i64,
    pub name: String,
    pub team: String,
    #[default]
    pub attachment: String,
    pub deleted_at: Option<String>,
}

#[derive(Default)]
struct EditorUsersTable {
    trash: bool,
}

impl DataTable for EditorUsersTable {
    fn from_request(request: &DataTables) -> laravel::Result<Self> {
        Ok(Self {
            trash: request.parameter("trash") == Some("1"),
        })
    }

    fn html(&self) -> HtmlBuilder {
        HtmlBuilder::new("users")
            .ajax(if self.trash {
                "/editor?trash=1"
            } else {
                "/editor"
            })
            .buttons(if self.trash {
                vec![Button::restore(), Button::force_delete()]
            } else {
                vec![Button::duplicate()]
            })
            .columns([
                Column::new("id").title("ID"),
                Column::new("name").render_text(),
                Column::new("team").render_text(),
                Column::new("attachment").searchable(false).orderable(false),
            ])
            .order_by(0, Direction::Asc)
            .page_length(10)
    }

    fn view_data(&self) -> ViewData {
        let mut data = ViewData::new();
        data.insert("trash", self.trash);
        let app = &laravel::config().app;
        data.insert(
            "editor_assets",
            app.public_path("editor/dataTables.editor.js").is_file()
                && app.public_path("editor/editor.dataTables.css").is_file(),
        );
        data
    }

    fn table(&self) -> impl TableSource {
        Table::eloquent(if self.trash {
            UsersEditor::query().filter(EditorUser::deleted_at.is_not_null())
        } else {
            UsersEditor::active_query()
        })
    }
}

pub(super) async fn show() -> laravel::Result<Response> {
    require_demo()?;
    EditorUsersTable::render("editor").await
}

pub(super) struct UsersEditor;

impl UsersEditor {
    async fn count_users() -> laravel::Result<Json<u64>> {
        Ok(Json(Self::active_query().count().await?))
    }
}

impl Editor for UsersEditor {
    type Model = EditorUser;
    const DELETED_AT: Option<&'static str> = Some("deleted_at");

    fn upload_rules(field: &str) -> Option<Vec<Rule>> {
        (field == "attachment").then(|| {
            vec![
                Rule::mimes(["png", "jpg", "jpeg", "pdf"]),
                Rule::max_kilobytes(2048),
            ]
        })
    }

    fn columns() -> impl IntoIterator<Item = EditorColumn<EditorUser>> {
        [
            EditorColumn::new(EditorUser::name),
            EditorColumn::new(EditorUser::team),
            EditorColumn::new(EditorUser::attachment),
        ]
    }

    fn authorize() -> laravel::Result<()> {
        require_demo()
    }

    fn custom_actions() -> EditorActions {
        EditorActions::new().action("countUsers", Self::count_users)
    }

    fn create_rules() -> Rules {
        let required = || Rule::required().message("Enter between 1 and 100 characters");
        let max = || Rule::max_length(100).message("Enter between 1 and 100 characters");
        Rules::new()
            .field("name", [required(), max()])
            .field("team", [required(), max()])
            .field("attachment", [Rule::custom(StoredAttachment)])
    }

    fn edit_rules(_user: &EditorUser) -> Rules {
        Self::create_rules().sometimes("name").sometimes("team")
    }
}

struct StoredAttachment;

impl ValidationRule for StoredAttachment {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let id = field
            .value
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        if id.is_empty() {
            return Ok(());
        }
        let filename = id
            .strip_prefix(UsersEditor::UPLOAD_DIRECTORY)
            .and_then(|path| path.strip_prefix('/'));
        let valid_name = matches!(filename.and_then(|name| name.rsplit_once('.')),
            Some((stem, "png" | "jpg" | "jpeg" | "pdf")) if !stem.is_empty() && stem.bytes().all(|c| c.is_ascii_alphanumeric()));
        if valid_name && storage::disk(UsersEditor::UPLOAD_DISK)?.exists(id).await? {
            return Ok(());
        }
        Err(field.reject("Choose an uploaded attachment."))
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
