pub mod filters;
pub mod keyword;

use rusqlite::{Connection, OptionalExtension, Row, params_from_iter, types::Value as SqlValue};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub type DbResult<T> = Result<T, String>;

fn db_error(error: impl std::fmt::Display) -> String {
    format!("SQLite query failed: {error}")
}

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Integer,
    Real,
    Bool,
    Json,
}

struct Column {
    sql: &'static str,
    wire: &'static str,
    kind: Kind,
}

const fn col(sql: &'static str, wire: &'static str, kind: Kind) -> Column {
    Column { sql, wire, kind }
}

/** Mirrors `SAVE_LIST_COLUMNS` in the upstream main process: raw_json, embedding,
 * clip_embedding, and transcript are deliberately excluded; raw_slim is renamed to rawJson. */
const SAVE_COLUMNS: &[Column] = &[
    col("id", "id", Kind::Text),
    col("source", "source", Kind::Text),
    col("source_id", "sourceId", Kind::Text),
    col("account_id", "accountId", Kind::Text),
    col("imported_from", "importedFrom", Kind::Text),
    col("url", "url", Kind::Text),
    col("title", "title", Kind::Text),
    col("description", "description", Kind::Text),
    col("author", "author", Kind::Text),
    col("lang", "lang", Kind::Text),
    col("site_name", "siteName", Kind::Text),
    col("published_at", "publishedAt", Kind::Integer),
    col("notes", "notes", Kind::Text),
    col("media_url", "mediaUrl", Kind::Text),
    col("media_type", "mediaType", Kind::Text),
    col("raw_slim", "rawJson", Kind::Json),
    col("tags", "tags", Kind::Json),
    col("list_kinds", "listKinds", Kind::Json),
    col("files", "files", Kind::Json),
    col("cover_index", "coverIndex", Kind::Integer),
    col("width", "width", Kind::Integer),
    col("height", "height", Kind::Integer),
    col("file_size", "fileSize", Kind::Integer),
    col("container", "container", Kind::Text),
    col("video_codec", "videoCodec", Kind::Text),
    col("audio_codec", "audioCodec", Kind::Text),
    col("bitrate", "bitrate", Kind::Integer),
    col("color_space", "colorSpace", Kind::Text),
    col("camera_make", "cameraMake", Kind::Text),
    col("camera_model", "cameraModel", Kind::Text),
    col("lens_model", "lensModel", Kind::Text),
    col("focal_length", "focalLength", Kind::Real),
    col("aperture", "aperture", Kind::Real),
    col("exposure_time", "exposureTime", Kind::Text),
    col("iso", "iso", Kind::Integer),
    col("taken_at", "takenAt", Kind::Integer),
    col("metadata_version", "metadataVersion", Kind::Integer),
    col("phash", "phash", Kind::Text),
    col("blurhash", "blurhash", Kind::Text),
    col("embedding_model", "embeddingModel", Kind::Text),
    col("embedding_input", "embeddingInput", Kind::Text),
    col("caption", "caption", Kind::Text),
    col("caption_model", "captionModel", Kind::Text),
    col("ocr_text", "ocrText", Kind::Text),
    col("ocr_model", "ocrModel", Kind::Text),
    col("transcript_model", "transcriptModel", Kind::Text),
    col("clip_model", "clipModel", Kind::Text),
    col("aesthetic", "aesthetic", Kind::Json),
    col("aesthetic_model", "aestheticModel", Kind::Text),
    col("sensitive_score", "sensitiveScore", Kind::Real),
    col("sensitive_model", "sensitiveModel", Kind::Text),
    col("auto_title_model", "autoTitleModel", Kind::Text),
    col("suggested_tags", "suggestedTags", Kind::Json),
    col("suggested_tags_model", "suggestedTagsModel", Kind::Text),
    col("rating", "rating", Kind::Integer),
    col("favorite", "favorite", Kind::Bool),
    col("inbox_state", "inboxState", Kind::Text),
    col("inbox_until", "inboxUntil", Kind::Integer),
    col("rotate", "rotate", Kind::Integer),
    col("flip_x", "flipX", Kind::Bool),
    col("flip_y", "flipY", Kind::Bool),
    col("crop", "crop", Kind::Json),
    col("dominant_colors", "dominantColors", Kind::Json),
    col("primary_color", "primaryColor", Kind::Text),
    col("font_activated", "fontActivated", Kind::Bool),
    col("status", "status", Kind::Text),
    col("ingest_started_at", "ingestStartedAt", Kind::Integer),
    col("ingest_completed_at", "ingestCompletedAt", Kind::Integer),
    col("deleted_at", "deletedAt", Kind::Integer),
    col("edited_at", "editedAt", Kind::Integer),
    col("saved_at", "savedAt", Kind::Integer),
    col("created_at", "createdAt", Kind::Integer),
];

fn projection(columns: &[Column]) -> String {
    columns
        .iter()
        .map(|column| format!("\"{}\"", column.sql))
        .collect::<Vec<_>>()
        .join(", ")
}

fn json_column(row: &Row<'_>, index: usize) -> rusqlite::Result<Value> {
    let text = row.get::<usize, Option<String>>(index)?;
    text.map_or(Ok(Value::Null), |text| {
        serde_json::from_str::<Value>(&text).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })
    })
}

fn save_from_row(row: &Row<'_>) -> rusqlite::Result<Value> {
    let mut out = Map::new();
    for (index, column) in SAVE_COLUMNS.iter().enumerate() {
        let value = match column.kind {
            Kind::Text => row
                .get::<usize, Option<String>>(index)?
                .map_or(Value::Null, Value::String),
            Kind::Integer => row
                .get::<usize, Option<i64>>(index)?
                .map_or(Value::Null, |value| json!(value)),
            Kind::Real => row
                .get::<usize, Option<f64>>(index)?
                .map_or(Value::Null, |value| json!(value)),
            Kind::Bool => row
                .get::<usize, Option<i64>>(index)?
                .map_or(Value::Null, |value| Value::Bool(value == 1)),
            Kind::Json => json_column(row, index)?,
        };
        let value = if matches!(column.wire, "savedAt" | "createdAt") && value.is_null() {
            json!(0)
        } else {
            value
        };
        out.insert(column.wire.to_string(), value);
    }
    Ok(Value::Object(out))
}

const TASK_COLUMNS: &[Column] = &[
    col("op", "op", Kind::Text),
    col("status", "status", Kind::Text),
    col("attempts", "attempts", Kind::Integer),
    col("max_attempts", "maxAttempts", Kind::Integer),
    col("generation_id", "generationId", Kind::Text),
    col("deferred_reason", "deferredReason", Kind::Text),
    col("last_error", "lastError", Kind::Text),
    col("next_run_at", "nextRunAt", Kind::Integer),
    col("lease_expires_at", "leaseExpiresAt", Kind::Integer),
    col("failed_at", "failedAt", Kind::Integer),
    col("completed_at", "completedAt", Kind::Integer),
    col("updated_at", "updatedAt", Kind::Integer),
];

fn task_from_row(row: &Row<'_>) -> rusqlite::Result<(String, String, Value)> {
    let save_id = row.get::<usize, String>(0)?;
    let op = row.get::<usize, String>(1)?;
    let mut out = Map::new();
    for (column_index, column) in TASK_COLUMNS.iter().enumerate() {
        let index = column_index + 1;
        let value = match column.kind {
            Kind::Text => row
                .get::<usize, Option<String>>(index)?
                .map_or(Value::Null, Value::String),
            Kind::Integer => row
                .get::<usize, Option<i64>>(index)?
                .map_or(Value::Null, |value| json!(value)),
            _ => unreachable!("task columns only use text and integer kinds"),
        };
        out.insert(column.wire.to_string(), value);
    }
    for key in ["nextRunAt", "updatedAt"] {
        if out.get(key).is_none_or(Value::is_null) {
            out.insert(key.to_string(), json!(0));
        }
    }
    let payload_index = TASK_COLUMNS.len() + 1;
    let payload = row
        .get::<usize, Option<String>>(payload_index)?
        .map(|text| {
            serde_json::from_str::<Value>(&text).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    payload_index,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })
        })
        .transpose()?;
    let interactive = payload
        .and_then(|payload| {
            payload
                .get("priority")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .as_deref()
        == Some("interactive");
    if interactive {
        out.insert("interactive".to_string(), Value::Bool(true));
    }
    Ok((save_id, op, Value::Object(out)))
}

fn op_order(op: &str) -> usize {
    const OPS: &[&str] = &[
        "harvest_metadata",
        "capture_tweet",
        "fetch_avatar",
        "render_text_cover",
        "fetch_blobs",
        "archive_page",
        "fetch_video_ytdlp",
        "ensure_poster",
        "finalize",
    ];
    OPS.iter()
        .position(|candidate| *candidate == op)
        .unwrap_or(OPS.len())
}

fn load_tasks(conn: &Connection, ids: &[String]) -> DbResult<HashMap<String, Vec<(usize, Value)>>> {
    let mut grouped: HashMap<String, Vec<(usize, Value)>> = HashMap::new();
    if ids.is_empty() {
        return Ok(grouped);
    }
    for chunk in ids.chunks(10_000) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT save_id, {}, payload FROM tasks WHERE save_id IN ({placeholders})",
            projection(TASK_COLUMNS)
        );
        let mut statement = conn.prepare(&sql).map_err(db_error)?;
        let rows = statement
            .query_map(params_from_iter(chunk.iter()), task_from_row)
            .map_err(db_error)?;
        for row in rows {
            let (save_id, op, task) = row.map_err(db_error)?;
            grouped
                .entry(save_id)
                .or_default()
                .push((op_order(&op), task));
        }
    }
    for tasks in grouped.values_mut() {
        tasks.sort_by_key(|(order, _)| *order);
    }
    Ok(grouped)
}

fn attach_tasks(conn: &Connection, rows: &mut [Value]) -> DbResult<()> {
    let ids = rows
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
        .collect::<Vec<_>>();
    let grouped = load_tasks(conn, &ids)?;
    for row in rows {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        if let Some(tasks) = grouped.get(id) {
            row.as_object_mut().unwrap().insert(
                "tasks".to_string(),
                Value::Array(tasks.iter().map(|(_, task)| task.clone()).collect()),
            );
        }
    }
    Ok(())
}

fn query_save_rows(
    conn: &Connection,
    where_sql: &str,
    order_sql: &str,
    limit: Option<i64>,
    params: Vec<SqlValue>,
) -> DbResult<Vec<Value>> {
    let mut sql = format!(
        "SELECT {} FROM saves {where_sql} {order_sql}",
        projection(SAVE_COLUMNS)
    );
    if let Some(limit) = limit {
        sql.push_str(&format!(" LIMIT {limit}"));
    }
    let mut statement = conn.prepare(&sql).map_err(db_error)?;
    let bind = params_from_iter(params.iter());
    let rows = statement.query_map(bind, save_from_row).map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(out)
}

fn input_array(input: &Value, key: &str) -> Vec<Value> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn note_save_where_sql() -> String {
    const CONTENT: &str = "(select value from json_each(saves.files) where coalesce(json_extract(value, '$.kind'), '') not in (select value from json_each('[\"thumbnail\",\"thumbnail_dark\",\"avatar\",\"source_icon\",\"poster\",\"article\"]')))";
    format!(
        "(lower(coalesce(saves.media_type, '')) = 'text'
          and saves.source not in (select value from json_each('[\"twitter\",\"threads\"]'))
          and (
            exists (select 1 from {CONTENT} as note_file where lower(json_extract(note_file.value, '$.path')) like '%.md' or lower(json_extract(note_file.value, '$.path')) like '%.markdown' or json_extract(note_file.value, '$.kind') = 'locked_note')
            or (saves.source = 'local' and not exists (select 1 from {CONTENT} as note_file))
          ))"
    )
}

fn json_sql_value(value: &Value) -> SqlValue {
    match value {
        Value::Null => SqlValue::Null,
        Value::Bool(value) => SqlValue::Integer(i64::from(*value)),
        Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                SqlValue::Integer(value)
            } else if let Some(value) = value.as_u64() {
                i64::try_from(value)
                    .map_or_else(|_| SqlValue::Real(value as f64), SqlValue::Integer)
            } else {
                SqlValue::Real(value.as_f64().unwrap_or(f64::NAN))
            }
        }
        Value::String(value) => SqlValue::Text(value.clone()),
        _ => SqlValue::Null,
    }
}

fn zod_invalid_cursor_error(received: &str) -> String {
    format!(
        "[\n  {{\n    \"expected\": \"object\",\n    \"code\": \"invalid_type\",\n    \"path\": [\n      \"cursor\"\n    ],\n    \"message\": \"Invalid input: expected object, received {received}\"\n  }}\n]"
    )
}

fn validate_query_cursor_shape(input: &Value) -> DbResult<()> {
    let Some(cursor) = input.get("cursor").filter(|value| !value.is_null()) else {
        return Ok(());
    };
    if cursor.is_object() {
        return Ok(());
    }
    let received = match cursor {
        Value::String(_) => "string",
        Value::Number(_) => "number",
        Value::Bool(_) => "boolean",
        Value::Array(_) => "array",
        Value::Null => "null",
        Value::Object(_) => unreachable!(),
    };
    Err(zod_invalid_cursor_error(received))
}

fn unsupported(feature: &str) -> String {
    format!("cove-shell read-only slice does not implement {feature} yet")
}

pub fn saves_list_page(conn: &Connection, input: &Value) -> DbResult<Value> {
    let requested_limit = input.get("limit").and_then(Value::as_i64).unwrap_or(250);
    let limit = if requested_limit == 0 {
        250
    } else {
        requested_limit
    }
    .clamp(1, 500);
    let cursor = input
        .get("cursor")
        .filter(|value| !value.is_null())
        .and_then(|cursor| {
            let saved_at = cursor.get("savedAt").filter(|value| value.is_number())?;
            let id = cursor
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())?;
            Some((json_sql_value(saved_at), id.to_string()))
        });
    let mut params = Vec::new();
    let where_sql = if let Some((saved_at, id)) = cursor.clone() {
        params.push(saved_at);
        params.push(SqlValue::Text(id));
        "WHERE (saved_at, id) < (?, ?)"
    } else {
        ""
    };
    let rows_plus = query_save_rows(
        conn,
        where_sql,
        "ORDER BY saved_at DESC, id DESC",
        Some(limit + 1),
        params,
    )?;
    let mut rows = rows_plus;
    let extra = rows.len() as i64 > limit;
    if extra {
        rows.truncate(limit as usize);
    }
    attach_tasks(conn, &mut rows)?;
    let next_cursor = if extra {
        rows.last().map(|row| {
            json!({
                "savedAt": row.get("savedAt").cloned().unwrap_or(Value::Null),
                "id": row.get("id").cloned().unwrap_or(Value::Null),
            })
        })
    } else {
        None
    };
    let total = if cursor.is_none() {
        conn.query_row("SELECT COUNT(*) FROM saves", [], |row| {
            row.get::<usize, i64>(0)
        })
        .map_err(db_error)?
        .into()
    } else {
        Value::Null
    };
    Ok(json!({
        "rows": rows,
        "nextCursor": next_cursor,
        "total": total,
    }))
}

fn scope_value<'a>(input: &'a Value, key: &str) -> Option<&'a Value> {
    input
        .get("scope")
        .and_then(Value::as_object)
        .and_then(|scope| scope.get(key))
        .filter(|value| !value.is_null())
}

fn scope_bool(input: &Value, key: &str) -> bool {
    scope_value(input, key)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn scope_array(input: &Value, key: &str) -> Option<Vec<Value>> {
    scope_value(input, key).and_then(Value::as_array).cloned()
}

fn scoped_where(conn: &Connection, input: &Value) -> DbResult<(String, Vec<SqlValue>)> {
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    let deleted_only = scope_bool(input, "deletedOnly");
    if deleted_only {
        clauses.push("deleted_at IS NOT NULL".to_string());
    } else {
        clauses.push("deleted_at IS NULL".to_string());
        clauses.push("status = 'complete'".to_string());
    }
    if let Some(query) = input.get("query")
        && let Some((clause, mut bound)) = filters::build_where(conn, query)?
    {
        clauses.push(clause);
        params.append(&mut bound);
    }
    if input
        .get("keywords")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty())
    {
        return Err(unsupported("keyword search"));
    }
    if scope_bool(input, "untagged") {
        clauses.push("json_array_length(tags) = 0".to_string());
    }
    if scope_bool(input, "uncategorized") {
        clauses.push(
            "NOT EXISTS (SELECT 1 FROM save_folders sf WHERE sf.save_id = saves.id)".to_string(),
        );
    }
    if scope_bool(input, "notes") {
        clauses.push(note_save_where_sql());
    }
    if let Some(inbox) = scope_value(input, "inbox")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        clauses.push("inbox_state = ?".to_string());
        params.push(SqlValue::Text(inbox.to_string()));
    }
    if let Some(source) = scope_value(input, "source")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        clauses.push("lower(source) = ?".to_string());
        params.push(SqlValue::Text(source.to_lowercase()));
    }
    if let Some(tag) = scope_value(input, "tag")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        clauses.push(
            "EXISTS (SELECT 1 FROM json_each(saves.tags) WHERE lower(value) = ?)".to_string(),
        );
        params.push(SqlValue::Text(tag.to_lowercase()));
    }
    if let Some(saved_since) = scope_value(input, "savedSince").and_then(Value::as_i64) {
        clauses.push("saved_at >= ?".to_string());
        params.push(SqlValue::Integer(saved_since));
    }
    if let Some(folder_ids) = scope_array(input, "folderIds") {
        let encoded = serde_json::to_string(&folder_ids).map_err(db_error)?;
        clauses.push(
            "id IN (SELECT sf.save_id FROM save_folders sf WHERE sf.folder_id IN (SELECT value FROM json_each(?)))"
                .to_string(),
        );
        params.push(SqlValue::Text(encoded));
    }
    if let Some(save_ids) = scope_array(input, "saveIds") {
        let encoded = serde_json::to_string(&save_ids).map_err(db_error)?;
        clauses.push("id IN (SELECT value FROM json_each(?))".to_string());
        params.push(SqlValue::Text(encoded));
    }
    Ok((format!("WHERE {}", clauses.join(" AND ")), params))
}

const UNPINNED_RANK: i64 = 1_000_000_000;

fn query_signature(input: &Value) -> String {
    let sort_key = input
        .get("sortKey")
        .and_then(Value::as_str)
        .unwrap_or("undefined");
    let sort_dir = input
        .get("sortDir")
        .and_then(Value::as_str)
        .unwrap_or("undefined");
    let random_seed = input
        .get("randomSeed")
        .and_then(Value::as_str)
        .unwrap_or("pond");
    let order_key = input_array(input, "_manualOrder")
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(",");
    let pin_key =
        serde_json::to_string(&input_array(input, "_pinnedIds")).unwrap_or_else(|_| "[]".into());
    format!("{sort_key}:{sort_dir}:{random_seed}:{order_key}:{pin_key}")
}

pub fn saves_query_page(conn: &Connection, input: &Value, library_id: &str) -> DbResult<Value> {
    query_page_or_ids(conn, input, library_id, true)
}

pub fn saves_query_ids(conn: &Connection, input: &Value, library_id: &str) -> DbResult<Value> {
    query_page_or_ids(conn, input, library_id, false)
}

pub fn saves_query_count(conn: &Connection, input: &Value) -> DbResult<Value> {
    let mut clauses = vec!["deleted_at IS NULL".to_string()];
    let mut params = Vec::new();
    // saves.queryCount catches schema-invalid queries to null upstream, unlike
    // queryPage/queryIds. Shape-valid queries still compile and can fail loudly.
    if input.get("query").is_some_and(filters::valid_group_shape)
        && let Some((clause, mut bound)) =
            filters::build_where(conn, input.get("query").expect("checked query"))?
    {
        clauses.push(clause);
        params.append(&mut bound);
    }
    let count = conn
        .query_row(
            &format!("SELECT COUNT(*) FROM saves WHERE {}", clauses.join(" AND ")),
            params_from_iter(params.iter()),
            |row| row.get::<usize, i64>(0),
        )
        .map_err(db_error)?;
    Ok(json!({ "count": count }))
}

fn query_page_or_ids(
    conn: &Connection,
    input: &Value,
    library_id: &str,
    page: bool,
) -> DbResult<Value> {
    validate_query_cursor_shape(input)?;
    if !input_array(input, "_manualOrder").is_empty() {
        return Err(unsupported("manual ordering"));
    }
    if !input_array(input, "_pinnedIds").is_empty() {
        return Err(unsupported("pinned Saves"));
    }
    let sort_key_input = input.get("sortKey");
    let sort_key = sort_key_input.and_then(Value::as_str).unwrap_or("savedAt");
    let unpinned_recency = match sort_key_input {
        None => true,
        Some(Value::String(key)) => key == "savedAt",
        Some(_) => false,
    };
    const UPSTREAM_SORT_KEYS: &[&str] = &[
        "random",
        "manual",
        "createdAt",
        "deletedAt",
        "editedAt",
        "publishedAt",
        "title",
        "tagName",
        "tagCount",
        "duration",
        "fileSize",
        "rating",
        "fileCount",
        "width",
        "height",
        "dimensions",
        "aspectRatio",
        "creator",
        "source",
        "type",
        "post",
    ];
    if sort_key != "savedAt" && UPSTREAM_SORT_KEYS.contains(&sort_key) {
        return Err(unsupported(&format!("sort key {sort_key}")));
    }
    let sort_dir = input
        .get("sortDir")
        .and_then(Value::as_str)
        .unwrap_or("desc");
    if !matches!(sort_dir, "asc" | "desc") {
        return Err(unsupported("sort direction outside asc/desc"));
    }
    if input
        .get("libraryId")
        .and_then(Value::as_str)
        .is_some_and(|request_library| !request_library.is_empty() && request_library != library_id)
    {
        return Err("library_mismatch: The active Library changed. Run the search again.".into());
    }
    let (where_sql, mut params) = scoped_where(conn, input)?;
    let revision = conn
        .query_row("SELECT total_changes()", [], |row| row.get::<usize, i64>(0))
        .map_err(db_error)?;
    let signature = query_signature(input);
    let count_params = params.clone();
    let cursor = if page {
        input.get("cursor").filter(|value| !value.is_null())
    } else {
        None
    };
    if let Some(cursor) = cursor {
        if cursor.get("libraryId").and_then(Value::as_str) != Some(library_id) {
            return Err(
                "library_mismatch: This cursor belongs to another Library. Run the search again."
                    .into(),
            );
        }
        if cursor.get("sortSignature").and_then(Value::as_str) != Some(signature.as_str()) {
            return Err("stale_cursor: The sort order changed. Run the search again.".into());
        }
    }
    let ascending = sort_dir == "asc";
    let mut cursor_sql = String::new();
    if let Some(cursor) = cursor {
        let value = cursor.get("value").cloned().unwrap_or(Value::Null);
        let id = cursor
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let rank = cursor
            .get("rank")
            .and_then(Value::as_i64)
            .unwrap_or(UNPINNED_RANK);
        let sql_value = json_sql_value(&value);
        let fast_cursor = unpinned_recency && rank == UNPINNED_RANK && !value.is_null();
        if fast_cursor {
            if ascending {
                cursor_sql = " AND (saved_at > ? OR (saved_at = ? AND id < ?))".to_string();
                params.push(sql_value.clone());
                params.push(sql_value);
                params.push(SqlValue::Text(id));
            } else {
                cursor_sql = " AND (saved_at, id) < (?, ?)".to_string();
                params.push(sql_value);
                params.push(SqlValue::Text(id));
            }
        } else {
            let (within_sql, mut within_params) = if value.is_null() {
                (
                    "saved_at IS NULL AND id < ?".to_string(),
                    vec![SqlValue::Text(id)],
                )
            } else {
                let comparison = if ascending { ">" } else { "<" };
                (
                    format!(
                        "saved_at IS NULL OR saved_at {comparison} ? OR (saved_at = ? AND id < ?)"
                    ),
                    vec![sql_value.clone(), sql_value, SqlValue::Text(id)],
                )
            };
            cursor_sql =
                format!(" AND ({UNPINNED_RANK} > ? OR ({UNPINNED_RANK} = ? AND ({within_sql})))");
            params.push(SqlValue::Integer(rank));
            params.push(SqlValue::Integer(rank));
            params.append(&mut within_params);
        }
    }
    let direction = if ascending { "ASC" } else { "DESC" };
    let order_sql = if unpinned_recency {
        format!("ORDER BY saved_at {direction}, id DESC")
    } else {
        format!("ORDER BY (saved_at IS NULL) ASC, saved_at {direction}, id DESC")
    };
    let where_with_cursor = where_sql.clone() + &cursor_sql;
    if page {
        let limit = input
            .get("limit")
            .and_then(Value::as_i64)
            .unwrap_or(250)
            .clamp(1, 500);
        let total_sql = format!("SELECT COUNT(*) FROM saves {where_sql}");
        let tx = conn.unchecked_transaction().map_err(db_error)?;
        let total = tx
            .query_row(&total_sql, params_from_iter(count_params.iter()), |row| {
                row.get::<usize, i64>(0)
            })
            .map_err(db_error)?;
        let sql = format!(
            "SELECT id, saved_at FROM saves {where_with_cursor} {order_sql} LIMIT {}",
            limit + 1
        );
        let mut statement = tx.prepare(&sql).map_err(db_error)?;
        let rows = statement
            .query_map(params_from_iter(params.iter()), |row| {
                Ok((
                    row.get::<usize, String>(0)?,
                    row.get::<usize, Option<i64>>(1)?,
                ))
            })
            .map_err(db_error)?;
        let mut rows = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_error)?;
        drop(statement);
        let extra = rows.len() as i64 > limit;
        if extra {
            rows.truncate(limit as usize);
        }
        let ids = rows.iter().map(|(id, _)| json!(id)).collect::<Vec<_>>();
        let next_cursor = if extra {
            rows.last().map(|(id, value)| {
                json!({
                    "value": value,
                    "id": id,
                    "libraryId": library_id,
                    "sortSignature": signature,
                })
            })
        } else {
            None
        };
        tx.commit().map_err(db_error)?;
        return Ok(json!({
            "ids": ids,
            "total": total,
            "revision": revision,
            "libraryId": library_id,
            "nextCursor": next_cursor,
        }));
    }
    let sql = format!("SELECT id FROM saves {where_with_cursor} {order_sql}");
    let mut statement = conn.prepare(&sql).map_err(db_error)?;
    let rows = statement
        .query_map(params_from_iter(params.iter()), |row| {
            row.get::<usize, String>(0)
        })
        .map_err(db_error)?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(json!(row.map_err(db_error)?));
    }
    Ok(json!({
        "ids": ids,
        "libraryId": library_id,
        "revision": revision,
    }))
}

fn truthy_flag(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(value)) => !value.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
        Some(Value::Null) | None => false,
    }
}

fn optional_number(input: &Value, key: &str) -> Option<f64> {
    match input.get(key) {
        Some(Value::Number(value)) => value.as_f64(),
        Some(Value::String(value)) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        Some(Value::Bool(value)) => Some(if *value { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn valid_nonempty_query(input: &Value) -> Option<&Value> {
    let query = input.get("query")?;
    if !filters::valid_group_shape(query) {
        return None;
    }
    let rules = query.get("rules")?.as_array()?;
    if rules.is_empty() { None } else { Some(query) }
}

fn library_sort_expression(sort_key: &str) -> &'static str {
    match sort_key {
        // librarySortColumn("random") uses the default "pond" seed when called
        // by saves.query; the operation has no randomSeed input.
        "random" => "pond_order_key(id, 'pond')",
        // saves.query cannot supply a manual order key. A fresh upstream
        // process has no rank map for the empty key, so every rank is NULL.
        "manual" => "NULL",
        "createdAt" => "created_at",
        "deletedAt" => "deleted_at",
        "editedAt" => "coalesce(edited_at, created_at)",
        "publishedAt" => "published_at",
        "title" => "lower(coalesce(title, ''))",
        "tagName" => "(select lower(value) from json_each(tags) order by lower(value) limit 1)",
        "tagCount" => "json_array_length(tags)",
        "duration" => {
            "coalesce(
            cast(json_extract(raw_json, '$.capture.duration') as real),
            (
              select cast(json_extract(value, '$.durationSec') as real)
              from json_each(json_extract(raw_json, '$.capture.media'))
              where cast(json_extract(value, '$.durationSec') as real) > 0
              limit 1
            ),
            cast(json_extract(raw_json, '$.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.youtube.durationSec') as real),
            cast(json_extract(raw_json, '$.youtube.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.tiktok.durationSec') as real),
            cast(json_extract(raw_json, '$.tiktok.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.twitter.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.twitter.media[0].durationSec') as real),
            cast(json_extract(raw_json, '$.instagram.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.instagram.media[0].durationSec') as real),
            cast(json_extract(raw_json, '$.pinterest.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.arena.ytdlp.duration') as real),
            cast(json_extract(raw_json, '$.cosmos.ytdlp.duration') as real)
          )"
        }
        "fileSize" => "file_size",
        "rating" => "rating",
        "fileCount" => "json_array_length(files)",
        "width" => "width",
        "height" => "height",
        "dimensions" => "cast(width as real) * height",
        "aspectRatio" => "cast(width as real) / nullif(height, 0)",
        "creator" => "lower(coalesce(author, ''))",
        "source" => "lower(source)",
        "type" => "lower(coalesce(media_type, ''))",
        "post" => {
            "printf('%06d %013d', coalesce(json_extract(raw_slim, '$.split.media[0]'), 999999), 9999999999999 - saved_at)"
        }
        _ => "saved_at",
    }
}

pub fn saves_list(conn: &Connection, input: &Value) -> DbResult<Value> {
    let limit = optional_number(input, "limit").map(|limit| {
        if limit.is_finite() {
            limit.min(100_000.0) as i64
        } else {
            100_000
        }
    });
    let mut rows = query_save_rows(conn, "", "ORDER BY saved_at DESC", limit, Vec::new())?;
    attach_tasks(conn, &mut rows)?;
    Ok(Value::Array(rows))
}

pub fn saves_query(conn: &Connection, input: &Value) -> DbResult<Value> {
    let Some(query) = valid_nonempty_query(input) else {
        return Ok(json!({ "ids": [] }));
    };
    let mut clauses = vec![if truthy_flag(input.get("deletedOnly")) {
        "deleted_at IS NOT NULL".to_string()
    } else {
        "deleted_at IS NULL".to_string()
    }];
    let mut params = Vec::new();
    if let Some((clause, mut bound)) = filters::build_where(conn, query)? {
        clauses.push(clause);
        params.append(&mut bound);
    }
    let sort_key = input
        .get("sortKey")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let sort_expr = library_sort_expression(sort_key);
    let direction = if input.get("sortDir").and_then(Value::as_str) == Some("asc") {
        "ASC"
    } else {
        "DESC"
    };
    let limit = optional_number(input, "limit").map(|limit| {
        if limit.is_finite() {
            limit.clamp(1.0, 100_000.0) as i64
        } else {
            100_000
        }
    });
    let mut sql = format!(
        "SELECT id FROM saves WHERE {} ORDER BY ({sort_expr} IS NULL) ASC, {sort_expr} {direction}, id DESC",
        clauses.join(" AND ")
    );
    if let Some(limit) = limit {
        sql.push_str(&format!(" LIMIT {limit}"));
    }
    let mut statement = conn.prepare(&sql).map_err(db_error)?;
    let rows = statement
        .query_map(params_from_iter(params.iter()), |row| {
            row.get::<usize, String>(0)
        })
        .map_err(db_error)?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(json!(row.map_err(db_error)?));
    }
    Ok(json!({ "ids": ids }))
}

pub fn saves_search_fts(conn: &Connection, input: &Value) -> DbResult<Value> {
    let q = input
        .get("q")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if q.is_empty() {
        return Ok(json!({ "ids": [], "scores": {} }));
    }
    let limit = input
        .get("limit")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value != 0.0)
        .unwrap_or(10_000.0)
        .clamp(1.0, 10_000.0) as i64;
    let mode = match input.get("mode").and_then(Value::as_str) {
        Some("any") => "any",
        _ => "all",
    };
    let deleted_only = input.get("deletedOnly").is_some_and(|value| match value {
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
        Value::Null => false,
    });
    let keyword = keyword::compile_keyword_where(q, mode, None)?
        .expect("nonempty trimmed input produces a keyword predicate");
    let deleted_sql = if deleted_only {
        "deleted_at IS NOT NULL"
    } else {
        "deleted_at IS NULL"
    };
    let sql = format!(
        "SELECT id FROM saves WHERE {deleted_sql} AND {} ORDER BY saved_at DESC, id DESC LIMIT ?",
        keyword.text
    );
    let mut params = keyword.params;
    params.push(SqlValue::Integer(limit));
    let mut statement = conn.prepare(&sql).map_err(db_error)?;
    let rows = statement
        .query_map(params_from_iter(params.iter()), |row| {
            row.get::<usize, String>(0)
        })
        .map_err(db_error)?;
    let mut ids = Vec::new();
    let mut scores = Map::new();
    for row in rows {
        let id = row.map_err(db_error)?;
        scores.insert(id.clone(), json!(1));
        ids.push(json!(id));
    }
    Ok(json!({ "ids": ids, "scores": Value::Object(scores) }))
}

pub fn saves_get_many(conn: &Connection, input: &Value) -> DbResult<Value> {
    let ids = input_array(input, "ids")
        .into_iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .filter(|id| !id.is_empty())
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(json!([]));
    }
    let mut all = Vec::new();
    for chunk in ids.chunks(10_000) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let rows = query_save_rows(
            conn,
            &format!("WHERE id IN ({placeholders})"),
            "",
            None,
            chunk.iter().map(|id| SqlValue::Text(id.clone())).collect(),
        )?;
        all.extend(rows);
    }
    attach_tasks(conn, &mut all)?;
    Ok(Value::Array(all))
}

pub fn saves_get(conn: &Connection, input: &Value) -> DbResult<Value> {
    let id = input.get("id").and_then(Value::as_str).unwrap_or_default();
    if id.is_empty() {
        return Ok(Value::Null);
    }
    let mut rows = query_save_rows(
        conn,
        "WHERE id = ?",
        "",
        Some(1),
        vec![SqlValue::Text(id.to_string())],
    )?;
    attach_tasks(conn, &mut rows)?;
    Ok(rows.into_iter().next().unwrap_or(Value::Null))
}

pub fn saves_list_blank_documents(_conn: &Connection) -> DbResult<Value> {
    Ok(json!({ "kinds": [], "icons": {} }))
}

pub fn saves_raw_json(conn: &Connection, input: &Value) -> DbResult<Value> {
    let id = input.get("id").and_then(Value::as_str).unwrap_or_default();
    if id.is_empty() {
        return Ok(json!({ "id": "", "rawJson": Value::Null }));
    }
    let raw_text = conn
        .query_row("SELECT raw_json FROM saves WHERE id = ?", [id], |row| {
            row.get::<usize, Option<String>>(0)
        })
        .optional()
        .map_err(db_error)?
        .flatten();
    let raw = match raw_text {
        Some(text) => serde_json::from_str::<Value>(&text).map_err(db_error)?,
        None => Value::Null,
    };
    Ok(json!({ "id": id, "rawJson": raw }))
}

pub fn queue_summary(conn: &Connection) -> DbResult<Value> {
    conn.query_row(
        "SELECT
          (SELECT COUNT(*) FROM tasks WHERE status = 'running') AS running,
          (SELECT COUNT(*) FROM tasks WHERE status = 'pending')
            + (SELECT COUNT(*) FROM tasks
              WHERE status = 'deferred' AND deferred_reason IN ('retry_backoff', 'worker_capacity')) AS waiting,
          (SELECT COUNT(*) FROM tasks
            WHERE status = 'deferred' AND deferred_reason NOT IN ('retry_backoff', 'worker_capacity')) AS parked,
          (SELECT COUNT(*) FROM tasks WHERE status = 'blocked') AS failed,
          (SELECT COUNT(*) FROM tasks WHERE status = 'cancelled') AS cancelled,
          (SELECT COUNT(*) FROM tasks WHERE status = 'dead') AS dead,
          (
            SELECT COUNT(*)
            FROM (
              SELECT DISTINCT save_id
              FROM tasks
              WHERE status IN ('pending', 'deferred', 'running', 'blocked', 'dead')
            ) active_saves
            CROSS JOIN saves s ON s.id = active_saves.save_id
            WHERE s.status != 'complete'
              AND s.deleted_at IS NULL
          ) AS actionable",
        [],
        |row| {
            Ok(json!({
                "running": row.get::<usize, i64>(0)?,
                "waiting": row.get::<usize, i64>(1)?,
                "parked": row.get::<usize, i64>(2)?,
                "failed": row.get::<usize, i64>(3)?,
                "cancelled": row.get::<usize, i64>(4)?,
                "dead": row.get::<usize, i64>(5)?,
                "actionable": row.get::<usize, i64>(6)?,
            }))
        },
    )
    .map_err(db_error)
}

pub fn saves_mentioned_by(conn: &Connection, input: &Value) -> DbResult<Value> {
    let id = input.get("id").and_then(Value::as_str).unwrap_or_default();
    let mut statement = conn
        .prepare(
            "SELECT r.save_id
             FROM save_relations r
             JOIN saves t ON t.id = r.save_id
             WHERE r.kind = 'mention'
               AND r.target = ?
               AND t.deleted_at IS NULL
             ORDER BY t.saved_at DESC, t.id DESC
             LIMIT 200",
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map([id], |row| row.get::<usize, String>(0))
        .map_err(db_error)?;
    let mut ids = Vec::new();
    for row in rows {
        let id = row.map_err(db_error)?;
        // walkRelations seeds its visited set with the requested Save, so a
        // self-mention is not returned even if a bad relation row creates one.
        if id != input.get("id").and_then(Value::as_str).unwrap_or_default() {
            ids.push(json!(id));
        }
    }
    Ok(json!({ "ids": ids }))
}

pub fn split_posts(conn: &Connection) -> DbResult<Value> {
    let sql = "SELECT saves.id, saves.source, r.target, saves.title, saves.saved_at
      FROM save_relations r JOIN saves ON saves.id = r.save_id
      WHERE r.kind = 'post'
        AND saves.deleted_at IS NULL
        AND saves.status = 'complete'
      ORDER BY r.target,
        printf('%06d %013d', coalesce(json_extract(saves.raw_slim, '$.split.media[0]'), 999999), 9999999999999 - saves.saved_at),
        saves.id DESC";
    let mut statement = conn.prepare(sql).map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<usize, String>(0)?,
                row.get::<usize, String>(1)?,
                row.get::<usize, String>(2)?,
                row.get::<usize, Option<String>>(3)?,
                row.get::<usize, i64>(4)?,
            ))
        })
        .map_err(db_error)?;
    struct Post {
        key: String,
        source: String,
        title: Option<String>,
        save_ids: Vec<String>,
        saved_at: i64,
    }
    let mut posts = Vec::<Post>::new();
    let mut positions = HashMap::<String, usize>::new();
    for row in rows {
        let (id, source, key, title, saved_at) = row.map_err(db_error)?;
        let index = match positions.get(&key) {
            Some(index) => *index,
            None => {
                let index = posts.len();
                positions.insert(key.clone(), index);
                posts.push(Post {
                    key: key.clone(),
                    source,
                    title: title.clone(),
                    save_ids: Vec::new(),
                    saved_at,
                });
                index
            }
        };
        let post = &mut posts[index];
        post.save_ids.push(id);
        if post.title.is_none() {
            post.title = title;
        }
        post.saved_at = post.saved_at.max(saved_at);
    }
    posts.retain(|post| post.save_ids.len() > 1);
    posts.sort_by(|left, right| {
        right
            .saved_at
            .cmp(&left.saved_at)
            .then_with(|| left.key.cmp(&right.key))
    });
    Ok(Value::Array(
        posts
            .into_iter()
            .map(|post| {
                json!({
                    "key": post.key,
                    "source": post.source,
                    "title": post.title,
                    "saveIds": post.save_ids,
                    "savedAt": post.saved_at,
                })
            })
            .collect(),
    ))
}

const LIVE_SAVE_WHERE: &str = "saves.deleted_at IS NULL AND saves.status = 'complete'";

fn recursive_folder_counts(conn: &Connection, save_where: &str) -> DbResult<Vec<(String, i64)>> {
    let sql = format!(
        "WITH RECURSIVE folder_tree(root_id, folder_id) AS (
          SELECT id, id FROM folders
          UNION
          SELECT folder_tree.root_id, folders.id
          FROM folder_tree
          JOIN folders ON folders.parent_id = folder_tree.folder_id
        )
        SELECT folder_tree.root_id, COUNT(DISTINCT save_folders.save_id)
        FROM folder_tree
        JOIN save_folders ON save_folders.folder_id = folder_tree.folder_id
        WHERE save_folders.save_id IN (SELECT saves.id FROM saves WHERE {save_where})
        GROUP BY folder_tree.root_id"
    );
    let mut statement = conn.prepare(&sql).map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<usize, String>(0)?, row.get::<usize, i64>(1)?))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(out)
}

fn folder_count_map(rows: Vec<(String, i64)>) -> Value {
    Value::Object(
        rows.into_iter()
            .map(|(id, count)| (id, json!(count)))
            .collect::<Map<_, _>>(),
    )
}

fn split_posts_count(conn: &Connection) -> DbResult<i64> {
    conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM (
              SELECT 1
              FROM save_relations r JOIN saves ON saves.id = r.save_id
              WHERE r.kind = 'post' AND {LIVE_SAVE_WHERE}
              GROUP BY r.target
              HAVING COUNT(*) > 1
            )"
        ),
        [],
        |row| row.get::<usize, i64>(0),
    )
    .map_err(db_error)
}

pub fn sidebar_counts(conn: &Connection, input: &Value) -> DbResult<Value> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(db_error)?
        .as_millis() as i64;
    sidebar_counts_at(conn, input, now)
}

fn sidebar_counts_at(conn: &Connection, input: &Value, now: i64) -> DbResult<Value> {
    let tx = conn.unchecked_transaction().map_err(db_error)?;
    let recent_since = now - 7 * 24 * 60 * 60 * 1000;
    let note_where = note_save_where_sql();
    let aggregate_sql = format!(
        "SELECT
          COUNT(*),
          SUM(CASE WHEN json_array_length(coalesce(tags,'[]'))=0 THEN 1 ELSE 0 END),
          SUM(CASE WHEN NOT EXISTS(SELECT 1 FROM save_folders WHERE save_id=saves.id) THEN 1 ELSE 0 END),
          SUM(CASE WHEN saved_at >= ? THEN 1 ELSE 0 END),
          SUM(CASE WHEN {note_where} THEN 1 ELSE 0 END),
          SUM(CASE WHEN inbox_state = 'review' THEN 1 ELSE 0 END),
          SUM(CASE WHEN inbox_state = 'snoozed' THEN 1 ELSE 0 END)
         FROM saves WHERE {LIVE_SAVE_WHERE}"
    );
    let row = tx
        .query_row(&aggregate_sql, [recent_since], |row| {
            Ok((
                row.get::<usize, i64>(0)?,
                row.get::<usize, Option<i64>>(1)?.unwrap_or(0),
                row.get::<usize, Option<i64>>(2)?.unwrap_or(0),
                row.get::<usize, Option<i64>>(3)?.unwrap_or(0),
                row.get::<usize, Option<i64>>(4)?.unwrap_or(0),
                row.get::<usize, Option<i64>>(5)?.unwrap_or(0),
                row.get::<usize, Option<i64>>(6)?.unwrap_or(0),
            ))
        })
        .map_err(db_error)?;
    let trash = tx
        .query_row(
            "SELECT COUNT(*) FROM saves WHERE deleted_at IS NOT NULL",
            [],
            |row| row.get::<usize, i64>(0),
        )
        .map_err(db_error)?;
    let folder_rows = recursive_folder_counts(&tx, LIVE_SAVE_WHERE)?;
    let downloading_rows = recursive_folder_counts(
        &tx,
        "saves.deleted_at IS NULL AND saves.status = 'ingesting'",
    )?;
    let recent_ids = input_array(input, "recentIds");
    let mut recently_used = 0_i64;
    let recent_id_texts = recent_ids
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect::<Vec<_>>();
    if !recent_id_texts.is_empty() {
        let placeholders = vec!["?"; recent_id_texts.len()].join(",");
        recently_used = tx
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM saves WHERE {LIVE_SAVE_WHERE} AND id IN ({placeholders})"
                ),
                params_from_iter(recent_id_texts.iter()),
                |row| row.get::<usize, i64>(0),
            )
            .map_err(db_error)?;
    }
    let output = json!({
        "library": row.0,
        "untagged": row.1,
        "uncategorized": row.2,
        "recentlyAdded": row.3,
        "inbox": row.5,
        "inboxSnoozed": row.6,
        "recentlyUsed": recently_used,
        "splitPosts": split_posts_count(&tx)?,
        "notes": row.4,
        "trash": trash,
        "folders": folder_count_map(folder_rows),
        "foldersDownloading": folder_count_map(downloading_rows),
    });
    tx.commit().map_err(db_error)?;
    Ok(output)
}

fn string_list_input(input: &Value, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| match item {
                    Value::String(value) => value.clone(),
                    Value::Number(value) => value.to_string(),
                    Value::Bool(value) => value.to_string(),
                    Value::Null => "null".to_string(),
                    Value::Array(_) | Value::Object(_) => String::new(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn encoded_json_array(values: &[String]) -> DbResult<String> {
    serde_json::to_string(values).map_err(db_error)
}

pub fn folder_downloading_count(conn: &Connection, input: &Value) -> DbResult<Value> {
    let folder_ids = string_list_input(input, "folderIds");
    if folder_ids.is_empty() {
        return Ok(json!({ "count": 0 }));
    }
    let encoded = encoded_json_array(&folder_ids)?;
    let count = conn
        .query_row(
            "SELECT COUNT(DISTINCT save_folders.save_id)
             FROM save_folders
             INNER JOIN saves ON saves.id = save_folders.save_id
             WHERE save_folders.folder_id IN (SELECT value FROM json_each(?))
               AND saves.deleted_at IS NULL
               AND saves.status = 'ingesting'",
            [encoded],
            |row| row.get::<usize, i64>(0),
        )
        .map_err(db_error)?;
    Ok(json!({ "count": count }))
}

fn query_folder_previews(conn: &Connection, folder_ids: &[String], limit: i64) -> DbResult<Value> {
    if folder_ids.is_empty() {
        return Ok(json!({}));
    }
    let encoded = encoded_json_array(folder_ids)?;
    let sql = "WITH RECURSIVE folder_tree(root_id, folder_id) AS (
          SELECT id, id FROM folders WHERE id IN (SELECT value FROM json_each(?))
          UNION ALL
          SELECT folder_tree.root_id, folders.id
          FROM folder_tree
          JOIN folders ON folders.parent_id = folder_tree.folder_id
        ),
        candidates(root_id, save_id, saved_at) AS (
          SELECT folder_tree.root_id, saves.id, saves.saved_at
          FROM folder_tree
          JOIN save_folders ON save_folders.folder_id = folder_tree.folder_id
          JOIN saves ON saves.id = save_folders.save_id
          WHERE saves.deleted_at IS NULL
            AND saves.status = 'complete'
          GROUP BY folder_tree.root_id, saves.id, saves.saved_at
        ),
        ranked(root_id, save_id, rank) AS (
          SELECT root_id, save_id, row_number() OVER (
            PARTITION BY root_id ORDER BY saved_at DESC, save_id DESC
          )
          FROM candidates
        )
        SELECT root_id, save_id
        FROM ranked
        WHERE rank <= ?
        ORDER BY root_id, rank";
    let mut statement = conn.prepare(sql).map_err(db_error)?;
    let rows = statement
        .query_map(rusqlite::params![encoded, limit], |row| {
            Ok((row.get::<usize, String>(0)?, row.get::<usize, String>(1)?))
        })
        .map_err(db_error)?;
    let mut previews = Map::new();
    for row in rows {
        let (root_id, save_id) = row.map_err(db_error)?;
        previews
            .entry(root_id)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .expect("preview array")
            .push(json!(save_id));
    }
    Ok(Value::Object(previews))
}

pub fn folder_previews(conn: &Connection, input: &Value) -> DbResult<Value> {
    let folder_ids = string_list_input(input, "folderIds");
    let limit = input
        .get("limit")
        .and_then(Value::as_i64)
        .filter(|limit| (1..=8).contains(limit))
        .unwrap_or(4);
    query_folder_previews(conn, &folder_ids, limit)
}

fn direct_folder_counts(
    conn: &Connection,
    folder_ids: &[String],
    status: &str,
) -> DbResult<HashMap<String, i64>> {
    let encoded = encoded_json_array(folder_ids)?;
    let mut statement = conn
        .prepare(
            "SELECT save_folders.folder_id, COUNT(save_folders.save_id)
             FROM save_folders
             INNER JOIN saves ON saves.id = save_folders.save_id
             WHERE save_folders.folder_id IN (SELECT value FROM json_each(?))
               AND saves.deleted_at IS NULL
               AND saves.status = ?
             GROUP BY save_folders.folder_id",
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map(rusqlite::params![encoded, status], |row| {
            Ok((row.get::<usize, String>(0)?, row.get::<usize, i64>(1)?))
        })
        .map_err(db_error)?;
    let mut out = HashMap::new();
    for row in rows {
        let (id, count) = row.map_err(db_error)?;
        out.insert(id, count);
    }
    Ok(out)
}

pub fn folder_summaries(conn: &Connection, input: &Value) -> DbResult<Value> {
    let parent_id = input
        .get("parentId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut statement = conn
        .prepare("SELECT id FROM folders WHERE parent_id = ? ORDER BY sort_order ASC, name ASC")
        .map_err(db_error)?;
    let rows = statement
        .query_map([parent_id], |row| row.get::<usize, String>(0))
        .map_err(db_error)?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(db_error)?);
    }
    if ids.is_empty() {
        return Ok(json!([]));
    }
    let save_counts = direct_folder_counts(conn, &ids, "complete")?;
    let downloading_counts = direct_folder_counts(conn, &ids, "ingesting")?;
    let encoded = encoded_json_array(&ids)?;
    let mut statement = conn
        .prepare(
            "SELECT parent_id, COUNT(id) FROM folders
             WHERE parent_id IN (SELECT value FROM json_each(?))
             GROUP BY parent_id",
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map([encoded], |row| {
            Ok((row.get::<usize, String>(0)?, row.get::<usize, i64>(1)?))
        })
        .map_err(db_error)?;
    let mut child_counts = HashMap::new();
    for row in rows {
        let (id, count) = row.map_err(db_error)?;
        child_counts.insert(id, count);
    }
    let previews = query_folder_previews(conn, &ids, 4)?;
    let mut out = Vec::new();
    for id in ids {
        out.push(json!({
            "id": id,
            "directSaveCount": save_counts.get(&id).copied().unwrap_or(0),
            "downloadingCount": downloading_counts.get(&id).copied().unwrap_or(0),
            "childFolderCount": child_counts.get(&id).copied().unwrap_or(0),
            "previewSaveIds": previews.get(&id).cloned().unwrap_or_else(|| json!([])),
        }));
    }
    Ok(Value::Array(out))
}

pub fn folder_metadata_get(conn: &Connection, input: &Value) -> DbResult<Value> {
    let folder_id = input
        .get("folderId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let row = conn
        .query_row(
            "SELECT description, external_link FROM folder_metadata WHERE folder_id = ?",
            [folder_id],
            |row| {
                Ok(json!({
                    "folderId": folder_id,
                    "description": row.get::<usize, Option<String>>(0)?,
                    "externalLink": row.get::<usize, Option<String>>(1)?,
                }))
            },
        )
        .optional()
        .map_err(db_error)?;
    Ok(row.unwrap_or_else(|| {
        json!({
            "folderId": folder_id,
            "description": Value::Null,
            "externalLink": Value::Null,
        })
    }))
}

pub fn list_folders(conn: &Connection) -> DbResult<Value> {
    let mut statement = conn
        .prepare("SELECT id, parent_id, name, color, sort_order, created_at FROM folders ORDER BY sort_order ASC, name ASC")
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<usize, String>(0)?,
                "parentId": row.get::<usize, Option<String>>(1)?,
                "name": row.get::<usize, String>(2)?,
                "color": row.get::<usize, Option<String>>(3)?,
                "sortOrder": row.get::<usize, i64>(4)?,
                "createdAt": row.get::<usize, i64>(5)?,
            }))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(Value::Array(out))
}

pub fn folder_memberships(conn: &Connection) -> DbResult<Value> {
    let mut statement = conn
        .prepare("SELECT save_id, folder_id FROM save_folders")
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok(json!({
                "saveId": row.get::<usize, String>(0)?,
                "folderId": row.get::<usize, String>(1)?,
            }))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(Value::Array(out))
}

pub fn list_tag_groups(conn: &Connection) -> DbResult<Value> {
    let mut statement = conn
        .prepare("SELECT id, name, description, color, sort_order, collapsed, created_at FROM tag_groups ORDER BY sort_order ASC, name ASC")
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<usize, String>(0)?,
                "name": row.get::<usize, String>(1)?,
                "description": row.get::<usize, Option<String>>(2)?,
                "color": row.get::<usize, Option<String>>(3)?,
                "sortOrder": row.get::<usize, i64>(4)?,
                "collapsed": row.get::<usize, i64>(5)? != 0,
                "createdAt": row.get::<usize, i64>(6)?,
            }))
        })
        .map_err(db_error)?;
    let mut groups = Vec::new();
    for row in rows {
        groups.push(row.map_err(db_error)?);
    }
    if groups.is_empty() {
        return Ok(Value::Array(groups));
    }
    let mut members = HashMap::<String, (Vec<Value>, Vec<Value>)>::new();
    for group in &groups {
        if let Some(id) = group.get("id").and_then(Value::as_str) {
            members.insert(id.to_string(), (Vec::new(), Vec::new()));
        }
    }
    let mut statement = conn
        .prepare(
            "SELECT tag_group_members.group_id, tag_group_members.tag_id, tags.name
             FROM tag_group_members
             INNER JOIN tags ON tags.id = tag_group_members.tag_id
             ORDER BY tag_group_members.sort_order ASC, tags.name ASC",
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<usize, String>(0)?,
                row.get::<usize, String>(1)?,
                row.get::<usize, String>(2)?,
            ))
        })
        .map_err(db_error)?;
    for row in rows {
        let (group_id, tag_id, tag_name) = row.map_err(db_error)?;
        if let Some((ids, names)) = members.get_mut(&group_id) {
            ids.push(json!(tag_id));
            names.push(json!(tag_name));
        }
    }
    for group in &mut groups {
        let Some(id) = group.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some((ids, names)) = members.get(id) else {
            continue;
        };
        let object = group.as_object_mut().expect("group object");
        object.insert("tagIds".to_string(), Value::Array(ids.clone()));
        object.insert("tagNames".to_string(), Value::Array(names.clone()));
    }
    Ok(Value::Array(groups))
}

pub fn list_tags(conn: &Connection) -> DbResult<Value> {
    let mut statement = conn
        .prepare("SELECT id, name, description, starred, archived, last_used_at, usage_count, created_at FROM tags")
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok(json!({
                "id": row.get::<usize, String>(0)?,
                "name": row.get::<usize, String>(1)?,
                "description": row.get::<usize, Option<String>>(2)?,
                "starred": row.get::<usize, i64>(3)? != 0,
                "archived": row.get::<usize, i64>(4)? != 0,
                "lastUsedAt": row.get::<usize, Option<i64>>(5)?,
                "usageCount": row.get::<usize, i64>(6)?,
                "createdAt": row.get::<usize, i64>(7)?,
            }))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(Value::Array(out))
}

pub fn list_saved_views(conn: &Connection) -> DbResult<Value> {
    let mut statement = conn
        .prepare("SELECT id, name, kind, parent_id, question, query, sort_key, sort_dir, layout, sort_order, created_at FROM saved_views ORDER BY sort_order ASC, created_at ASC")
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            let query_text = row.get::<usize, Option<String>>(5)?;
            let query = query_text
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .unwrap_or_else(|| json!({"combinator":"and","rules":[]}));
            Ok(json!({
                "id": row.get::<usize, String>(0)?,
                "name": row.get::<usize, String>(1)?,
                "kind": row.get::<usize, String>(2)?,
                "parentId": row.get::<usize, Option<String>>(3)?,
                "question": row.get::<usize, Option<String>>(4)?,
                "query": query,
                "sortKey": row.get::<usize, String>(6)?,
                "sortDir": row.get::<usize, String>(7)?,
                "layout": row.get::<usize, Option<String>>(8)?,
                "sortOrder": row.get::<usize, i64>(9)?,
                "createdAt": row.get::<usize, i64>(10)?,
            }))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db_error)?);
    }
    Ok(Value::Array(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column_type(kind: Kind) -> &'static str {
        match kind {
            Kind::Text | Kind::Json => "TEXT",
            Kind::Integer | Kind::Bool => "INTEGER",
            Kind::Real => "REAL",
        }
    }

    fn create_wire_tables(conn: &Connection) {
        let save_columns = SAVE_COLUMNS
            .iter()
            .map(|column| format!("{} {}", column.sql, column_type(column.kind)))
            .chain(["raw_json TEXT".to_string()])
            .collect::<Vec<_>>()
            .join(", ");
        let task_columns = TASK_COLUMNS
            .iter()
            .map(|column| format!("{} {}", column.sql, column_type(column.kind)))
            .collect::<Vec<_>>()
            .join(", ");
        conn.execute_batch(&format!(
            "CREATE TABLE saves ({save_columns});
             CREATE TABLE tasks (save_id TEXT, {task_columns}, payload TEXT);
             CREATE TABLE folders (id TEXT PRIMARY KEY, parent_id TEXT, name TEXT, color TEXT, sort_order INTEGER, created_at INTEGER);
             CREATE TABLE folder_metadata (folder_id TEXT PRIMARY KEY, description TEXT, external_link TEXT);
             CREATE TABLE save_folders (save_id TEXT, folder_id TEXT);
             CREATE TABLE save_relations (kind TEXT, save_id TEXT, target TEXT, detail TEXT);
             CREATE TABLE tags (id TEXT PRIMARY KEY, name TEXT, description TEXT, starred INTEGER, archived INTEGER, last_used_at INTEGER, usage_count INTEGER, created_at INTEGER);
             CREATE TABLE tag_groups (id TEXT PRIMARY KEY, name TEXT, description TEXT, color TEXT, sort_order INTEGER, collapsed INTEGER, created_at INTEGER);
             CREATE TABLE tag_group_members (tag_id TEXT, group_id TEXT, sort_order INTEGER);
             CREATE VIRTUAL TABLE saves_fts USING fts5(id UNINDEXED, title, description, author, tag_names, caption, ocr_text, transcript, notes, url, document_text);
             CREATE VIRTUAL TABLE excerpts_fts USING fts5(id UNINDEXED, source_id UNINDEXED, body, comments);"
        ))
        .unwrap();
    }

    fn insert_save(
        conn: &Connection,
        id: &str,
        saved_at: i64,
        status: &str,
        deleted_at: Option<i64>,
    ) {
        conn.execute(
            "INSERT INTO saves (
              id, source, source_id, url, raw_json, raw_slim, tags, list_kinds, files,
              cover_index, favorite, flip_x, flip_y, crop, dominant_colors,
              status, deleted_at, saved_at, created_at, inbox_state, media_type, phash
            ) VALUES (
              ?1, 'local', ?1, '', '{}', '{}', '[]', '[]', '[]',
              0, 0, 0, 0, NULL, '[]',
              ?2, ?3, ?4, ?4, NULL, 'image', 'abc123'
            )",
            rusqlite::params![id, status, deleted_at, saved_at],
        )
        .unwrap();
    }

    fn wire_fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        insert_save(&conn, "newer", 300, "complete", None);
        insert_save(&conn, "older", 200, "complete", None);
        conn
    }

    #[test]
    fn list_page_returns_wire_rows_and_keyset_cursor() {
        let conn = wire_fixture();
        let first = saves_list_page(&conn, &json!({ "limit": 1 })).unwrap();
        assert_eq!(first["total"], json!(2));
        assert_eq!(first["rows"].as_array().unwrap().len(), 1);
        let row = &first["rows"][0];
        assert_eq!(row["id"], json!("newer"));
        assert_eq!(row["savedAt"], json!(300));
        assert!(row["tags"].is_array());
        assert!(row["files"].is_array());
        assert!(row["rawJson"].is_object());
        assert_eq!(row.get("title"), Some(&Value::Null));
        assert!(row.get("tasks").is_none());
        conn.execute(
            "INSERT INTO tasks (save_id, op, status, attempts, max_attempts, next_run_at, updated_at, payload)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                "newer",
                "fetch_blobs",
                "pending",
                0,
                5,
                10,
                11,
                r#"{"priority":"interactive"}"#,
            ],
        )
        .unwrap();
        let tasked = saves_list_page(&conn, &json!({ "limit": 1 })).unwrap();
        assert_eq!(tasked["rows"][0]["tasks"][0]["interactive"], json!(true));
        assert_eq!(tasked["rows"][0]["tasks"][0]["nextRunAt"], json!(10));
        let cursor = first["nextCursor"].clone();
        assert_eq!(cursor, json!({ "savedAt": 300, "id": "newer" }));

        let second = saves_list_page(&conn, &json!({ "limit": 1, "cursor": cursor })).unwrap();
        assert_eq!(second["total"], Value::Null);
        assert_eq!(second["rows"][0]["id"], json!("older"));
        assert_eq!(second["nextCursor"], Value::Null);
    }

    #[test]
    fn get_many_and_raw_json_use_upstream_wire_names() {
        let conn = wire_fixture();
        let rows = saves_get_many(&conn, &json!({ "ids": ["older", "newer"] })).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert!(rows[0].get("rawJson").is_some());
        assert!(rows[0].get("rawSlim").is_none());
        let one = saves_get(&conn, &json!({ "id": "newer" })).unwrap();
        assert_eq!(one["phash"], json!("abc123"));
        let raw = saves_raw_json(&conn, &json!({ "id": "older" })).unwrap();
        assert_eq!(raw, json!({ "id": "older", "rawJson": {} }));
    }

    #[test]
    fn missing_save_ids_are_omitted_or_null_like_upstream() {
        let conn = wire_fixture();
        let rows = saves_get_many(&conn, &json!({ "ids": ["missing", "older"] })).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["id"], json!("older"));
        assert_eq!(
            saves_get(&conn, &json!({ "id": "missing" })).unwrap(),
            Value::Null
        );
        assert_eq!(
            saves_raw_json(&conn, &json!({ "id": "missing" })).unwrap(),
            json!({ "id": "missing", "rawJson": Value::Null })
        );
    }

    #[test]
    fn malformed_json_columns_fail_instead_of_becoming_null() {
        let conn = wire_fixture();
        conn.execute("UPDATE saves SET tags='not-json' WHERE id='newer'", [])
            .unwrap();
        assert!(saves_get(&conn, &json!({ "id": "newer" })).is_err());
        conn.execute("UPDATE saves SET raw_json='not-json' WHERE id='older'", [])
            .unwrap();
        assert!(saves_raw_json(&conn, &json!({ "id": "older" })).is_err());
        conn.execute(
            "INSERT INTO tasks (save_id, op, status, payload) VALUES ('older', 'finalize', 'pending', 'not-json')",
            [],
        )
        .unwrap();
        assert!(saves_get(&conn, &json!({ "id": "older" })).is_err());
    }

    #[test]
    fn nullable_wire_columns_follow_upstream_null_and_default_rules() {
        let conn = wire_fixture();
        conn.execute(
            "UPDATE saves SET saved_at=NULL, created_at=NULL, favorite=2, flip_x=NULL WHERE id='newer'",
            [],
        )
        .unwrap();
        let row = saves_get(&conn, &json!({ "id": "newer" })).unwrap();
        assert_eq!(row["savedAt"], json!(0));
        assert_eq!(row["createdAt"], json!(0));
        assert_eq!(row["favorite"], json!(false));
        assert_eq!(row["flipX"], Value::Null);
    }

    #[test]
    fn list_page_treats_zero_limit_and_bad_cursor_as_upstream_defaults() {
        let conn = wire_fixture();
        let zero = saves_list_page(&conn, &json!({ "limit": 0 })).unwrap();
        assert_eq!(zero["rows"].as_array().unwrap().len(), 2);
        let malformed = saves_list_page(
            &conn,
            &json!({ "limit": 1, "cursor": { "savedAt": 0, "id": "" } }),
        )
        .unwrap();
        assert_eq!(malformed["total"], json!(2));
        assert_eq!(malformed["rows"][0]["id"], json!("newer"));
    }

    #[test]
    fn tasks_follow_pipeline_order_and_wire_defaults() {
        let conn = wire_fixture();
        for (op, payload) in [
            ("finalize", r#"{"priority":"interactive"}"#),
            ("harvest_metadata", r#"{"priority":"background"}"#),
            ("fetch_blobs", r#"{"priority":"interactive"}"#),
        ] {
            conn.execute(
                "INSERT INTO tasks (save_id, op, status, attempts, max_attempts, payload)
                 VALUES ('newer', ?1, 'pending', 0, 5, ?2)",
                rusqlite::params![op, payload],
            )
            .unwrap();
        }
        let row = saves_get(&conn, &json!({ "id": "newer" })).unwrap();
        let tasks = row["tasks"].as_array().unwrap();
        assert_eq!(
            tasks
                .iter()
                .map(|task| task["op"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["harvest_metadata", "fetch_blobs", "finalize"]
        );
        assert_eq!(
            tasks[0],
            json!({
                "op": "harvest_metadata",
                "status": "pending",
                "attempts": 0,
                "maxAttempts": 5,
                "generationId": Value::Null,
                "deferredReason": Value::Null,
                "lastError": Value::Null,
                "nextRunAt": 0,
                "leaseExpiresAt": Value::Null,
                "failedAt": Value::Null,
                "completedAt": Value::Null,
                "updatedAt": 0
            })
        );
        assert!(tasks[0].get("interactive").is_none());
        assert_eq!(tasks[1]["interactive"], json!(true));
    }

    fn sidebar_fixture() -> (Connection, i64) {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        let now = 1_000_000_000_000_i64;
        let day = 24 * 60 * 60 * 1000;
        let recent = now - 1_000;
        let old = now - 8 * day;
        insert_save(&conn, "newer", recent, "complete", None);
        insert_save(&conn, "loose", recent, "complete", None);
        insert_save(&conn, "older", old, "complete", None);
        insert_save(&conn, "ingesting", recent, "ingesting", None);
        insert_save(&conn, "deleted", recent, "complete", Some(now - 1));
        conn.execute_batch(
            "UPDATE saves SET inbox_state='review' WHERE id='loose';
             UPDATE saves SET inbox_state='snoozed' WHERE id='older';
             INSERT INTO folders (id,parent_id,name,sort_order,created_at) VALUES
               ('root',NULL,'Root',0,1),
               ('child','root','Child',0,1),
               ('leaf','child','Leaf',0,1),
               ('empty',NULL,'Empty',0,1);
             INSERT INTO save_folders (save_id,folder_id) VALUES
               ('newer','child'),
               ('older','leaf'),
               ('ingesting','leaf'),
               ('deleted','leaf');
             INSERT INTO save_relations (kind,save_id,target) VALUES
               ('post','newer','instagram:DAbC'),
               ('post','older','instagram:DAbC'),
               ('post','loose','instagram:solo'),
               ('post','ingesting','instagram:dead'),
               ('post','deleted','instagram:dead');",
        )
        .unwrap();
        (conn, now)
    }

    #[test]
    fn sidebar_counts_use_live_scope_recursive_folders_and_split_posts() {
        let (conn, now) = sidebar_fixture();
        let counts = sidebar_counts_at(
            &conn,
            &json!({ "recentIds": ["loose", "ingesting", "deleted", "missing"] }),
            now,
        )
        .unwrap();
        assert_eq!(
            counts,
            json!({
                "library": 3,
                "untagged": 3,
                "uncategorized": 1,
                "recentlyAdded": 2,
                "inbox": 1,
                "inboxSnoozed": 1,
                "recentlyUsed": 1,
                "splitPosts": 1,
                "notes": 0,
                "trash": 1,
                "folders": { "root": 2, "child": 2, "leaf": 1 },
                "foldersDownloading": { "root": 1, "child": 1, "leaf": 1 },
            })
        );
    }

    fn note_fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        let cases = [
            (
                "md",
                "local",
                "text",
                r#"[{"kind":"text_file","path":"note.md"}]"#,
            ),
            (
                "upper",
                "local",
                "text",
                r#"[{"kind":"text_file","path":"Plan.MARKDOWN"}]"#,
            ),
            (
                "web",
                "web",
                "text",
                r#"[{"kind":"text_file","path":"readme.md"}]"#,
            ),
            ("empty-local", "local", "text", r#"[]"#),
            (
                "txt",
                "local",
                "text",
                r#"[{"kind":"text_file","path":"notes.txt"}]"#,
            ),
            (
                "aux-only",
                "local",
                "text",
                r#"[{"kind":"thumbnail","path":"thumbnail.png"}]"#,
            ),
            (
                "image",
                "local",
                "image",
                r#"[{"kind":"image","path":"shot.png"}]"#,
            ),
            (
                "twitter",
                "twitter",
                "text",
                r#"[{"kind":"text_file","path":"post.md"}]"#,
            ),
            ("empty-web", "web", "text", r#"[]"#),
            (
                "mixed",
                "local",
                "Text",
                r#"[{"kind":"text_file","path":"note.md"},{"kind":"image","path":"pasted.png"}]"#,
            ),
            (
                "locked",
                "web",
                "text",
                r#"[{"kind":"locked_note","path":"note.locked.json"}]"#,
            ),
            (
                "locked-twitter",
                "twitter",
                "text",
                r#"[{"kind":"locked_note","path":"note.locked.json"}]"#,
            ),
        ];
        for (index, (id, source, media_type, files)) in cases.iter().enumerate() {
            insert_save(&conn, id, 100 + index as i64, "complete", None);
            conn.execute(
                "UPDATE saves SET source=?2, media_type=?3, files=?4 WHERE id=?1",
                rusqlite::params![id, source, media_type, files],
            )
            .unwrap();
        }
        for (id, status, deleted_at) in [
            ("note-ingesting", "ingesting", None),
            ("note-deleted", "complete", Some(999)),
        ] {
            insert_save(&conn, id, 900, status, deleted_at);
            conn.execute(
                "UPDATE saves SET source='local', media_type='text', files='[{\"kind\":\"text_file\",\"path\":\"note.md\"}]' WHERE id=?1",
                [id],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn note_counts_and_scope_match_upstream_note_save_where() {
        let conn = note_fixture();
        let counts = sidebar_counts_at(&conn, &json!({}), 1_000).unwrap();
        assert_eq!(counts["notes"], json!(7));
        let page = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "asc",
                "scope": { "notes": true }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(
            page["ids"],
            json!([
                "md",
                "upper",
                "web",
                "empty-local",
                "aux-only",
                "mixed",
                "locked"
            ])
        );
        assert_eq!(page["total"], json!(7));
    }

    fn query_fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE saves (
              id TEXT PRIMARY KEY,
              status TEXT,
              deleted_at INTEGER,
              saved_at INTEGER,
              tags TEXT,
              inbox_state TEXT,
              source TEXT,
              media_type TEXT
            );
            CREATE TABLE save_folders (save_id TEXT, folder_id TEXT);",
        )
        .unwrap();
        for (id, status, deleted, saved, tags, inbox, source) in [
            ("active-new", "complete", None, 300, "[]", None, "local"),
            (
                "active-old",
                "complete",
                None,
                200,
                "[\"tag\"]",
                None,
                "web",
            ),
            (
                "inbox",
                "complete",
                None,
                100,
                "[]",
                Some("review"),
                "local",
            ),
            ("ingesting", "ingesting", None, 400, "[]", None, "local"),
            ("deleted", "complete", Some(500), 500, "[]", None, "local"),
        ] {
            conn.execute(
                "INSERT INTO saves (id,status,deleted_at,saved_at,tags,inbox_state,source,media_type)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,'image')",
                rusqlite::params![id, status, deleted, saved, tags, inbox, source],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO save_folders (save_id, folder_id) VALUES ('active-old', 'folder')",
            [],
        )
        .unwrap();
        conn
    }

    #[test]
    fn query_signature_matches_upstream_optional_keys() {
        assert_eq!(query_signature(&json!({})), "undefined:undefined:pond::[]");
    }

    #[test]
    fn query_page_filters_live_complete_saves_and_paginates() {
        let conn = query_fixture();
        let input = json!({ "sortKey": "savedAt", "sortDir": "desc", "limit": 1 });
        let first = saves_query_page(&conn, &input, "library").unwrap();
        assert_eq!(first["ids"], json!(["active-new"]));
        assert_eq!(first["total"], json!(3));
        assert_eq!(first["libraryId"], json!("library"));
        assert_eq!(
            first["nextCursor"],
            json!({
                "value": 300,
                "id": "active-new",
                "libraryId": "library",
                "sortSignature": "savedAt:desc:pond::[]"
            })
        );

        let next_input = json!({
            "sortKey": "savedAt",
            "sortDir": "desc",
            "limit": 1,
            "cursor": first["nextCursor"],
        });
        let second = saves_query_page(&conn, &next_input, "library").unwrap();
        assert_eq!(second["ids"], json!(["active-old"]));

        let unknown_sort = saves_query_page(
            &conn,
            &json!({ "sortKey": "not-a-real-sort", "sortDir": "desc" }),
            "library",
        )
        .unwrap();
        assert_eq!(
            unknown_sort["ids"],
            json!(["active-new", "active-old", "inbox"])
        );
    }

    #[test]
    fn query_cursors_tie_break_ids_descending_in_both_directions() {
        let conn = query_fixture();
        for id in ["tie-a", "tie-b"] {
            conn.execute(
                "INSERT INTO saves (id,status,deleted_at,saved_at,tags,inbox_state,source,media_type)
                 VALUES (?1,'complete',NULL,250,'[]',NULL,'local','image')",
                [id],
            )
            .unwrap();
        }
        let descending = saves_query_page(
            &conn,
            &json!({ "sortKey": "savedAt", "sortDir": "desc" }),
            "library",
        )
        .unwrap();
        assert_eq!(
            descending["ids"],
            json!(["active-new", "tie-b", "tie-a", "active-old", "inbox"])
        );
        let after_tie = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "cursor": {
                    "value": 250,
                    "id": "tie-b",
                    "libraryId": "library",
                    "sortSignature": "savedAt:desc:pond::[]"
                }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(after_tie["ids"], json!(["tie-a", "active-old", "inbox"]));

        let ascending = saves_query_page(
            &conn,
            &json!({ "sortKey": "savedAt", "sortDir": "asc" }),
            "library",
        )
        .unwrap();
        assert_eq!(
            ascending["ids"],
            json!(["inbox", "active-old", "tie-b", "tie-a", "active-new"])
        );
        let after_tie = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "asc",
                "cursor": {
                    "value": 250,
                    "id": "tie-b",
                    "libraryId": "library",
                    "sortSignature": "savedAt:asc:pond::[]"
                }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(after_tie["ids"], json!(["tie-a", "active-new"]));
    }

    #[test]
    fn search_fts_matches_scopes_excerpts_folders_and_deleted_state() {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        insert_save(&conn, "cat", 300, "complete", None);
        insert_save(&conn, "excerpt", 200, "complete", None);
        insert_save(&conn, "deleted-cat", 100, "complete", Some(50));
        for (id, title, notes) in [
            ("cat", "Suspiria lighting", ""),
            ("excerpt", "Plain", ""),
            ("deleted-cat", "Suspiria deleted", ""),
        ] {
            let rowid = conn
                .query_row("SELECT rowid FROM saves WHERE id = ?", [id], |row| {
                    row.get::<usize, i64>(0)
                })
                .unwrap();
            conn.execute(
                "INSERT INTO saves_fts(rowid, id, title, notes) VALUES (?, ?, ?, ?)",
                rusqlite::params![rowid, id, title, notes],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO excerpts_fts(id, source_id, body, comments) VALUES ('e1', 'excerpt', 'Suspiria passage', '')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO folders(id, name, sort_order, created_at) VALUES ('folder', 'Reference Images', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO save_folders(save_id, folder_id) VALUES ('excerpt', 'folder')",
            [],
        )
        .unwrap();

        let result = saves_search_fts(&conn, &json!({ "q": "suspiria" })).unwrap();
        assert_eq!(
            result.get("ids").and_then(Value::as_array),
            Some(&vec![json!("cat"), json!("excerpt")])
        );
        assert_eq!(
            result.pointer("/scores/cat").and_then(Value::as_i64),
            Some(1)
        );

        let deleted =
            saves_search_fts(&conn, &json!({ "q": "suspiria", "deletedOnly": true })).unwrap();
        assert_eq!(
            deleted.get("ids").and_then(Value::as_array),
            Some(&vec![json!("deleted-cat")])
        );

        let title = saves_search_fts(&conn, &json!({ "q": "title:suspiria" })).unwrap();
        assert_eq!(
            title.get("ids").and_then(Value::as_array),
            Some(&vec![json!("cat")])
        );

        let folder = saves_search_fts(&conn, &json!({ "q": "folder:reference" })).unwrap();
        assert_eq!(
            folder.get("ids").and_then(Value::as_array),
            Some(&vec![json!("excerpt")])
        );
    }

    #[test]
    fn list_and_legacy_query_cover_limits_filters_sorts_and_trash() {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        filters::register_functions(&conn).unwrap();
        insert_save(&conn, "alpha", 100, "complete", None);
        insert_save(&conn, "beta", 200, "complete", None);
        insert_save(&conn, "gamma", 300, "ingesting", None);
        insert_save(&conn, "trash", 400, "complete", Some(50));
        for (id, title) in [
            ("alpha", "Zulu"),
            ("beta", "Alpha"),
            ("gamma", "Middle"),
            ("trash", "Trash"),
        ] {
            conn.execute("UPDATE saves SET title = ? WHERE id = ?", [title, id])
                .unwrap();
        }

        let listed = saves_list(&conn, &json!({ "limit": 2 })).unwrap();
        let rows = listed.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get("id").and_then(Value::as_str), Some("trash"));
        assert_eq!(rows[1].get("id").and_then(Value::as_str), Some("gamma"));

        let empty = saves_query(
            &conn,
            &json!({ "query": { "combinator": "and", "rules": [] } }),
        )
        .unwrap();
        assert_eq!(empty.get("ids").and_then(Value::as_array), Some(&vec![]));
        let invalid = saves_query(&conn, &json!({ "query": { "not": "yes" } })).unwrap();
        assert_eq!(invalid.get("ids").and_then(Value::as_array), Some(&vec![]));

        let query = json!({
            "query": {
                "combinator": "and",
                "rules": [{ "field": "source", "operator": "eq", "value": "local" }]
            },
            "sortKey": "title",
            "sortDir": "asc",
            "limit": 2
        });
        let result = saves_query(&conn, &query).unwrap();
        assert_eq!(
            result.get("ids").and_then(Value::as_array),
            Some(&vec![json!("beta"), json!("gamma")])
        );

        let trashed = saves_query(
            &conn,
            &json!({
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "source", "operator": "eq", "value": "local" }]
                },
                "deletedOnly": true
            }),
        )
        .unwrap();
        assert_eq!(
            trashed.get("ids").and_then(Value::as_array),
            Some(&vec![json!("trash")])
        );

        let random = saves_query(
            &conn,
            &json!({
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "source", "operator": "eq", "value": "local" }]
                },
                "sortKey": "random"
            }),
        )
        .unwrap();
        assert_eq!(
            random.get("ids").and_then(Value::as_array).map(Vec::len),
            Some(3)
        );
    }

    #[test]
    fn split_posts_group_live_members_in_post_order() {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        insert_save(&conn, "first", 100, "complete", None);
        insert_save(&conn, "second", 200, "complete", None);
        insert_save(&conn, "incomplete", 300, "ingesting", None);
        insert_save(&conn, "deleted", 400, "complete", Some(50));
        insert_save(&conn, "single", 500, "complete", None);
        conn.execute(
            "UPDATE saves SET title = 'Gallery title' WHERE id = 'second'",
            [],
        )
        .unwrap();
        for (save_id, target) in [
            ("first", "instagram:post"),
            ("second", "instagram:post"),
            ("incomplete", "instagram:post"),
            ("deleted", "instagram:post"),
            ("single", "instagram:single"),
        ] {
            conn.execute(
                "INSERT INTO save_relations(kind, save_id, target) VALUES ('post', ?, ?)",
                [save_id, target],
            )
            .unwrap();
        }
        let result = split_posts(&conn).unwrap();
        assert_eq!(
            result,
            json!([{
                "key": "instagram:post",
                "source": "local",
                "title": "Gallery title",
                "saveIds": ["second", "first"],
                "savedAt": 200
            }])
        );
    }

    #[test]
    fn folder_metadata_and_tag_groups_match_wire_shapes() {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        conn.execute(
            "INSERT INTO folders(id, name, sort_order, created_at) VALUES ('folder', 'Folder', 0, 10)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO folder_metadata(folder_id, description, external_link) VALUES ('folder', 'Description', 'https://example.com')",
            [],
        )
        .unwrap();
        assert_eq!(
            folder_metadata_get(&conn, &json!({ "folderId": "folder" })).unwrap(),
            json!({
                "folderId": "folder",
                "description": "Description",
                "externalLink": "https://example.com"
            })
        );
        assert_eq!(
            folder_metadata_get(&conn, &json!({ "folderId": "missing" })).unwrap(),
            json!({
                "folderId": "missing",
                "description": Value::Null,
                "externalLink": Value::Null
            })
        );

        conn.execute(
            "INSERT INTO tag_groups(id, name, description, color, sort_order, collapsed, created_at) VALUES
             ('group-b', 'Beta', NULL, '#fff', 2, 0, 20),
             ('group-a', 'Alpha', 'Description', NULL, 1, 1, 10)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tags(id, name, starred, archived, usage_count, created_at) VALUES
             ('tag-b', 'beta', 0, 0, 0, 20),
             ('tag-a', 'alpha', 0, 0, 0, 10)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tag_group_members(tag_id, group_id, sort_order) VALUES
             ('tag-b', 'group-a', 2),
             ('tag-a', 'group-a', 1),
             ('tag-b', 'group-b', 1)",
            [],
        )
        .unwrap();
        let groups = list_tag_groups(&conn).unwrap();
        assert_eq!(
            groups,
            json!([
                {
                    "id": "group-a",
                    "name": "Alpha",
                    "description": "Description",
                    "color": Value::Null,
                    "sortOrder": 1,
                    "collapsed": true,
                    "createdAt": 10,
                    "tagIds": ["tag-a", "tag-b"],
                    "tagNames": ["alpha", "beta"]
                },
                {
                    "id": "group-b",
                    "name": "Beta",
                    "description": Value::Null,
                    "color": "#fff",
                    "sortOrder": 2,
                    "collapsed": false,
                    "createdAt": 20,
                    "tagIds": ["tag-b"],
                    "tagNames": ["beta"]
                }
            ])
        );
    }

    #[test]
    fn folder_summaries_previews_and_downloading_use_recursive_live_scopes() {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        for (id, parent, name, sort) in [
            ("root", None, "Root", 0),
            ("child-b", Some("root"), "Beta", 2),
            ("child-a", Some("root"), "Alpha", 1),
            ("grand", Some("child-a"), "Grand", 1),
        ] {
            conn.execute(
                "INSERT INTO folders(id, parent_id, name, sort_order, created_at) VALUES (?, ?, ?, ?, 0)",
                rusqlite::params![id, parent, name, sort],
            )
            .unwrap();
        }
        insert_save(&conn, "direct-new", 300, "complete", None);
        insert_save(&conn, "nested-old", 100, "complete", None);
        insert_save(&conn, "direct-ingesting", 400, "ingesting", None);
        insert_save(&conn, "direct-deleted", 500, "complete", Some(50));
        for (save_id, folder_id) in [
            ("direct-new", "child-a"),
            ("nested-old", "grand"),
            ("direct-ingesting", "child-a"),
            ("direct-deleted", "child-a"),
        ] {
            conn.execute(
                "INSERT INTO save_folders(save_id, folder_id) VALUES (?, ?)",
                [save_id, folder_id],
            )
            .unwrap();
        }

        assert_eq!(
            folder_downloading_count(&conn, &json!({ "folderIds": ["child-a"] })).unwrap(),
            json!({ "count": 1 })
        );
        assert_eq!(
            folder_previews(&conn, &json!({ "folderIds": ["child-a"], "limit": 1 })).unwrap(),
            json!({ "child-a": ["direct-new"] })
        );
        assert_eq!(
            folder_summaries(&conn, &json!({ "parentId": "root" })).unwrap(),
            json!([
                {
                    "id": "child-a",
                    "directSaveCount": 1,
                    "downloadingCount": 1,
                    "childFolderCount": 1,
                    "previewSaveIds": ["direct-new", "nested-old"]
                },
                {
                    "id": "child-b",
                    "directSaveCount": 0,
                    "downloadingCount": 0,
                    "childFolderCount": 0,
                    "previewSaveIds": []
                }
            ])
        );
    }

    #[test]
    fn mentioned_by_returns_live_mentioning_saves_newest_first() {
        let conn = Connection::open_in_memory().unwrap();
        create_wire_tables(&conn);
        insert_save(&conn, "target", 100, "complete", None);
        insert_save(&conn, "older-note", 200, "complete", None);
        insert_save(&conn, "newer-note", 300, "ingesting", None);
        insert_save(&conn, "deleted-note", 400, "complete", Some(50));
        for save_id in ["older-note", "newer-note", "deleted-note", "target"] {
            conn.execute(
                "INSERT INTO save_relations(kind, save_id, target) VALUES ('mention', ?, 'target')",
                [save_id],
            )
            .unwrap();
        }
        assert_eq!(
            saves_mentioned_by(&conn, &json!({ "id": "target" })).unwrap(),
            json!({ "ids": ["newer-note", "older-note"] })
        );
    }

    #[test]
    fn query_rejects_a_mismatched_request_library() {
        let conn = query_fixture();
        let error = saves_query_page(&conn, &json!({ "libraryId": "other-library" }), "library")
            .unwrap_err();
        assert!(error.starts_with("library_mismatch:"));
        assert!(
            saves_query_page(&conn, &json!({ "libraryId": "" }), "library").is_ok(),
            "upstream treats an empty libraryId as absent"
        );
    }

    #[test]
    fn query_ids_ignores_cursor_like_the_upstream_full_id_path() {
        let conn = query_fixture();
        let result = saves_query_ids(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "cursor": {
                    "value": 300,
                    "id": "active-new",
                    "libraryId": "other-library",
                    "sortSignature": "stale"
                }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(result["ids"], json!(["active-new", "active-old", "inbox"]));
    }

    #[test]
    fn query_page_applies_nested_upstream_scope_shape() {
        let conn = query_fixture();
        let folder = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "scope": { "folderIds": ["folder"] }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(folder["ids"], json!(["active-old"]));

        let inbox = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "scope": { "inbox": "review" }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(inbox["ids"], json!(["inbox"]));

        let none = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "scope": { "saveIds": [] }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(none["ids"], json!([]));

        let negated_empty = saves_query_page(
            &conn,
            &json!({
                "query": { "combinator": "and", "rules": [], "not": true }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(negated_empty["ids"], json!([]));
    }

    #[test]
    fn query_count_counts_non_deleted_rows_including_ingesting() {
        let conn = query_fixture();
        for input in [
            json!({ "query": Value::Null }),
            json!({ "query": { "combinator": "and", "rules": [] } }),
        ] {
            assert_eq!(
                saves_query_count(&conn, &input).unwrap(),
                json!({ "count": 4 })
            );
        }
        assert_eq!(
            saves_query_count(
                &conn,
                &json!({ "query": { "combinator": "and", "rules": [], "not": true } }),
            )
            .unwrap(),
            json!({ "count": 0 })
        );
        assert_eq!(
            saves_query_count(
                &conn,
                &json!({
                    "query": {
                        "combinator": "and",
                        "rules": [{ "field": "tags", "operator": "some", "value": ["tag"] }]
                    }
                }),
            )
            .unwrap(),
            json!({ "count": 1 })
        );
    }

    #[test]
    fn invalid_cursor_shape_uses_the_upstream_zod_message() {
        let conn = query_fixture();
        let error =
            saves_query_page(&conn, &json!({ "cursor": "not-a-cursor" }), "library").unwrap_err();
        assert_eq!(
            error,
            "[\n  {\n    \"expected\": \"object\",\n    \"code\": \"invalid_type\",\n    \"path\": [\n      \"cursor\"\n    ],\n    \"message\": \"Invalid input: expected object, received string\"\n  }\n]"
        );
        let error =
            saves_query_ids(&conn, &json!({ "cursor": "not-a-cursor" }), "library").unwrap_err();
        assert!(error.contains("invalid_type"));
    }

    #[test]
    fn query_cursor_errors_use_upstream_names_and_messages() {
        let conn = query_fixture();
        let mut cursor = json!({
            "value": 300,
            "id": "active-new",
            "libraryId": "other-library",
            "sortSignature": "savedAt:desc:pond::[]"
        });
        let error = saves_query_page(
            &conn,
            &json!({ "sortKey": "savedAt", "sortDir": "desc", "cursor": cursor }),
            "library",
        )
        .unwrap_err();
        assert_eq!(
            error,
            "library_mismatch: This cursor belongs to another Library. Run the search again."
        );

        cursor["libraryId"] = json!("library");
        cursor["sortSignature"] = json!("stale");
        let error = saves_query_page(
            &conn,
            &json!({ "sortKey": "savedAt", "sortDir": "desc", "cursor": cursor }),
            "library",
        )
        .unwrap_err();
        assert_eq!(
            error,
            "stale_cursor: The sort order changed. Run the search again."
        );
    }

    #[test]
    fn query_page_null_cursor_value_follows_upstream_general_cursor_path() {
        let conn = query_fixture();
        let page = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "cursor": {
                    "value": Value::Null,
                    "id": "active-new",
                    "libraryId": "library",
                    "sortSignature": "savedAt:desc:pond::[]"
                }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(page["ids"], json!([]));
        assert_eq!(page["total"], json!(3));
        assert_eq!(page["nextCursor"], Value::Null);

        let after_pinned_rank = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "cursor": {
                    "value": 300,
                    "id": "active-new",
                    "rank": 0,
                    "libraryId": "library",
                    "sortSignature": "savedAt:desc:pond::[]"
                }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(
            after_pinned_rank["ids"],
            json!(["active-new", "active-old", "inbox"])
        );

        let string_value = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "cursor": {
                    "value": "300",
                    "id": "active-new",
                    "libraryId": "library",
                    "sortSignature": "savedAt:desc:pond::[]"
                }
            }),
            "library",
        )
        .unwrap();
        assert_eq!(string_value["ids"], json!(["active-old", "inbox"]));
    }
}
