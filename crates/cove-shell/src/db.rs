pub mod filters;

use rusqlite::{Connection, Row, params_from_iter, types::Value as SqlValue};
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
    Ok(text
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null))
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
                .map_or(Value::Bool(false), |value| Value::Bool(value != 0)),
            Kind::Json => json_column(row, index)?,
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
    let payload = row.get::<usize, Option<String>>(TASK_COLUMNS.len() + 1)?;
    let interactive = payload
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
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

fn unsupported(feature: &str) -> String {
    format!("cove-shell read-only slice does not implement {feature} yet")
}

pub fn saves_list_page(conn: &Connection, input: &Value) -> DbResult<Value> {
    let limit = input
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(250)
        .clamp(1, 500);
    let cursor = input.get("cursor").filter(|value| !value.is_null());
    let mut params = Vec::new();
    let where_sql = if let Some(cursor) = cursor {
        let saved_at = cursor.get("savedAt").and_then(Value::as_i64).unwrap_or(0);
        let id = cursor
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        params.push(SqlValue::Integer(saved_at));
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
    // `query` present-but-`null` fails upstream's request schema; an absent
    // key defaults to the empty query and adds no clause.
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
        return Err(unsupported("notes scope"));
    }
    if let Some(inbox) = scope_value(input, "inbox").and_then(Value::as_str) {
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

fn query_page_or_ids(
    conn: &Connection,
    input: &Value,
    library_id: &str,
    page: bool,
) -> DbResult<Value> {
    if !input_array(input, "_manualOrder").is_empty() {
        return Err(unsupported("manual ordering"));
    }
    if !input_array(input, "_pinnedIds").is_empty() {
        return Err(unsupported("pinned Saves"));
    }
    let sort_key = input
        .get("sortKey")
        .and_then(Value::as_str)
        .unwrap_or("savedAt");
    if sort_key != "savedAt" {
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
        .is_some_and(|request_library| request_library != library_id)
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
            return Err("library_mismatch: This cursor belongs to another Library".into());
        }
        if cursor.get("sortSignature").and_then(Value::as_str) != Some(signature.as_str()) {
            return Err("stale_cursor: The sort order changed".into());
        }
    }
    let ascending = sort_dir == "asc";
    let mut cursor_sql = String::new();
    if let Some(cursor) = cursor {
        let value = cursor.get("value").and_then(Value::as_i64).unwrap_or(0);
        let id = cursor
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if ascending {
            cursor_sql = " AND (saved_at > ? OR (saved_at = ? AND id < ?))".to_string();
            params.push(SqlValue::Integer(value));
            params.push(SqlValue::Integer(value));
            params.push(SqlValue::Text(id));
        } else {
            cursor_sql = " AND (saved_at, id) < (?, ?)".to_string();
            params.push(SqlValue::Integer(value));
            params.push(SqlValue::Text(id));
        }
    }
    let direction = if ascending { "ASC" } else { "DESC" };
    let order_sql = format!("ORDER BY saved_at {direction}, id DESC");
    let where_with_cursor = where_sql.clone() + &cursor_sql;
    if page {
        let limit = input
            .get("limit")
            .and_then(Value::as_i64)
            .unwrap_or(250)
            .clamp(1, 500);
        let total_sql = format!("SELECT COUNT(*) FROM saves {where_sql}");
        let total = conn
            .query_row(&total_sql, params_from_iter(count_params.iter()), |row| {
                row.get::<usize, i64>(0)
            })
            .map_err(db_error)?;
        let sql = format!(
            "SELECT id, saved_at FROM saves {where_with_cursor} {order_sql} LIMIT {}",
            limit + 1
        );
        let mut statement = conn.prepare(&sql).map_err(db_error)?;
        let rows = statement
            .query_map(params_from_iter(params.iter()), |row| {
                Ok((row.get::<usize, String>(0)?, row.get::<usize, i64>(1)?))
            })
            .map_err(db_error)?;
        let mut rows = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_error)?;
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

pub fn saves_get_many(conn: &Connection, input: &Value) -> DbResult<Value> {
    let ids = input_array(input, "ids")
        .into_iter()
        .filter_map(|value| value.as_str().map(str::to_string))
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
    let raw = conn
        .query_row("SELECT raw_json FROM saves WHERE id = ?", [id], |row| {
            row.get::<usize, Option<String>>(0)
        })
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null);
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

pub fn sidebar_counts(conn: &Connection, input: &Value) -> DbResult<Value> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(db_error)?
        .as_millis() as i64;
    let recent_since = now - 7 * 24 * 60 * 60 * 1000;
    let row = conn
        .query_row(
            "SELECT
              COUNT(*),
              SUM(CASE WHEN json_array_length(coalesce(tags,'[]'))=0 THEN 1 ELSE 0 END),
              SUM(CASE WHEN NOT EXISTS(SELECT 1 FROM save_folders WHERE save_id=saves.id) THEN 1 ELSE 0 END),
              SUM(CASE WHEN saved_at >= ? THEN 1 ELSE 0 END),
              SUM(CASE WHEN lower(coalesce(media_type,'')) = 'text' THEN 1 ELSE 0 END),
              SUM(CASE WHEN inbox_state = 'review' THEN 1 ELSE 0 END),
              SUM(CASE WHEN inbox_state = 'snoozed' THEN 1 ELSE 0 END)
             FROM saves WHERE deleted_at IS NULL",
            [recent_since],
            |row| {
                Ok((
                    row.get::<usize, i64>(0)?,
                    row.get::<usize, Option<i64>>(1)?.unwrap_or(0),
                    row.get::<usize, Option<i64>>(2)?.unwrap_or(0),
                    row.get::<usize, Option<i64>>(3)?.unwrap_or(0),
                    row.get::<usize, Option<i64>>(4)?.unwrap_or(0),
                    row.get::<usize, Option<i64>>(5)?.unwrap_or(0),
                    row.get::<usize, Option<i64>>(6)?.unwrap_or(0),
                ))
            },
        )
        .map_err(db_error)?;
    let trash = conn
        .query_row(
            "SELECT COUNT(*) FROM saves WHERE deleted_at IS NOT NULL",
            [],
            |row| row.get::<usize, i64>(0),
        )
        .map_err(db_error)?;
    let mut folder_counts = Map::new();
    let mut statement = conn
        .prepare(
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
            WHERE save_folders.save_id IN (SELECT id FROM saves WHERE deleted_at IS NULL)
            GROUP BY folder_tree.root_id",
        )
        .map_err(db_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<usize, String>(0)?, row.get::<usize, i64>(1)?))
        })
        .map_err(db_error)?;
    for row in rows {
        let (id, count) = row.map_err(db_error)?;
        folder_counts.insert(id, json!(count));
    }
    let recent_ids = input_array(input, "recentIds");
    let mut recently_used = 0_i64;
    let recent_id_texts = recent_ids
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect::<Vec<_>>();
    if !recent_id_texts.is_empty() {
        let placeholders = vec!["?"; recent_id_texts.len()].join(",");
        recently_used = conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM saves WHERE deleted_at IS NULL AND id IN ({placeholders})"
                ),
                params_from_iter(recent_id_texts.iter()),
                |row| row.get::<usize, i64>(0),
            )
            .map_err(db_error)?;
    }
    Ok(json!({
        "library": row.0,
        "untagged": row.1,
        "uncategorized": row.2,
        "recentlyAdded": row.3,
        "inbox": row.5,
        "inboxSnoozed": row.6,
        "recentlyUsed": recently_used,
        "splitPosts": 0,
        "notes": row.4,
        "trash": trash,
        "folders": Value::Object(folder_counts),
        "foldersDownloading": {},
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
             CREATE TABLE save_folders (save_id TEXT, folder_id TEXT);"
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
        assert!(first["nextCursor"].is_object());

        let next_input = json!({
            "sortKey": "savedAt",
            "sortDir": "desc",
            "limit": 1,
            "cursor": first["nextCursor"],
        });
        let second = saves_query_page(&conn, &next_input, "library").unwrap();
        assert_eq!(second["ids"], json!(["active-old"]));
    }

    #[test]
    fn query_rejects_a_mismatched_request_library() {
        let conn = query_fixture();
        let error = saves_query_page(&conn, &json!({ "libraryId": "other-library" }), "library")
            .unwrap_err();
        assert!(error.starts_with("library_mismatch:"));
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

    fn filter_fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        filters::register_functions(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE saves (
              id TEXT PRIMARY KEY, status TEXT, deleted_at INTEGER, saved_at INTEGER,
              tags TEXT, title TEXT, source TEXT, site_name TEXT, url TEXT,
              media_type TEXT, favorite INTEGER, notes TEXT, raw_json TEXT,
              raw_slim TEXT
            );
            CREATE TABLE save_folders (save_id TEXT, folder_id TEXT);",
        )
        .unwrap();
        for (id, status, deleted, saved, tags, title, source) in [
            ("tagged", "complete", None, 300, "[\"X\"]", "Alpha", "local"),
            ("plain", "complete", None, 200, "[]", "Beta", "local"),
            ("web", "complete", None, 100, "[]", "Gamma", "web"),
            (
                "ingesting",
                "ingesting",
                None,
                400,
                "[\"X\"]",
                "Delta",
                "local",
            ),
            (
                "trashed",
                "complete",
                Some(500),
                500,
                "[\"X\"]",
                "Epsilon",
                "local",
            ),
        ] {
            conn.execute(
                "INSERT INTO saves (id,status,deleted_at,saved_at,tags,title,source,\
                 media_type,favorite,raw_json,raw_slim,url,site_name,notes)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,'image',0,'{}','{}','',?8,NULL)",
                rusqlite::params![
                    id,
                    status,
                    deleted,
                    saved,
                    tags,
                    title,
                    source,
                    if source == "web" { "x.com" } else { "" }
                ],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn query_page_compiles_structured_filters_inside_live_scope() {
        let conn = filter_fixture();
        let input = json!({
            "sortKey": "savedAt",
            "sortDir": "desc",
            "query": {
                "combinator": "and",
                "rules": [{ "field": "tags", "operator": "some", "value": ["x"] }],
            },
        });
        let page = saves_query_page(&conn, &input, "library").unwrap();
        // The ingesting and trashed rows carry the tag but are out of scope.
        assert_eq!(page["ids"], json!(["tagged"]));
        assert_eq!(page["total"], json!(1));

        let ids = saves_query_ids(&conn, &input, "library").unwrap();
        assert_eq!(ids["ids"], json!(["tagged"]));

        // Trash scope keeps only deleted rows and still applies the filter.
        let trashed = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "scope": { "deletedOnly": true },
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "tags", "operator": "some", "value": ["x"] }],
                },
            }),
            "library",
        )
        .unwrap();
        assert_eq!(trashed["ids"], json!(["trashed"]));

        // The filter combines with the existing scope clauses.
        let scoped = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "scope": { "source": "web" },
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "title", "operator": "contains", "value": "gamma" }],
                },
            }),
            "library",
        )
        .unwrap();
        assert_eq!(scoped["ids"], json!(["web"]));

        // A registered `pond_source_identity` powers the source field.
        let sourced = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "sortDir": "desc",
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "source", "operator": "eq", "value": "x.com" }],
                },
            }),
            "library",
        )
        .unwrap();
        assert_eq!(sourced["ids"], json!(["web"]));
    }

    #[test]
    fn query_page_fails_loudly_on_unsupported_or_invalid_filters() {
        let conn = filter_fixture();
        let error = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "title", "operator": "near", "value": "x" }],
                },
            }),
            "library",
        )
        .unwrap_err();
        assert_eq!(error, "Unsupported filter: title near");

        let invalid = saves_query_page(
            &conn,
            &json!({
                "sortKey": "savedAt",
                "query": {
                    "combinator": "and",
                    "rules": [{ "field": "tags", "operator": "some", "value": "x" }],
                },
            }),
            "library",
        )
        .unwrap_err();
        assert_eq!(invalid, "Invalid filter: tags some");

        // `query: null` fails upstream request validation too.
        let null_query =
            saves_query_page(&conn, &json!({ "query": Value::Null }), "library").unwrap_err();
        assert!(null_query.starts_with("invalid filter query"));
    }

    #[test]
    fn query_still_rejects_unimplemented_features() {
        let conn = filter_fixture();
        let keyword =
            saves_query_page(&conn, &json!({ "keywords": "alpha" }), "library").unwrap_err();
        assert!(keyword.contains("keyword search"));
        let notes =
            saves_query_page(&conn, &json!({ "scope": { "notes": true } }), "library").unwrap_err();
        assert!(notes.contains("notes scope"));
        let manual = saves_query_page(
            &conn,
            &json!({ "sortKey": "manual", "_manualOrder": ["tagged"] }),
            "library",
        )
        .unwrap_err();
        assert!(manual.contains("manual ordering") || manual.contains("sort key manual"));
        let pinned =
            saves_query_page(&conn, &json!({ "_pinnedIds": ["tagged"] }), "library").unwrap_err();
        assert!(pinned.contains("pinned Saves"));
        let sorted =
            saves_query_page(&conn, &json!({ "sortKey": "title" }), "library").unwrap_err();
        assert!(sorted.contains("sort key title"));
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
    }
}
