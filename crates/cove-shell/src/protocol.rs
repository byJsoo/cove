use http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use http::{Response, StatusCode};
use percent_encoding::percent_decode_str;
use sha1::{Digest, Sha1};
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use url::Url;

const META_HOST: &str = "_meta";
const REPLAY_HOST: &str = "_replay";
const EXCERPT_FILES_HOST: &str = "_excerpts";
const VIDEO_CACHE_HOST: &str = "_video_cache";
const RENDER_CARD_PAYLOAD_HOST: &str = "_render-card";
const THUMBNAIL_CACHE_VERSION: u32 = 3;

pub fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") | Some("map") => "application/json; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("ttc") => "font/collection",
        Some("eot") => "application/vnd.ms-fontobject",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") | Some("jpe") => "image/jpeg",
        Some("jfif") => "image/pjpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("heic") => "image/heic",
        Some("heif") => "image/heif",
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("jxl") => "image/jxl",
        Some("exr") => "image/aces",
        Some("tga") => "image/x-tga",
        Some("dds") => "image/vnd.ms-dds",
        Some("dng") => "image/x-adobe-dng",
        Some("tif") | Some("tiff") => "image/tiff",
        Some("mp4") => "video/mp4",
        Some("m4v") => "video/x-m4v",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("avi") => "video/x-msvideo",
        Some("ogv") => "video/ogg",
        Some("mpeg") | Some("mpg") => "video/mpeg",
        Some("3gp") => "video/3gpp",
        Some("wmv") => "video/x-ms-wmv",
        Some("flv") => "video/x-flv",
        Some("f4v") => "video/x-f4v",
        Some("rm") => "application/vnd.rn-realmedia",
        Some("rmvb") => "application/vnd.rn-realmedia-vbr",
        Some("ts") | Some("mts") | Some("m2ts") => "video/mp2t",
        Some("m4a") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("aac") => "audio/aac",
        Some("flac") => "audio/x-flac",
        Some("ogg") | Some("oga") | Some("opus") => "audio/ogg",
        Some("aif") | Some("aiff") => "audio/x-aiff",
        Some("mid") | Some("midi") => "audio/midi",
        Some("pdf") => "application/pdf",
        Some("psd") => "image/vnd.adobe.photoshop",
        Some("ai") | Some("eps") | Some("ps") => "application/postscript",
        Some("txt") => "text/plain; charset=utf-8",
        Some("md") | Some("markdown") => "text/markdown; charset=utf-8",
        Some("java") => "text/x-java-source; charset=utf-8",
        Some("sql") => "application/sql",
        Some("csv") => "text/csv; charset=utf-8",
        Some("yaml") | Some("yml") => "text/yaml; charset=utf-8",
        Some("xml") => "application/xml",
        Some("zip") => "application/zip",
        Some("rar") => "application/vnd.rar",
        Some("7z") => "application/x-7z-compressed",
        Some("epub") => "application/epub+zip",
        Some("mobi") => "application/x-mobipocket-ebook",
        Some("cbz") | Some("cbr") => "application/x-cbr",
        Some("mhtml") => "message/rfc822",
        Some("doc") => "application/msword",
        Some("xls") => "application/vnd.ms-excel",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("potx") => "application/vnd.openxmlformats-officedocument.presentationml.template",
        Some("key") => "application/vnd.apple.keynote",
        Some("pages") => "application/vnd.apple.pages",
        Some("numbers") => "application/vnd.apple.numbers",
        Some("glb") => "model/gltf-binary",
        Some("gltf") => "model/gltf+json",
        Some("obj") => "model/obj",
        Some("fbx") => "application/vnd.autodesk.fbx",
        Some("3mf") => "model/3mf",
        Some("stl") => "model/stl",
        Some("usdz") => "model/vnd.usdz+zip",
        Some("swf") => "application/x-shockwave-flash",
        Some("ico") => "image/vnd.microsoft.icon",
        _ => "application/octet-stream",
    }
}

fn parse_decimal_digits(value: &str) -> Option<u64> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(value.bytes().fold(0_u64, |number, digit| {
        number
            .saturating_mul(10)
            .saturating_add(u64::from(digit - b'0'))
    }))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RangeError {
    Invalid,
    Unsatisfiable,
}

fn parse_range(value: &str, len: u64) -> Result<Option<(u64, u64)>, RangeError> {
    if value.is_empty() {
        return Ok(None);
    }
    let value = value.trim();
    let Some(range) = value
        .get(..6)
        .filter(|unit| unit.eq_ignore_ascii_case("bytes="))
        .map(|_| &value[6..])
    else {
        return Err(RangeError::Invalid);
    };
    let Some((start, end)) = range.split_once('-') else {
        return Err(RangeError::Invalid);
    };
    let Some(start) = parse_decimal_digits(start) else {
        return Err(RangeError::Invalid);
    };
    if start >= len {
        return Err(RangeError::Unsatisfiable);
    }
    let end = if end.is_empty() {
        len - 1
    } else {
        parse_decimal_digits(end)
            .ok_or(RangeError::Invalid)?
            .min(len - 1)
    };
    if end < start {
        return Err(RangeError::Unsatisfiable);
    }
    Ok(Some((start, end)))
}

fn empty(status: StatusCode) -> http::Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).unwrap()
}

pub fn serve_file(
    path: &Path,
    request: &http::Request<Vec<u8>>,
    immutable: bool,
) -> http::Response<Vec<u8>> {
    let method = request.method().clone();
    if method != http::Method::GET && method != http::Method::HEAD {
        return empty(StatusCode::METHOD_NOT_ALLOWED);
    }
    let Ok(metadata) = fs::metadata(path) else {
        return message(StatusCode::NOT_FOUND, "not found");
    };
    if !metadata.is_file() {
        return message(StatusCode::NOT_FOUND, "not found");
    }
    let Ok(mut file) = fs::File::open(path) else {
        return message(StatusCode::NOT_FOUND, "not found");
    };
    let len = metadata.len();
    let cache = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=600"
    };
    let mut range_values = request.headers().get_all(RANGE).iter();
    let first_range = range_values.next();
    let multiple_range_headers = range_values.next().is_some();
    let range_result = if multiple_range_headers {
        Err(RangeError::Invalid)
    } else {
        match first_range.and_then(|value| value.to_str().ok()) {
            Some(value) => parse_range(value, len),
            None => Ok(None),
        }
    };
    let range = match range_result {
        Ok(range) => range,
        Err(error) => {
            let message = match error {
                RangeError::Invalid => "invalid range",
                RangeError::Unsatisfiable => "range not satisfiable",
            };
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(CONTENT_TYPE, mime_for(path))
                .header(ACCEPT_RANGES, "bytes")
                .header(CACHE_CONTROL, cache)
                .header("access-control-allow-origin", "*")
                .header(CONTENT_RANGE, format!("bytes */{len}"))
                .body(message.as_bytes().to_vec())
                .unwrap();
        }
    };
    let (status, start, end) = match range {
        Some((start, end)) => (StatusCode::PARTIAL_CONTENT, start, end),
        None => (StatusCode::OK, 0, len.saturating_sub(1)),
    };
    let byte_len = if len == 0 { 0 } else { end - start + 1 };
    let mut bytes = vec![0; byte_len as usize];
    if file
        .seek(SeekFrom::Start(start))
        .and_then(|_| file.read_exact(&mut bytes))
        .is_err()
    {
        return empty(StatusCode::INTERNAL_SERVER_ERROR);
    }
    if method == http::Method::HEAD {
        bytes.clear();
    }
    let mut response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime_for(path))
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, cache)
        .header(CONTENT_LENGTH, byte_len.to_string())
        .header("access-control-allow-origin", "*");
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.body(bytes).unwrap()
}

fn valid_percent_escapes(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

fn decoded_segments(raw_path: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for segment in raw_path.trim_start_matches('/').split('/') {
        if segment.is_empty() {
            continue;
        }
        if !valid_percent_escapes(segment) {
            return None;
        }
        let decoded = percent_decode_str(segment).decode_utf8().ok()?.to_string();
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
            || decoded.contains('\0')
        {
            return None;
        }
        out.push(decoded);
    }
    Some(out)
}

fn has_empty_path_segment(raw_path: &str) -> bool {
    raw_path
        .strip_prefix('/')
        .unwrap_or(raw_path)
        .split('/')
        .any(str::is_empty)
}

fn lexical_path_segments(root: &Path, segments: &[String]) -> Option<PathBuf> {
    let mut candidate = root.to_path_buf();
    for segment in segments {
        if Path::new(segment).components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return None;
        }
        candidate.push(segment);
    }
    Some(candidate)
}

fn confined_path_segments(root: &Path, segments: &[String]) -> Option<PathBuf> {
    let candidate = lexical_path_segments(root, segments)?;
    let root = root.canonicalize().ok()?;
    let path = candidate.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

fn confined_path(root: &Path, raw_path: &str) -> Option<PathBuf> {
    confined_path_segments(root, &decoded_segments(raw_path)?)
}

fn message(status: StatusCode, text: &'static str) -> http::Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain;charset=UTF-8")
        .body(text.as_bytes().to_vec())
        .unwrap()
}

fn unsupported(feature: &str) -> http::Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_IMPLEMENTED)
        .header(CONTENT_TYPE, "text/plain;charset=UTF-8")
        .body(format!("cove-shell does not implement {feature}").into_bytes())
        .unwrap()
}

fn query_param(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(name, _)| name.as_ref() == key)
        .map(|(_, value)| value.into_owned())
}

fn parse_radix_number(digits: &str, radix: u32) -> Option<f64> {
    if digits.is_empty() {
        return None;
    }
    digits.chars().try_fold(0.0, |number, digit| {
        digit
            .to_digit(radix)
            .map(|value| number * radix as f64 + f64::from(value))
    })
}

fn parse_thumbnail_number(raw: &str) -> Option<f64> {
    let value = raw.trim();
    if value.is_empty() {
        return Some(0.0);
    }
    if !value.starts_with('+') && !value.starts_with('-') {
        for (prefix, radix) in [("0x", 16), ("0b", 2), ("0o", 8)] {
            if let Some(digits) = value
                .strip_prefix(prefix)
                .or_else(|| value.strip_prefix(&prefix.to_ascii_uppercase()))
            {
                return parse_radix_number(digits, radix);
            }
        }
    }
    value.parse::<f64>().ok()
}

fn clamp_thumb_width(raw: &str) -> Option<u32> {
    let number = parse_thumbnail_number(raw)?;
    if !number.is_finite() || number <= 0.0 {
        return None;
    }
    Some(number.round().clamp(16.0, 2048.0) as u32)
}

fn thumbnail_save_dir_name(save_id: &str) -> String {
    save_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn thumbnail_output(dir: &Path, source_path: &Path, version: &str, width: u32) -> PathBuf {
    let key_input = format!(
        "{}|{}|{}|webp|{}",
        source_path.to_string_lossy(),
        version,
        width,
        THUMBNAIL_CACHE_VERSION
    );
    let digest = Sha1::digest(key_input.as_bytes());
    let mut key = String::with_capacity(40);
    for byte in digest {
        write!(&mut key, "{byte:02x}").unwrap();
    }
    key.truncate(20);
    dir.join(format!("{key}.webp"))
}

fn versionless_thumbnail_version(source_path: &Path) -> Option<String> {
    let metadata = fs::metadata(source_path).ok()?;
    let modified = metadata.modified().ok()?;
    let since_epoch = modified.duration_since(UNIX_EPOCH).ok()?;
    let milliseconds =
        since_epoch.as_secs() as f64 * 1000.0 + f64::from(since_epoch.subsec_nanos()) / 1_000_000.0;
    Some(format!(
        "{}-{}",
        milliseconds.round() as u64,
        metadata.len()
    ))
}

fn cached_thumbnail(
    cache_root: &Path,
    save_id: &str,
    source_path: &Path,
    width: u32,
    version: Option<&str>,
) -> Option<PathBuf> {
    let resolved_version = match version {
        Some(version) if !version.is_empty() => version.to_owned(),
        _ => versionless_thumbnail_version(source_path)?,
    };
    let output = thumbnail_output(
        &cache_root.join(thumbnail_save_dir_name(save_id)),
        source_path,
        &resolved_version,
        width,
    );
    output.exists().then_some(output)
}

fn is_excerpt_id_character(byte: u8) -> bool {
    byte.is_ascii_digit()
        || (byte.is_ascii_uppercase() && !matches!(byte, b'I' | b'L' | b'O' | b'U'))
}

fn valid_excerpt_path(segments: &[String]) -> bool {
    if segments.len() != 2 {
        return false;
    }
    let Some(id) = segments[0].strip_suffix(".files") else {
        return false;
    };
    let name = &segments[1];
    id.len() == 26
        && id.bytes().all(is_excerpt_id_character)
        && name.len() <= 121
        && name
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn replay_asset(file: &str) -> Option<&'static str> {
    match file {
        "index.html" => Some("index.html"),
        "ui.js" | "replay/ui.js" => Some("ui.js"),
        "replay/sw.js" => Some("sw.js"),
        _ => None,
    }
}

pub struct PondProtocol<'a> {
    pub library_root: &'a Path,
    pub thumbnail_cache_root: Option<&'a Path>,
    pub replay_root: Option<&'a Path>,
}

struct ProtocolRoute {
    root: PathBuf,
    segments: Vec<String>,
    save_id: String,
    width_routing: bool,
}

impl<'a> PondProtocol<'a> {
    pub fn new(library_root: &'a Path) -> Self {
        Self {
            library_root,
            thumbnail_cache_root: None,
            replay_root: None,
        }
    }

    pub fn with_thumbnail_cache_root(mut self, root: Option<&'a Path>) -> Self {
        self.thumbnail_cache_root = root;
        self
    }

    pub fn with_replay_root(mut self, root: Option<&'a Path>) -> Self {
        self.replay_root = root;
        self
    }

    fn route_for(&self, host: &str, segments: &[String]) -> Result<ProtocolRoute, StatusCode> {
        if host == RENDER_CARD_PAYLOAD_HOST {
            return Err(StatusCode::NOT_IMPLEMENTED);
        }
        let save_id = host.to_ascii_uppercase();
        if host == META_HOST {
            return Ok(ProtocolRoute {
                root: self.library_root.join("_meta"),
                segments: segments.to_vec(),
                save_id,
                width_routing: false,
            });
        }
        if host == REPLAY_HOST {
            let file = segments.join("/");
            let (Some(root), Some(asset)) = (self.replay_root, replay_asset(&file)) else {
                return Err(StatusCode::FORBIDDEN);
            };
            return Ok(ProtocolRoute {
                root: root.to_path_buf(),
                segments: vec![asset.to_owned()],
                save_id,
                width_routing: true,
            });
        }
        if host == EXCERPT_FILES_HOST {
            if !valid_excerpt_path(segments) {
                return Err(StatusCode::FORBIDDEN);
            }
            return Ok(ProtocolRoute {
                root: self.library_root.join("excerpts"),
                segments: segments.to_vec(),
                save_id,
                width_routing: false,
            });
        }
        if host == VIDEO_CACHE_HOST {
            return Ok(ProtocolRoute {
                root: self.library_root.join("_video_cache"),
                segments: segments.to_vec(),
                save_id,
                width_routing: true,
            });
        }

        /* Deliberate divergence: upstream's lexical containment permits `..` to cross
         * between Save directories under items/ and follows symlinks out of the Library.
         * Cove keeps one URL inside the addressed Save directory and canonicalizes served
         * targets, so encoded separators and symlink escapes fail closed. */
        if host.is_empty()
            || host.len() > 80
            || !host
                .chars()
                .all(|character| character.is_ascii_alphanumeric())
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(ProtocolRoute {
            root: self
                .library_root
                .join("items")
                .join(format!("{save_id}.info")),
            segments: segments.to_vec(),
            save_id,
            width_routing: true,
        })
    }

    pub fn serve(&self, request: http::Request<Vec<u8>>) -> http::Response<Vec<u8>> {
        let Ok(url) = Url::parse(&request.uri().to_string()) else {
            return message(StatusCode::BAD_REQUEST, "bad request");
        };
        let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
            return message(StatusCode::BAD_REQUEST, "bad request");
        };
        let Some(segments) = decoded_segments(url.path()) else {
            return message(StatusCode::NOT_FOUND, "not found");
        };
        if host.is_empty() || segments.is_empty() {
            return message(StatusCode::BAD_REQUEST, "bad request");
        }
        if matches!(host.as_str(), REPLAY_HOST | EXCERPT_FILES_HOST)
            && has_empty_path_segment(url.path())
        {
            return message(StatusCode::FORBIDDEN, "forbidden");
        }
        let route = match self.route_for(&host, &segments) {
            Ok(route) => route,
            Err(StatusCode::NOT_IMPLEMENTED) => {
                return unsupported("_render-card payloads");
            }
            Err(StatusCode::FORBIDDEN) => return message(StatusCode::FORBIDDEN, "forbidden"),
            Err(StatusCode::BAD_REQUEST) => {
                return message(StatusCode::BAD_REQUEST, "bad request");
            }
            Err(status) => return empty(status),
        };
        let Some(source_path) = lexical_path_segments(&route.root, &route.segments) else {
            return message(StatusCode::NOT_FOUND, "not found");
        };

        let version = query_param(&url, "v");
        let version_present = version.is_some();
        let mut immutable = version_present;
        let preview = query_param(&url, "preview");
        let width_param = preview
            .clone()
            .or_else(|| query_param(&url, "tw"))
            .or_else(|| query_param(&url, "w"));
        let mut thumbnail = None;
        if route.width_routing
            && let Some(width_param) = width_param.as_deref()
            && !width_param.is_empty()
            && let Some(width) = clamp_thumb_width(width_param)
        {
            let preview_request = preview.as_deref().is_some_and(|value| !value.is_empty());
            thumbnail = self.thumbnail_cache_root.and_then(|cache_root| {
                cached_thumbnail(
                    cache_root,
                    &route.save_id,
                    &source_path,
                    width,
                    version.as_deref(),
                )
            });
            /* Cove does not generate cache misses in this read-only lane. Upstream also
             * falls back to the source when generation fails, so this is an oracle-shaped
             * degradation; only the write-capable derivative is absent. */
            if thumbnail.is_some() {
                immutable = preview_request || version_present;
            } else if !preview_request {
                immutable = false;
            }
        }
        let target = match thumbnail {
            Some(thumbnail) => thumbnail,
            None => {
                let Some(path) = confined_path_segments(&route.root, &route.segments) else {
                    return message(StatusCode::NOT_FOUND, "not found");
                };
                path
            }
        };
        serve_file(&target, &request, immutable)
    }
}

pub fn serve_renderer(
    renderer_root: &Path,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let Ok(url) = Url::parse(&request.uri().to_string()) else {
        return empty(StatusCode::BAD_REQUEST);
    };
    let raw_path = if url.path() == "/" {
        "/index.html"
    } else {
        url.path()
    };
    if let Some(path) = confined_path(renderer_root, raw_path) {
        return serve_file(&path, &request, false);
    }
    /* The upstream SPA uses client-side routes. Missing asset files still 404;
     * extensionless paths fall back to the document. */
    if !raw_path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .contains('.')
        && let Some(index) = confined_path(renderer_root, "/index.html")
    {
        return serve_file(&index, &request, false);
    }
    empty(StatusCode::NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVE_ID: &str = "01M9XMRDA1YH1Z0HMF9HHJR4P6";
    const LOWER_SAVE_ID: &str = "01m9xmrda1yh1z0hmf9hhjr4p6";
    const IMMUTABLE_CACHE: &str = "public, max-age=31536000, immutable";
    const SHORT_CACHE: &str = "public, max-age=600";

    fn unique_temp_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "cove-shell-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn get(uri: impl AsRef<str>) -> http::Request<Vec<u8>> {
        http::Request::builder()
            .method(http::Method::GET)
            .uri(uri.as_ref())
            .body(Vec::new())
            .unwrap()
    }

    fn get_with_range(uri: &str, range: &str) -> http::Request<Vec<u8>> {
        http::Request::builder()
            .method(http::Method::GET)
            .uri(uri)
            .header(RANGE, range)
            .body(Vec::new())
            .unwrap()
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn create_save(root: &Path, save_id: &str, name: &str, bytes: &[u8]) -> PathBuf {
        let path = root
            .join("items")
            .join(format!("{save_id}.info"))
            .join(name);
        write_file(&path, bytes);
        path
    }

    fn write_cached_thumbnail(
        cache_root: &Path,
        save_id: &str,
        source_path: &Path,
        version: &str,
        width: u32,
        bytes: &[u8],
    ) -> PathBuf {
        let output = thumbnail_output(
            &cache_root.join(thumbnail_save_dir_name(save_id)),
            source_path,
            version,
            width,
        );
        write_file(&output, bytes);
        output
    }

    fn file_count(root: &Path) -> usize {
        let mut count = 0;
        let mut pending = vec![root.to_path_buf()];
        while let Some(path) = pending.pop() {
            if path.is_file() {
                count += 1;
            } else if let Ok(entries) = fs::read_dir(path) {
                pending.extend(entries.filter_map(|entry| entry.ok().map(|entry| entry.path())));
            }
        }
        count
    }

    fn assert_cache_control(response: &http::Response<Vec<u8>>, expected: &str) {
        assert_eq!(response.headers()[CACHE_CONTROL], expected);
    }

    #[test]
    fn media_mimes_match_upstream_content_types() {
        assert_eq!(
            mime_for(Path::new("x.js")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(mime_for(Path::new("x.mov")), "video/quicktime");
        assert_eq!(mime_for(Path::new("x.m4v")), "video/x-m4v");
        assert_eq!(mime_for(Path::new("x.mkv")), "video/x-matroska");
        assert_eq!(mime_for(Path::new("x.ts")), "video/mp2t");
        assert_eq!(mime_for(Path::new("x.flac")), "audio/x-flac");
        assert_eq!(mime_for(Path::new("x.opus")), "audio/ogg");
        assert_eq!(mime_for(Path::new("x.tiff")), "image/tiff");
        assert_eq!(mime_for(Path::new("x.jfif")), "image/pjpeg");
        assert_eq!(mime_for(Path::new("x.md")), "text/markdown; charset=utf-8");
        assert_eq!(mime_for(Path::new("x.csv")), "text/csv; charset=utf-8");
        assert_eq!(mime_for(Path::new("x.ico")), "image/vnd.microsoft.icon");
        assert_eq!(mime_for(Path::new("x.dng")), "image/x-adobe-dng");
        assert_eq!(
            mime_for(Path::new("x.rmvb")),
            "application/vnd.rn-realmedia-vbr"
        );
        assert_eq!(mime_for(Path::new("x.aiff")), "audio/x-aiff");
        assert_eq!(mime_for(Path::new("x.mhtml")), "message/rfc822");
        assert_eq!(
            mime_for(Path::new("x.key")),
            "application/vnd.apple.keynote"
        );
        assert_eq!(mime_for(Path::new("x.unknown")), "application/octet-stream");
    }

    #[test]
    fn ranges_match_upstream_protocol_semantics() {
        assert_eq!(parse_range("bytes=0-31", 100), Ok(Some((0, 31))));
        assert_eq!(parse_range("bytes=40-", 100), Ok(Some((40, 99))));
        assert_eq!(parse_range("bytes=0-120", 100), Ok(Some((0, 99))));
        assert_eq!(parse_range("BYTES=10-19", 100), Ok(Some((10, 19))));
        assert_eq!(parse_range("  bytes=10-19  ", 100), Ok(Some((10, 19))));
        assert_eq!(parse_range("", 100), Ok(None));
        assert_eq!(
            parse_range("bytes=0-999999999999999999999999", 100),
            Ok(Some((0, 99)))
        );

        assert_eq!(parse_range("bytes=-20", 100), Err(RangeError::Invalid));
        assert_eq!(parse_range("bytes=-0", 100), Err(RangeError::Invalid));
        assert_eq!(
            parse_range("bytes=20-10", 100),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range("bytes=100-120", 100),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(parse_range("bytes=0-1,4-5", 100), Err(RangeError::Invalid));
        assert_eq!(parse_range("items=0-1", 100), Err(RangeError::Invalid));
        assert_eq!(parse_range("bytes=0", 100), Err(RangeError::Invalid));
        assert_eq!(parse_range("bytes=0-x", 100), Err(RangeError::Invalid));
        assert_eq!(parse_range("bytes=0-", 0), Err(RangeError::Unsatisfiable));
    }

    #[test]
    fn serves_exact_range_bytes_and_media_metadata() {
        let root = unique_temp_dir("range");
        let file = root.join("image.webp");
        let bytes = (0_u8..100).collect::<Vec<_>>();
        fs::write(&file, &bytes).unwrap();
        let request = http::Request::builder()
            .method(http::Method::GET)
            .uri("pond://SAVE/file")
            .header(RANGE, "bytes=10-19")
            .body(Vec::new())
            .unwrap();
        let response = serve_file(&file, &request, true);
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[CONTENT_TYPE], "image/webp");
        assert_eq!(response.headers()[CONTENT_RANGE], "bytes 10-19/100");
        assert_eq!(response.headers()[CONTENT_LENGTH], "10");
        assert_eq!(response.body(), &bytes[10..20]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn suffix_multi_and_unknown_ranges_are_upstream_416s() {
        let root = unique_temp_dir("invalid-range");
        let file = root.join("video.mp4");
        fs::write(&file, (0_u8..100).collect::<Vec<_>>()).unwrap();
        for (range, message) in [
            ("bytes=-20", "invalid range"),
            ("bytes=0-1,4-5", "invalid range"),
            ("items=0-1", "invalid range"),
            ("bytes=100-120", "range not satisfiable"),
        ] {
            let response = serve_file(
                &file,
                &get_with_range("pond://SAVE/video.mp4", range),
                false,
            );
            assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
            assert_eq!(response.headers()[CONTENT_TYPE], "video/mp4");
            assert_eq!(response.headers()[ACCEPT_RANGES], "bytes");
            assert_cache_control(&response, SHORT_CACHE);
            assert_eq!(response.headers()["access-control-allow-origin"], "*");
            assert_eq!(response.headers()[CONTENT_RANGE], "bytes */100");
            assert_eq!(response.body(), message.as_bytes());
        }

        let mut request = get("pond://SAVE/video.mp4");
        let headers = request.headers_mut();
        headers.append(RANGE, http::HeaderValue::from_static("bytes=0-1"));
        headers.append(RANGE, http::HeaderValue::from_static("bytes=2-3"));
        let response = serve_file(&file, &request, false);
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.body(), b"invalid range");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn head_range_response_has_exact_length_without_body() {
        let root = unique_temp_dir("head-range");
        let file = root.join("audio.mp3");
        fs::write(&file, (0_u8..100).collect::<Vec<_>>()).unwrap();
        let request = http::Request::builder()
            .method(http::Method::HEAD)
            .uri("pond://SAVE/audio.mp3")
            .header(RANGE, "bytes=10-19")
            .body(Vec::new())
            .unwrap();
        let response = serve_file(&file, &request, false);
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[CONTENT_LENGTH], "10");
        assert!(response.body().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn non_get_head_methods_are_explicitly_rejected() {
        let root = unique_temp_dir("method");
        let file = root.join("image.png");
        write_file(&file, b"image");
        let request = http::Request::builder()
            .method(http::Method::POST)
            .uri("pond://SAVE/image.png")
            .body(Vec::new())
            .unwrap();
        let response = serve_file(&file, &request, false);
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert!(response.body().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pond_save_ids_restore_uppercase_ulids() {
        let root = unique_temp_dir("library");
        create_save(&root, SAVE_ID, "image.webp", b"image");
        let protocol = PondProtocol::new(&root);
        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/image.webp")));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"image");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn routes_meta_video_cache_and_excerpt_files() {
        let root = unique_temp_dir("special-hosts");
        write_file(&root.join("_meta").join("meta.txt"), b"meta");
        write_file(
            &root.join("_video_cache").join("preview.mp4"),
            b"0123456789",
        );
        let excerpt_dir = format!("{SAVE_ID}.files");
        write_file(
            &root
                .join("excerpts")
                .join(&excerpt_dir)
                .join("01-chart.png"),
            b"chart",
        );
        let protocol = PondProtocol::new(&root);

        let response = protocol.serve(get("pond://_meta/meta.txt"));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(response.body(), b"meta");
        let response = protocol.serve(get("pond://_META/meta.txt"));
        assert_eq!(response.status(), StatusCode::OK);

        let response = protocol.serve(get_with_range(
            "pond://_video_cache/preview.mp4",
            "bytes=2-5",
        ));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[CONTENT_TYPE], "video/mp4");
        assert_eq!(response.body(), b"2345");

        let response = protocol.serve(get(format!("pond://_excerpts/{excerpt_dir}/01-chart.png")));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_TYPE], "image/png");
        assert_eq!(response.body(), b"chart");

        let lowercase = excerpt_dir.to_ascii_lowercase();
        let response = protocol.serve(get(format!("pond://_excerpts/{lowercase}/01-chart.png")));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.body(), b"forbidden");
        let response = protocol.serve(get(format!(
            "pond://_excerpts/{excerpt_dir}/nested/01-chart.png"
        )));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let response = protocol.serve(get(format!("pond://_excerpts/{excerpt_dir}//01-chart.png")));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn excerpt_paths_match_the_upstream_crockford_regex() {
        let directory = format!("{SAVE_ID}.files");
        let segments = |name: &str| vec![directory.clone(), name.to_owned()];
        assert!(valid_excerpt_path(&segments("a")));
        assert!(valid_excerpt_path(&segments(&format!(
            "a{}",
            "x".repeat(120)
        ))));
        assert!(!valid_excerpt_path(&segments(&format!(
            "a{}",
            "x".repeat(121)
        ))));
        assert!(!valid_excerpt_path(&segments("_name.png")));
        assert!(!valid_excerpt_path(&segments("unicode-é.png")));

        let excluded_character = format!("I{}.files", &SAVE_ID[1..]);
        assert!(!valid_excerpt_path(&[
            excluded_character,
            "image.png".to_owned()
        ]));
    }

    #[test]
    fn routes_replay_assets_only_through_the_upstream_allowlist() {
        let root = unique_temp_dir("replay");
        let library = root.join("library");
        fs::create_dir_all(&library).unwrap();
        let replay = root.join("replay");
        write_file(&replay.join("index.html"), b"replay html");
        write_file(&replay.join("ui.js"), b"replay ui");
        write_file(&replay.join("sw.js"), b"replay worker");
        let protocol = PondProtocol {
            library_root: &library,
            thumbnail_cache_root: None,
            replay_root: Some(&replay),
        };

        let response = protocol.serve(get("pond://_replay/index.html"));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(response.body(), b"replay html");
        let response = protocol.serve(get("pond://_replay/replay/ui.js"));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"replay ui");
        let response = protocol.serve(get("pond://_replay/replay/sw.js"));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"replay worker");

        let response = protocol.serve(get("pond://_replay/sw.js"));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let response = protocol.serve(get("pond://_replay/replay//sw.js"));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let without_assets = PondProtocol::new(&library);
        let response = without_assets.serve(get("pond://_replay/index.html"));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn render_card_payloads_are_explicitly_unsupported() {
        let root = unique_temp_dir("render-card");
        let protocol = PondProtocol::new(&root);
        let response = protocol.serve(get("pond://_render-card/token"));
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        assert!(String::from_utf8_lossy(response.body()).contains("_render-card"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_encoded_path_escape() {
        assert_eq!(
            decoded_segments("/normal/file.png"),
            Some(vec!["normal".into(), "file.png".into()])
        );
        assert_eq!(decoded_segments("/../secret"), None);
        assert_eq!(decoded_segments("/%2e%2e/secret"), None);
        assert_eq!(decoded_segments("/%2e%2e%2fsecret"), None);
        assert_eq!(decoded_segments("/%2f/secret"), None);
        assert_eq!(decoded_segments("/%"), None);
        assert_eq!(decoded_segments("/%zz"), None);
        assert_eq!(decoded_segments("/%u0041"), None);
    }

    #[test]
    fn malformed_percent_escapes_do_not_fall_through_to_literal_files() {
        let root = unique_temp_dir("malformed-percent");
        create_save(&root, SAVE_ID, "%zz", b"literal");
        let protocol = PondProtocol::new(&root);
        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/%zz")));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_ne!(response.body(), b"literal");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parser_normalized_encoded_dots_match_upstream_url_semantics() {
        let root = unique_temp_dir("normalized-dots");
        create_save(&root, SAVE_ID, "secret.png", b"same-save");
        let protocol = PondProtocol::new(&root);
        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/%2e%2e/secret.png")));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"same-save");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn encoded_cross_save_traversal_is_rejected_deliberately() {
        let root = unique_temp_dir("cross-save");
        let other_save = "01M9XMRD6YYSSFMNWDQPMT9EQK";
        create_save(&root, SAVE_ID, "image.png", b"image");
        create_save(&root, other_save, "secret.png", b"secret");
        let protocol = PondProtocol::new(&root);
        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/%2e%2e%2f{other_save}.info/secret.png"
        )));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.body(), b"not found");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escapes_fail_closed() {
        let library = unique_temp_dir("symlink-library");
        let outside = unique_temp_dir("symlink-outside");
        let outside_file = outside.join("secret.png");
        write_file(&outside_file, b"secret");
        let item = library.join("items").join(format!("{SAVE_ID}.info"));
        fs::create_dir_all(&item).unwrap();
        std::os::unix::fs::symlink(&outside_file, item.join("link.png")).unwrap();
        let protocol = PondProtocol::new(&library);
        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/link.png")));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_ne!(response.body(), b"secret");
        fs::remove_dir_all(library).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn thumbnail_width_clamps_like_upstream() {
        assert_eq!(clamp_thumb_width("8"), Some(16));
        assert_eq!(clamp_thumb_width("0.4"), Some(16));
        assert_eq!(clamp_thumb_width("16"), Some(16));
        assert_eq!(clamp_thumb_width("320"), Some(320));
        assert_eq!(clamp_thumb_width("2049"), Some(2048));
        assert_eq!(clamp_thumb_width("32.5"), Some(33));
        assert_eq!(clamp_thumb_width(" 64"), Some(64));
        assert_eq!(clamp_thumb_width("1e3"), Some(1000));
        assert_eq!(clamp_thumb_width("0x10"), Some(16));
        assert_eq!(clamp_thumb_width("0o20"), Some(16));
        assert_eq!(clamp_thumb_width("0b1000000000"), Some(512));
        assert_eq!(clamp_thumb_width("+0x10"), None);
        assert_eq!(clamp_thumb_width("0"), None);
        assert_eq!(clamp_thumb_width("-1"), None);
        assert_eq!(clamp_thumb_width("abc"), None);
        assert_eq!(clamp_thumb_width("Infinity"), None);
    }

    #[test]
    fn thumbnail_output_matches_upstream_sha1_key() {
        let output = thumbnail_output(
            Path::new("/cache/SAVE"),
            Path::new("/library/items/SAVE.info/photo.webp"),
            "abcdef123456",
            256,
        );
        assert_eq!(
            output.file_name().and_then(|name| name.to_str()),
            Some("745474c013994505fe88.webp")
        );
        assert_eq!(thumbnail_save_dir_name("abc$def"), "abc_def");
    }

    #[test]
    fn versioned_thumbnail_requests_use_existing_cache_and_upstream_fallbacks() {
        let library = unique_temp_dir("thumb-library");
        let cache = unique_temp_dir("thumb-cache");
        let source = create_save(&library, SAVE_ID, "photo.png", b"original");
        let version = "abcdef123456";
        write_cached_thumbnail(&cache, SAVE_ID, &source, version, 16, b"thumb16");
        let thumb256_path =
            write_cached_thumbnail(&cache, SAVE_ID, &source, version, 256, b"thumb256");
        let old_mtime = UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        fs::OpenOptions::new()
            .write(true)
            .open(&thumb256_path)
            .unwrap()
            .set_modified(old_mtime)
            .unwrap();
        let thumb256_modified = fs::metadata(&thumb256_path).unwrap().modified().unwrap();
        assert_eq!(thumb256_modified, old_mtime);
        let protocol = PondProtocol {
            library_root: &library,
            thumbnail_cache_root: Some(&cache),
            replay_root: None,
        };

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=256&tv=3"
        )));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CONTENT_TYPE], "image/webp");
        assert_eq!(response.body(), b"thumb256");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&w=256&tv=999"
        )));
        assert_eq!(response.body(), b"thumb256");

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&preview=16&tw=256&w=2048"
        )));
        assert_eq!(response.body(), b"thumb16");

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=1"
        )));
        assert_eq!(response.body(), b"thumb16");

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=512"
        )));
        assert_eq!(response.body(), b"original");
        assert_cache_control(&response, SHORT_CACHE);

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&preview=512"
        )));
        assert_eq!(response.body(), b"original");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=abc"
        )));
        assert_eq!(response.body(), b"original");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&preview=&tw=256"
        )));
        assert_eq!(response.body(), b"original");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=&w=256"
        )));
        assert_eq!(response.body(), b"original");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/photo.png?v={version}")));
        assert_eq!(response.body(), b"original");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        assert_eq!(file_count(&cache), 2);
        let thumb256_metadata = fs::metadata(&thumb256_path).unwrap();
        assert_eq!(thumb256_metadata.len(), b"thumb256".len() as u64);
        assert_eq!(thumb256_metadata.modified().unwrap(), thumb256_modified);

        fs::remove_dir_all(library).unwrap();
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn meta_and_excerpt_hosts_bypass_thumbnail_width_routing() {
        let library = unique_temp_dir("excluded-thumb-library");
        let cache = unique_temp_dir("excluded-thumb-cache");
        let version = "abcdef123456";
        let meta_source = library.join("_meta").join("image.png");
        write_file(&meta_source, b"meta original");
        write_cached_thumbnail(&cache, "_META", &meta_source, version, 256, b"meta thumb");
        let excerpt_dir = format!("{SAVE_ID}.files");
        let excerpt_source = library
            .join("excerpts")
            .join(&excerpt_dir)
            .join("image.png");
        write_file(&excerpt_source, b"excerpt original");
        write_cached_thumbnail(
            &cache,
            "_EXCERPTS",
            &excerpt_source,
            version,
            256,
            b"excerpt thumb",
        );
        let protocol = PondProtocol {
            library_root: &library,
            thumbnail_cache_root: Some(&cache),
            replay_root: None,
        };

        let response = protocol.serve(get(format!("pond://_meta/image.png?v={version}&tw=256")));
        assert_eq!(response.body(), b"meta original");
        let response = protocol.serve(get(format!(
            "pond://_excerpts/{excerpt_dir}/image.png?v={version}&preview=256"
        )));
        assert_eq!(response.body(), b"excerpt original");

        fs::remove_dir_all(library).unwrap();
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn versionless_thumbnail_version_matches_upstream_mtime_size_fallback() {
        let root = unique_temp_dir("version-fallback");
        let file = root.join("photo.png");
        write_file(&file, b"12345678");
        let modified = UNIX_EPOCH + std::time::Duration::new(1_700_000_123, 456_789_000);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(
            versionless_thumbnail_version(&file).as_deref(),
            Some("1700000123457-8")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn versioned_cache_hits_can_outlive_the_source_like_upstream() {
        let library = unique_temp_dir("stale-thumb-library");
        let cache = unique_temp_dir("stale-thumb-cache");
        let source = create_save(&library, SAVE_ID, "photo.png", b"original");
        let version = "abcdef123456";
        write_cached_thumbnail(&cache, SAVE_ID, &source, version, 256, b"thumb256");
        fs::remove_file(&source).unwrap();
        let protocol = PondProtocol {
            library_root: &library,
            thumbnail_cache_root: Some(&cache),
            replay_root: None,
        };
        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=256"
        )));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"thumb256");
        assert_cache_control(&response, IMMUTABLE_CACHE);
        fs::remove_dir_all(library).unwrap();
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn cache_output_directories_are_upstream_not_found_responses() {
        let library = unique_temp_dir("cache-collision-library");
        let cache = unique_temp_dir("cache-collision-cache");
        let source = create_save(&library, SAVE_ID, "photo.png", b"original");
        let version = "abcdef123456";
        let output = thumbnail_output(
            &cache.join(thumbnail_save_dir_name(SAVE_ID)),
            &source,
            version,
            256,
        );
        fs::create_dir_all(&output).unwrap();
        let protocol = PondProtocol {
            library_root: &library,
            thumbnail_cache_root: Some(&cache),
            replay_root: None,
        };
        let response = protocol.serve(get(format!(
            "pond://{LOWER_SAVE_ID}/photo.png?v={version}&tw=256"
        )));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.body(), b"not found");
        fs::remove_dir_all(library).unwrap();
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn versionless_preview_hits_are_immutable_but_card_hits_are_not() {
        let library = unique_temp_dir("versionless-thumb-library");
        let cache = unique_temp_dir("versionless-thumb-cache");
        let source = create_save(&library, SAVE_ID, "photo.png", b"original");
        let version = versionless_thumbnail_version(&source).unwrap();
        write_cached_thumbnail(&cache, SAVE_ID, &source, &version, 256, b"thumb256");
        let protocol = PondProtocol {
            library_root: &library,
            thumbnail_cache_root: Some(&cache),
            replay_root: None,
        };

        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/photo.png?tw=256")));
        assert_eq!(response.body(), b"thumb256");
        assert_cache_control(&response, SHORT_CACHE);

        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/photo.png?preview=256")));
        assert_eq!(response.body(), b"thumb256");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        let response = protocol.serve(get(format!("pond://{LOWER_SAVE_ID}/photo.png?v=&tw=256")));
        assert_eq!(response.body(), b"thumb256");
        assert_cache_control(&response, IMMUTABLE_CACHE);

        fs::remove_dir_all(library).unwrap();
        fs::remove_dir_all(cache).unwrap();
    }
}
