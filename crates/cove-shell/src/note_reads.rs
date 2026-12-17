use crate::system_reads;
use crate::validation::{zod_invalid_int, zod_invalid_type, zod_too_small};
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn is_auxiliary_kind(kind: &str) -> bool {
    matches!(
        kind,
        "thumbnail" | "thumbnail_dark" | "avatar" | "source_icon" | "poster" | "article"
    )
}

fn is_markdown_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

fn is_locked_file(file: &Value) -> bool {
    file.get("kind").and_then(Value::as_str) == Some("locked_note")
}

fn note_file_index(files: &[Value]) -> Option<usize> {
    if let Some(index) = files.iter().position(is_locked_file) {
        return Some(index);
    }
    files.iter().position(|file| {
        let kind = file.get("kind").and_then(Value::as_str).unwrap_or("");
        let path = file.get("path").and_then(Value::as_str).unwrap_or("");
        !is_auxiliary_kind(kind) && is_markdown_path(path)
    })
}

fn frontmatter_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?s)^---[ \t]*\r?\n.*?\r?\n(?:---|\.\.\.)[ \t]*(?:\r?\n|$)(?:[ \t]*\r?\n)*")
            .unwrap()
    })
}

fn heading_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^\s*#[ \t]+(.+?)[ \t]*#*[ \t]*(?:\r?\n|$)").unwrap())
}

fn after_heading_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"^\s*\n").unwrap())
}

fn js_trim(text: &str) -> &str {
    text.trim()
}

struct NoteDocument {
    frontmatter: String,
    body: String,
}

fn split_note_document(source: &str, title: Option<&str>) -> NoteDocument {
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let frontmatter = frontmatter_regex()
        .find(text)
        .map(|found| found.as_str().to_string())
        .unwrap_or_default();
    let rest = &text[frontmatter.len()..];
    let wanted = title.map(js_trim).filter(|title| !title.is_empty());
    if let (Some(wanted), Some(first)) = (wanted, heading_regex().captures(rest)) {
        let first_title = first
            .get(1)
            .map(|title| js_trim(title.as_str()))
            .unwrap_or("");
        if first_title == wanted {
            let whole = first.get(0).unwrap().as_str();
            let mut body = &rest[whole.len()..];
            if let Some(blank) = after_heading_regex().find(body) {
                body = &body[blank.len()..];
            }
            return NoteDocument {
                frontmatter,
                body: js_trim(body).to_string(),
            };
        }
    }
    NoteDocument {
        frontmatter,
        body: js_trim(rest).to_string(),
    }
}

fn decode_utf16(units: impl Iterator<Item = u16>, odd_trailing_byte: bool) -> String {
    let mut out = String::new();
    for unit in char::decode_utf16(units) {
        out.push(unit.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    if odd_trailing_byte {
        out.push(char::REPLACEMENT_CHARACTER);
    }
    out
}

fn decode_utf16le(bytes: &[u8]) -> String {
    decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair)),
        !bytes.len().is_multiple_of(2),
    )
}

fn decode_utf16_be_bytes(bytes: &[u8]) -> String {
    decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair)),
        false,
    )
}

fn windows_1252_char(byte: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20ac, 0x0081, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x008d, 0x017d, 0x008f, 0x0090, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022,
        0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x009d, 0x017e, 0x0178,
    ];
    if (0x80..=0x9f).contains(&byte) {
        char::from_u32(u32::from(HIGH[usize::from(byte - 0x80)])).unwrap()
    } else {
        char::from(byte)
    }
}

fn decode_windows_1252(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| windows_1252_char(*byte)).collect()
}

fn likely_utf16(bytes: &[u8]) -> Option<&'static str> {
    let sample_len = bytes.len().min(4096);
    let sample = &bytes[..sample_len];
    let mut even_zeros = 0usize;
    let mut odd_zeros = 0usize;
    for (index, byte) in sample.iter().enumerate() {
        if *byte != 0 {
            continue;
        }
        if index % 2 == 0 {
            even_zeros += 1;
        } else {
            odd_zeros += 1;
        }
    }
    let threshold = (sample_len / 8).max(2);
    if odd_zeros > threshold && odd_zeros > even_zeros * 2 {
        Some("utf-16le")
    } else if even_zeros > threshold && even_zeros > odd_zeros * 2 {
        Some("utf-16be")
    } else {
        None
    }
}

fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        return decode_utf16le(&bytes[2..]);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return decode_utf16_be_bytes(&bytes[2..]);
    }
    match likely_utf16(bytes) {
        Some("utf-16le") => return decode_utf16le(bytes),
        Some("utf-16be") => return decode_utf16_be_bytes(bytes),
        _ => {}
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => decode_windows_1252(bytes),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn save_dir(library_root: &Path, id: &str) -> PathBuf {
    library_root.join("items").join(format!("{id}.info"))
}

fn note_file_path(library_root: &Path, id: &str, file_path: &str) -> PathBuf {
    PathBuf::from(system_reads::node_join(
        &save_dir(library_root, id),
        file_path,
    ))
}

fn parse_files(text: Option<String>) -> Vec<Value> {
    text.and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

fn missing_note_file(description: Option<String>, path: String) -> Value {
    json!({
        "ok": true,
        "markdown": description.unwrap_or_default(),
        "frontmatter": "",
        "path": path,
        "revision": Value::Null,
    })
}

pub fn read_note(
    connection: &Connection,
    input: &Value,
    library_root: &Path,
) -> Result<Value, String> {
    let id = system_reads::coerce_string(input.get("id"));
    let row = connection
        .query_row(
            "SELECT title, description, files FROM saves WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get::<usize, Option<String>>(0)?,
                    row.get::<usize, Option<String>>(1)?,
                    row.get::<usize, Option<String>>(2)?,
                ))
            },
        )
        .ok();
    let Some((title, description, files_text)) = row else {
        return Ok(json!({
            "ok": false,
            "error": "This Note is no longer in the Library."
        }));
    };
    let files = parse_files(files_text);
    let Some(index) = note_file_index(&files) else {
        return Ok(json!({
            "ok": true,
            "markdown": description.unwrap_or_default(),
            "frontmatter": "",
            "path": Value::Null,
            "revision": Value::Null,
        }));
    };
    let file = &files[index];
    let path = file
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let absolute = note_file_path(library_root, &id, &path);
    if is_locked_file(file) {
        if !absolute.exists() {
            return Err("This locked Note's file is missing.".into());
        }
        return Ok(json!({
            "ok": false,
            "error": "This Note is locked. Unlock it with the Lock Password first."
        }));
    }
    let Ok(bytes) = fs::read(&absolute) else {
        return Ok(missing_note_file(description, path));
    };
    let text = decode_text_bytes(&bytes);
    let document = split_note_document(&text, title.as_deref());
    Ok(json!({
        "ok": true,
        "markdown": document.body,
        "frontmatter": document.frontmatter,
        "path": path,
        "revision": sha256_hex(&bytes),
    }))
}

fn version_name_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"^(\d{4})-(\d{2})-(\d{2})T(\d{2})-(\d{2})-(\d{2})Z\.(?:md|locked\.json)$")
            .unwrap()
    })
}

fn floor_div(left: i64, right: i64) -> i64 {
    left.div_euclid(right)
}

fn days_from_civil(mut year: i64, month: i64, day: i64) -> i64 {
    year -= i64::from(month <= 2);
    let era = floor_div(year, 400);
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn date_utc_ms(
    year: i64,
    zero_based_month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> i64 {
    let year = if (0..=99).contains(&year) {
        year + 1900
    } else {
        year
    };
    let total_months = year * 12 + zero_based_month;
    let normalized_year = floor_div(total_months, 12);
    let normalized_month_zero = total_months - normalized_year * 12;
    let first = days_from_civil(normalized_year, normalized_month_zero + 1, 1);
    let days = first + day - 1;
    days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000
}

fn version_created_at(name: &str) -> Option<i64> {
    let captures = version_name_regex().captures(name)?;
    let numbers = |index| captures.get(index)?.as_str().parse::<i64>().ok();
    Some(date_utc_ms(
        numbers(1)?,
        numbers(2)? - 1,
        numbers(3)?,
        numbers(4)?,
        numbers(5)?,
        numbers(6)?,
    ))
}

fn versions_dir(library_root: &Path, id: &str) -> PathBuf {
    save_dir(library_root, id).join("versions")
}

pub fn list_note_versions(input: &Value, library_root: &Path) -> Value {
    let id = system_reads::coerce_string(input.get("id"));
    let mut versions = Vec::new();
    if let Ok(entries) = fs::read_dir(versions_dir(library_root, &id)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(created_at) = version_created_at(&name) else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            versions.push(json!({
                "name": name,
                "createdAt": created_at,
                "sizeBytes": metadata.len(),
            }));
        }
    }
    versions.sort_by(|left, right| {
        right
            .get("createdAt")
            .and_then(Value::as_i64)
            .cmp(&left.get("createdAt").and_then(Value::as_i64))
    });
    json!({ "ok": true, "versions": versions })
}

pub fn read_note_version(input: &Value, library_root: &Path) -> Value {
    let id = system_reads::coerce_string(input.get("id"));
    let name = system_reads::coerce_string(input.get("name"));
    let valid = version_created_at(&name).is_some();
    if valid {
        let path = versions_dir(library_root, &id).join(&name);
        if let Ok(bytes) = fs::read(&path) {
            if name.ends_with(".locked.json") {
                return json!({
                    "ok": false,
                    "error": "This Note is locked. Unlock it with the Lock Password first."
                });
            }
            return json!({
                "ok": true,
                "source": String::from_utf8_lossy(&bytes),
            });
        }
    }
    json!({
        "ok": false,
        "error": "That version is no longer there."
    })
}

fn ffmpeg_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(path) = std::env::var("POND_FFMPEG_PATH")
        && !path.is_empty()
    {
        candidates.push(PathBuf::from(path));
    }
    let executable = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    candidates.push(manifest.join(format!(
        "../../apps/desktop/node_modules/ffmpeg-static/{executable}"
    )));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(format!(
            "apps/desktop/node_modules/ffmpeg-static/{executable}"
        )));
        candidates.push(cwd.join(format!("node_modules/ffmpeg-static/{executable}")));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            candidates.push(directory.join(executable));
        }
    }
    candidates
}

fn ffmpeg_binary() -> Option<PathBuf> {
    ffmpeg_candidates()
        .into_iter()
        .find(|candidate| candidate.is_file())
}

fn frame_rate_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"(?i)Video:[^\n]*?\s(\d+(?:\.\d+)?)\s+fps\b").unwrap())
}

fn video_dimensions_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"Video:.*?\s(\d{2,5})x(\d{2,5})").unwrap())
}

fn probe_has_video_dimensions(output: &str) -> bool {
    let Some(captures) = video_dimensions_regex().captures(output) else {
        return false;
    };
    let width = captures
        .get(1)
        .and_then(|value| value.as_str().parse::<f64>().ok())
        .unwrap_or(f64::NAN);
    let height = captures
        .get(2)
        .and_then(|value| value.as_str().parse::<f64>().ok())
        .unwrap_or(f64::NAN);
    width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0
}

fn frame_rate_from_probe(output: &str) -> Option<f64> {
    let fps = frame_rate_regex()
        .captures(output)?
        .get(1)?
        .as_str()
        .parse::<f64>()
        .ok()?;
    if !fps.is_finite() || fps <= 0.0 || fps > 1000.0 {
        return None;
    }
    if fps == 23.98 {
        return Some(24_000.0 / 1001.0);
    }
    if fps == 29.97 {
        return Some(30_000.0 / 1001.0);
    }
    if fps == 59.94 {
        return Some(60_000.0 / 1001.0);
    }
    Some(fps)
}

fn probe_ffmpeg_stderr(binary: &Path, video_path: &str) -> Option<String> {
    let mut child = Command::new(binary)
        .args(["-hide_banner", "-i", video_path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                break;
            }
            Err(_) => break,
        }
    }
    let output = child.wait_with_output().ok()?;
    Some(String::from_utf8_lossy(&output.stderr).into_owned())
}

pub fn media_timing(
    connection: &Connection,
    input: &Value,
    library_root: &Path,
) -> Result<Value, String> {
    let id_value = input.get("id");
    let id_path = [json!("id")];
    let Some(id) = id_value.and_then(Value::as_str) else {
        return Err(zod_invalid_type("string", &id_path, id_value));
    };
    if id.is_empty() {
        return Err(zod_too_small("string", 1, &id_path, " characters"));
    }
    let index_value = input.get("fileIndex");
    let index_path = [json!("fileIndex")];
    let Some(index) = index_value.and_then(Value::as_f64) else {
        return Err(zod_invalid_type("number", &index_path, index_value));
    };
    if index.fract() != 0.0 || !index.is_finite() || index.abs() > 9_007_199_254_740_991.0 {
        return Err(zod_invalid_int(&index_path));
    }
    if index < 0.0 {
        return Err(zod_too_small("number", 0, &index_path, ""));
    }
    let mut validated = input.clone();
    if let Some(object) = validated.as_object_mut() {
        object.insert("id".into(), json!(id));
        object.insert("fileIndex".into(), json!(index));
    }
    let resolved = system_reads::save_file_path(connection, &validated, library_root);
    let Some(path) = resolved
        .get("path")
        .and_then(Value::as_str)
        .filter(|_| resolved.get("ok") == Some(&json!(true)))
    else {
        return Ok(json!({ "frameRate": Value::Null }));
    };
    let stderr = ffmpeg_binary().and_then(|binary| probe_ffmpeg_stderr(&binary, path));
    let frame_rate = stderr
        .as_deref()
        .filter(|output| probe_has_video_dimensions(output))
        .and_then(frame_rate_from_probe);
    let frame_rate = frame_rate.map_or(Value::Null, |fps| json!(fps));
    Ok(json!({ "frameRate": frame_rate }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_document_splits_frontmatter_heading_and_body_like_upstream() {
        let document = split_note_document(
            "---\ntags: test\n---\n\n# My title\n\nFirst body.\n\nSecond body.\n",
            Some("My title"),
        );
        assert_eq!(document.frontmatter, "---\ntags: test\n---\n\n");
        assert_eq!(document.body, "First body.\n\nSecond body.");

        let untitled = split_note_document("# Other\n\nBody  ", Some("My title"));
        assert_eq!(untitled.body, "# Other\n\nBody");
    }

    #[test]
    fn text_decoder_covers_utf8_utf16_and_windows_1252() {
        assert_eq!(decode_text_bytes(b"plain"), "plain");
        assert_eq!(decode_text_bytes(&[0xef, 0xbb, 0xbf, b'a']), "a");
        assert_eq!(decode_text_bytes(&[0xff, 0xfe, b'a', 0, b'b', 0]), "ab");
        assert_eq!(decode_text_bytes(&[0xfe, 0xff, 0, b'a', 0, b'b']), "ab");
        assert_eq!(decode_text_bytes(&[0x93, 0x94]), "“”");
        assert_eq!(decode_text_bytes(&[0xfe, 0xff, 0, b'a', 0, b'b', 0]), "ab");
        assert_eq!(decode_text_bytes(&[0xff, 0xfe, b'a', 0, b'b']), "a�");
    }

    #[test]
    fn version_names_sort_and_normalize_like_js_date_utc() {
        assert_eq!(
            version_created_at("2026-01-02T03-04-05Z.md"),
            Some(1767323045000)
        );
        assert_eq!(
            version_created_at("2026-01-02T03-04-05Z.locked.json"),
            Some(1767323045000)
        );
        assert_eq!(version_created_at("../note.md"), None);
        assert_eq!(
            version_created_at("2020-01-01T00-00-00Z.md"),
            Some(1577836800000)
        );
    }

    #[test]
    fn frame_rate_probe_matches_upstream_special_cases() {
        assert_eq!(
            frame_rate_from_probe("Stream #0:0: Video: h264, yuv420p, 1920x1080, 23.98 fps"),
            Some(24_000.0 / 1001.0)
        );
        assert_eq!(
            frame_rate_from_probe("Video: vp9, 640x480, 29.97 fps, tbn"),
            Some(30_000.0 / 1001.0)
        );
        assert_eq!(
            frame_rate_from_probe("Video: vp9, 640x480, 30 fps, tbn"),
            Some(30.0)
        );
        assert_eq!(frame_rate_from_probe("Audio: aac"), None);
        assert!(probe_has_video_dimensions(
            "Stream #0:0: Video: h264, yuv420p, 1920x1080, 30 fps"
        ));
        assert!(!probe_has_video_dimensions(
            "Stream #0:0: Video: h264, yuv420p, 30 fps"
        ));
    }
}
