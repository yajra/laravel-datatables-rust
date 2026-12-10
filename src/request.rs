//! Convert DataTables' nested form and JSON input to the same parameters as a GET draw.
use std::collections::{BTreeMap, HashMap};

use laravel::{axum::extract::Query, http::Request, view::ViewData};
use serde::Serialize;

use crate::DataTables;

impl DataTables {
    /// Read query parameters and the loaded form or JSON body of a Laravel request.
    /// Body fields take precedence. This also works with query-only GET requests.
    pub async fn from_http(request: &mut Request) -> laravel::Result<Self> {
        request.load_input().await?;
        let Query(query) = Query::<HashMap<String, String>>::try_from_uri(request.uri())
            .map_err(|e| laravel::abort_with(400, e.to_string()))?;
        let data = nested_input(&query);
        let mut input = data
            .get("input")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        input.extend(request.parse::<BTreeMap<String, _>>()?);
        Self::from_input(input)
    }

    /// Construct a request from serializable nested DataTables input, including arrays.
    pub fn from_input(input: impl Serialize) -> laravel::Result<Self> {
        let mut data = ViewData::new();
        data.insert("input", input);
        let object = data
            .get("input")
            .and_then(|v| v.as_object())
            .ok_or_else(|| laravel::abort_with(400, "Expected a DataTables request object"))?;
        let mut stack: Vec<_> = object.iter().map(|(key, v)| (key.clone(), v)).collect();
        let mut parameters = HashMap::new();
        while let Some((key, value)) = stack.pop() {
            if let Some(map) = value.as_object() {
                stack.extend(map.iter().map(|(k, v)| (format!("{key}[{k}]"), v)));
            } else if let Some(list) = value.as_array() {
                if key.ends_with("[value]") {
                    parameters.insert(
                        key,
                        list.iter()
                            .map(|item| {
                                item.as_str()
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| item.to_string())
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                } else {
                    stack.extend(
                        list.iter()
                            .enumerate()
                            .map(|(i, v)| (format!("{key}[{i}]"), v)),
                    );
                }
            } else if !value.is_null() {
                parameters.insert(
                    key,
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
        }
        let mut request = Self::from_parameters(parameters)
            .map_err(|message| laravel::abort_with(400, message))?;
        if laravel::context::Context::current().is_some() && laravel::config().app.debug {
            let mut original = ViewData::new();
            for (key, value) in object {
                original.insert(key, value);
            }
            request.original_input = Some(original);
        }
        Ok(request)
    }

    pub(crate) fn input(&self) -> ViewData {
        if let Some(input) = &self.original_input {
            return input.clone();
        }
        let root = nested_input(&self.parameters);
        let mut result = ViewData::new();
        if let Some(object) = root.get("input").and_then(|v| v.as_object()) {
            for (key, value) in object {
                result.insert(key, value);
            }
        }
        result
    }
}

fn nested_input(parameters: &HashMap<String, String>) -> ViewData {
    let mut data = ViewData::new();
    data.insert("input", BTreeMap::<String, String>::new());
    let mut root = data.get("input").cloned().expect("empty map serializes");
    for (name, value) in parameters {
        let mut node = &mut root;
        for part in name.split('[') {
            if !node.is_object() {
                *node = std::iter::empty::<(String, String)>().collect();
            }
            node = &mut node[part.trim_end_matches(']')];
        }
        *node = value.as_str().into();
    }
    data.insert("input", root);
    data
}
