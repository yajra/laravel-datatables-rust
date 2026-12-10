use std::collections::BTreeMap;

use laravel::{
    axum::{
        Json,
        extract::{FromRequest, Request},
        response::{IntoResponse, Response},
    },
    http::{Request as LaravelRequest, UploadedFile},
    storage,
    validation::{Rule, Rules, Validate, ValidatesRequest, ValidationError},
};
use serde::{Deserialize, Serialize};

use super::{Editor, EditorError};

#[derive(Deserialize, Validate)]
struct UploadCommand {
    action: String,
    #[serde(rename = "uploadField")]
    upload_field: Option<String>,
}

#[derive(Deserialize, Validate)]
struct Upload {
    upload: UploadedFile,
}

#[derive(Clone)]
struct FileRules(Vec<Rule>);

impl ValidatesRequest for Upload {
    async fn authorize(_: &LaravelRequest) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn rules(&self, request: &LaravelRequest, rules: Rules) -> laravel::Result<Rules> {
        let rules_for_file = request
            .extension::<FileRules>()
            .expect("Editor supplies upload rules");
        Ok(rules.field("upload", rules_for_file.0.clone()))
    }
}

#[derive(Serialize)]
struct StoredFile<'a> {
    filename: &'a str,
    original_name: &'a str,
    size: u64,
    directory: &'static str,
    disk: &'static str,
    url: String,
}

#[derive(Serialize)]
struct UploadResponse<'a> {
    action: &'static str,
    data: [(); 0],
    files: BTreeMap<&'static str, BTreeMap<&'a str, StoredFile<'a>>>,
    upload: BTreeMap<&'static str, &'a str>,
}

fn invalid_upload(field: &str, message: &str) -> Response {
    #[derive(Serialize)]
    struct Rejection {
        action: &'static str,
        data: [(); 0],
        #[serde(flatten)]
        error: EditorError,
    }
    Json(Rejection {
        action: "upload",
        data: [],
        error: EditorError::field(field, message),
    })
    .into_response()
}

pub(super) async fn handle<E: Editor + ?Sized>(request: Request) -> laravel::Result<Response> {
    let mut request = LaravelRequest::from_request(request, &()).await?;
    let command: UploadCommand = request.parse()?;
    if command.action != "upload" {
        return Ok(EditorError::message("Expected an Editor upload").into_response());
    }
    let field = command
        .upload_field
        .as_deref()
        .filter(|v| !v.is_empty())
        .unwrap_or("file");
    let Some(rules) = E::upload_rules(field) else {
        return Ok(invalid_upload(field, "Uploads are disabled for this field"));
    };
    request.extensions_mut().insert(FileRules(rules));
    let file = match request.validate::<Upload>().await {
        Ok(input) => input.upload,
        Err(ValidationError::Invalid(errors)) => {
            let message = errors
                .errors()
                .values()
                .flatten()
                .next()
                .map(String::as_str)
                .unwrap_or("Invalid upload");
            return Ok(invalid_upload(field, message));
        }
        Err(ValidationError::Failed(error)) => return Err(error),
    };
    let disk = storage::disk(E::UPLOAD_DISK)?;
    let id = file.store(E::UPLOAD_DIRECTORY).disk(E::UPLOAD_DISK).await?;
    let url = match disk.url(&id).await {
        Ok(url) => url,
        Err(error) => {
            disk.delete(&id).await?;
            return Err(error);
        }
    };
    let metadata = StoredFile {
        filename: &id,
        original_name: file.client_name(),
        size: file.size(),
        directory: E::UPLOAD_DIRECTORY,
        disk: E::UPLOAD_DISK,
        url,
    };
    Ok(Json(UploadResponse {
        action: "upload",
        data: [],
        files: BTreeMap::from([("files", BTreeMap::from([(id.as_str(), metadata)]))]),
        upload: BTreeMap::from([("id", id.as_str())]),
    })
    .into_response())
}
