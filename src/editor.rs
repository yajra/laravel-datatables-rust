//! Server-side protocol for DataTables Editor mutations.

use std::{collections::BTreeMap, fmt, future::Future, str::FromStr};

use laravel::{
    axum::{
        Form, Json,
        body::{Body, to_bytes},
        extract::{FromRequest, Request},
        response::{IntoResponse, Response},
    },
    db,
    model::{__delete, __query, Assignments, Column, Fill, Model, UpdateBuilder},
    validation::{Rules, ValidationError},
};
use serde::Serialize;

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_ROWS: usize = 100;

pub type EditorFields = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Create,
    Edit,
    Remove,
}

/// A form submission extracted directly by Laravel from an Editor POST request.
pub struct EditorRequest {
    action: Action,
    rows: BTreeMap<String, EditorFields>,
}

impl<S: Send + Sync> FromRequest<S> for EditorRequest {
    type Rejection = EditorError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let (parts, body) = request.into_parts();
        let body = to_bytes(body, MAX_BODY_BYTES).await.map_err(|_| {
            EditorError::message("Editor submission exceeds the body limit or could not be read")
        })?;
        let Form(pairs) = Form::<Vec<(String, String)>>::from_request(
            Request::from_parts(parts, Body::from(body)),
            state,
        )
        .await
        .map_err(|_| EditorError::message("Expected an Editor form submission"))?;
        Self::parse(pairs)
    }
}

impl EditorRequest {
    fn parse(pairs: Vec<(String, String)>) -> Result<Self, EditorError> {
        let mut action = None;
        let mut rows = BTreeMap::<String, EditorFields>::new();
        for (key, value) in pairs {
            if key == "action" {
                let parsed = match value.as_str() {
                    "create" => Action::Create,
                    "edit" => Action::Edit,
                    "remove" => Action::Remove,
                    _ => return Err(EditorError::message("Unsupported Editor action")),
                };
                if action.replace(parsed).is_some() {
                    return Err(EditorError::message("Expected one Editor action"));
                }
            } else if let Some(key) = key.strip_prefix("data[") {
                let (id, field) = key
                    .strip_suffix(']')
                    .and_then(|key| key.split_once("]["))
                    .filter(|(id, field)| {
                        !id.is_empty()
                            && id.len() <= 128
                            && !id.contains(['[', ']'])
                            && !field.is_empty()
                            && !field.contains(['[', ']'])
                    })
                    .ok_or_else(|| EditorError::message("Invalid Editor row or field"))?;
                if rows
                    .entry(id.to_owned())
                    .or_default()
                    .insert(field.to_owned(), value)
                    .is_some()
                {
                    return Err(EditorError::message("Duplicate Editor field"));
                }
                if rows.len() > MAX_ROWS {
                    return Err(EditorError::message("Too many Editor rows"));
                }
            }
        }
        let action = action.ok_or_else(|| EditorError::message("Missing Editor action"))?;
        if rows.is_empty() {
            return Err(EditorError::message("No Editor rows were submitted"));
        }
        if action == Action::Create && rows.keys().any(|key| key.parse::<usize>().is_err()) {
            return Err(EditorError::message("Invalid Editor create row index"));
        }
        Ok(Self { action, rows })
    }
}

/// A validation or business error that can be shown in the Editor form.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorError {
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    field_errors: Vec<FieldError>,
}

#[derive(Clone, Debug, Serialize)]
struct FieldError {
    name: String,
    status: String,
}

impl EditorError {
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            error: Some(message.into()),
            field_errors: Vec::new(),
        }
    }

    pub fn field(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error: None,
            field_errors: vec![FieldError {
                name: name.into(),
                status: message.into(),
            }],
        }
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.error.as_deref().unwrap_or("Editor validation failed"))
    }
}

impl std::error::Error for EditorError {}

impl IntoResponse for EditorError {
    fn into_response(self) -> Response {
        Json(self).into_response()
    }
}

#[derive(Serialize)]
struct EditorResponse<T> {
    data: Vec<T>,
}

type AssignColumn<M> = dyn Fn(&mut Assignments<M>, &str) -> Result<(), EditorError> + Send + Sync;

/// A model column that may be written from an Editor form.
pub struct EditorColumn<M: Model> {
    name: &'static str,
    assign: Box<AssignColumn<M>>,
}

impl<M: Model> EditorColumn<M> {
    pub fn new<T>(column: Column<M, T>) -> Self
    where
        T: FromStr + db::IntoExpr + Clone + Send + Sync + 'static,
    {
        Self {
            name: column.name(),
            assign: Box::new(move |values, value| {
                let value = value
                    .parse::<T>()
                    .map_err(|_| EditorError::field(column.name(), "Invalid value"))?;
                values.__set::<Column<M, T>, T>(column, value);
                Ok(())
            }),
        }
    }
}

struct EditorValues<M: Model>(Assignments<M>);

impl<M: Model> Fill<M> for EditorValues<M> {
    fn __fill(self, values: &mut Assignments<M>) {
        *values = self.0;
    }
}

/// Configure a model-backed Editor. The package writes and validates each batch.
pub trait Editor {
    type Model: Model<Key: FromStr> + Serialize;

    fn columns() -> impl IntoIterator<Item = EditorColumn<Self::Model>>;

    fn query() -> db::Builder<Self::Model> {
        __query::<Self::Model>()
    }

    fn authorize() -> laravel::Result<()> {
        Ok(())
    }

    fn create_rules() -> Rules {
        Rules::new()
    }

    fn edit_rules(_model: &Self::Model) -> Rules {
        Rules::new()
    }

    fn remove_rules(_model: &Self::Model) -> Rules {
        Rules::new()
    }

    fn process(request: EditorRequest) -> impl Future<Output = laravel::Result<Response>> + Send {
        async move {
            Self::authorize()?;
            let connection = match Self::Model::META.connection {
                Some(name) => db::connection(name)?,
                None => db::default_connection()?,
            };
            let columns: Vec<_> = Self::columns().into_iter().collect();
            let result = connection
                .transaction(async |_| {
                    let mut data = Vec::new();
                    for (id, mut fields) in request.rows {
                        for value in fields.values_mut() {
                            *value = value.trim().to_owned();
                        }
                        if request.action == Action::Create {
                            let values = writable_values(&columns, &fields)?;
                            validate(Self::create_rules(), &fields).await?;
                            let builder: laravel::model::CreateBuilder<Self::Model> =
                                Self::query().create().into();
                            let model = builder.fill(values).await?;
                            let key = Self::Model::META.key.get(&model).clone();
                            data.push(
                                Self::query()
                                    .filter(
                                        db::col(Self::Model::META.key.name())
                                            .eq(db::IntoExpr::into_expr(key)),
                                    )
                                    .first()
                                    .await?
                                    .ok_or_else(unavailable)?,
                            );
                            continue;
                        }

                        let key = id
                            .parse::<<Self::Model as Model>::Key>()
                            .map_err(|_| EditorError::message("Invalid row ID"))?;
                        if key.to_string() != id {
                            return Err(EditorError::message("Invalid row ID").into());
                        }
                        let mut model = Self::query()
                            .lock_for_update()
                            .filter(
                                db::col(Self::Model::META.key.name())
                                    .eq(db::IntoExpr::into_expr(key.clone())),
                            )
                            .first()
                            .await?
                            .ok_or_else(unavailable)?;
                        if request.action == Action::Remove {
                            validate(Self::remove_rules(&model), &fields).await?;
                            __delete(model).await?;
                        } else {
                            let values = writable_values(&columns, &fields)?;
                            validate(Self::edit_rules(&model), &fields).await?;
                            UpdateBuilder::new(&mut model).fill(values).await?;
                            data.push(
                                Self::query()
                                    .filter(
                                        db::col(Self::Model::META.key.name())
                                            .eq(db::IntoExpr::into_expr(key)),
                                    )
                                    .first()
                                    .await?
                                    .ok_or_else(unavailable)?,
                            );
                        }
                    }
                    Ok(EditorResponse { data })
                })
                .await;

            match result {
                Ok(response) => Ok(Json(response).into_response()),
                Err(error) => {
                    if let Some(error) = error.downcast_ref::<EditorError>() {
                        return Ok(error.clone().into_response());
                    }
                    Err(error)
                }
            }
        }
    }
}

fn unavailable() -> EditorError {
    EditorError::message("This row is unavailable")
}

fn writable_values<M: Model>(
    columns: &[EditorColumn<M>],
    fields: &EditorFields,
) -> Result<EditorValues<M>, EditorError> {
    let mut values = Assignments::default();
    for (name, value) in fields {
        let column = columns
            .iter()
            .find(|column| column.name == name && column.name != M::META.key.name())
            .ok_or_else(|| EditorError::message("This field cannot be edited"))?;
        (column.assign)(&mut values, value)?;
    }
    Ok(EditorValues(values))
}

async fn validate(rules: Rules, fields: &EditorFields) -> laravel::Result<()> {
    let input = fields
        .iter()
        .map(|(name, value)| (name.clone(), value.clone().into()))
        .collect();
    match rules.validate(&input).await {
        Ok(()) => Ok(()),
        Err(ValidationError::Failed(error)) => Err(error),
        Err(ValidationError::Invalid(errors)) => Err(EditorError {
            error: None,
            field_errors: errors
                .errors()
                .iter()
                .filter_map(|(name, messages)| {
                    Some(FieldError {
                        name: name.clone(),
                        status: messages.first()?.clone(),
                    })
                })
                .collect(),
        }
        .into()),
    }
}
