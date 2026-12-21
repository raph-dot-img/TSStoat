//! Checks every request and every answer against the frozen OpenAPI specification.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use jsonschema::Validator;
use serde_json::{Map, Value, json};

const OPENAPI: &str = include_str!("../../../docs/vendor/stoat/openapi.json");

pub(crate) static SPEC: LazyLock<Spec> = LazyLock::new(Spec::load);

struct Operation {
    /// `METHOD /template`, as in the specification.
    name: String,
    method: String,
    segments: Vec<String>,
    query: HashMap<String, Value>,
    request: Option<Value>,
    /// Status and schema of the success answer.
    status: u16,
    response: Option<Value>,
}

pub(crate) struct Spec {
    operations: Vec<Operation>,
    schemas: Value,
    validators: Mutex<HashMap<String, Arc<Validator>>>,
}

/// A call that matches an operation of the specification.
pub(crate) struct Matched {
    pub(crate) name: &'static str,
    pub(crate) params: Vec<String>,
    pub(crate) status: u16,
}

/// Rewrites the OpenAPI 3.0 dialect into plain JSON Schema: `nullable`, tuples written as a list
/// of `items`, and names with a space in a reference.
fn plain(value: &Value) -> Value {
    match value {
        Value::Array(values) => values.iter().map(plain).collect(),
        Value::Object(object) => {
            let mut result = Map::new();
            for (key, value) in object {
                let (key, value) = match (key.as_str(), value) {
                    ("nullable", _) => continue,
                    ("$ref", Value::String(path)) => {
                        (key.as_str(), path.replace(' ', "%20").into())
                    }
                    ("items", Value::Array(_)) => ("prefixItems", plain(value)),
                    (key, value) => (key, plain(value)),
                };
                result.insert(key.to_owned(), value);
            }
            if object.get("nullable") == Some(&Value::Bool(true)) {
                result =
                    Map::from_iter([("anyOf".to_owned(), json!([result, { "type": "null" }]))]);
            }
            Value::Object(result)
        }
        other => other.clone(),
    }
}

fn json_schema(content: Option<&Value>) -> Option<Value> {
    content?
        .get("content")?
        .get("application/json")?
        .get("schema")
        .map(plain)
}

impl Spec {
    fn load() -> Self {
        let document: Value = serde_json::from_str(OPENAPI).unwrap_or_default();
        let mut operations = Vec::new();
        for (path, methods) in document["paths"].as_object().into_iter().flatten() {
            for (method, operation) in methods.as_object().into_iter().flatten() {
                let method = method.to_uppercase();
                let success = operation["responses"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .find(|(code, _)| *code != "default");
                operations.push(Operation {
                    name: format!("{method} {path}"),
                    method,
                    segments: path.split('/').skip(1).map(str::to_owned).collect(),
                    query: operation["parameters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|parameter| parameter["in"] == "query")
                        .filter_map(|parameter| {
                            Some((
                                parameter["name"].as_str()?.to_owned(),
                                plain(&parameter["schema"]),
                            ))
                        })
                        .collect(),
                    request: json_schema(operation.get("requestBody")),
                    status: success
                        .as_ref()
                        .and_then(|(code, _)| code.parse().ok())
                        .unwrap_or(200),
                    response: json_schema(success.map(|(_, answer)| answer)),
                });
            }
        }
        let mut schemas = plain(&document["components"]);
        // The generator of the specification loses the type of this field: the server sends
        // channel objects in the second form (`models/src/v0/servers.rs`).
        schemas["schemas"]["FetchServerResponse"]["anyOf"][1]["properties"]["channels"]["items"] =
            json!({ "$ref": "#/components/schemas/Channel" });
        Self {
            operations,
            schemas,
            validators: Mutex::default(),
        }
    }

    fn operation(&self, name: &str) -> Option<&Operation> {
        self.operations
            .iter()
            .find(|operation| operation.name == name)
    }

    /// Finds the operation of a call. A fixed segment wins over a parameter.
    pub(crate) fn find(&'static self, method: &str, path: &[String]) -> Option<Matched> {
        let is_param = |segment: &str| segment.starts_with('{');
        let operation = self
            .operations
            .iter()
            .filter(|operation| {
                operation.method == method
                    && operation.segments.len() == path.len()
                    && operation
                        .segments
                        .iter()
                        .zip(path)
                        .all(|(segment, part)| is_param(segment) || segment == part)
            })
            .min_by_key(|operation| {
                operation
                    .segments
                    .iter()
                    .filter(|segment| is_param(segment))
                    .count()
            })?;
        let params = operation
            .segments
            .iter()
            .zip(path)
            .filter(|(segment, _)| is_param(segment))
            .map(|(_, part)| part.clone());
        Some(Matched {
            name: &operation.name,
            params: params.collect(),
            status: operation.status,
        })
    }

    fn check(&self, key: String, schema: &Value, value: &Value) -> Result<(), String> {
        let cached = self
            .validators
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned();
        let validator = match cached {
            Some(validator) => validator,
            None => {
                let root = json!({ "allOf": [schema], "components": self.schemas });
                let validator = jsonschema::draft202012::new(&root)
                    .map_err(|error| format!("{key}: bad schema: {error}"))?;
                let validator = Arc::new(validator);
                self.validators
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(key.clone(), validator.clone());
                validator
            }
        };
        validator
            .validate(value)
            .map_err(|error| format!("{key}: {} at {}", error.masked(), error.instance_path()))
    }

    /// Checks an object, such as `User`, against its schema.
    pub(crate) fn check_object(&self, name: &str, value: &Value) -> Result<(), String> {
        self.check(
            name.to_owned(),
            &json!({ "$ref": format!("#/components/schemas/{name}") }),
            value,
        )
    }

    pub(crate) fn check_request(
        &self,
        name: &str,
        query: &[(String, String)],
        body: Option<&Value>,
    ) -> Result<(), String> {
        let Some(operation) = self.operation(name) else {
            return Err(format!("{name}: not in the specification"));
        };
        for (key, text) in query {
            let schema = operation
                .query
                .get(key)
                .ok_or(format!("{name}: unknown query parameter {key}"))?;
            // A query has no types: the text is valid when one reading of it is valid.
            let label = format!("{name} ?{key}");
            let typed = serde_json::from_str(text).unwrap_or(Value::Null);
            if typed.is_null() || self.check(label.clone(), schema, &typed).is_err() {
                self.check(label, schema, &Value::String(text.clone()))?;
            }
        }
        match (&operation.request, body) {
            (Some(schema), Some(body)) => {
                self.check(format!("{name} body"), schema, body)?;
                self.known_fields(name, schema, body)
            }
            (Some(_), None) => Err(format!("{name}: a body is necessary")),
            (None, Some(_)) => Err(format!("{name}: unexpected body")),
            (None, None) => Ok(()),
        }
    }

    pub(crate) fn check_response(&self, name: &str, body: Option<&Value>) -> Result<(), String> {
        match (
            self.operation(name)
                .and_then(|operation| operation.response.as_ref()),
            body,
        ) {
            (Some(schema), Some(body)) => self.check(format!("{name} answer"), schema, body),
            (None, None) => Ok(()),
            _ => Err(format!("{name}: presence of the answer body")),
        }
    }

    /// The server ignores a field that it does not know, so a wrong name would pass unseen.
    fn known_fields(&self, name: &str, schema: &Value, body: &Value) -> Result<(), String> {
        let Some(body) = body.as_object() else {
            return Ok(());
        };
        let mut sets = Vec::new();
        self.field_sets(schema, &mut sets);
        if sets.is_empty()
            || sets
                .iter()
                .any(|set| body.keys().all(|key| set.contains(&key)))
        {
            return Ok(());
        }
        Err(format!(
            "{name}: unknown field in {:?}",
            body.keys().collect::<Vec<_>>()
        ))
    }

    fn field_sets<'a>(&'a self, schema: &'a Value, sets: &mut Vec<Vec<&'a String>>) {
        if let Some(name) = schema["$ref"]
            .as_str()
            .and_then(|path| path.rsplit('/').next())
        {
            self.field_sets(&self.schemas["schemas"][name.replace("%20", " ")], sets);
        }
        if let Some(properties) = schema["properties"].as_object() {
            sets.push(properties.keys().collect());
        }
        for key in ["anyOf", "oneOf", "allOf"] {
            for part in schema[key].as_array().into_iter().flatten() {
                self.field_sets(part, sets);
            }
        }
    }
}
