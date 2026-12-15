use http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use http::{Response, StatusCode};
use percent_encoding::percent_decode_str;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use url::Url;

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
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("heic") => "image/heic",
        Some("heif") => "image/heif",
        Some("avif") => "image/avif",
        Some("mp4") => "video/mp4",
        Some("m4v") => "video/x-m4v",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("m4a") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain; charset=utf-8",
        Some("md") | Some("markdown") => "text/markdown; charset=utf-8",
        Some("ico") => "image/vnd.microsoft.icon",
        _ => "application/octet-stream",
    }
}

fn parse_range(value: &str, len: u64) -> Result<Option<(u64, u64)>, ()> {
    if len == 0 {
        return Err(());
    }
    let Some(ranges) = value.strip_prefix("bytes=") else {
        return Ok(None);
    };
    if ranges.contains(',') {
        return Err(());
    }
    let range = ranges.trim();
    if let Some(suffix) = range.strip_prefix('-') {
        let suffix_len = suffix.parse::<u64>().map_err(|_| ())?;
        if suffix_len == 0 {
            return Err(());
        }
        let start = len.saturating_sub(suffix_len);
        return Ok(Some((start, len - 1)));
    }
    let Some((start, end)) = range.split_once('-') else {
        return Err(());
    };
    let start = start.parse::<u64>().map_err(|_| ())?;
    if start >= len {
        return Err(());
    }
    let end = if end.is_empty() {
        len - 1
    } else {
        end.parse::<u64>().map_err(|_| ())?.min(len - 1)
    };
    if end < start {
        return Err(());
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
    let Ok(mut file) = fs::File::open(path) else {
        return empty(StatusCode::NOT_FOUND);
    };
    let Ok(len) = file.metadata().map(|metadata| metadata.len()) else {
        return empty(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let range_header = request
        .headers()
        .get(RANGE)
        .and_then(|value| value.to_str().ok());
    let range = match range_header {
        Some(value) => match parse_range(value, len) {
            Ok(range) => range,
            Err(()) => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(CONTENT_RANGE, format!("bytes */{len}"))
                    .body(Vec::new())
                    .unwrap();
            }
        },
        None => None,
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
    let cache = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=600"
    };
    let mut response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime_for(path))
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, cache)
        .header(CONTENT_LENGTH, byte_len.to_string())
        .header("access-control-allow-origin", "*")
        .header(
            "access-control-expose-headers",
            "accept-ranges, content-range, content-length",
        );
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.body(bytes).unwrap()
}

fn decoded_segments(raw_path: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for segment in raw_path.trim_start_matches('/').split('/') {
        if segment.is_empty() {
            continue;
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

fn confined_path(root: &Path, raw_path: &str) -> Option<PathBuf> {
    let segments = decoded_segments(raw_path)?;
    let mut candidate = root.to_path_buf();
    for segment in segments {
        if Path::new(&segment).components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return None;
        }
        candidate.push(segment);
    }
    let root = root.canonicalize().ok()?;
    let path = candidate.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

pub fn serve_pond_library(
    library_root: &Path,
    request: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    let Ok(url) = Url::parse(&request.uri().to_string()) else {
        return empty(StatusCode::BAD_REQUEST);
    };
    let Some(save_id) = url.host_str() else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if save_id.is_empty()
        || save_id.len() > 80
        || !save_id.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return empty(StatusCode::BAD_REQUEST);
    }
    let canonical_save_id = save_id.to_ascii_uppercase();
    let item_root = library_root
        .join("items")
        .join(format!("{canonical_save_id}.info"));
    let Some(path) = confined_path(&item_root, url.path()) else {
        return empty(StatusCode::NOT_FOUND);
    };
    let immutable = url.query_pairs().any(|(key, _)| key == "v");
    serve_file(&path, &request, immutable)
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

    #[test]
    fn media_mimes_match_upstream_content_types() {
        assert_eq!(
            mime_for(Path::new("x.js")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(mime_for(Path::new("x.mov")), "video/quicktime");
        assert_eq!(mime_for(Path::new("x.m4v")), "video/x-m4v");
        assert_eq!(mime_for(Path::new("x.md")), "text/markdown; charset=utf-8");
        assert_eq!(mime_for(Path::new("x.ico")), "image/vnd.microsoft.icon");
    }

    #[test]
    fn ranges_match_http_semantics() {
        assert_eq!(parse_range("bytes=0-31", 100), Ok(Some((0, 31))));
        assert_eq!(parse_range("bytes=40-", 100), Ok(Some((40, 99))));
        assert_eq!(parse_range("bytes=-20", 100), Ok(Some((80, 99))));
        assert_eq!(parse_range("bytes=20-10", 100), Err(()));
        assert_eq!(parse_range("bytes=100-120", 100), Err(()));
        assert_eq!(parse_range("bytes=0-1,4-5", 100), Err(()));
        assert_eq!(parse_range("items=0-1", 100), Ok(None));
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "cove-shell-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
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
    fn pond_save_ids_restore_uppercase_ulids() {
        let root = unique_temp_dir("library");
        let save_id = "01M9XMRDA1YH1Z0HMF9HHJR4P6";
        let item = root.join("items").join(format!("{save_id}.info"));
        fs::create_dir_all(&item).unwrap();
        fs::write(item.join("image.webp"), b"image").unwrap();
        let request = http::Request::builder()
            .method(http::Method::GET)
            .uri("pond://01m9xmrda1yh1z0hmf9hhjr4p6/image.webp")
            .body(Vec::new())
            .unwrap();
        let response = serve_pond_library(&root, request);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"image");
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
        assert_eq!(decoded_segments("/%2f/secret"), None);
    }
}
