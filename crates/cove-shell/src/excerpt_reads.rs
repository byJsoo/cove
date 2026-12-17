use crate::excerpt_text::{
    canonicalize, find_exact_quote, find_similar_quote, reader_document, slice_utf16_string,
    utf16_len, utf16_units,
};
use crate::note_reads;
use crate::validation::{
    zod_excerpt_id_regex, zod_invalid_int, zod_invalid_type, zod_too_big, zod_too_small,
};
use rusqlite::{Connection, params, params_from_iter};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn is_locked_file(file: &Value) -> bool {
    file.get("kind").and_then(Value::as_str) == Some("locked_note")
}

fn is_locked_note(files: &[Value]) -> bool {
    files.iter().any(is_locked_file)
}

fn parse_files(text: Option<String>) -> Vec<Value> {
    text.and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

fn file_sha(files: &[Value], asset: &str) -> Option<String> {
    files
        .iter()
        .find(|file| file.get("path").and_then(Value::as_str) == Some(asset))
        .and_then(|file| file.get("sha256"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn number_at(value: &Value, key: &str) -> usize {
    value.get(key).and_then(Value::as_u64).unwrap_or(0) as usize
}

fn match_in(text: &str, start: usize, end: usize) -> Value {
    let len = utf16_len(text);
    let body = slice_utf16_string(text, start, end);
    json!({
        "start": start,
        "end": end,
        "text": body,
        "hint": if len > 0 { (start as f64 / len as f64).min(1.0) } else { 0.0 },
    })
}

fn is_boundary_unit(unit: u16) -> bool {
    matches!(unit, 46 | 33 | 63 | 10)
}

fn is_whitespace_unit(unit: u16) -> bool {
    char::from_u32(u32::from(unit)).is_some_and(crate::excerpt_text::is_js_whitespace_char)
}

/** Widens a reworded match to a nearby sentence boundary, matching upstream. */
fn to_boundaries(units: &[u16], start: usize, end: usize) -> (usize, usize) {
    let reach = (((end.saturating_sub(start)) as f64) * 0.25)
        .round()
        .max(8.0) as usize;
    let mut from = start;
    while from > 0
        && start - from < reach
        && !units.get(from - 1).copied().is_some_and(is_boundary_unit)
    {
        from -= 1;
    }
    if from > 0 && !units.get(from - 1).copied().is_some_and(is_boundary_unit) {
        from = start;
    }
    let mut to = end;
    while to < units.len()
        && to - end < reach
        && !units
            .get(to.wrapping_sub(1))
            .copied()
            .is_some_and(is_boundary_unit)
    {
        to += 1;
    }
    if to < units.len()
        && !units
            .get(to.wrapping_sub(1))
            .copied()
            .is_some_and(is_boundary_unit)
    {
        to = end;
    }
    while from < to && units.get(from).copied().is_some_and(is_whitespace_unit) {
        from += 1;
    }
    (from, to)
}

fn anchor_quote(text: &str, quote: &Value, position: Option<&Value>) -> (String, Option<Value>) {
    let canonical = canonicalize(text);
    let len = utf16_len(text);
    let hint = position.and_then(|position| {
        if len > 0 {
            Some(((number_at(position, "start") as f64) / len as f64).min(1.0))
        } else {
            None
        }
    });
    if let Some(exact) = find_exact_quote(&canonical, quote, hint) {
        return (
            "intact".into(),
            Some(match_in(text, exact.start, exact.end)),
        );
    }
    if let Some(similar) = find_similar_quote(&canonical, quote, hint) {
        let units = utf16_units(text);
        let (start, end) = to_boundaries(&units, similar.start, similar.end);
        return ("changed".into(), Some(match_in(text, start, end)));
    }
    ("lost".into(), None)
}

struct SourceInfo {
    exists: bool,
    trashed: bool,
    locked: bool,
    text: Option<String>,
    sha256: Option<String>,
}

fn anchor_excerpt(excerpt: &Value, source: &SourceInfo) -> (String, Option<Value>) {
    if !source.exists {
        return ("deleted".into(), None);
    }
    if source.trashed {
        return ("trashed".into(), None);
    }
    if source.locked {
        return ("locked".into(), None);
    }
    let kind = excerpt.get("kind").and_then(Value::as_str).unwrap_or("");
    let selector = excerpt.get("selector").cloned().unwrap_or(Value::Null);
    match kind {
        "text" => {
            let Some(markdown) = source.text.as_deref() else {
                return ("lost".into(), None);
            };
            let document = reader_document(markdown);
            let quote = selector.get("quote").cloned().unwrap_or(Value::Null);
            let position = selector.get("position").cloned().unwrap_or(Value::Null);
            let end = number_at(&position, "end");
            if excerpt
                .get("sourceSha256")
                .is_some_and(|value| !value.is_null())
                && source.sha256.as_deref() == excerpt.get("sourceSha256").and_then(Value::as_str)
                && end <= document.len
            {
                return (
                    "intact".into(),
                    Some(match_in(&document.text, number_at(&position, "start"), end)),
                );
            }
            anchor_quote(&document.text, &quote, Some(&position))
        }
        "pdf-text" => {
            if excerpt
                .get("sourceSha256")
                .is_some_and(|value| !value.is_null())
                && source.sha256.as_deref() == excerpt.get("sourceSha256").and_then(Value::as_str)
            {
                let position = selector.get("position").cloned().unwrap_or(Value::Null);
                return (
                    "intact".into(),
                    Some(json!({
                        "start": number_at(&position,"start"),
                        "end": number_at(&position,"end"),
                        "text": selector.pointer("/quote/exact").cloned().unwrap_or(Value::Null),
                        "hint": 0,
                    })),
                );
            }
            let Some(text) = source.text.as_deref() else {
                return ("lost".into(), None);
            };
            anchor_quote(
                text,
                selector.get("quote").unwrap_or(&Value::Null),
                selector.get("position"),
            )
        }
        "pdf-region" | "image-region" | "time-span" => {
            if source.sha256.is_none() {
                return ("lost".into(), None);
            }
            let state = if excerpt.get("sourceSha256").is_none_or(Value::is_null)
                || source.sha256.as_deref() == excerpt.get("sourceSha256").and_then(Value::as_str)
            {
                "intact"
            } else {
                "changed"
            };
            (state.into(), None)
        }
        _ => ("lost".into(), None),
    }
}

type SourceRow = (Option<String>, bool, Vec<Value>);

fn source_file_path(library_root: &Path, id: &str, asset: &str) -> Option<String> {
    let items = library_root.join("items");
    let save_dir = crate::system_reads::node_join(&items, &format!("{id}.info"));
    let root = crate::system_reads::node_join(Path::new(&save_dir), ".");
    let path = crate::system_reads::node_join(Path::new(&root), asset);
    let separator = if cfg!(windows) { '\\' } else { '/' };
    path.starts_with(&format!("{root}{separator}"))
        .then_some(path)
}

fn pdfjs_dist_dir() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("POND_PDFJS_DIST")
        && !path.is_empty()
    {
        let candidate = PathBuf::from(path);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    let mut candidates = Vec::new();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    candidates.push(manifest.join("../../apps/desktop/node_modules/pdfjs-dist"));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("apps/desktop/node_modules/pdfjs-dist"));
        candidates.push(cwd.join("node_modules/pdfjs-dist"));
    }
    candidates.into_iter().find(|candidate| candidate.is_dir())
}

fn pdf_page_script(pdfjs: &Path) -> Option<String> {
    let build = pdfjs.join("legacy/build");
    let worker = url::Url::from_file_path(build.join("pdf.worker.mjs")).ok()?;
    let library = url::Url::from_file_path(build.join("pdf.mjs")).ok()?;
    Some(format!(
        r#"import {{ readFile, stat }} from 'node:fs/promises';
const worker = await import({worker:?});
Reflect.set(globalThis, 'pdfjsWorker', worker);
const pdfjs = await import({library:?});
function pageText(items) {{
  let text = '';
  for (const item of items) {{
    if (!item || typeof item.str !== 'string') continue;
    text += item.str;
    text += item.hasEOL ? '\n' : ' ';
  }}
  return text
    .replaceAll(/[^\S\n]+/g, ' ')
    .replaceAll(/ ?\n ?/g, '\n')
    .replaceAll(/\n{{3,}}/g, '\n\n')
    .trim();
}}
const path = process.argv[1];
const pageNumber = Number(process.argv[2]);
if ((await stat(path)).size <= 64 * 1024 * 1024) {{
  const task = pdfjs.getDocument({{
    data: new Uint8Array(await readFile(path)),
    disableFontFace: true,
    useSystemFonts: false,
    verbosity: 0,
  }});
  try {{
    const document = await task.promise;
    if (pageNumber < 1 || pageNumber > document.numPages) {{
      console.log(JSON.stringify({{ text: null }}));
    }} else {{
      const page = await document.getPage(pageNumber);
      try {{
        const text = pageText((await page.getTextContent()).items);
        console.log(JSON.stringify({{ text }}));
      }} finally {{
        page.cleanup();
      }}
    }}
  }} finally {{
    await task.destroy();
  }}
}} else {{
  console.log(JSON.stringify({{ text: null }}));
}}
"#,
        worker = worker.as_str(),
        library = library.as_str(),
    ))
}

fn run_pdf_page_helper(script: &str, path: &str, page: usize) -> Option<String> {
    let node = std::env::var("POND_NODE_PATH").unwrap_or_else(|_| "node".into());
    let page_text = page.to_string();
    let mut child = Command::new(node)
        .args(["--input-type=module", "--eval", script, path, &page_text])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(15) => {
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
    if !output.status.success() {
        return None;
    }
    let value = serde_json::from_slice::<Value>(&output.stdout).ok()?;
    value.get("text")?.as_str().map(str::to_string)
}

fn pdf_page_text(path: &str, page: usize) -> Option<String> {
    let pdfjs = pdfjs_dist_dir()?;
    let script = pdf_page_script(&pdfjs)?;
    run_pdf_page_helper(&script, path, page)
}

fn source_rows(
    connection: &Connection,
    ids: &[String],
) -> Result<std::collections::HashMap<String, SourceRow>, String> {
    let mut rows = std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(rows);
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql =
        format!("SELECT id, title, deleted_at, files FROM saves WHERE id IN ({placeholders})");
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("could not prepare excerpt source rows: {error}"))?;
    let queried = statement
        .query_map(params_from_iter(ids.iter()), |row| {
            Ok((
                row.get::<usize, String>(0)?,
                row.get::<usize, Option<String>>(1)?,
                row.get::<usize, Option<i64>>(2)?,
                row.get::<usize, Option<String>>(3)?,
            ))
        })
        .map_err(|error| format!("could not query excerpt source rows: {error}"))?;
    for row in queried {
        let (id, title, deleted_at, files) =
            row.map_err(|error| format!("could not read excerpt source row: {error}"))?;
        rows.insert(id, (title, deleted_at.is_some(), parse_files(files)));
    }
    Ok(rows)
}

fn source_for(
    connection: &Connection,
    excerpt: &Value,
    row: Option<&(Option<String>, bool, Vec<Value>)>,
    library_root: &std::path::Path,
) -> SourceInfo {
    let Some((_, trashed, files)) = row else {
        return SourceInfo {
            exists: false,
            trashed: false,
            locked: false,
            text: None,
            sha256: None,
        };
    };
    let base = SourceInfo {
        exists: true,
        trashed: *trashed,
        locked: is_locked_note(files),
        text: None,
        sha256: None,
    };
    if base.trashed || base.locked {
        return base;
    }
    let kind = excerpt.get("kind").and_then(Value::as_str).unwrap_or("");
    let asset = excerpt.get("asset").and_then(Value::as_str).unwrap_or("");
    match kind {
        "text" => {
            let id = excerpt.get("source").and_then(Value::as_str).unwrap_or("");
            let note = note_reads::read_note(connection, &json!({"id": id}), library_root)
                .ok()
                .filter(|value| value.get("ok") == Some(&json!(true)));
            SourceInfo {
                text: note
                    .as_ref()
                    .and_then(|value| value.get("markdown"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                sha256: note
                    .as_ref()
                    .and_then(|value| value.get("revision"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                ..base
            }
        }
        "pdf-text" => {
            let sha256 = file_sha(files, asset);
            if sha256.is_some()
                && sha256.as_deref() == excerpt.get("sourceSha256").and_then(Value::as_str)
            {
                return SourceInfo { sha256, ..base };
            }
            let page = excerpt
                .get("selector")
                .and_then(|selector| selector.get("page"))
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let source_id = excerpt.get("source").and_then(Value::as_str).unwrap_or("");
            let text = source_file_path(library_root, source_id, asset)
                .and_then(|path| pdf_page_text(&path, page));
            SourceInfo {
                sha256,
                text,
                ..base
            }
        }
        "pdf-region" | "image-region" | "time-span" => SourceInfo {
            sha256: file_sha(files, asset),
            ..base
        },
        _ => base,
    }
}

fn parse_excerpt_rows(rows: Vec<String>) -> Vec<Value> {
    rows.into_iter()
        .filter_map(|data| serde_json::from_str::<Value>(&data).ok())
        .collect()
}

fn view_excerpts(
    connection: &Connection,
    excerpts: Vec<Value>,
    library_root: &std::path::Path,
) -> Result<Vec<Value>, String> {
    let mut source_ids = Vec::new();
    let mut seen = HashSet::new();
    for excerpt in &excerpts {
        if let Some(id) = excerpt.get("source").and_then(Value::as_str)
            && seen.insert(id.to_string())
        {
            source_ids.push(id.to_string());
        }
    }
    let rows = source_rows(connection, &source_ids)?;
    let mut out = Vec::with_capacity(excerpts.len());
    for excerpt in excerpts {
        let source_id = excerpt.get("source").and_then(Value::as_str).unwrap_or("");
        let row = rows.get(source_id);
        let source = source_for(connection, &excerpt, row, library_root);
        let (state, matching) = anchor_excerpt(&excerpt, &source);
        let mut object = Map::new();
        object.insert("excerpt".into(), excerpt.clone());
        object.insert("state".into(), json!(state));
        object.insert("match".into(), matching.unwrap_or(Value::Null));
        let source_title = row
            .and_then(|(title, _, _)| title.as_deref())
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_string)
            .or_else(|| {
                excerpt
                    .get("sourceTitle")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        object.insert("sourceTitle".into(), json!(source_title));
        out.push(Value::Object(object));
    }
    Ok(out)
}

fn excerpt_id_valid(id: &str) -> bool {
    id.len() == 26
        && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'H' | b'J'..=b'K' | b'M'..=b'N' | b'P'..=b'T' | b'V'..=b'Z'))
}

pub(crate) fn get_excerpt(
    connection: &Connection,
    input: &Value,
    library_root: &std::path::Path,
) -> Result<Value, String> {
    let id_value = input.get("id");
    let path = [json!("id")];
    let Some(id) = id_value.and_then(Value::as_str) else {
        return Err(zod_invalid_type("string", &path, id_value));
    };
    if !excerpt_id_valid(id) {
        return Err(zod_excerpt_id_regex(&path));
    }
    let data = connection
        .query_row(
            "SELECT data FROM excerpts WHERE id = ?1",
            params![id],
            |row| row.get::<usize, String>(0),
        )
        .ok();
    let Some(data) = data else {
        return Ok(Value::Null);
    };
    let excerpt = serde_json::from_str::<Value>(&data)
        .map_err(|error| format!("could not parse indexed excerpt: {error}"))?;
    let mut views = view_excerpts(connection, vec![excerpt], library_root)?;
    Ok(views.pop().unwrap_or(Value::Null))
}

pub(crate) fn get_many_excerpts(
    connection: &Connection,
    input: &Value,
    library_root: &std::path::Path,
) -> Result<Value, String> {
    let ids_value = input.get("ids");
    let ids_path = [json!("ids")];
    let Some(values) = ids_value.and_then(Value::as_array) else {
        return Err(zod_invalid_type("array", &ids_path, ids_value));
    };
    if values.len() > 5000 {
        return Err(zod_too_big("array", 5000, &ids_path, " items"));
    }
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for (index, value) in values.iter().enumerate() {
        let path = [json!("ids"), json!(index)];
        let Some(id) = value.as_str() else {
            return Err(zod_invalid_type("string", &path, Some(value)));
        };
        if !excerpt_id_valid(id) {
            return Err(zod_excerpt_id_regex(&path));
        }
        if seen.insert(id.to_string()) {
            ids.push(id.to_string());
        }
    }
    if ids.is_empty() {
        return Ok(json!([]));
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!("SELECT data FROM excerpts WHERE id IN ({placeholders})");
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("could not prepare excerpts.getMany: {error}"))?;
    let rows = statement
        .query_map(params_from_iter(ids.iter()), |row| {
            row.get::<usize, String>(0)
        })
        .map_err(|error| format!("could not query excerpts.getMany: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not read excerpts.getMany: {error}"))?;
    Ok(json!(view_excerpts(
        connection,
        parse_excerpt_rows(rows),
        library_root
    )?))
}

fn optional_integer(input: &Value, key: &str) -> Result<Option<i64>, String> {
    let Some(value) = input.get(key) else {
        return Ok(None);
    };
    let path = [json!(key)];
    let Some(number) = value.as_f64() else {
        return Err(zod_invalid_type("number", &path, Some(value)));
    };
    if number.fract() != 0.0 || !number.is_finite() || number.abs() > 9_007_199_254_740_991.0 {
        return Err(zod_invalid_int(&path));
    }
    Ok(Some(number as i64))
}

pub(crate) fn list_excerpts(
    connection: &Connection,
    input: &Value,
    library_root: &std::path::Path,
) -> Result<Value, String> {
    let source_value = input.get("sourceId");
    let source_path = [json!("sourceId")];
    let source_id = match source_value {
        None => None,
        Some(value) => {
            let Some(text) = value.as_str() else {
                return Err(zod_invalid_type("string", &source_path, Some(value)));
            };
            if text.is_empty() {
                return Err(zod_too_small("string", 1, &source_path, " characters"));
            }
            if utf16_len(text) > 200 {
                return Err(zod_too_big("string", 200, &source_path, " characters"));
            }
            Some(text.to_string())
        }
    };
    let limit_path = [json!("limit")];
    let limit = optional_integer(input, "limit")?.unwrap_or(200);
    if limit < 1 {
        return Err(zod_too_small("number", 1, &limit_path, ""));
    }
    if limit > 1000 {
        return Err(zod_too_big("number", 1000, &limit_path, ""));
    }
    let offset_path = [json!("offset")];
    let offset = optional_integer(input, "offset")?.unwrap_or(0);
    if offset < 0 {
        return Err(zod_too_small("number", 0, &offset_path, ""));
    }
    let sql = if source_id.is_some() {
        "SELECT data FROM excerpts WHERE source_id = ?1 ORDER BY captured_at DESC, id DESC LIMIT ?2 OFFSET ?3"
    } else {
        "SELECT data FROM excerpts ORDER BY captured_at DESC, id DESC LIMIT ?1 OFFSET ?2"
    };
    let mut statement = connection
        .prepare(sql)
        .map_err(|error| format!("could not prepare excerpts.list: {error}"))?;
    let rows = if let Some(source_id) = source_id {
        statement
            .query_map(params![source_id, limit, offset], |row| {
                row.get::<usize, String>(0)
            })
            .map_err(|error| format!("could not query excerpts.list: {error}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("could not read excerpts.list: {error}"))?
    } else {
        statement
            .query_map(params![limit, offset], |row| row.get::<usize, String>(0))
            .map_err(|error| format!("could not query excerpts.list: {error}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("could not read excerpts.list: {error}"))?
    };
    Ok(json!(view_excerpts(
        connection,
        parse_excerpt_rows(rows),
        library_root
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpt_ids_match_the_upstream_crockford_shape() {
        assert!(excerpt_id_valid("01M9ZBJGG00000000000000001"));
        assert!(!excerpt_id_valid("01M9ZBJGG0000000000000000I"));
        assert!(!excerpt_id_valid("01m9zbjgg00000000000000001"));
        assert!(!excerpt_id_valid("short"));
    }

    fn test_pdf(pages: &[&str]) -> Vec<u8> {
        let page_ids = pages
            .iter()
            .enumerate()
            .map(|(index, _)| 4 + index * 2)
            .collect::<Vec<_>>();
        let mut objects = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            format!(
                "<</Type/Pages/Kids[{}]/Count {}>>",
                page_ids
                    .iter()
                    .map(|id| format!("{id} 0 R"))
                    .collect::<Vec<_>>()
                    .join(" "),
                pages.len()
            ),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string(),
        ];
        for (index, text) in pages.iter().enumerate() {
            let stream = format!("BT /F1 18 Tf 72 700 Td ({text}) Tj ET");
            objects.push(format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents {} 0 R>>",
                5 + index * 2
            ));
            objects.push(format!(
                "<</Length {}>>\nstream\n{stream}\nendstream",
                stream.len()
            ));
        }
        let mut body = "%PDF-1.4\n".to_string();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(body.len());
            body.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        let xref = body.len();
        body.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for offset in offsets {
            body.push_str(&format!("{offset:010} 00000 n \n"));
        }
        body.push_str(&format!(
            "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        body.into_bytes()
    }

    #[test]
    fn pdf_page_helper_reads_upstream_pdfjs_text_when_available() {
        if pdfjs_dist_dir().is_none() {
            return;
        }
        let node = std::env::var("POND_NODE_PATH").unwrap_or_else(|_| "node".into());
        if Command::new(node).arg("--version").output().is_err() {
            return;
        }
        let directory = std::env::temp_dir().join(format!("cove-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("test.pdf");
        std::fs::write(&path, test_pdf(&["alpha beta gamma", "delta epsilon"])).unwrap();
        let path = path.to_string_lossy().to_string();
        assert_eq!(pdf_page_text(&path, 1).as_deref(), Some("alpha beta gamma"));
        assert_eq!(pdf_page_text(&path, 2).as_deref(), Some("delta epsilon"));
        assert_eq!(pdf_page_text(&path, 3), None);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&directory);
    }

    #[test]
    fn source_file_paths_stay_inside_the_save() {
        if cfg!(windows) {
            let root = Path::new(r"C:\library");
            assert_eq!(
                source_file_path(root, "save", "file.pdf").as_deref(),
                Some(r"C:\library\items\save.info\file.pdf")
            );
        } else {
            let root = Path::new("/tmp/library");
            assert_eq!(
                source_file_path(root, "save", "file.pdf").as_deref(),
                Some("/tmp/library/items/save.info/file.pdf")
            );
        }
        let root = if cfg!(windows) {
            Path::new(r"C:\library")
        } else {
            Path::new("/tmp/library")
        };
        assert_eq!(source_file_path(root, "save", "../file.pdf"), None);
        assert_eq!(source_file_path(root, "save", "../../info.json"), None);
    }

    #[test]
    fn approximate_matches_widen_to_sentence_boundaries() {
        let text =
            "Intro. The deterministic passage has several important words for matching. Outro.";
        let canonical = canonicalize(text);
        let quote = json!({"exact":"The deterministic passage has several important words for matching.","prefix":"","suffix":""});
        let similar = find_similar_quote(&canonical, &quote, None).unwrap();
        let units = utf16_units(text);
        let (start, end) = to_boundaries(&units, similar.start, similar.end);
        assert_eq!(
            slice_utf16_string(text, start, end),
            "The deterministic passage has several important words for matching."
        );
    }
}
