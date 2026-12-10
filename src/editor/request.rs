use std::collections::BTreeMap;

use super::{EditorError, EditorFields};
use laravel::axum::{
    Form, Json,
    body::{Body, to_bytes},
    extract::{FromRequest, Request, rejection::FormRejection},
};
use serde::Deserialize;

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_ROWS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowAction {
    Create,
    Edit,
    Remove,
    Restore,
    ForceDelete,
}

pub(super) type EditorRows = BTreeMap<String, EditorFields>;

/// An Editor POST, extracted by Laravel before dispatch.
pub struct EditorRequest(pub(super) Submission);

pub(super) enum Submission {
    Rows(RowAction, EditorRows),
    Read(Vec<String>),
    Upload(Request),
    Custom(String, Request),
}

#[derive(Deserialize)]
struct ActionName {
    action: String,
}

#[derive(Deserialize)]
struct ReadInput {
    #[serde(default)]
    ids: Vec<WireValue>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireValue {
    Text(String),
    Signed(i64),
    Unsigned(u64),
    Decimal(f64),
    Bool(bool),
    Null(()),
}

impl WireValue {
    fn text(self) -> String {
        match self {
            Self::Text(value) => value,
            Self::Signed(value) => value.to_string(),
            Self::Unsigned(value) => value.to_string(),
            Self::Decimal(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
            Self::Null(()) => String::new(),
        }
    }
}

#[derive(Deserialize)]
struct RowsInput {
    data: WireRows,
}

type WireFields = BTreeMap<String, WireValue>;

#[derive(Deserialize)]
#[serde(untagged)]
enum WireRows {
    Indexed(Vec<WireFields>),
    ById(BTreeMap<String, WireFields>),
}

impl WireRows {
    fn into_rows(self) -> EditorRows {
        let rows = match self {
            Self::Indexed(rows) => rows
                .into_iter()
                .enumerate()
                .map(|(i, row)| (i.to_string(), row))
                .collect(),
            Self::ById(rows) => rows,
        };
        rows.into_iter()
            .map(|(id, fields)| {
                let fields = fields
                    .into_iter()
                    .map(|(name, value)| (name, value.text()))
                    .collect();
                (id, fields)
            })
            .collect()
    }
}

impl<S: Send + Sync> FromRequest<S> for EditorRequest {
    type Rejection = EditorError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if request
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("multipart/form-data"))
        {
            return Ok(Self(Submission::Upload(request)));
        }
        let (parts, body) = request.into_parts();
        let body = to_bytes(body, MAX_BODY_BYTES).await.map_err(|_| {
            EditorError::message("Editor submission exceeds the body limit or could not be read")
        })?;
        let request = || Request::from_parts(parts.clone(), Body::from(body.clone()));
        let (name, pairs) =
            match Form::<Vec<(String, String)>>::from_request(request(), state).await {
                Ok(Form(pairs)) => {
                    let mut names = pairs.iter().filter(|(key, _)| key == "action");
                    let (_, name) = names
                        .next()
                        .ok_or_else(|| EditorError::message("Missing Editor action"))?;
                    if names.next().is_some() {
                        return Err(EditorError::message("Expected one Editor action"));
                    }
                    (name.clone(), Some(pairs))
                }
                Err(FormRejection::InvalidFormContentType(_)) => {
                    let Json(command) = Json::<ActionName>::from_request(request(), state)
                        .await
                        .map_err(|_| {
                            EditorError::message(
                                "Expected an Editor form or JSON object with an action",
                            )
                        })?;
                    (command.action, None)
                }
                Err(_) => return Err(EditorError::message("Expected an Editor form submission")),
            };
        let action = match name.as_str() {
            "create" => RowAction::Create,
            "edit" => RowAction::Edit,
            "remove" => RowAction::Remove,
            "restore" => RowAction::Restore,
            "forceDelete" => RowAction::ForceDelete,
            "upload" => return Ok(Self(Submission::Upload(request()))),
            "read" => {
                let ids: Vec<String> = if let Some(pairs) = pairs {
                    pairs
                        .into_iter()
                        .filter(|(key, _)| {
                            key == "ids[]"
                                || key
                                    .strip_prefix("ids[")
                                    .and_then(|k| k.strip_suffix(']'))
                                    .is_some_and(|i| i.parse::<usize>().is_ok())
                        })
                        .map(|(_, id)| id)
                        .collect()
                } else {
                    Json::<ReadInput>::from_bytes(&body)
                        .map_err(|_| EditorError::message("Invalid Editor IDs"))?
                        .0
                        .ids
                        .into_iter()
                        .map(WireValue::text)
                        .collect()
                };
                if ids.len() > MAX_ROWS {
                    return Err(EditorError::message("Too many Editor rows"));
                }
                return Ok(Self(Submission::Read(ids)));
            }
            _ => {
                return Ok(Self(Submission::Custom(
                    name,
                    Request::from_parts(parts, Body::from(body)),
                )));
            }
        };
        let rows = match pairs {
            Some(pairs) => parse_rows(pairs)?,
            None => {
                let Json(input) = Json::<RowsInput>::from_bytes(&body)
                    .map_err(|_| EditorError::message("Invalid Editor rows"))?;
                input.data.into_rows()
            }
        };
        if rows.is_empty() {
            return Err(EditorError::message("No Editor rows were submitted"));
        }
        if rows.len() > MAX_ROWS {
            return Err(EditorError::message("Too many Editor rows"));
        }
        if rows.iter().any(|(id, fields)| {
            id.is_empty()
                || id.len() > 128
                || id.contains(['[', ']'])
                || fields
                    .keys()
                    .any(|field| field.is_empty() || field.contains(['[', ']']))
        }) {
            return Err(EditorError::message("Invalid Editor row or field"));
        }
        Ok(Self(Submission::Rows(action, rows)))
    }
}

fn parse_rows(pairs: Vec<(String, String)>) -> Result<EditorRows, EditorError> {
    let mut rows = EditorRows::new();
    for (key, value) in pairs {
        if let Some(key) = key.strip_prefix("data[") {
            let (id, field) = key
                .strip_suffix(']')
                .and_then(|key| key.split_once("]["))
                .ok_or_else(|| EditorError::message("Invalid Editor row or field"))?;
            if rows
                .entry(id.to_owned())
                .or_default()
                .insert(field.to_owned(), value)
                .is_some()
            {
                return Err(EditorError::message("Duplicate Editor field"));
            }
        }
    }
    Ok(rows)
}
