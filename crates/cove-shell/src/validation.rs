use serde_json::{Value, json};

pub(crate) fn json_path_lines(path: &[Value]) -> String {
    let mut out = String::new();
    for (index, part) in path.iter().enumerate() {
        out.push_str("      ");
        out.push_str(&serde_json::to_string(part).unwrap_or_else(|_| "null".into()));
        if index + 1 != path.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out
}

pub(crate) fn zod_issue(fields: &[(&str, Value)], path: &[Value]) -> String {
    let mut out = String::from("[\n  {\n");
    for (index, (key, value)) in fields.iter().enumerate() {
        out.push_str("    \"");
        out.push_str(key);
        out.push_str("\": ");
        if *key == "path" {
            out.push_str("[\n");
            out.push_str(&json_path_lines(path));
            out.push_str("    ]");
        } else {
            out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "null".into()));
        }
        if index + 1 != fields.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  }\n]");
    out
}

pub(crate) fn received_type(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

pub(crate) fn zod_invalid_type(expected: &str, path: &[Value], value: Option<&Value>) -> String {
    let received = received_type(value);
    zod_issue(
        &[
            ("expected", json!(expected)),
            ("code", json!("invalid_type")),
            ("path", Value::Null),
            (
                "message",
                json!(format!(
                    "Invalid input: expected {expected}, received {received}"
                )),
            ),
        ],
        path,
    )
}

pub(crate) fn zod_invalid_int(path: &[Value]) -> String {
    zod_issue(
        &[
            ("expected", json!("int")),
            ("format", json!("safeint")),
            ("code", json!("invalid_type")),
            ("path", Value::Null),
            (
                "message",
                json!("Invalid input: expected int, received number"),
            ),
        ],
        path,
    )
}

pub(crate) fn zod_excerpt_id_regex(path: &[Value]) -> String {
    zod_issue(
        &[
            ("origin", json!("string")),
            ("code", json!("invalid_format")),
            ("format", json!("regex")),
            ("pattern", json!("/^[0-9A-HJKMNP-TV-Z]{26}$/")),
            ("path", Value::Null),
            ("message", json!("An Excerpt id is a ULID.")),
        ],
        path,
    )
}

pub(crate) fn zod_too_small(origin: &str, minimum: i64, path: &[Value], unit: &str) -> String {
    zod_issue(
        &[
            ("origin", json!(origin)),
            ("code", json!("too_small")),
            ("minimum", json!(minimum)),
            ("inclusive", json!(true)),
            ("path", Value::Null),
            (
                "message",
                json!(format!(
                    "Too small: expected {origin} to {} >={minimum}{unit}",
                    if matches!(origin, "string" | "array") {
                        "have"
                    } else {
                        "be"
                    },
                )),
            ),
        ],
        path,
    )
}

pub(crate) fn zod_too_big(origin: &str, maximum: i64, path: &[Value], unit: &str) -> String {
    zod_issue(
        &[
            ("origin", json!(origin)),
            ("code", json!("too_big")),
            ("maximum", json!(maximum)),
            ("inclusive", json!(true)),
            ("path", Value::Null),
            (
                "message",
                json!(format!(
                    "Too big: expected {origin} to {} <={maximum}{unit}",
                    if matches!(origin, "string" | "array") {
                        "have"
                    } else {
                        "be"
                    },
                )),
            ),
        ],
        path,
    )
}
