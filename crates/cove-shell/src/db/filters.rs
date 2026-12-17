//! Port of the upstream structured filter compiler
//! (`packages/schema/src/filters/to-sql.ts`, `fields/*`, `color.ts`,
//! `duration.ts`, `domain.ts`) plus the deterministic SQLite functions
//! Pond registers on every index connection (`pond_source_identity`,
//! `pond_color_near` from `apps/desktop/src/main/database/pond-schema.ts`).
//!
//! `pond_manual_rank` and `pond_file_extension` are intentionally not
//! registered: manual ordering is process-memory state rather than a pure SQL
//! function, and extension keyword scope compiles to path matching directly.
//!
//! Compile errors mirror upstream text: an operator a field does not list
//! throws `Unsupported filter: {field} {operator}` and a value the field
//! cannot translate throws `Invalid filter: {field} {operator}`. Input that
//! upstream's `QuerySchema` rejects (wrong shape, unknown field, unknown
//! operator) fails the whole request there, so it is a loud error here too.

use rusqlite::{
    Connection,
    functions::FunctionFlags,
    types::{Value as SqlValue, ValueRef},
};
use serde_json::Value;
use std::collections::HashSet;

use super::DbResult;

const FIELD_IDS: &[&str] = &[
    "title",
    "tags",
    "folder",
    "list",
    "source",
    "post",
    "importedFrom",
    "inbox",
    "type",
    "format",
    "fileCount",
    "duration",
    "shape",
    "aspect",
    "creator",
    "account",
    "note",
    "caption",
    "transcript",
    "sensitiveContent",
    "color",
    "savedAt",
    "publishedAt",
    "takenAt",
    "modifiedAt",
    "rating",
    "favorite",
    "fileSize",
    "width",
    "height",
    "url",
    "fontFamily",
    "fontActivated",
    "bpm",
    "cameraMake",
    "cameraModel",
    "lensModel",
    "focalLength",
    "aperture",
    "iso",
];

const COMPARATOR_IDS: &[&str] = &[
    "eq",
    "neq",
    "in",
    "nin",
    "lt",
    "lte",
    "gt",
    "gte",
    "between",
    "contains",
    "startsWith",
    "endsWith",
    "some",
    "every",
    "exact",
    "none",
    "exists",
    "empty",
    "near",
];

const STRING_OPS: &[&str] = &[
    "eq",
    "neq",
    "in",
    "nin",
    "contains",
    "startsWith",
    "endsWith",
];
const STRING_ARRAY_OPS: &[&str] = &["some", "every", "exact", "none", "empty"];
const ENUM_OPS: &[&str] = &["eq", "neq", "in", "nin"];
const NUMBER_OPS: &[&str] = &["eq", "neq", "lt", "lte", "gt", "gte", "between"];
const BOOLEAN_OPS: &[&str] = &["eq"];
const DATE_OPS: &[&str] = &["lt", "lte", "gt", "gte", "between"];
const OPTIONAL_OPS: &[&str] = &["exists", "contains"];
const COLOR_OPS: &[&str] = &["near"];
/** `post` narrows the enum default, `format` drops `exact` from the
 *  stringArray default; see `fields/post.ts` and `fields/format.ts`. */
const POST_OPS: &[&str] = &["eq", "neq"];
const FORMAT_OPS: &[&str] = &["some", "every", "none", "empty"];

fn field_comparators(field: &str) -> &'static [&'static str] {
    match field {
        "title" | "fontFamily" | "cameraMake" | "cameraModel" | "lensModel" => STRING_OPS,
        "tags" | "folder" | "list" => STRING_ARRAY_OPS,
        "format" => FORMAT_OPS,
        "post" => POST_OPS,
        "source" | "importedFrom" | "inbox" | "type" | "shape" | "aspect" | "creator"
        | "account" | "sensitiveContent" => ENUM_OPS,
        "fileCount" | "duration" | "bpm" | "focalLength" | "aperture" | "iso" | "rating"
        | "fileSize" | "width" | "height" => NUMBER_OPS,
        "fontActivated" | "favorite" => BOOLEAN_OPS,
        "savedAt" | "publishedAt" | "takenAt" | "modifiedAt" => DATE_OPS,
        "note" | "caption" | "transcript" | "url" => OPTIONAL_OPS,
        "color" => COLOR_OPS,
        _ => &[],
    }
}

/** Upstream `isDateField`: `takenAt` is deliberately absent, so string
 *  values for it fall through to the `parseFloat` path. */
fn is_date_field(field: &str) -> bool {
    matches!(field, "savedAt" | "publishedAt" | "modifiedAt")
}

/// One compiled fragment plus its bound parameters.
struct Sql {
    text: String,
    params: Vec<SqlValue>,
}

impl Sql {
    fn new(text: impl Into<String>, params: Vec<SqlValue>) -> Self {
        Sql {
            text: text.into(),
            params,
        }
    }

    fn bare(text: impl Into<String>) -> Self {
        Sql::new(text, Vec::new())
    }

    /// drizzles `and(...)`/`or(...)`: a single part is returned unwrapped.
    fn joined(parts: Vec<Sql>, separator: &str) -> Sql {
        if parts.len() == 1 {
            return parts.into_iter().next().unwrap();
        }
        let mut text = String::from("(");
        let mut params = Vec::new();
        for (index, part) in parts.into_iter().enumerate() {
            if index > 0 {
                text.push_str(separator);
            }
            text.push_str(&part.text);
            params.extend(part.params);
        }
        text.push(')');
        Sql { text, params }
    }

    fn and(parts: Vec<Sql>) -> Sql {
        Sql::joined(parts, " and ")
    }

    fn or(parts: Vec<Sql>) -> Sql {
        Sql::joined(parts, " or ")
    }
}

fn num_param(value: f64) -> SqlValue {
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        SqlValue::Integer(value as i64)
    } else {
        SqlValue::Real(value)
    }
}

/// Compile-time context: the connection backs JS-compatible date
/// evaluation (`today`, `Date.parse`) through SQLite's own date functions,
/// which share the OS local timezone with the upstream renderer.
struct Ctx<'a> {
    conn: &'a Connection,
    now_ms: i64,
    today_ms: Option<i64>,
}

impl<'a> Ctx<'a> {
    fn new(conn: &'a Connection) -> Self {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or_default();
        let today_ms = conn
            .query_row(
                "SELECT CAST(ROUND((julianday('now','localtime','start of day') \
                 - 2440587.5) * 86400000.0) AS INTEGER)",
                [],
                |row| row.get::<usize, Option<i64>>(0),
            )
            .ok()
            .flatten();
        Ctx {
            conn,
            now_ms,
            today_ms,
        }
    }
}

// ---------- upstream value coercion (to-sql.ts scalarValue/numericValue) ----------

/** `Number.parseFloat` semantics: parse the longest valid numeric prefix;
 *  `Infinity` parses but is not finite, so callers reject it. */
fn js_parse_float(text: &str) -> Option<f64> {
    let text = text.trim_start();
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut negative = false;
    if matches!(bytes.get(index), Some(b'+') | Some(b'-')) {
        negative = bytes[index] == b'-';
        index += 1;
    }
    if text[index..].starts_with("Infinity") {
        return Some(if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    let mut saw_digit = false;
    while matches!(bytes.get(index), Some(b'0'..=b'9')) {
        index += 1;
        saw_digit = true;
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        while matches!(bytes.get(index), Some(b'0'..=b'9')) {
            index += 1;
            saw_digit = true;
        }
    }
    if !saw_digit {
        return None;
    }
    let mantissa_end = index;
    if matches!(bytes.get(index), Some(b'e') | Some(b'E')) {
        let mut cursor = index + 1;
        if matches!(bytes.get(cursor), Some(b'+') | Some(b'-')) {
            cursor += 1;
        }
        let digits_start = cursor;
        while matches!(bytes.get(cursor), Some(b'0'..=b'9')) {
            cursor += 1;
        }
        if cursor > digits_start {
            index = cursor;
        } else {
            index = mantissa_end;
        }
    }
    text[..index].parse::<f64>().ok()
}

/** `isoDurationToMillis`: `^([+-]?)P(?:(\d+)Y)?(?:(\d+)M)?(?:(\d+)W)?(?:(\d+)D)?$` */
fn iso_duration_to_millis(input: &str) -> Option<i64> {
    let bytes = input.as_bytes();
    let mut index = 0;
    let mut sign = 1_i64;
    if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        sign = if bytes[0] == b'-' { -1 } else { 1 };
        index += 1;
    }
    if bytes.get(index) != Some(&b'P') {
        return None;
    }
    index += 1;
    let mut days = 0_i64;
    for (marker, factor) in [(b'Y', 365), (b'M', 30), (b'W', 7), (b'D', 1)] {
        let start = index;
        while matches!(bytes.get(index), Some(b'0'..=b'9')) {
            index += 1;
        }
        if index == start || bytes.get(index) != Some(&marker) {
            index = start;
            continue;
        }
        let value: i64 = input[start..index].parse().ok()?;
        index += 1;
        days = days.checked_add(value.checked_mul(factor)?)?;
    }
    if index != input.len() {
        return None;
    }
    if days == 0 {
        return Some(0);
    }
    Some(sign * days * 86_400_000)
}

fn date_only(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

/// `Date.parse` for the ISO-8601 subset SQLite also understands; anything
/// else fails loudly instead of guessing semantics JavaScript alone defines.
fn js_date_parse(conn: &Connection, text: &str) -> Option<i64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let bytes = text.as_bytes();
    if date_only(text) {
        return julian_millis(conn, text, None);
    }
    let has_time = bytes.len() >= 16
        && date_only(&text[..10])
        && matches!(bytes[10], b'T' | b't' | b' ')
        && bytes[11..13].iter().all(u8::is_ascii_digit)
        && bytes[13] == b':'
        && bytes[14..16].iter().all(u8::is_ascii_digit);
    if !has_time {
        return None;
    }
    // A trailing zone (Z or ±HH:MM / ±HHMM) keeps the instant absolute;
    // without it JavaScript reads the fields as local wall-clock time.
    let tail = &text[10..];
    let last = |width: usize| (tail.len() >= width).then(|| &tail.as_bytes()[tail.len() - width..]);
    let is_sign = |byte: &u8| matches!(byte, b'+' | b'-');
    let colon_offset = last(6).is_some_and(|s| {
        is_sign(&s[0])
            && s[1..3].iter().all(u8::is_ascii_digit)
            && s[3] == b':'
            && s[4..6].iter().all(u8::is_ascii_digit)
    });
    let bare_offset =
        last(5).is_some_and(|s| is_sign(&s[0]) && s[1..5].iter().all(u8::is_ascii_digit));
    if tail.ends_with(['Z', 'z']) || colon_offset {
        return julian_millis(conn, text, None);
    }
    if bare_offset {
        // SQLite only accepts the colon form; it is the same instant.
        let mut normalized = text.to_string();
        normalized.insert(normalized.len() - 2, ':');
        return julian_millis(conn, &normalized, None);
    }
    julian_millis(conn, text, Some("utc"))
}

fn julian_millis(conn: &Connection, text: &str, modifier: Option<&str>) -> Option<i64> {
    let sql = match modifier {
        Some(modifier) => format!(
            "SELECT CAST(ROUND((julianday(?, '{modifier}') - 2440587.5) * 86400000.0) AS INTEGER)"
        ),
        None => {
            "SELECT CAST(ROUND((julianday(?) - 2440587.5) * 86400000.0) AS INTEGER)".to_string()
        }
    };
    conn.query_row(&sql, [text], |row| row.get::<usize, Option<i64>>(0))
        .ok()
        .flatten()
}

/// `resolveNumeric`/`numericValue` for comparator right-hand sides.
fn numeric_value(ctx: &Ctx<'_>, field: &str, raw: &Value) -> Option<SqlValue> {
    if let Some(number) = raw.as_f64()
        && number.is_finite()
    {
        return Some(num_param(number));
    }
    let text = raw.as_str()?;
    if !is_date_field(field) {
        return js_parse_float(text)
            .filter(|number| number.is_finite())
            .map(num_param);
    }
    if text == "today" {
        return ctx.today_ms.map(SqlValue::Integer);
    }
    if text.starts_with('P') || text.starts_with("-P") || text.starts_with("+P") {
        return iso_duration_to_millis(text).map(|delta| SqlValue::Integer(ctx.now_ms + delta));
    }
    js_date_parse(ctx.conn, text).map(SqlValue::Integer)
}

/// `stringValue`: only strings, trimmed, non-empty, lowercased.
fn string_value(raw: &Value) -> Option<String> {
    let trimmed = raw.as_str()?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_lowercase())
    }
}

fn scalar_value(ctx: &Ctx<'_>, field: &str, raw: &Value) -> Option<SqlValue> {
    if raw.is_null() {
        return None;
    }
    if let Some(flag) = raw.as_bool() {
        return Some(SqlValue::Integer(i64::from(flag)));
    }
    if is_date_field(field) {
        return numeric_value(ctx, field, raw);
    }
    if let Some(number) = raw.as_f64()
        && number.is_finite()
    {
        return Some(num_param(number));
    }
    string_value(raw).map(SqlValue::Text)
}

fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn scalar_clause(
    ctx: &Ctx<'_>,
    column: &str,
    field: &str,
    operator: &str,
    raw: &Value,
) -> Option<Sql> {
    match operator {
        "eq" => {
            let value = scalar_value(ctx, field, raw)?;
            Some(Sql::new(format!("{column} = ?"), vec![value]))
        }
        "neq" => {
            let value = scalar_value(ctx, field, raw)?;
            Some(Sql::new(
                format!("({column} is null or {column} <> ?)"),
                vec![value],
            ))
        }
        "in" | "nin" => {
            let list = raw.as_array()?;
            let mut params = Vec::new();
            for item in list {
                if let Some(value) = scalar_value(ctx, field, item) {
                    params.push(value);
                }
            }
            if params.is_empty() {
                return None;
            }
            let placeholders = vec!["?"; params.len()].join(", ");
            let text = if operator == "in" {
                format!("{column} in ({placeholders})")
            } else {
                format!("({column} is null or {column} not in ({placeholders}))")
            };
            Some(Sql::new(text, params))
        }
        "lt" | "lte" | "gt" | "gte" => {
            let value = numeric_value(ctx, field, raw)?;
            let op = match operator {
                "lt" => "<",
                "lte" => "<=",
                "gt" => ">",
                _ => ">=",
            };
            Some(Sql::new(format!("{column} {op} ?"), vec![value]))
        }
        "between" => {
            let list = raw.as_array()?;
            if list.len() != 2 {
                return None;
            }
            let lo = numeric_value(ctx, field, &list[0])?;
            let hi = numeric_value(ctx, field, &list[1])?;
            Some(Sql::new(format!("{column} between ? and ?"), vec![lo, hi]))
        }
        "contains" | "startsWith" | "endsWith" => {
            let value = string_value(raw)?;
            let pattern = match operator {
                "contains" => format!("%{}%", escape_like(&value)),
                "startsWith" => format!("{}%", escape_like(&value)),
                _ => format!("%{}", escape_like(&value)),
            };
            Some(Sql::new(
                format!("{column} like ? escape '\\'"),
                vec![SqlValue::Text(pattern)],
            ))
        }
        "exists" => {
            if raw.as_bool() == Some(false) {
                Some(Sql::bare(format!("{column} is null")))
            } else {
                Some(Sql::bare(format!("{column} is not null")))
            }
        }
        _ => None,
    }
}

// ---------- json array fields (tags, list) ----------

/// `String(v).toLowerCase()` over a deduped list; numbers stringify.
fn lowered_list(raw: &Value) -> Option<Vec<String>> {
    let items = raw.as_array()?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let text = match item {
            Value::String(text) => text.to_lowercase(),
            Value::Number(number) => number.to_string().to_lowercase(),
            _ => continue,
        };
        if !text.is_empty() && seen.insert(text.clone()) {
            out.push(text);
        }
    }
    Some(out)
}

fn json_array_empty(column: &str) -> Sql {
    Sql::bare(format!("not exists (select 1 from json_each({column}))"))
}

fn json_array_exists(column: &str, count: usize, params: Vec<SqlValue>) -> Sql {
    let placeholders = vec!["?"; count].join(", ");
    Sql::new(
        format!(
            "exists (select 1 from json_each({column}) where lower(value) in ({placeholders}))"
        ),
        params,
    )
}

fn json_array_distinct_count(column: &str, count: usize, params: Vec<SqlValue>) -> Sql {
    let placeholders = vec!["?"; count].join(", ");
    Sql::new(
        format!(
            "(select count(distinct lower(value)) from json_each({column}) \
             where lower(value) in ({placeholders}))"
        ),
        params,
    )
}

fn json_array_clause(column: &str, operator: &str, raw: &Value) -> Option<Sql> {
    if operator == "empty" {
        return Some(json_array_empty(column));
    }
    let lowered = lowered_list(raw)?;
    if lowered.is_empty() {
        return Some(match operator {
            "exact" => json_array_empty(column),
            "some" => Sql::bare("0"),
            _ => Sql::bare("1"),
        });
    }
    let count = lowered.len();
    let params = lowered.into_iter().map(SqlValue::Text).collect::<Vec<_>>();
    match operator {
        "some" => Some(json_array_exists(column, count, params)),
        "every" => {
            let mut counted = json_array_distinct_count(column, count, params);
            counted.text.push_str(" = ?");
            counted.params.push(num_param(count as f64));
            Some(counted)
        }
        "exact" => {
            let mut matched = json_array_distinct_count(column, count, params);
            matched.text.push_str(" = ?");
            matched.params.push(num_param(count as f64));
            let total = Sql::new(
                format!(
                    "(select count(distinct lower(value)) from json_each({column}) where 1) = ?"
                ),
                vec![num_param(count as f64)],
            );
            let mut bound = matched.params;
            bound.extend(total.params);
            Some(Sql::new(
                format!("({} and {})", matched.text, total.text),
                bound,
            ))
        }
        "none" => {
            let mut exists = json_array_exists(column, count, params);
            exists.text = format!("not {}", exists.text);
            Some(exists)
        }
        _ => None,
    }
}

// ---------- folder field ----------

fn folder_exists(ids: &[String]) -> Sql {
    if ids.is_empty() {
        return Sql::bare(
            "not exists (select 1 from save_folders where save_id = saves.id)".to_string(),
        );
    }
    let placeholders = vec!["?"; ids.len()].join(", ");
    Sql::new(
        format!(
            "exists (select 1 from save_folders where save_id = saves.id \
             and folder_id in ({placeholders}))"
        ),
        ids.iter().cloned().map(SqlValue::Text).collect(),
    )
}

fn folder_clause(operator: &str, raw: &Value) -> Option<Sql> {
    if operator == "empty" {
        return Some(folder_exists(&[]));
    }
    let lowered = lowered_list(raw)?;
    if lowered.is_empty() {
        return Some(match operator {
            "exact" => folder_exists(&[]),
            "some" => Sql::bare("0"),
            _ => Sql::bare("1"),
        });
    }
    let count = lowered.len();
    let params = lowered
        .iter()
        .cloned()
        .map(SqlValue::Text)
        .collect::<Vec<_>>();
    let placeholders = vec!["?"; count].join(", ");
    let matches = Sql::new(
        format!(
            "(select count(distinct lower(folder_id)) from save_folders \
             where save_id = saves.id and lower(folder_id) in ({placeholders})) = ?"
        ),
        params
            .iter()
            .cloned()
            .chain([num_param(count as f64)])
            .collect(),
    );
    match operator {
        "some" => Some(Sql::new(
            format!(
                "exists (select 1 from save_folders where save_id = saves.id \
                 and lower(folder_id) in ({placeholders}))"
            ),
            params,
        )),
        "every" => Some(matches),
        "exact" => {
            let total = Sql::new(
                "(select count(distinct lower(folder_id)) from save_folders \
                 where save_id = saves.id) = ?",
                vec![num_param(count as f64)],
            );
            let mut bound = matches.params;
            bound.extend(total.params);
            Some(Sql::new(
                format!("({} and {})", matches.text, total.text),
                bound,
            ))
        }
        "none" => Some(Sql::new(
            format!(
                "not (exists (select 1 from save_folders where save_id = saves.id \
                 and lower(folder_id) in ({placeholders})))"
            ),
            params,
        )),
        _ => None,
    }
}

// ---------- format field (file extensions on saves.files) ----------

fn file_format_clause(operator: &str, raw: &Value) -> Option<Sql> {
    if operator == "empty" {
        return Some(Sql::bare("json_array_length(saves.\"files\") = 0"));
    }
    let items = raw.as_array().filter(|items| !items.is_empty())?;
    let mut seen = HashSet::new();
    let mut extensions = Vec::new();
    for item in items {
        let text = match item {
            Value::String(text) => text.to_lowercase(),
            Value::Number(number) => number.to_string().to_lowercase(),
            _ => continue,
        };
        let text = text.strip_prefix('.').unwrap_or(&text).to_string();
        let valid = {
            let mut chars = text.chars();
            matches!(chars.next(), Some('a'..='z') | Some('0'..='9'))
                && text.chars().all(|ch| {
                    ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '+' | '_' | '-')
                })
        };
        if valid && seen.insert(text.clone()) {
            extensions.push(text);
        }
    }
    if extensions.is_empty() {
        return None;
    }
    let matches = extensions
        .into_iter()
        .map(|extension| {
            Sql::new(
                "exists (select 1 from json_each(saves.\"files\") \
                 where lower(json_extract(value, '$.path')) like ?)",
                vec![SqlValue::Text(format!("%.{extension}"))],
            )
        })
        .collect::<Vec<_>>();
    match operator {
        "some" => Some(Sql::or(matches)),
        "every" => Some(Sql::and(matches)),
        "none" => {
            let any = Sql::or(matches);
            Some(Sql::new(format!("not ({})", any.text), any.params))
        }
        _ => None,
    }
}

// ---------- aspect field ----------

const ASPECT_TOLERANCE: f64 = 0.06;

fn unsigned_decimal(text: &str) -> Option<f64> {
    let text = text.trim();
    let mut parts = text.splitn(2, '.');
    let whole = parts.next().unwrap_or_default();
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(fraction) = parts.next()
        && (fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    text.parse::<f64>().ok()
}

/// `parseAspectRatio`: `^\s*(\d+(?:\.\d+)?)\s*:\s*(\d+(?:\.\d+)?)\s*$`
fn parse_aspect_ratio(value: &str) -> Option<f64> {
    let (left, right) = value.split_once(':')?;
    if right.contains(':') {
        return None;
    }
    let width = unsigned_decimal(left)?;
    let height = unsigned_decimal(right)?;
    let ratio = width / height;
    if width > 0.0 && height > 0.0 && ratio.is_finite() {
        Some(ratio)
    } else {
        None
    }
}

fn aspect_clause(operator: &str, raw: &Value) -> Option<Sql> {
    let values: &[Value] = match raw {
        Value::Array(items) => items.as_slice(),
        single => std::slice::from_ref(single),
    };
    if values.is_empty() {
        return None;
    }
    let mut comparisons = Vec::new();
    for value in values {
        let ratio = parse_aspect_ratio(value.as_str()?)?;
        comparisons.push(Sql::new(
            "abs((cast(saves.\"width\" as real) / saves.\"height\") - ?) / ? <= ?",
            vec![
                SqlValue::Real(ratio),
                SqlValue::Real(ratio),
                SqlValue::Real(ASPECT_TOLERANCE),
            ],
        ));
    }
    let any = Sql::or(comparisons);
    let mut positive = Sql::new(
        format!(
            "coalesce((saves.\"width\" > 0 and saves.\"height\" > 0 and ({})), 0)",
            any.text
        ),
        any.params,
    );
    if matches!(operator, "neq" | "nin") {
        positive.text = format!("not ({})", positive.text);
    }
    Some(positive)
}

// ---------- post field (split posts via raw_slim) ----------

fn split_post_clause(operator: &str, raw: &Value) -> Option<Sql> {
    let key = raw.as_str()?;
    let at = key.find(':')?;
    if at == 0 || at == key.len() - 1 {
        return None;
    }
    let source = &key[..at];
    let source_id = &key[at + 1..];
    if operator != "eq" && operator != "neq" {
        return None;
    }
    let matched = Sql::new(
        "(saves.\"source\" = ? \
         and json_extract(saves.\"raw_slim\", '$.split.sourceId') is not null \
         and json_extract(saves.\"raw_slim\", '$.split.sourceId') = ?)",
        vec![
            SqlValue::Text(source.to_string()),
            SqlValue::Text(source_id.to_string()),
        ],
    );
    if operator == "eq" {
        Some(matched)
    } else {
        Some(Sql::new(format!("not {}", matched.text), matched.params))
    }
}

// ---------- color field ----------

fn parse_hex(hex: &str) -> Option<(i64, i64, i64)> {
    let hex = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = i64::from_str_radix(hex, 16).ok()?;
    Some(((value >> 16) & 255, (value >> 8) & 255, value & 255))
}

fn color_near(target: &str, palette: &[String], tolerance: f64) -> bool {
    let Some(target) = parse_hex(target) else {
        return false;
    };
    let tolerance_sq = tolerance * tolerance;
    palette.iter().any(|entry| {
        let Some(color) = parse_hex(entry) else {
            return false;
        };
        let dr = color.0 - target.0;
        let dg = color.1 - target.1;
        let db = color.2 - target.2;
        (dr * dr + dg * dg + db * db) as f64 <= tolerance_sq
    })
}

const DEFAULT_COLOR_TOLERANCE: f64 = 60.0;

/// `readColorMatch`: string or `{hex, tolerance}` (tolerance 0..=150,
/// default 60); an unparseable hex rejects the match.
fn read_color_match(raw: &Value) -> Option<(String, f64)> {
    let (hex, tolerance) = match raw {
        Value::String(hex) => (hex.as_str(), DEFAULT_COLOR_TOLERANCE),
        Value::Object(object) => {
            let hex = object.get("hex")?.as_str()?;
            let tolerance = match object.get("tolerance") {
                None => DEFAULT_COLOR_TOLERANCE,
                Some(value) => {
                    let tolerance = value.as_f64()?;
                    if !tolerance.is_finite() || !(0.0..=150.0).contains(&tolerance) {
                        return None;
                    }
                    tolerance
                }
            };
            (hex, tolerance)
        }
        _ => return None,
    };
    parse_hex(hex)?;
    Some((
        format!("#{}", hex.trim().trim_start_matches('#').to_lowercase()),
        tolerance,
    ))
}

fn color_clause(operator: &str, raw: &Value) -> Option<Sql> {
    if operator != "near" {
        return None;
    }
    let (hex, tolerance) = read_color_match(raw)?;
    Some(Sql::new(
        "pond_color_near(saves.\"dominant_colors\", ?, ?) = 1",
        vec![SqlValue::Text(hex), SqlValue::Real(tolerance)],
    ))
}

// ---------- scalar field projections ----------

fn duration_projection() -> &'static str {
    "coalesce(\
      cast(json_extract(saves.\"raw_json\", '$.capture.duration') as real),\
      (select cast(json_extract(value, '$.durationSec') as real)\
        from json_each(json_extract(saves.\"raw_json\", '$.capture.media'))\
        where cast(json_extract(value, '$.durationSec') as real) > 0 limit 1),\
      cast(json_extract(saves.\"raw_json\", '$.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.youtube.durationSec') as real),\
      cast(json_extract(saves.\"raw_json\", '$.youtube.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.tiktok.durationSec') as real),\
      cast(json_extract(saves.\"raw_json\", '$.tiktok.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.twitter.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.twitter.media[0].durationSec') as real),\
      cast(json_extract(saves.\"raw_json\", '$.instagram.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.instagram.media[0].durationSec') as real),\
      cast(json_extract(saves.\"raw_json\", '$.pinterest.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.arena.ytdlp.duration') as real),\
      cast(json_extract(saves.\"raw_json\", '$.cosmos.ytdlp.duration') as real))"
}

fn sql_projection(field: &str) -> Option<String> {
    let projection = match field {
        "title" => "lower(saves.\"title\")".to_string(),
        "source" => {
            "pond_source_identity(saves.\"site_name\", saves.\"source\", saves.\"url\")".to_string()
        }
        "importedFrom" => "coalesce(saves.\"imported_from\", '')".to_string(),
        "inbox" => "coalesce(saves.\"inbox_state\", '')".to_string(),
        "type" => "case when saves.\"source\" = 'web' \
            and json_extract(saves.\"raw_json\", '$.capture.extras.product') = 1 \
            then 'product' when saves.\"source\" = 'web' then 'link' \
            else lower(coalesce(saves.\"media_type\", '')) end"
            .to_string(),
        "fileCount" => "json_array_length(saves.\"files\")".to_string(),
        "duration" => duration_projection().to_string(),
        "fontFamily" => "lower(json_extract(saves.\"files\", '$[0].family'))".to_string(),
        "fontActivated" => "saves.\"font_activated\"".to_string(),
        "bpm" => "json_extract(saves.\"files\", '$[0].bpm')".to_string(),
        "cameraMake" => "lower(saves.\"camera_make\")".to_string(),
        "cameraModel" => "lower(saves.\"camera_model\")".to_string(),
        "lensModel" => "lower(saves.\"lens_model\")".to_string(),
        "focalLength" => "saves.\"focal_length\"".to_string(),
        "aperture" => "saves.\"aperture\"".to_string(),
        "iso" => "saves.\"iso\"".to_string(),
        "takenAt" => "saves.\"taken_at\"".to_string(),
        "shape" => {
            let ratio = "(cast(saves.\"width\" as real) / cast(saves.\"height\" as real))";
            format!(
                "case \
                  when saves.\"width\" is null or saves.\"height\" is null \
                    or saves.\"width\" <= 0 or saves.\"height\" <= 0 then null \
                  when {ratio} >= 2 then 'panoramic-landscape' \
                  when {ratio} <= 0.5 then 'panoramic-portrait' \
                  when {ratio} >= 0.9 and {ratio} <= 1.1 then 'square' \
                  when {ratio} > 1 then 'landscape' \
                  else 'portrait' end"
            )
        }
        "creator" => "lower(saves.\"author\")".to_string(),
        "account" => "lower(coalesce(saves.\"account_id\", ''))".to_string(),
        "note" => {
            "nullif(trim(coalesce(saves.\"notes\", saves.\"description\", '')), '')".to_string()
        }
        "caption" => "nullif(trim(coalesce(saves.\"caption\", '')), '')".to_string(),
        "transcript" => "nullif(trim(coalesce(saves.\"transcript\", '')), '')".to_string(),
        "sensitiveContent" => "case \
            when saves.\"sensitive_score\" is null then 'not-checked' \
            when saves.\"sensitive_score\" >= 0.8 then 'likely-sensitive' \
            when saves.\"sensitive_score\" >= 0.5 then 'possible-sensitive' \
            else 'not-sensitive' end"
            .to_string(),
        "savedAt" => "saves.\"saved_at\"".to_string(),
        "publishedAt" => "saves.\"published_at\"".to_string(),
        "modifiedAt" => "coalesce(saves.\"created_at\", saves.\"saved_at\")".to_string(),
        "rating" => "coalesce(saves.\"rating\", 0)".to_string(),
        "favorite" => "saves.\"favorite\"".to_string(),
        "fileSize" => "saves.\"file_size\"".to_string(),
        "width" => "saves.\"width\"".to_string(),
        "height" => "saves.\"height\"".to_string(),
        "url" => "nullif(trim(lower(saves.\"url\")), '')".to_string(),
        _ => return None,
    };
    Some(projection)
}

// ---------- clause compilation ----------

fn compile_for_field(ctx: &Ctx<'_>, field: &str, operator: &str, raw: &Value) -> Option<Sql> {
    match field {
        "color" => color_clause(operator, raw),
        "aspect" => aspect_clause(operator, raw),
        "tags" => json_array_clause("saves.\"tags\"", operator, raw),
        "folder" => folder_clause(operator, raw),
        "list" => json_array_clause("saves.\"list_kinds\"", operator, raw),
        "format" => file_format_clause(operator, raw),
        "post" => split_post_clause(operator, raw),
        _ => {
            let column = sql_projection(field)?;
            scalar_clause(ctx, &column, field, operator, raw)
        }
    }
}

fn compile_predicate(ctx: &Ctx<'_>, predicate: &serde_json::Map<String, Value>) -> DbResult<Sql> {
    let field = predicate["field"].as_str().unwrap_or_default();
    let operator = predicate["operator"].as_str().unwrap_or_default();
    if !field_comparators(field).contains(&operator) {
        return Err(format!("Unsupported filter: {field} {operator}"));
    }
    let Some(expr) = compile_for_field(ctx, field, operator, &predicate["value"]) else {
        return Err(format!("Invalid filter: {field} {operator}"));
    };
    // `post` already evaluates to 0/1; every other field is null-safe
    // through `coalesce((expr), 0)` so missing values never match.
    let boolean = if field == "post" {
        expr
    } else {
        Sql::new(format!("coalesce(({}), 0)", expr.text), expr.params)
    };
    if predicate.get("negate").and_then(Value::as_bool) == Some(true) {
        Ok(Sql::new(format!("not ({})", boolean.text), boolean.params))
    } else {
        Ok(boolean)
    }
}

fn compile_clause(ctx: &Ctx<'_>, clause: &Value, path: &str) -> DbResult<Sql> {
    let object = clause.as_object();
    if let Some(object) = object
        && validate_predicate(object)
    {
        return compile_predicate(ctx, object);
    }
    if let Some(object) = object
        && validate_group(object)
    {
        let rules = object["rules"].as_array().unwrap();
        if rules.is_empty() {
            return Ok(Sql::bare(
                if object.get("not").and_then(Value::as_bool) == Some(true) {
                    "0"
                } else {
                    "1"
                },
            ));
        }
        let mut parts = Vec::with_capacity(rules.len());
        for (index, rule) in rules.iter().enumerate() {
            parts.push(compile_clause(
                ctx,
                rule,
                &format!("{path}.rules[{index}]"),
            )?);
        }
        let combined = if object["combinator"].as_str() == Some("or") {
            Sql::or(parts)
        } else {
            Sql::and(parts)
        };
        return if object.get("not").and_then(Value::as_bool) == Some(true) {
            Ok(Sql::new(
                format!("not ({})", combined.text),
                combined.params,
            ))
        } else {
            Ok(combined)
        };
    }
    Err(format!(
        "invalid filter query: {path} is neither a predicate nor a group"
    ))
}

fn optional_string(object: &serde_json::Map<String, Value>, key: &str) -> bool {
    object.get(key).is_none_or(Value::is_string)
}

fn validate_predicate(object: &serde_json::Map<String, Value>) -> bool {
    optional_string(object, "id")
        && object.get("negate").is_none_or(Value::is_boolean)
        && object
            .get("field")
            .and_then(Value::as_str)
            .is_some_and(|field| FIELD_IDS.contains(&field))
        && object
            .get("operator")
            .and_then(Value::as_str)
            .is_some_and(|operator| COMPARATOR_IDS.contains(&operator))
        && object.get("value").is_some_and(valid_predicate_value)
}

fn valid_predicate_value(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => true,
        Value::Array(items) => items
            .iter()
            .all(|item| item.is_string() || item.is_number()),
        Value::Object(object) => {
            object.get("hex").is_some_and(Value::is_string)
                && object.get("tolerance").is_some_and(Value::is_number)
        }
    }
}

fn validate_group(object: &serde_json::Map<String, Value>) -> bool {
    if !optional_string(object, "id")
        || !object.get("not").is_none_or(Value::is_boolean)
        || !matches!(
            object.get("combinator").and_then(Value::as_str),
            Some("and" | "or")
        )
    {
        return false;
    }
    object
        .get("rules")
        .and_then(Value::as_array)
        .is_some_and(|rules| rules.iter().all(validate_clause_shape))
}

fn validate_clause_shape(clause: &Value) -> bool {
    let Some(object) = clause.as_object() else {
        return false;
    };
    validate_predicate(object) || validate_group(object)
}

pub(crate) fn valid_group_shape(query: &Value) -> bool {
    query.as_object().is_some_and(validate_group)
}

/** `buildWhere`: an empty non-negated query compiles to nothing (no WHERE
 *  clause); anything else compiles to a boolean SQL fragment. */
pub fn build_where(conn: &Connection, query: &Value) -> DbResult<Option<(String, Vec<SqlValue>)>> {
    let object = query
        .as_object()
        .filter(|object| validate_group(object))
        .ok_or_else(|| "invalid filter query: expected a filter group".to_string())?;
    let rules = object["rules"].as_array().unwrap();
    let negated = object.get("not").and_then(Value::as_bool) == Some(true);
    if rules.is_empty() && !negated {
        return Ok(None);
    }
    let ctx = Ctx::new(conn);
    let compiled = compile_clause(&ctx, query, "query")?;
    Ok(Some((compiled.text, compiled.params)))
}

// ---------- deterministic SQLite functions (pond-schema.ts) ----------

/// HOST_TO_CANONICAL in insertion order; first suffix match wins.
const HOST_TO_CANONICAL: &[(&str, &str)] = &[
    ("x.com", "x.com"),
    ("twitter.com", "x.com"),
    ("instagram.com", "instagram.com"),
    ("pinterest.com", "pinterest.com"),
    ("pin.it", "pinterest.com"),
    ("are.na", "are.na"),
    ("cosmos.so", "cosmos.so"),
    ("tiktok.com", "tiktok.com"),
    ("youtube.com", "youtube.com"),
    ("youtu.be", "youtube.com"),
    ("reddit.com", "reddit.com"),
    ("redd.it", "reddit.com"),
    ("threads.net", "threads.net"),
    ("threads.com", "threads.net"),
    ("github.com", "github.com"),
    ("substack.com", "substack.com"),
    ("tumblr.com", "tumblr.com"),
    ("savee.com", "savee.com"),
    ("savee.it", "savee.com"),
    ("behance.net", "behance.net"),
    ("be.net", "behance.net"),
    ("vimeo.com", "vimeo.com"),
    ("dribbble.com", "dribbble.com"),
    ("drbl.in", "dribbble.com"),
    ("unsplash.com", "unsplash.com"),
    ("bsky.app", "bsky.app"),
    ("marked.dev", "marked.dev"),
    ("linkedin.com", "linkedin.com"),
    ("mymind.com", "mymind.com"),
];

fn canonical_host(hostname: &str) -> String {
    let bare = hostname
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("www."))
        .map_or(hostname, |_| &hostname[4..])
        .to_lowercase();
    if bare.is_empty() {
        return bare;
    }
    if let Some((_, canonical)) = HOST_TO_CANONICAL.iter().find(|(host, _)| *host == bare) {
        return (*canonical).to_string();
    }
    for (owned, canonical) in HOST_TO_CANONICAL {
        if bare.ends_with(&format!(".{owned}")) {
            return (*canonical).to_string();
        }
    }
    bare
}

fn domain_from_url(raw_url: Option<&str>) -> Option<String> {
    let raw_url = raw_url?;
    if raw_url.trim().is_empty() {
        return None;
    }
    let host = url::Url::parse(raw_url).ok()?.host_str()?.to_string();
    let canonical = canonical_host(&host);
    if canonical.is_empty() {
        None
    } else {
        Some(canonical)
    }
}

fn source_identity(site_name: Option<&str>, source: Option<&str>, url: Option<&str>) -> String {
    if let Some(site) = site_name
        && !site.trim().is_empty()
    {
        return canonical_host(site.trim());
    }
    if source == Some("local") {
        return "local".to_string();
    }
    if let Some(host) = domain_from_url(url) {
        return host;
    }
    source.unwrap_or_default().to_lowercase()
}

fn seeded_order_key(id: &str, seed: &str) -> i64 {
    let mut hash = 2_166_136_261_u32;
    for character in format!("{seed}\0{id}").chars() {
        hash = (hash ^ character as u32).wrapping_mul(16_777_619);
    }
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85_eb_ca_6b);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xc2_b2_ae_35);
    i64::from(hash ^ (hash >> 16))
}

fn text_arg(ctx: &rusqlite::functions::Context<'_>, index: usize) -> Option<String> {
    match ctx.get_raw(index) {
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// Register the deterministic SQLite functions structured filters need.
pub fn register_functions(conn: &Connection) -> DbResult<()> {
    conn.create_scalar_function(
        "pond_source_identity",
        3,
        FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8,
        |ctx| {
            Ok(source_identity(
                text_arg(ctx, 0).as_deref(),
                text_arg(ctx, 1).as_deref(),
                text_arg(ctx, 2).as_deref(),
            ))
        },
    )
    .map_err(|error| format!("register pond_source_identity: {error}"))?;
    conn.create_scalar_function(
        "pond_order_key",
        2,
        FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8,
        |ctx| {
            let (Some(id), Some(seed)) = (text_arg(ctx, 0), text_arg(ctx, 1)) else {
                return Ok(0_i64);
            };
            Ok(seeded_order_key(&id, &seed))
        },
    )
    .map_err(|error| format!("register pond_order_key: {error}"))?;
    conn.create_scalar_function(
        "pond_color_near",
        3,
        FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8,
        |ctx| {
            let Some(hex) = text_arg(ctx, 1) else {
                return Ok(0_i64);
            };
            let Some(palette) = text_arg(ctx, 0) else {
                return Ok(0_i64);
            };
            let tolerance = match ctx.get_raw(2) {
                ValueRef::Integer(value) => value as f64,
                ValueRef::Real(value) => value,
                _ => return Ok(0_i64),
            };
            let colors = serde_json::from_str::<Value>(&palette)
                .ok()
                .and_then(|parsed| {
                    parsed.as_array().map(|items| {
                        items
                            .iter()
                            .map(|item| item.as_str().map(str::to_string))
                            .collect::<Option<Vec<_>>>()
                    })
                })
                .flatten();
            let Some(colors) = colors else {
                return Ok(0_i64);
            };
            Ok(i64::from(color_near(&hex, &colors, tolerance)))
        },
    )
    .map_err(|error| format!("register pond_color_near: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params_from_iter;
    use serde_json::{Map, json};

    const FIXTURE_COLUMNS: &[&str] = &[
        "id",
        "title",
        "tags",
        "list_kinds",
        "files",
        "source",
        "site_name",
        "url",
        "media_type",
        "raw_json",
        "raw_slim",
        "width",
        "height",
        "rating",
        "favorite",
        "notes",
        "description",
        "caption",
        "transcript",
        "sensitive_score",
        "dominant_colors",
        "saved_at",
        "published_at",
        "taken_at",
        "created_at",
        "imported_from",
        "inbox_state",
        "account_id",
        "author",
        "font_activated",
        "file_size",
        "focal_length",
        "aperture",
        "iso",
        "camera_make",
        "camera_model",
        "lens_model",
    ];

    fn insert(conn: &Connection, id: &str, fields: &Value) {
        let object: &Map<String, Value> = fields.as_object().unwrap();
        let mut columns = vec!["id".to_string()];
        let mut params = vec![SqlValue::Text(id.to_string())];
        for (key, value) in object {
            columns.push(key.clone());
            params.push(match value {
                Value::Null => SqlValue::Null,
                Value::Bool(flag) => SqlValue::Integer(i64::from(*flag)),
                Value::Number(number) => number
                    .as_i64()
                    .map(SqlValue::Integer)
                    .unwrap_or_else(|| SqlValue::Real(number.as_f64().unwrap())),
                Value::String(text) => SqlValue::Text(text.clone()),
                other => SqlValue::Text(serde_json::to_string(other).unwrap()),
            });
        }
        let placeholders = vec!["?"; columns.len()].join(",");
        conn.execute(
            &format!(
                "INSERT INTO saves ({}) VALUES ({placeholders})",
                columns.join(",")
            ),
            params_from_iter(params.iter()),
        )
        .unwrap();
    }

    #[test]
    fn seeded_order_key_matches_upstream_hashing() {
        let conn = Connection::open_in_memory().unwrap();
        register_functions(&conn).unwrap();
        for (id, seed, expected) in [
            ("abc", "pond", 329_477_584_i64),
            ("01M9XMRCS09R0ZW3F7PZZCN98F", "pond", 1_740_251_847_i64),
            ("xyz", "seed", 3_377_762_643_i64),
        ] {
            let actual = conn
                .query_row(
                    "SELECT pond_order_key(?, ?)",
                    rusqlite::params![id, seed],
                    |row| row.get::<usize, i64>(0),
                )
                .unwrap();
            assert_eq!(actual, expected, "{id}/{seed}");
        }
    }

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        register_functions(&conn).unwrap();
        // Numeric columns need real affinity, or SQLite compares bound
        // integers against TEXT values lexicographically.
        conn.execute_batch(&format!(
            "CREATE TABLE saves ({});
             CREATE TABLE save_folders (save_id TEXT, folder_id TEXT);",
            FIXTURE_COLUMNS
                .iter()
                .map(|column| {
                    let kind = match *column {
                        "width" | "height" | "rating" | "favorite" | "saved_at"
                        | "published_at" | "taken_at" | "created_at" | "font_activated"
                        | "file_size" | "iso" => "INTEGER",
                        "sensitive_score" | "focal_length" | "aperture" => "REAL",
                        _ => "TEXT",
                    };
                    format!("{column} {kind}")
                })
                .collect::<Vec<_>>()
                .join(",")
        ))
        .unwrap();
        insert(
            &conn,
            "cat",
            &json!({
                "title": "Black cat food", "tags": ["Design", "blue"],
                "width": 2100, "height": 900, "sensitive_score": 0.91,
                "dominant_colors": ["#0000ff"], "favorite": 0, "saved_at": 100,
                "source": "local", "url": "", "media_type": "image",
                "files": [{"path": "a.png", "kind": "image"}], "notes": "cat note",
            }),
        );
        insert(
            &conn,
            "dog",
            &json!({
                "title": "Black dog store", "tags": ["design", "blue", "extra"],
                "width": 1600, "height": 900, "sensitive_score": 0.55,
                "favorite": 1, "rating": 4, "saved_at": 200, "source": "local",
                "url": "", "media_type": "image", "description": "dog desc",
                "files": [{"path": "b.jpg", "kind": "image"}],
            }),
        );
        insert(
            &conn,
            "none",
            &json!({
                "tags": [], "saved_at": 50, "source": "local", "url": "",
                "files": [],
            }),
        );
        insert(
            &conn,
            "shop",
            &json!({
                "title": "Kind of Blue", "saved_at": 300, "source": "web",
                "site_name": "example.com",
                "url": "https://example.com/records/kind-of-blue",
                "media_type": "link", "sensitive_score": 0.1,
                "raw_json": {"capture": {"extras": {"product": true}}},
                "taken_at": 100,
            }),
        );
        insert(
            &conn,
            "site",
            &json!({
                "title": "Example", "saved_at": 400, "source": "web",
                "site_name": "example.com", "url": "https://example.com",
                "media_type": "link",
            }),
        );
        insert(
            &conn,
            "tw-url",
            &json!({
                "title": "Tweet", "saved_at": 800, "source": "twitter",
                "url": "https://twitter.com/b/status/2", "media_type": "video",
                "list_kinds": ["Read Later"], "font_activated": 0,
                "files": [{"path": "c.mp4", "family": "Inter", "bpm": 120}],
            }),
        );
        insert(
            &conn,
            "post-a",
            &json!({
                "saved_at": 500, "source": "instagram", "media_type": "image",
                "raw_slim": {"split": {"sourceId": "DAbC", "media": [0]}},
            }),
        );
        insert(
            &conn,
            "post-b",
            &json!({
                "saved_at": 600, "source": "instagram", "media_type": "image",
                "raw_slim": {"split": {"sourceId": "DAbC", "media": [1]}},
            }),
        );
        insert(
            &conn,
            "other",
            &json!({
                "saved_at": 700, "source": "instagram", "media_type": "image",
                "raw_slim": {"split": {"sourceId": "dabc", "media": [0]}},
            }),
        );
        insert(
            &conn,
            "recent",
            &json!({
                "title": "Recent thing", "source": "local", "media_type": "text",
            }),
        );
        // Local midnight plus one second, matching the JS "today" boundary.
        conn.execute(
            "UPDATE saves SET saved_at = CAST(ROUND((julianday('now','localtime','start of day') \
             - 2440587.5) * 86400000.0) AS INTEGER) + 1000 WHERE id = 'recent'",
            [],
        )
        .unwrap();
        for (save, folder) in [("cat", "FolderA"), ("dog", "FolderA"), ("dog", "FolderB")] {
            conn.execute(
                "INSERT INTO save_folders (save_id, folder_id) VALUES (?, ?)",
                [save, folder],
            )
            .unwrap();
        }
        conn
    }

    /// `WHERE {compiled}` against the fixture; `None` (empty query) selects all.
    fn filtered_ids(conn: &Connection, query: Value) -> DbResult<Vec<String>> {
        let Some((clause, params)) = build_where(conn, &query)? else {
            return Ok(all_ids(conn));
        };
        let mut statement = conn
            .prepare(&format!("SELECT id FROM saves WHERE {clause} ORDER BY id"))
            .unwrap();
        let rows = statement
            .query_map(params_from_iter(params.iter()), |row| {
                row.get::<usize, String>(0)
            })
            .unwrap();
        Ok(rows.collect::<Result<_, _>>().unwrap())
    }

    fn all_ids(conn: &Connection) -> Vec<String> {
        let mut statement = conn.prepare("SELECT id FROM saves ORDER BY id").unwrap();
        statement
            .query_map([], |row| row.get::<usize, String>(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn group(combinator: &str, rules: Value) -> Value {
        json!({ "combinator": combinator, "rules": rules })
    }

    fn rule(field: &str, operator: &str, value: Value) -> Value {
        json!({ "field": field, "operator": operator, "value": value })
    }

    #[test]
    fn json_array_fields_cover_some_every_exact_none_empty() {
        let conn = fixture();
        let some = filtered_ids(
            &conn,
            group("and", json!([rule("tags", "some", json!(["BLUE"]))])),
        )
        .unwrap();
        assert_eq!(some, ["cat", "dog"]);
        let every = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("tags", "every", json!(["design", "blue"]))]),
            ),
        )
        .unwrap();
        assert_eq!(every, ["cat", "dog"]);
        let exact = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("tags", "exact", json!(["Design", "blue", "blue"]))]),
            ),
        )
        .unwrap();
        assert_eq!(exact, ["cat"]);
        let none = filtered_ids(
            &conn,
            group("and", json!([rule("tags", "none", json!(["blue"]))])),
        )
        .unwrap();
        assert_eq!(
            none,
            [
                "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        // `not exists json_each` treats both [] and NULL tags as empty.
        let empty = filtered_ids(
            &conn,
            group("and", json!([rule("tags", "empty", json!(true))])),
        )
        .unwrap();
        assert_eq!(
            empty,
            [
                "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        // An emptied value list degrades the way upstream does.
        let none_list = filtered_ids(
            &conn,
            group("and", json!([rule("tags", "none", json!([]))])),
        )
        .unwrap();
        assert_eq!(none_list, all_ids(&conn));
        let some_empty = filtered_ids(
            &conn,
            group("and", json!([rule("tags", "some", json!([]))])),
        )
        .unwrap();
        assert!(some_empty.is_empty());
        // `list` shares the same JSON-array path over list_kinds.
        let list = filtered_ids(
            &conn,
            group("and", json!([rule("list", "some", json!(["read later"]))])),
        )
        .unwrap();
        assert_eq!(list, ["tw-url"]);
    }

    #[test]
    fn folder_field_matches_membership_semantics() {
        let conn = fixture();
        let some = filtered_ids(
            &conn,
            group("and", json!([rule("folder", "some", json!(["FOLDERA"]))])),
        )
        .unwrap();
        assert_eq!(some, ["cat", "dog"]);
        let every = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("folder", "every", json!(["foldera", "folderb"]))]),
            ),
        )
        .unwrap();
        assert_eq!(every, ["dog"]);
        let exact = filtered_ids(
            &conn,
            group("and", json!([rule("folder", "exact", json!(["foldera"]))])),
        )
        .unwrap();
        assert_eq!(exact, ["cat"]);
        let none = filtered_ids(
            &conn,
            group("and", json!([rule("folder", "none", json!(["foldera"]))])),
        )
        .unwrap();
        assert_eq!(
            none,
            [
                "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        let empty = filtered_ids(
            &conn,
            group("and", json!([rule("folder", "empty", json!(true))])),
        )
        .unwrap();
        assert_eq!(empty, none);
        // `exact` with an empty list means "no folders at all".
        let exact_empty = filtered_ids(
            &conn,
            group("and", json!([rule("folder", "exact", json!([]))])),
        )
        .unwrap();
        assert_eq!(exact_empty, none);
        let every_empty = filtered_ids(
            &conn,
            group("and", json!([rule("folder", "every", json!([]))])),
        )
        .unwrap();
        assert_eq!(every_empty, all_ids(&conn));
    }

    #[test]
    fn scalar_strings_enums_and_null_coalesce() {
        let conn = fixture();
        let contains = filtered_ids(
            &conn,
            group("and", json!([rule("title", "contains", json!("cat"))])),
        )
        .unwrap();
        assert_eq!(contains, ["cat"]);
        // `neq` includes rows whose column is NULL, unlike `eq` inverted.
        let neq = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("title", "neq", json!("black cat food"))]),
            ),
        )
        .unwrap();
        assert_eq!(
            neq,
            [
                "dog", "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        let eq = filtered_ids(
            &conn,
            group("and", json!([rule("title", "eq", json!("BLACK CAT FOOD"))])),
        )
        .unwrap();
        // The title projection and the bound value are both lowercased.
        assert_eq!(eq, ["cat"]);
        let in_list = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("title", "in", json!(["black cat food", "example"]))]),
            ),
        )
        .unwrap();
        assert_eq!(in_list, ["cat", "site"]);
        // The `type` projection maps web+product to product, web to link.
        let product = filtered_ids(
            &conn,
            group("and", json!([rule("type", "eq", json!("product"))])),
        )
        .unwrap();
        assert_eq!(product, ["shop"]);
        let link = filtered_ids(
            &conn,
            group("and", json!([rule("type", "eq", json!("link"))])),
        )
        .unwrap();
        assert_eq!(link, ["site"]);
        // `nin` keeps NULL media types.
        let nin = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("type", "nin", json!(["image", "video", "text"]))]),
            ),
        )
        .unwrap();
        assert_eq!(nin, ["none", "shop", "site"]);
    }

    #[test]
    fn source_identity_uses_canonical_hosts() {
        let conn = fixture();
        // site_name wins: "example.com"; url-only twitter row canonicalizes.
        let x = filtered_ids(
            &conn,
            group("and", json!([rule("source", "eq", json!("x.com"))])),
        )
        .unwrap();
        assert_eq!(x, ["tw-url"]);
        let example = filtered_ids(
            &conn,
            group("and", json!([rule("source", "eq", json!("example.com"))])),
        )
        .unwrap();
        assert_eq!(example, ["shop", "site"]);
        // Bare source fallback for local rows is the literal "local".
        let local = filtered_ids(
            &conn,
            group("and", json!([rule("source", "eq", json!("local"))])),
        )
        .unwrap();
        assert_eq!(local, ["cat", "dog", "none", "recent"]);
        // instagram rows have no site or URL host, so they fall back to the
        // source string "instagram", not the canonical "instagram.com".
        let ig = filtered_ids(
            &conn,
            group("and", json!([rule("source", "eq", json!("instagram.com"))])),
        )
        .unwrap();
        assert!(ig.is_empty());
    }

    #[test]
    fn numbers_booleans_and_null_handling() {
        let conn = fixture();
        // rating projection coalesces NULL to 0.
        let unrated =
            filtered_ids(&conn, group("and", json!([rule("rating", "eq", json!(0))]))).unwrap();
        assert_eq!(
            unrated,
            [
                "cat", "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        let rated = filtered_ids(
            &conn,
            group("and", json!([rule("rating", "gte", json!(4))])),
        )
        .unwrap();
        assert_eq!(rated, ["dog"]);
        // A boolean rule value binds 1/0 like upstream.
        let favorites = filtered_ids(
            &conn,
            group("and", json!([rule("favorite", "eq", json!(true))])),
        )
        .unwrap();
        assert_eq!(favorites, ["dog"]);
        // `favorite = 0` is NULL on every row without an explicit flag, and
        // the `coalesce((expr), 0)` wrapper turns that NULL into a miss.
        let not_favorite = filtered_ids(
            &conn,
            group("and", json!([rule("favorite", "eq", json!(false))])),
        )
        .unwrap();
        assert_eq!(not_favorite, ["cat"]);
        // String right-hand sides go through parseFloat for number fields.
        let coerced = filtered_ids(
            &conn,
            group("and", json!([rule("rating", "gte", json!("3.5"))])),
        )
        .unwrap();
        assert_eq!(coerced, ["dog"]);
    }

    #[test]
    fn date_fields_support_numbers_today_durations_and_iso_strings() {
        let conn = fixture();
        let recent = filtered_ids(
            &conn,
            group("and", json!([rule("savedAt", "gte", json!("today"))])),
        )
        .unwrap();
        assert_eq!(recent, ["recent"]);
        let last_day = filtered_ids(
            &conn,
            group("and", json!([rule("savedAt", "gte", json!("-P1D"))])),
        )
        .unwrap();
        assert_eq!(last_day, ["recent"]);
        let window = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("savedAt", "between", json!([100, 300]))]),
            ),
        )
        .unwrap();
        assert_eq!(window, ["cat", "dog", "shop"]);
        // `takenAt` is not a date field upstream: strings hit parseFloat.
        let quirk = filtered_ids(
            &conn,
            group("and", json!([rule("takenAt", "gte", json!("50abc"))])),
        )
        .unwrap();
        assert_eq!(quirk, ["shop"]);
        // modifiedAt coalesces created_at over saved_at.
        let modified = filtered_ids(
            &conn,
            group("and", json!([rule("modifiedAt", "gte", json!(700))])),
        )
        .unwrap();
        assert_eq!(modified, ["other", "recent", "tw-url"]);
    }

    #[test]
    fn optional_fields_and_aspect_shape_and_format() {
        let conn = fixture();
        let has_note = filtered_ids(
            &conn,
            group("and", json!([rule("note", "exists", json!(true))])),
        )
        .unwrap();
        assert_eq!(has_note, ["cat", "dog"]);
        let no_note = filtered_ids(
            &conn,
            group("and", json!([rule("note", "exists", json!(false))])),
        )
        .unwrap();
        assert_eq!(
            no_note,
            [
                "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        let url = filtered_ids(
            &conn,
            group("and", json!([rule("url", "contains", json!("EXAMPLE"))])),
        )
        .unwrap();
        assert_eq!(url, ["shop", "site"]);
        // 2100/900 is within 6% of 21:9; 1600/900 is 16:9.
        let wide = filtered_ids(
            &conn,
            group("and", json!([rule("aspect", "eq", json!("21:9"))])),
        )
        .unwrap();
        assert_eq!(wide, ["cat"]);
        let not_wide = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("aspect", "nin", json!(["21:9", "16:9"]))]),
            ),
        )
        .unwrap();
        assert_eq!(
            not_wide,
            [
                "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        let landscape = filtered_ids(
            &conn,
            group("and", json!([rule("shape", "eq", json!("landscape"))])),
        )
        .unwrap();
        assert_eq!(landscape, ["dog"]);
        let pano = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule("shape", "eq", json!("panoramic-landscape"))]),
            ),
        )
        .unwrap();
        assert_eq!(pano, ["cat"]);
        let png = filtered_ids(
            &conn,
            group("and", json!([rule("format", "some", json!([".PNG"]))])),
        )
        .unwrap();
        assert_eq!(png, ["cat"]);
        let no_png = filtered_ids(
            &conn,
            group("and", json!([rule("format", "none", json!(["png"]))])),
        )
        .unwrap();
        assert_eq!(
            no_png,
            [
                "dog", "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
    }

    #[test]
    fn post_and_color_use_their_special_paths() {
        let conn = fixture();
        let post = filtered_ids(
            &conn,
            group("and", json!([rule("post", "eq", json!("instagram:DAbC"))])),
        )
        .unwrap();
        assert_eq!(post, ["post-a", "post-b"]);
        // Source IDs are case-sensitive: "dabc" is a different post.
        let other = filtered_ids(
            &conn,
            group("and", json!([rule("post", "eq", json!("instagram:dabc"))])),
        )
        .unwrap();
        assert_eq!(other, ["other"]);
        let rest = filtered_ids(
            &conn,
            group("and", json!([rule("post", "neq", json!("instagram:DAbC"))])),
        )
        .unwrap();
        assert_eq!(
            rest,
            [
                "cat", "dog", "none", "other", "recent", "shop", "site", "tw-url"
            ]
        );
        let blue = filtered_ids(
            &conn,
            group(
                "and",
                json!([rule(
                    "color",
                    "near",
                    json!({"hex": "#0000ff", "tolerance": 20})
                )]),
            ),
        )
        .unwrap();
        assert_eq!(blue, ["cat"]);
        // The string form uses the default 60 tolerance.
        let blue_default = filtered_ids(
            &conn,
            group("and", json!([rule("color", "near", json!("#0000FF"))])),
        )
        .unwrap();
        assert_eq!(blue_default, ["cat"]);
    }

    #[test]
    fn nested_groups_negation_and_schema_edge_cases() {
        let conn = fixture();
        // Mirrors the upstream filter-correctness negated-OR query.
        let nested = filtered_ids(
            &conn,
            json!({
                "combinator": "or",
                "not": true,
                "rules": [
                    rule("title", "contains", json!("cat")),
                    {
                        "combinator": "and",
                        "not": true,
                        "rules": [
                            rule("tags", "exact", json!(["DESIGN", "blue", "blue"])),
                        ],
                    },
                ],
            }),
        )
        .unwrap();
        assert!(nested.is_empty());
        // An empty negated group compiles to 0: no rows.
        let negated_empty = filtered_ids(
            &conn,
            json!({ "combinator": "and", "not": true, "rules": [] }),
        )
        .unwrap();
        assert!(negated_empty.is_empty());
        // Predicate `negate` wraps `not (...)`.
        let negated = filtered_ids(
            &conn,
            group(
                "and",
                json!([{
                    "field": "title",
                    "operator": "contains",
                    "value": "cat",
                    "negate": true,
                }]),
            ),
        )
        .unwrap();
        assert_eq!(
            negated,
            [
                "dog", "none", "other", "post-a", "post-b", "recent", "shop", "site", "tw-url"
            ]
        );
        // Zod unions try predicate first, so a bad field on a group-shaped
        // object is still a group, not an error.
        let ambiguous = filtered_ids(
            &conn,
            json!({
                "combinator": "and",
                "rules": [{ "field": "bogus", "combinator": "and", "rules": [] }],
            }),
        )
        .unwrap();
        assert_eq!(ambiguous, all_ids(&conn));
        // The empty query adds no clause at all.
        assert_eq!(build_where(&conn, &group("and", json!([]))).unwrap(), None);
    }

    #[test]
    fn unsupported_and_invalid_filters_fail_loudly() {
        let conn = fixture();
        let assert_error = |query: Value, expected: &str| {
            let error = build_where(&conn, &query).unwrap_err();
            assert!(error.starts_with(expected), "{error} !~ {expected}");
        };
        assert_error(
            group("and", json!([rule("title", "near", json!("x"))])),
            "Unsupported filter: title near",
        );
        assert_error(
            group("and", json!([rule("favorite", "neq", json!(false))])),
            "Unsupported filter: favorite neq",
        );
        assert_error(
            group("and", json!([rule("color", "eq", json!("#fff"))])),
            "Unsupported filter: color eq",
        );
        assert_error(
            group("and", json!([rule("tags", "some", json!("blue"))])),
            "Invalid filter: tags some",
        );
        assert_error(
            group("and", json!([rule("rating", "gt", json!("zzz"))])),
            "Invalid filter: rating gt",
        );
        assert_error(
            group("and", json!([rule("savedAt", "between", json!([1]))])),
            "Invalid filter: savedAt between",
        );
        assert_error(
            group("and", json!([rule("aspect", "eq", json!("bogus"))])),
            "Invalid filter: aspect eq",
        );
        assert_error(
            group(
                "and",
                json!([rule(
                    "color",
                    "near",
                    json!({"hex": "not-a-hex", "tolerance": 20})
                )]),
            ),
            "Invalid filter: color near",
        );
        assert_error(
            group("and", json!([rule("post", "eq", json!("nocolon"))])),
            "Invalid filter: post eq",
        );
        // Schema-level failures (what upstream's ZodError rejects).
        assert_error(json!("not a query"), "invalid filter query");
        assert_error(Value::Null, "invalid filter query");
        assert_error(json!({ "rules": [] }), "invalid filter query");
        assert_error(
            group(
                "and",
                json!([{ "field": "bogus", "operator": "eq", "value": 1 }]),
            ),
            "invalid filter query",
        );
        assert_error(
            group("and", json!([{ "field": "title", "operator": "eq" }])),
            "invalid filter query",
        );
        assert_error(
            group("and", json!([rule("title", "bogusOp", json!("x"))])),
            "invalid filter query",
        );
    }
}
