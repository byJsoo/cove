use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub type ReadResult<T> = Result<T, String>;

pub(crate) fn coerce_string(value: Option<&Value>) -> String {
    fn js_string(value: &Value) -> String {
        match value {
            Value::Null => "null".into(),
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            Value::Array(values) => values
                .iter()
                .map(|value| match value {
                    Value::Null => String::new(),
                    _ => js_string(value),
                })
                .collect::<Vec<_>>()
                .join(","),
            Value::Object(_) => "[object Object]".into(),
        }
    }
    match value {
        None | Some(Value::Null) => String::new(),
        Some(value) => js_string(value),
    }
}

fn coerce_number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(f64::NAN),
        Some(Value::Bool(flag)) => usize::from(*flag) as f64,
        _ => f64::NAN,
    }
}

fn failure(reason: &str) -> Value {
    json!({ "ok": false, "reason": reason })
}

fn is_auxiliary_kind(kind: &str) -> bool {
    matches!(
        kind,
        "thumbnail" | "thumbnail_dark" | "avatar" | "source_icon" | "poster" | "article"
    )
}

fn normalize_posix_absolute(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

fn windows_root(path: &str) -> Option<(String, String)> {
    let path = path.replace('/', "\\");
    if let Some(rest) = path.strip_prefix("\\\\") {
        let mut pieces = rest.split('\\').filter(|piece| !piece.is_empty());
        let server = pieces.next()?;
        let share = pieces.next()?;
        let prefix_len = 2 + server.len() + 1 + share.len();
        let consumed = if path.len() > prefix_len {
            prefix_len + 1
        } else {
            prefix_len
        };
        return Some((
            format!("\\\\{server}\\{share}\\"),
            path[consumed..].to_string(),
        ));
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        return Some((path[..3].to_string(), path[3..].to_string()));
    }
    if let Some(rest) = path.strip_prefix('\\') {
        return Some(("\\".to_string(), rest.to_string()));
    }
    None
}

/** Lexically normalize an absolute Windows path the way Node's win32 path.resolve
 * does for the absolute paths Cove handles. Drive-relative paths are outside the
 * Library use case here; absolute drive and UNC paths keep their casing. */
fn normalize_windows_absolute(path: &str) -> String {
    let path = path.replace('/', "\\");
    let Some((root, rest)) = windows_root(&path) else {
        return path.trim_end_matches('\\').to_string();
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        root
    } else {
        format!("{}{}", root, parts.join("\\"))
    }
}

fn windows_base_root(path: &str) -> String {
    windows_root(path)
        .map(|(root, _)| root)
        .unwrap_or_else(|| "\\".to_string())
}

fn windows_join(base: &Path, child: &str) -> String {
    let child = child.replace('/', "\\");
    let base_text = base.to_string_lossy().replace('/', "\\");
    if child.starts_with("\\\\") || windows_root(&child).is_some_and(|(root, _)| root.len() > 1) {
        return normalize_windows_absolute(&child);
    }
    if let Some(rest) = child.strip_prefix('\\') {
        return normalize_windows_absolute(&format!("{}{}", windows_base_root(&base_text), rest));
    }
    normalize_windows_absolute(&format!("{}\\{}", base_text.trim_end_matches('\\'), child))
}

/** Lexically normalize an absolute path the way Node's platform path.resolve does,
 * without requiring the target to exist. */
fn normalize_absolute(path: &str) -> String {
    if cfg!(windows) {
        normalize_windows_absolute(path)
    } else {
        normalize_posix_absolute(path)
    }
}

pub(crate) fn node_join(base: &Path, child: &str) -> String {
    if cfg!(windows) {
        return windows_join(base, child);
    }
    let mut joined = base.to_string_lossy().trim_end_matches('/').to_string();
    joined.push('/');
    joined.push_str(child);
    normalize_absolute(&joined)
}

fn resolve_save_file(library_root: &Path, id: &str, file_path: &str) -> (String, String) {
    let saves_root = normalize_absolute(&format!("{}/items", library_root.to_string_lossy()));
    let save_dir = format!("{}/{}.info", saves_root, id);
    (saves_root, node_join(Path::new(&save_dir), file_path))
}

fn resolve_file_path(
    library_root: &Path,
    id: &str,
    files: Option<&Value>,
    file_index: f64,
) -> Value {
    let Some(files) = files.and_then(Value::as_array) else {
        return failure("no_files");
    };
    if files.is_empty() {
        return failure("no_files");
    }
    let index = if file_index.is_finite()
        && file_index >= 0.0
        && file_index.fract() == 0.0
        && file_index <= usize::MAX as f64
    {
        Some(file_index as usize)
    } else {
        None
    };
    let Some(file) = index.and_then(|index| files.get(index)) else {
        return failure("out_of_range");
    };
    let kind = file.get("kind").and_then(Value::as_str).unwrap_or("");
    if is_auxiliary_kind(kind) {
        return failure("auxiliary_file");
    }
    let path = file.get("path").and_then(Value::as_str).unwrap_or("");
    let (saves_root, absolute) = resolve_save_file(library_root, id, path);
    let separator = std::path::MAIN_SEPARATOR;
    if absolute != saves_root && !absolute.starts_with(&format!("{saves_root}{separator}")) {
        return failure("unsafe_path");
    }
    if !Path::new(&absolute).exists() {
        return failure("missing");
    }
    json!({ "ok": true, "path": absolute })
}

pub fn save_file_path(connection: &Connection, input: &Value, library_root: &Path) -> Value {
    let id = coerce_string(input.get("id"));
    if id.is_empty() {
        return failure("not_found");
    }
    let file_index = {
        let number = coerce_number(input.get("fileIndex"));
        if number.is_finite() { number } else { 0.0 }
    };
    let row = connection.query_row(
        "SELECT files FROM saves WHERE id = ?1",
        params![id],
        |row| row.get::<usize, Option<String>>(0),
    );
    let files_text = match row {
        Ok(files) => files,
        Err(rusqlite::Error::QueryReturnedNoRows) => return failure("not_found"),
        Err(_) => return failure("not_found"),
    };
    let Some(files_text) = files_text else {
        return resolve_file_path(library_root, &id, Some(&Value::Null), file_index);
    };
    match serde_json::from_str::<Value>(&files_text) {
        Ok(files) => resolve_file_path(library_root, &id, Some(&files), file_index),
        Err(_) => failure("not_found"),
    }
}

fn parse_json_text(text: Option<String>) -> Value {
    text.and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null)
}

fn object(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn number_field(object: &Map<String, Value>, key: &str) -> Option<f64> {
    object
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn bool_field(object: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(fallback)
}

fn enum_field(object: &Map<String, Value>, key: &str, allowed: &[&str], fallback: &str) -> Value {
    let value = object
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| allowed.contains(value))
        .unwrap_or(fallback);
    json!(value)
}

fn snap_to_set(value: Option<f64>, allowed: &[i64], fallback: i64) -> Option<i64> {
    let value = value?;
    let number = value.floor();
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    let mut best = fallback;
    let mut best_delta = (fallback as f64 - number).abs();
    for bucket in allowed {
        let delta = (*bucket as f64 - number).abs();
        if delta < best_delta {
            best = *bucket;
            best_delta = delta;
        }
    }
    Some(best)
}

fn snapped_field(object: &Map<String, Value>, key: &str, allowed: &[i64], fallback: i64) -> Value {
    match snap_to_set(number_field(object, key), allowed, fallback) {
        Some(value) => json!(value),
        None => Value::Null,
    }
}

fn clamped_filesize(object: &Map<String, Value>, key: &str, ceiling: i64) -> Value {
    let Some(value) = number_field(object, key) else {
        return Value::Null;
    };
    let number = value.floor() as i64;
    if number <= 0 {
        Value::Null
    } else {
        json!(number.min(ceiling))
    }
}

fn normalize_video(input: &Value) -> Value {
    let input = object(input);
    let mut out = Map::new();
    out.insert(
        "autoDownload".into(),
        json!(bool_field(&input, "autoDownload", false)),
    );
    out.insert(
        "maxHeight".into(),
        snapped_field(
            &input,
            "maxHeight",
            &[144, 240, 360, 480, 720, 1080, 1440, 2160, 4320],
            1080,
        ),
    );
    out.insert(
        "maxFps".into(),
        snapped_field(&input, "maxFps", &[24, 30, 60], 60),
    );
    out.insert(
        "videoCodec".into(),
        enum_field(
            &input,
            "videoCodec",
            &["h264", "hevc", "av1", "vp9", "any"],
            "h264",
        ),
    );
    out.insert(
        "audioCodec".into(),
        enum_field(&input, "audioCodec", &["aac", "opus", "any"], "aac"),
    );
    out.insert(
        "container".into(),
        enum_field(
            &input,
            "container",
            &["auto", "mp4", "mkv", "webm", "mov"],
            "auto",
        ),
    );
    out.insert(
        "maxFileSizeMb".into(),
        clamped_filesize(&input, "maxFileSizeMb", 10_000),
    );
    out.insert(
        "subtitles".into(),
        enum_field(&input, "subtitles", &["off", "download", "embed"], "off"),
    );
    out.insert(
        "subtitleLang".into(),
        json!(
            input
                .get("subtitleLang")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("en")
        ),
    );
    for (key, fallback) in [
        ("embedMetadata", true),
        ("embedThumbnail", false),
        ("embedChapters", false),
        ("sponsorblockRemove", false),
    ] {
        out.insert(key.into(), json!(bool_field(&input, key, fallback)));
    }
    Value::Object(out)
}

fn normalize_image(input: &Value) -> Value {
    let input = object(input);
    let mut out = Map::new();
    out.insert(
        "maxLongEdge".into(),
        snapped_field(&input, "maxLongEdge", &[1024, 2048, 4096, 8192], 2048),
    );
    out.insert(
        "format".into(),
        enum_field(
            &input,
            "format",
            &["original", "jpeg", "png", "webp", "avif"],
            "original",
        ),
    );
    out.insert(
        "quality".into(),
        json!(
            number_field(&input, "quality")
                .map(|value| (value.floor() as i64).clamp(1, 100))
                .unwrap_or(80)
        ),
    );
    for (key, fallback) in [
        ("lossless", false),
        ("progressive", false),
        ("preserveMetadata", false),
    ] {
        out.insert(key.into(), json!(bool_field(&input, key, fallback)));
    }
    out.insert(
        "maxFileSizeMb".into(),
        clamped_filesize(&input, "maxFileSizeMb", 1000),
    );
    out.insert(
        "splitPosts".into(),
        json!(bool_field(&input, "splitPosts", false)),
    );
    out.insert(
        "splitMinMedia".into(),
        json!(
            snap_to_set(number_field(&input, "splitMinMedia"), &[2, 3, 4, 5, 10], 2).unwrap_or(2)
        ),
    );
    Value::Object(out)
}

fn insert_bool_override(out: &mut Map<String, Value>, input: &Map<String, Value>, key: &str) {
    if let Some(value) = input.get(key).and_then(Value::as_bool) {
        out.insert(key.into(), json!(value));
    }
}

fn insert_number_override(out: &mut Map<String, Value>, input: &Map<String, Value>, key: &str) {
    match input.get(key) {
        Some(Value::Null) => {
            out.insert(key.into(), Value::Null);
        }
        Some(Value::Number(number)) => {
            out.insert(key.into(), json!(number));
        }
        _ => {}
    }
}

fn insert_enum_override(
    out: &mut Map<String, Value>,
    input: &Map<String, Value>,
    key: &str,
    allowed: &[&str],
) {
    if let Some(value) = input
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| allowed.contains(value))
    {
        out.insert(key.into(), json!(value));
    }
}

fn video_override(input: &Value) -> Value {
    let input = object(input);
    let mut out = Map::new();
    insert_bool_override(&mut out, &input, "autoDownload");
    insert_number_override(&mut out, &input, "maxHeight");
    insert_number_override(&mut out, &input, "maxFps");
    insert_enum_override(
        &mut out,
        &input,
        "videoCodec",
        &["h264", "hevc", "av1", "vp9", "any"],
    );
    insert_enum_override(&mut out, &input, "audioCodec", &["aac", "opus", "any"]);
    insert_enum_override(
        &mut out,
        &input,
        "container",
        &["auto", "mp4", "mkv", "webm", "mov"],
    );
    insert_number_override(&mut out, &input, "maxFileSizeMb");
    insert_enum_override(&mut out, &input, "subtitles", &["off", "download", "embed"]);
    if let Some(value) = input
        .get("subtitleLang")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        out.insert("subtitleLang".into(), json!(value));
    }
    for key in [
        "embedMetadata",
        "embedThumbnail",
        "embedChapters",
        "sponsorblockRemove",
    ] {
        insert_bool_override(&mut out, &input, key);
    }
    Value::Object(out)
}

fn image_override(input: &Value) -> Value {
    let input = object(input);
    let mut out = Map::new();
    insert_number_override(&mut out, &input, "maxLongEdge");
    insert_enum_override(
        &mut out,
        &input,
        "format",
        &["original", "jpeg", "png", "webp", "avif"],
    );
    insert_number_override(&mut out, &input, "quality");
    for key in ["lossless", "progressive", "preserveMetadata"] {
        insert_bool_override(&mut out, &input, key);
    }
    insert_number_override(&mut out, &input, "maxFileSizeMb");
    insert_bool_override(&mut out, &input, "splitPosts");
    insert_number_override(&mut out, &input, "splitMinMedia");
    Value::Object(out)
}

const EXTERNAL_SOURCES: &[&str] = &[
    "twitter",
    "instagram",
    "pinterest",
    "arena",
    "cosmos",
    "tiktok",
    "youtube",
    "reddit",
    "threads",
    "github",
    "substack",
    "tumblr",
    "savee",
    "behance",
    "vimeo",
    "dribbble",
    "unsplash",
    "bluesky",
    "marked",
    "linkedin",
    "mymind",
];

fn source_overrides(input: &Value, video: bool) -> Value {
    let mut out = Map::new();
    let Some(sources) = input.get("sources").and_then(Value::as_object) else {
        return Value::Object(out);
    };
    for source in EXTERNAL_SOURCES {
        if let Some(stored) = sources.get(*source) {
            let parsed = if video {
                video_override(stored)
            } else {
                image_override(stored)
            };
            out.insert((*source).to_string(), parsed);
        }
    }
    Value::Object(out)
}

fn default_video() -> Value {
    json!({
        "autoDownload": false,
        "maxHeight": 1080,
        "maxFps": null,
        "videoCodec": "h264",
        "audioCodec": "aac",
        "container": "auto",
        "maxFileSizeMb": 500,
        "subtitles": "off",
        "subtitleLang": "en",
        "embedMetadata": true,
        "embedThumbnail": false,
        "embedChapters": false,
        "sponsorblockRemove": false,
    })
}

fn default_image() -> Value {
    json!({
        "maxLongEdge": 2048,
        "format": "original",
        "quality": 80,
        "lossless": false,
        "progressive": false,
        "preserveMetadata": false,
        "maxFileSizeMb": 10,
        "splitPosts": false,
        "splitMinMedia": 2,
    })
}

fn download_config(input: &Value) -> Value {
    let video_input = match input.get("video") {
        None | Some(Value::Null) => default_video(),
        Some(value) => value.clone(),
    };
    let image_input = match input.get("image") {
        None | Some(Value::Null) => default_image(),
        Some(value) => value.clone(),
    };
    json!({
        "videoDownload": normalize_video(&video_input),
        "imageDownload": normalize_image(&image_input),
        "videoDownloadSources": source_overrides(&video_input, true),
        "imageDownloadSources": source_overrides(&image_input, false),
    })
}

fn library_downloads(library_root: &Path) -> Option<Value> {
    let text = fs::read_to_string(library_root.join("settings.json")).ok()?;
    let settings = serde_json::from_str::<Value>(&text).ok()?;
    let data = settings.get("data")?.as_object()?;
    data.get("downloads").cloned()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

pub fn settings_get(connection: &Connection, library_root: &Path) -> ReadResult<Value> {
    let row = connection
        .query_row(
            "SELECT id, video_download, image_download, prefs, library_root, onboarded, updated_at \
             FROM settings WHERE id = 'singleton'",
            [],
            |row| {
                Ok((
                    row.get::<usize, Option<String>>(0)?,
                    row.get::<usize, Option<String>>(1)?,
                    row.get::<usize, Option<String>>(2)?,
                    row.get::<usize, Option<String>>(3)?,
                    row.get::<usize, Option<String>>(4)?,
                    row.get::<usize, Option<i64>>(5)?,
                    row.get::<usize, Option<i64>>(6)?,
                ))
            },
        )
        .optional()
        .map_err(|error| format!("could not read settings: {error}"))?;

    let (video_text, image_text, mut out) =
        if let Some((id, video, image, prefs, library_root, onboarded, updated_at)) = row {
            let mut out = Map::new();
            out.insert(
                "id".into(),
                json!(id.unwrap_or_else(|| "singleton".to_string())),
            );
            out.insert("videoDownload".into(), parse_json_text(video.clone()));
            out.insert("imageDownload".into(), parse_json_text(image.clone()));
            out.insert("prefs".into(), parse_json_text(prefs));
            out.insert(
                "libraryRoot".into(),
                library_root.map_or(Value::Null, Value::String),
            );
            out.insert("onboarded".into(), json!(onboarded.unwrap_or(0) != 0));
            out.insert("updatedAt".into(), json!(updated_at.unwrap_or_default()));
            (video, image, out)
        } else {
            let mut out = Map::new();
            out.insert("id".into(), json!("singleton"));
            out.insert("libraryRoot".into(), Value::Null);
            out.insert("updatedAt".into(), json!(now_ms()));
            (None, None, out)
        };

    let device_input = json!({
        "video": video_text.and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null),
        "image": image_text.and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null),
    });
    let active_library_root = library_root.to_string_lossy().to_string();
    if out.get("libraryRoot").and_then(Value::as_str) != Some(active_library_root.as_str()) {
        out.insert("libraryRoot".into(), json!(active_library_root));
        out.insert("updatedAt".into(), json!(now_ms()));
    }

    let downloads_input = library_downloads(library_root).unwrap_or(device_input);
    let downloads = download_config(&downloads_input);
    if let Some(downloads) = downloads.as_object() {
        for (key, value) in downloads {
            out.insert(key.clone(), value.clone());
        }
    }
    Ok(Value::Object(out))
}

fn valid_icon(value: &str) -> bool {
    if value.len() > 1_000_000 {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    let Some(media) = lower.strip_prefix("data:image/") else {
        return false;
    };
    let Some((kind, _)) = media.split_once(";base64,") else {
        return false;
    };
    !kind.is_empty()
        && kind.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-')
        })
}

fn valid_accent(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit())
}

fn strip_suffix(name: &str, suffix: &str) -> String {
    if name.len() >= suffix.len() && name.to_ascii_lowercase().ends_with(suffix) {
        name[..name.len() - suffix.len()].to_string()
    } else {
        name.to_string()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Library")
        .to_string()
}

fn identity_name(path: &Path) -> String {
    let name = file_name(path);
    let lower = name.to_ascii_lowercase();
    let stripped = if lower.ends_with(".pond") {
        &name[..name.len() - ".pond".len()]
    } else if lower.ends_with(".library") {
        &name[..name.len() - ".library".len()]
    } else {
        &name
    };
    if stripped.is_empty() {
        "Library".to_string()
    } else {
        stripped.to_string()
    }
}

struct Identity {
    name: String,
    icon: Option<String>,
    accent: Option<String>,
}

fn read_library_identity(root: &Path) -> Identity {
    let fallback = |root: &Path| Identity {
        name: identity_name(root),
        icon: None,
        accent: None,
    };
    let Ok(text) = fs::read_to_string(root.join("metadata.json")) else {
        return fallback(root);
    };
    let Ok(metadata) = serde_json::from_str::<Value>(&text) else {
        return fallback(root);
    };
    let Some(metadata) = metadata.as_object() else {
        return fallback(root);
    };
    let invalid = ["name", "icon", "accent"]
        .iter()
        .any(|key| match (metadata.get(*key), *key) {
            (Some(value), "name") => value
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .is_none(),
            (Some(value), "icon") => value.as_str().is_none_or(|value| !valid_icon(value)),
            (Some(value), "accent") => value.as_str().is_none_or(|value| !valid_accent(value)),
            _ => false,
        });
    if invalid {
        return fallback(root);
    }
    let icon = metadata
        .get("icon")
        .and_then(Value::as_str)
        .map(str::to_string);
    Identity {
        name: metadata
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| identity_name(root)),
        icon: icon.clone(),
        accent: metadata
            .get("accent")
            .and_then(Value::as_str)
            .map(str::to_uppercase),
    }
}

pub fn recent_libraries(app_data: &Path, active_path: &Path) -> ReadResult<Value> {
    let file = app_data.join("recent-libraries.json");
    let mut history = if file.exists() {
        let text = fs::read_to_string(&file)
            .map_err(|error| format!("could not read recent libraries: {error}"))?;
        serde_json::from_str::<Vec<Value>>(&text)
            .map_err(|error| format!("could not parse recent libraries: {error}"))?
    } else {
        Vec::new()
    };
    for entry in &history {
        let valid = entry.as_object().is_some_and(|entry| {
            entry.get("path").is_some_and(Value::is_string)
                && entry.get("lastOpened").is_some_and(Value::is_number)
                && entry.get("icon").is_none_or(|value| value.is_string())
                && entry.get("hidden").is_none_or(|value| value.is_boolean())
        });
        if !valid {
            return Err("could not parse recent libraries: invalid entry shape".into());
        }
    }
    let active = normalize_absolute(&active_path.to_string_lossy());
    if !history
        .iter()
        .any(|entry| entry.get("path").and_then(Value::as_str) == Some(active.as_str()))
    {
        history.insert(0, json!({ "path": active, "lastOpened": 0 }));
    }

    let mut output = Vec::new();
    for entry in history {
        if entry.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(path_text) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        let path = PathBuf::from(path_text);
        let available = fs::metadata(path.join("metadata.json")).is_ok();
        let identity = available.then(|| read_library_identity(&path));
        let fallback_name = strip_suffix(&file_name(&path), ".pond");
        let mut row = Map::new();
        row.insert("path".into(), json!(path_text));
        row.insert(
            "lastOpened".into(),
            entry.get("lastOpened").cloned().unwrap_or_else(|| json!(0)),
        );
        row.insert(
            "icon".into(),
            identity
                .as_ref()
                .and_then(|identity| identity.icon.clone().map(Value::String))
                .or_else(|| entry.get("icon").cloned())
                .unwrap_or(Value::Null),
        );
        row.insert(
            "accent".into(),
            identity
                .as_ref()
                .and_then(|identity| identity.accent.clone())
                .map_or(Value::Null, Value::String),
        );
        row.insert(
            "name".into(),
            json!(
                identity
                    .as_ref()
                    .map(|identity| identity.name.clone())
                    .unwrap_or(fallback_name)
            ),
        );
        row.insert("active".into(), json!(path_text == active));
        row.insert("available".into(), json!(available));
        output.push(Value::Object(row));
    }
    Ok(Value::Array(output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "cove-system-reads-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn windows_paths_normalize_and_join_like_node_win32() {
        assert_eq!(
            normalize_windows_absolute("C:/Libs/A.pond//"),
            "C:\\Libs\\A.pond"
        );
        assert_eq!(
            normalize_windows_absolute("C:\\Libs\\A.pond\\"),
            "C:\\Libs\\A.pond"
        );
        assert_eq!(normalize_windows_absolute("C:\\foo\\..\\bar"), "C:\\bar");
        assert_eq!(
            normalize_windows_absolute("\\\\server\\share"),
            "\\\\server\\share\\"
        );
        assert_eq!(
            windows_join(
                Path::new("C:\\Libraries\\My.pond\\items\\save.info"),
                "image.png"
            ),
            "C:\\Libraries\\My.pond\\items\\save.info\\image.png"
        );
        assert_eq!(
            windows_join(Path::new("C:\\Libraries\\My.pond"), "\\cache\\x"),
            "C:\\cache\\x"
        );
        assert_eq!(
            windows_join(Path::new("C:\\Libraries\\My.pond"), "..\\outside.png"),
            "C:\\Libraries\\outside.png"
        );
    }

    #[test]
    fn save_file_resolution_matches_upstream_reasons() {
        let root = temp_root("files");
        let id = "01TESTSAVE";
        let save_dir = root.join("items").join(format!("{id}.info"));
        fs::create_dir_all(&save_dir).unwrap();
        fs::write(save_dir.join("image.png"), b"image").unwrap();
        fs::write(save_dir.join("image.png_thumbnail.webp"), b"thumb").unwrap();
        let files = json!([
            {"kind":"image","path":"image.png"},
            {"kind":"thumbnail","path":"image.png_thumbnail.webp"},
        ]);

        let primary = resolve_file_path(&root, id, Some(&files), 0.0);
        assert_eq!(primary.get("ok"), Some(&json!(true)));
        assert!(
            primary
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|path| path.ends_with("image.png"))
        );
        assert_eq!(
            resolve_file_path(&root, id, Some(&files), 1.0).get("reason"),
            Some(&json!("auxiliary_file"))
        );
        assert_eq!(
            resolve_file_path(&root, id, Some(&files), 99.0).get("reason"),
            Some(&json!("out_of_range"))
        );
        assert_eq!(
            resolve_file_path(&root, id, Some(&json!([])), 0.0).get("reason"),
            Some(&json!("no_files"))
        );
        let traversal = json!([{"kind":"image","path":"../../outside.png"}]);
        assert_eq!(
            resolve_file_path(&root, id, Some(&traversal), 0.0).get("reason"),
            Some(&json!("unsafe_path"))
        );
        let missing = json!([{"kind":"image","path":"missing.png"}]);
        assert_eq!(
            resolve_file_path(&root, id, Some(&missing), 0.0).get("reason"),
            Some(&json!("missing"))
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn save_file_path_distinguishes_missing_rows_and_empty_files() {
        let root = temp_root("db");
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute("CREATE TABLE saves (id TEXT PRIMARY KEY, files TEXT)", [])
            .unwrap();
        connection
            .execute("INSERT INTO saves (id, files) VALUES ('empty', '[]')", [])
            .unwrap();
        assert_eq!(
            save_file_path(&connection, &json!({"id":"missing"}), &root).get("reason"),
            Some(&json!("not_found"))
        );
        assert_eq!(
            save_file_path(&connection, &json!({"id":"empty"}), &root).get("reason"),
            Some(&json!("no_files"))
        );
        assert_eq!(
            save_file_path(&connection, &json!({"id":""}), &root).get("reason"),
            Some(&json!("not_found"))
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_config_normalizes_library_downloads() {
        let input = json!({
            "video": {
                "autoDownload": true,
                "maxHeight": 721,
                "maxFps": 61,
                "videoCodec": "av1",
                "audioCodec": "opus",
                "container": "mp4",
                "maxFileSizeMb": 501.8,
                "subtitles": "embed",
                "subtitleLang": " en ",
                "embedMetadata": false,
                "embedThumbnail": true,
                "embedChapters": true,
                "sponsorblockRemove": true,
                "sources": {"twitter": {"maxHeight": 999, "subtitles": "download"}}
            },
            "image": {
                "maxLongEdge": 2050,
                "format": "webp",
                "quality": 81.8,
                "lossless": true,
                "progressive": true,
                "preserveMetadata": true,
                "maxFileSizeMb": 11.8,
                "splitPosts": true,
                "splitMinMedia": 4,
                "sources": {"instagram": {"format": "png", "splitPosts": true}}
            }
        });
        let config = download_config(&input);
        assert_eq!(config["videoDownload"]["maxHeight"], json!(720));
        assert_eq!(config["videoDownload"]["maxFps"], json!(60));
        assert_eq!(config["videoDownload"]["maxFileSizeMb"], json!(501));
        assert_eq!(config["videoDownload"]["subtitleLang"], json!("en"));
        assert_eq!(
            config["videoDownloadSources"]["twitter"],
            json!({"maxHeight":999,"subtitles":"download"})
        );
        assert_eq!(config["imageDownload"]["maxLongEdge"], json!(2048));
        assert_eq!(config["imageDownload"]["quality"], json!(81));
        assert_eq!(config["imageDownload"]["maxFileSizeMb"], json!(11));
        assert_eq!(
            config["imageDownloadSources"]["instagram"],
            json!({"format":"png","splitPosts":true})
        );
    }

    #[test]
    fn recent_libraries_reads_identity_and_marks_availability() {
        let root = temp_root("recent");
        let app_data = root.join("app-data");
        let active = root.join("Active.pond");
        let offline = root.join("Offline.pond");
        fs::create_dir_all(&app_data).unwrap();
        fs::create_dir_all(&active).unwrap();
        fs::write(
            active.join("metadata.json"),
            r##"{"name":"Design Library","accent":"#ff3366"}"##,
        )
        .unwrap();
        fs::write(
            app_data.join("recent-libraries.json"),
            format!(
                "[{{\"path\":{},\"lastOpened\":2}},{{\"path\":{},\"lastOpened\":1}}]",
                json!(active.to_string_lossy()),
                json!(offline.to_string_lossy())
            ),
        )
        .unwrap();
        let rows = recent_libraries(&app_data, &active).unwrap();
        assert_eq!(rows[0]["name"], json!("Design Library"));
        assert_eq!(rows[0]["accent"], json!("#FF3366"));
        assert_eq!(rows[0]["active"], json!(true));
        assert_eq!(rows[0]["available"], json!(true));
        assert_eq!(rows[1]["name"], json!("Offline"));
        assert_eq!(rows[1]["active"], json!(false));
        assert_eq!(rows[1]["available"], json!(false));
        let _ = fs::remove_dir_all(root);
    }
}
