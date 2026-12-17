use crate::ShellState;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const ARTIFACT_SCHEMA: &str = "pond-oracle-artifact/v1";
const ORACLE_TAG: &str = "$pondOracle";
const ORACLE_REF: &str = "$oracleRef";
const MATRIX_JSON: &str = include_str!("../../../apps/desktop/scripts/oracle/scenario-matrix.json");

pub fn encode_oracle_value(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(encode_oracle_value).collect()),
        Value::Object(object) if object.contains_key(ORACLE_TAG) => {
            let entries = object
                .iter()
                .map(|(key, item)| json!([key, encode_oracle_value(item)]))
                .collect::<Vec<_>>();
            json!({
                ORACLE_TAG: "object",
                "entries": entries,
            })
        }
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, item)| (key.clone(), encode_oracle_value(item)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

fn is_oracle_ref(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.len() == 1 && object.contains_key(ORACLE_REF))
}

fn read_ref_path<'a>(mut current: &'a Value, path: &'a [Value]) -> Result<&'a Value, String> {
    for part in path {
        current = if let Some(index) = part.as_u64() {
            current
                .as_array()
                .and_then(|items| items.get(index as usize))
                .ok_or_else(|| format!("array index {index} is absent"))?
        } else if let Some(key) = part.as_str() {
            current
                .as_object()
                .and_then(|object| object.get(key))
                .ok_or_else(|| format!("object key {key} is absent"))?
        } else {
            return Err("oracle reference path parts must be strings or array indexes".into());
        };
    }
    Ok(current)
}

fn resolve_oracle_ref(
    reference: &Value,
    outputs: &HashMap<String, Value>,
) -> Result<Value, String> {
    let scenario = reference
        .get("scenario")
        .and_then(Value::as_str)
        .ok_or("malformed oracle reference scenario")?;
    let path = reference
        .get("path")
        .and_then(Value::as_array)
        .ok_or("malformed oracle reference path")?;
    let output = outputs
        .get(scenario)
        .ok_or_else(|| format!("scenario {scenario} has no successful output"))?;
    read_ref_path(output, path).cloned()
}

fn resolve_oracle_refs(value: &Value, outputs: &HashMap<String, Value>) -> Result<Value, String> {
    if is_oracle_ref(value) {
        return resolve_oracle_ref(&value[ORACLE_REF], outputs);
    }
    match value {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_oracle_refs(item, outputs)?);
            }
            Ok(Value::Array(out))
        }
        Value::Object(object) => {
            let mut out = Map::new();
            for (key, item) in object {
                out.insert(key.clone(), resolve_oracle_refs(item, outputs)?);
            }
            Ok(Value::Object(out))
        }
        _ => Ok(value.clone()),
    }
}

fn contains_oracle_ref(value: &Value) -> bool {
    if is_oracle_ref(value) {
        return true;
    }
    match value {
        Value::Array(items) => items.iter().any(contains_oracle_ref),
        Value::Object(object) => object.values().any(contains_oracle_ref),
        _ => false,
    }
}

fn now_rfc3339() -> Result<String, String> {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|error| error.to_string())
}

pub fn load_matrix(path: Option<&Path>) -> Result<Value, String> {
    let text = match path {
        Some(path) => fs::read_to_string(path).map_err(|error| {
            format!(
                "could not read oracle scenario matrix {}: {error}",
                path.display()
            )
        })?,
        None => MATRIX_JSON.to_string(),
    };
    serde_json::from_str::<Value>(&text)
        .map_err(|error| format!("could not parse oracle scenario matrix: {error}"))
}

fn now_unix_ms() -> Result<i64, String> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis() as i64)
}

fn input_envelope(present: bool, input: Option<&Value>) -> Value {
    json!({
        "presence": if present { "present" } else { "absent" },
        "value": input.map(encode_oracle_value).unwrap_or(Value::Null),
    })
}

fn run_matrix(state: &ShellState, matrix: &Value) -> Result<Vec<Value>, String> {
    let scenarios = matrix
        .get("scenarios")
        .and_then(Value::as_array)
        .ok_or("oracle scenario matrix has no scenarios array")?;
    let mut outputs = HashMap::new();
    let mut records = Vec::with_capacity(scenarios.len());
    for scenario in scenarios {
        let object = scenario
            .as_object()
            .ok_or("oracle scenario entries must be objects")?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or("oracle scenario is missing id")?
            .to_string();
        let operation = object
            .get("operation")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("oracle scenario {id} is missing operation"))?
            .to_string();
        let input_present = object.contains_key("input");
        let input_template = object.get("input").cloned();
        let mut record = Map::new();
        record.insert("id".into(), json!(id));
        record.insert("operation".into(), json!(operation));
        record.insert("inputTemplatePresent".into(), json!(input_present));
        record.insert(
            "inputTemplate".into(),
            input_template.clone().unwrap_or(Value::Null),
        );
        record.insert(
            "inputTemplateUsesImplementationValues".into(),
            json!(input_template.as_ref().is_some_and(contains_oracle_ref)),
        );
        record.insert("invoked".into(), json!(false));
        record.insert("outcome".into(), json!("not_run"));

        let resolved = if input_present {
            resolve_oracle_refs(
                input_template
                    .as_ref()
                    .expect("input template exists when input is present"),
                &outputs,
            )
            .map(Some)
        } else {
            Ok(None)
        };
        let resolved = match resolved {
            Ok(resolved) => resolved,
            Err(reason) => {
                record.insert("input".into(), input_envelope(input_present, None));
                record.insert("outcome".into(), json!("resolution_error"));
                record.insert(
                    "error".into(),
                    json!({
                        "name": "OracleResolutionError",
                        "message": reason,
                    }),
                );
                records.push(Value::Object(record));
                continue;
            }
        };
        record.insert(
            "input".into(),
            input_envelope(input_present, resolved.as_ref()),
        );
        record.insert("invoked".into(), json!(true));
        let query_input = resolved.unwrap_or_else(|| json!({}));
        match state.query(&operation, query_input) {
            Ok(output) => {
                outputs.insert(id.clone(), json!({ "output": output.clone() }));
                record.insert("outcome".into(), json!("success"));
                record.insert("output".into(), encode_oracle_value(&output));
            }
            Err(message) => {
                record.insert("outcome".into(), json!("error"));
                record.insert(
                    "error".into(),
                    json!({
                        "name": "Error",
                        "message": message,
                    }),
                );
            }
        }
        records.push(Value::Object(record));
    }
    Ok(records)
}

fn summarize(scenarios: &[Value]) -> Value {
    let outcome = |wanted: &str| {
        scenarios
            .iter()
            .filter(|scenario| scenario.get("outcome").and_then(Value::as_str) == Some(wanted))
            .count()
    };
    json!({
        "scenarios": scenarios.len(),
        "successful": outcome("success"),
        "errors": outcome("error"),
        "resolutionErrors": outcome("resolution_error"),
    })
}

fn matrix_meta(matrix: &Value, scenario_count: usize) -> Value {
    json!({
        "name": matrix.get("name").cloned().unwrap_or(Value::Null),
        "schemaVersion": matrix.get("schemaVersion").cloned().unwrap_or(Value::Null),
        "scenarioCount": scenario_count,
    })
}

pub fn write_report(state: &ShellState, path: &Path) -> Result<(), String> {
    let matrix = load_matrix(state.config.oracle_matrix.as_deref())?;
    let scenarios = run_matrix(state, &matrix)?;
    let artifact = json!({
        "schemaVersion": ARTIFACT_SCHEMA,
        "implementation": "cove-shell",
        "capturedAt": now_rfc3339()?,
        "capturedAtUnixMs": now_unix_ms()?,
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "libraryId": state.library_id.as_str(),
        "fixture": {
            "mode": "external-library",
        },
        "matrix": matrix_meta(&matrix, scenarios.len()),
        "summary": summarize(&scenarios),
        "scenarios": scenarios,
    });
    write_artifact(path, &artifact)
}

fn write_artifact(path: &Path, artifact: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(artifact).map_err(|error| error.to_string())?;
    fs::write(path, format!("{text}\n")).map_err(|error| error.to_string())
}

fn renderer_artifact(library_id: &str, matrix: &Value, report: &Value) -> Result<Value, String> {
    if let Some(error) = report.get("error") {
        let message = error.as_str().unwrap_or("unknown renderer oracle failure");
        return Err(format!("renderer oracle runner failed: {message}"));
    }
    let scenarios = report
        .get("scenarios")
        .and_then(Value::as_array)
        .ok_or("renderer oracle report has no scenarios array")?;
    Ok(json!({
        "schemaVersion": ARTIFACT_SCHEMA,
        "implementation": "cove-shell-renderer",
        "capture": {
            "boundary": "window.pond.query",
            "transport": "tauri invoke pond_query",
            "runner": "webview initialization script",
        },
        "capturedAt": now_rfc3339()?,
        "capturedAtUnixMs": now_unix_ms()?,
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "libraryId": library_id,
        "renderer": report.get("renderer").cloned().unwrap_or(Value::Null),
        "fixture": {
            "mode": "external-library",
        },
        "stabilization": report.get("stabilization").cloned().unwrap_or(Value::Null),
        "matrix": matrix_meta(matrix, scenarios.len()),
        "summary": summarize(scenarios),
        "scenarios": scenarios,
    }))
}

pub fn write_renderer_report(
    state: &ShellState,
    path: &Path,
    report: &Value,
) -> Result<(), String> {
    let matrix = load_matrix(state.config.oracle_matrix.as_deref())?;
    let artifact = renderer_artifact(&state.library_id, &matrix, report)?;
    write_artifact(path, &artifact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_ref_scenarios(value: &Value, out: &mut Vec<String>) {
        if is_oracle_ref(value) {
            if let Some(scenario) = value[ORACLE_REF]["scenario"].as_str() {
                out.push(scenario.to_string());
            }
            return;
        }
        match value {
            Value::Array(items) => {
                for item in items {
                    collect_ref_scenarios(item, out);
                }
            }
            Value::Object(object) => {
                for item in object.values() {
                    collect_ref_scenarios(item, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn matrix_has_unique_ids_and_the_core_priority_operations() {
        let matrix = serde_json::from_str::<Value>(MATRIX_JSON).unwrap();
        let scenarios = matrix["scenarios"].as_array().unwrap();
        let mut ids = std::collections::HashSet::new();
        for scenario in scenarios {
            let id = scenario["id"].as_str().unwrap().to_string();
            if let Some(input) = scenario.get("input") {
                let mut references = Vec::new();
                collect_ref_scenarios(input, &mut references);
                for reference in references {
                    assert!(
                        ids.contains(&reference),
                        "scenario {id} references {reference} before it succeeds"
                    );
                }
            }
            assert!(ids.insert(id));
        }
        for operation in [
            "saves.listPage",
            "saves.queryPage",
            "saves.queryIds",
            "saves.getMany",
            "saves.get",
            "saves.rawJson",
            "saves.sidebarCounts",
            "queue.summary",
            "folders.list",
            "folders.memberships",
            "tags.list",
            "savedViews.list",
        ] {
            assert!(
                scenarios
                    .iter()
                    .any(|scenario| scenario["operation"] == operation),
                "missing {operation}"
            );
        }
    }

    #[test]
    fn refs_resolve_nested_object_keys_and_array_indexes() {
        let mut outputs = HashMap::new();
        outputs.insert(
            "first".to_string(),
            json!({
                "output": {
                    "ids": ["newest", "older"],
                    "nextCursor": { "value": 10, "id": "newest" },
                }
            }),
        );
        let input = json!({
            "id": { ORACLE_REF: { "scenario": "first", "path": ["output", "ids", 1] } },
            "cursor": { ORACLE_REF: { "scenario": "first", "path": ["output", "nextCursor"] } },
        });
        let resolved = resolve_oracle_refs(&input, &outputs).unwrap();
        assert_eq!(resolved["id"], json!("older"));
        assert_eq!(resolved["cursor"], json!({ "value": 10, "id": "newest" }));
    }

    #[test]
    fn refs_fail_when_their_source_scenario_did_not_succeed() {
        let input = json!({ ORACLE_REF: { "scenario": "missing", "path": ["output"] } });
        let error = resolve_oracle_refs(&input, &HashMap::new()).unwrap_err();
        assert!(error.contains("missing"));
    }

    #[test]
    fn renderer_artifact_marks_the_boundary_and_recomputes_summary() {
        let matrix = serde_json::from_str::<Value>(MATRIX_JSON).unwrap();
        let report = json!({
            "scenarios": [
                { "id": "a", "outcome": "success" },
                { "id": "b", "outcome": "error" },
                { "id": "c", "outcome": "resolution_error" },
            ],
            "stabilization": { "settled": true },
            "renderer": { "userAgent": "test" },
        });
        let artifact = renderer_artifact("lib", &matrix, &report).unwrap();
        assert_eq!(artifact["implementation"], json!("cove-shell-renderer"));
        assert_eq!(artifact["capture"]["boundary"], json!("window.pond.query"));
        assert_eq!(artifact["summary"]["successful"], json!(1));
        assert_eq!(artifact["summary"]["errors"], json!(1));
        assert_eq!(artifact["summary"]["resolutionErrors"], json!(1));
        assert_eq!(artifact["scenarios"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn renderer_artifact_rejects_runner_failures() {
        let matrix = serde_json::from_str::<Value>(MATRIX_JSON).unwrap();
        let error = renderer_artifact("lib", &matrix, &json!({ "error": "boom" })).unwrap_err();
        assert!(error.contains("boom"));
    }

    #[test]
    fn encoder_escapes_product_objects_that_use_the_encoding_tag() {
        let mut object = Map::new();
        object.insert(ORACLE_TAG.to_string(), json!("product-data"));
        object.insert("nested".into(), json!(null));
        let encoded = encode_oracle_value(&Value::Object(object));
        assert_eq!(encoded[ORACLE_TAG], json!("object"));
        assert!(
            encoded["entries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry[0] == json!(ORACLE_TAG))
        );
    }
}
