use http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use http::{Response, StatusCode};
use percent_encoding::percent_decode_str;
use serde::Serialize;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;
use url::Url;
use uuid::Uuid;

const MAX_RANGE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Serialize)]
struct LoopbackInfo {
    origin: String,
    token: String,
}

#[derive(Serialize)]
struct MediaCandidates {
    save_host_prefix: String,
    localhost_prefix: String,
}

#[derive(Serialize)]
struct Bootstrap {
    probe_version: &'static str,
    tauri_version: &'static str,
    platform: &'static str,
    arch: &'static str,
    build_profile: &'static str,
    autorun: bool,
    media: MediaCandidates,
    loopback_origin: String,
    loopback_probe_url: String,
    fixtures: Vec<String>,
}

fn fixture_root(resource_dir: Option<&Path>) -> PathBuf {
    if let Some(resource_dir) = resource_dir {
        let bundled = resource_dir.join("fixtures/media");
        if bundled.is_dir() {
            return bundled;
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/media")
}

fn fixture_names(root: &Path) -> Vec<String> {
    let mut names = fs::read_dir(root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| !name.starts_with('.'))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn autorun_enabled() -> bool {
    std::env::var_os("COVE_PROBE_AUTORUN").is_some()
}

fn media_prefixes() -> MediaCandidates {
    if cfg!(windows) || cfg!(target_os = "android") {
        MediaCandidates {
            save_host_prefix: "http://pond.probe-media".into(),
            localhost_prefix: "http://pond.localhost".into(),
        }
    } else {
        MediaCandidates {
            save_host_prefix: "pond://probe-media".into(),
            localhost_prefix: "pond://localhost".into(),
        }
    }
}

#[tauri::command]
fn bootstrap(app: tauri::AppHandle, loopback: tauri::State<'_, LoopbackInfo>) -> Bootstrap {
    let resource_dir = app.path().resource_dir().ok();
    let fixture_root = fixture_root(resource_dir.as_deref());
    Bootstrap {
        probe_version: env!("CARGO_PKG_VERSION"),
        tauri_version: tauri::VERSION,
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        build_profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        autorun: autorun_enabled(),
        media: media_prefixes(),
        loopback_origin: loopback.origin.clone(),
        loopback_probe_url: format!("{}/probe/{}/", loopback.origin, loopback.token),
        fixtures: fixture_names(&fixture_root),
    }
}

#[tauri::command]
fn ipc_echo(payload: String) -> usize {
    payload.len()
}

#[tauri::command]
fn ipc_echo_raw(request: tauri::ipc::Request<'_>) -> Result<usize, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected a raw body".into());
    };
    Ok(bytes.len())
}

#[tauri::command]
fn exit_probe(app: tauri::AppHandle) {
    if autorun_enabled() {
        app.exit(0);
    }
}

#[tauri::command]
fn save_report(app: tauri::AppHandle, report: String) -> Result<String, String> {
    if report.len() > 20 * 1024 * 1024 {
        return Err("The report is larger than 20 MB.".into());
    }
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis();
    let path = directory.join(format!("probe-report-{timestamp}.json"));
    fs::write(&path, report).map_err(|error| error.to_string())?;
    Ok(path.display().to_string())
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("heic") => "image/heic",
        Some("avif") => "image/avif",
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("m4a") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

fn fixture_path(root: &Path, raw_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode_str(raw_path).decode_utf8().ok()?;
    let relative = decoded.trim_start_matches('/');
    let path = Path::new(relative);
    if relative.is_empty()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return None;
    }
    let candidate = root.join(path);
    candidate.is_file().then_some(candidate)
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

fn serve_fixture(root: &Path, request: http::Request<Vec<u8>>) -> http::Response<Vec<u8>> {
    let method = request.method().clone();
    if method != http::Method::GET && method != http::Method::HEAD {
        return Response::builder()
            .status(StatusCode::METHOD_NOT_ALLOWED)
            .body(Vec::new())
            .unwrap();
    }
    let range_header = request
        .headers()
        .get(RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let uri = request.uri().to_string();
    let Ok(url) = Url::parse(&uri) else {
        return Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(Vec::new())
            .unwrap();
    };
    let Some(path) = fixture_path(root, url.path()) else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap();
    };
    let Ok(mut file) = fs::File::open(&path) else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap();
    };
    let Ok(len) = file.metadata().map(|metadata| metadata.len()) else {
        return Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Vec::new())
            .unwrap();
    };
    let range = match range_header.as_deref() {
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
        Some((start, requested_end)) => {
            let end = requested_end.min(start + MAX_RANGE_BYTES - 1).min(len - 1);
            (StatusCode::PARTIAL_CONTENT, start, end)
        }
        None => (StatusCode::OK, 0, len.saturating_sub(1)),
    };
    let byte_len = if len == 0 { 0 } else { end - start + 1 };
    let mut bytes = vec![0; byte_len as usize];
    if file
        .seek(SeekFrom::Start(start))
        .and_then(|_| file.read_exact(&mut bytes))
        .is_err()
    {
        return Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Vec::new())
            .unwrap();
    }
    if method == http::Method::HEAD {
        bytes.clear();
    }
    let mut response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime_for(&path))
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, "public, max-age=3600")
        .header(CONTENT_LENGTH, byte_len.to_string())
        .header("access-control-allow-origin", "*")
        .header(
            "access-control-expose-headers",
            "accept-ranges, content-range, content-length, x-cove-host",
        )
        .header("x-cove-host", url.host_str().unwrap_or_default());
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.body(bytes).unwrap()
}

fn http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let headers = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\ncache-control: no-store\r\ncontent-security-policy: default-src 'self'; script-src 'self'; connect-src 'self'; worker-src 'self'\r\nconnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(headers.as_bytes())?;
    stream.write_all(body)
}

fn serve_loopback(mut stream: TcpStream, token: &str) {
    let mut buffer = [0_u8; 8192];
    let Ok(size) = stream.read(&mut buffer) else {
        return;
    };
    let request = String::from_utf8_lossy(&buffer[..size]);
    let Some(line) = request.lines().next() else {
        return;
    };
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if method != "GET" && method != "HEAD" {
        let _ = http_response(&mut stream, "405 Method Not Allowed", "text/plain", b"");
        return;
    }
    let path = target.split('?').next().unwrap_or_default();
    let prefix = format!("/probe/{token}/");
    if !path.starts_with(&prefix) || path.contains("..") {
        let _ = http_response(&mut stream, "404 Not Found", "text/plain", b"not found");
        return;
    }
    let asset = &path[prefix.len()..];
    let empty_body = method == "HEAD";
    let (content_type, body) = match asset {
        "" | "index.html" => (
            "text/html; charset=utf-8",
            br#"<!doctype html><meta charset="utf-8"><title>Cove loopback probe</title><script src="./page.js" defer></script>"#
                .as_slice(),
        ),
        "page.js" => (
            "text/javascript; charset=utf-8",
            br#"async function run(){const result={serviceWorker:"serviceWorker" in navigator};try{if(!result.serviceWorker)throw new Error("serviceWorker unavailable");const registration=await navigator.serviceWorker.register("./sw.js");result.registered=Boolean(registration);await navigator.serviceWorker.ready;result.controller=Boolean(navigator.serviceWorker.controller);if(!result.controller&&!sessionStorage.getItem("cove-sw-reload")){sessionStorage.setItem("cove-sw-reload","1");location.reload();return}const response=await fetch("./sw-ping",{cache:"no-store"});result.status=response.status;result.text=await response.text();result.ok=response.ok&&result.text==="loopback service worker ok";result.controlledByServiceWorker=result.text==="loopback service worker ok"}catch(error){result.error=String(error&&error.message?error.message:error)}parent.postMessage({type:"cove-loopback-sw-result",result},"*")}run();"#
                .as_slice(),
        ),
        "sw.js" => (
            "text/javascript; charset=utf-8",
            br#"self.addEventListener("install",event=>self.skipWaiting());self.addEventListener("activate",event=>event.waitUntil(self.clients.claim()));self.addEventListener("fetch",event=>{if(new URL(event.request.url).pathname.endsWith("/sw-ping"))event.respondWith(new Response("loopback service worker ok",{status:200,headers:{"content-type":"text/plain"}}))});"#
                .as_slice(),
        ),
        "sw-ping" => ("text/plain; charset=utf-8", b"network fallback".as_slice()),
        _ => {
            let _ = http_response(&mut stream, "404 Not Found", "text/plain", b"not found");
            return;
        }
    };
    let body = if empty_body { &[][..] } else { body };
    let _ = http_response(&mut stream, "200 OK", content_type, body);
}

fn start_loopback() -> LoopbackInfo {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind the loopback probe");
    let port = listener.local_addr().expect("loopback address").port();
    let token = Uuid::new_v4().simple().to_string();
    let thread_token = token.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let token = thread_token.clone();
            thread::spawn(move || serve_loopback(stream, &token));
        }
    });
    LoopbackInfo {
        origin: format!("http://127.0.0.1:{port}"),
        token,
    }
}

fn main() {
    let loopback = start_loopback();
    tauri::Builder::default()
        .manage(loopback)
        .setup(|app| {
            let window = app.get_webview_window("main").expect("main probe window");
            if autorun_enabled() {
                window.set_position(tauri::PhysicalPosition::new(-100_000, -100_000))?;
            }
            window.show()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            ipc_echo,
            ipc_echo_raw,
            exit_probe,
            save_report
        ])
        .register_uri_scheme_protocol("pond", |context, request| {
            let resource_dir = context.app_handle().path().resource_dir().ok();
            serve_fixture(&fixture_root(resource_dir.as_deref()), request)
        })
        .run(tauri::generate_context!())
        .expect("run the Cove compatibility probe");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exact_ranges() {
        assert_eq!(parse_range("bytes=0-31", 100), Ok(Some((0, 31))));
        assert_eq!(parse_range("bytes=40-", 100), Ok(Some((40, 99))));
        assert_eq!(parse_range("bytes=-20", 100), Ok(Some((80, 99))));
    }

    #[test]
    fn rejects_invalid_ranges() {
        assert_eq!(parse_range("bytes=20-10", 100), Err(()));
        assert_eq!(parse_range("bytes=100-120", 100), Err(()));
        assert_eq!(parse_range("bytes=0-1,4-5", 100), Err(()));
        assert_eq!(parse_range("bytes=0-1", 0), Err(()));
        assert_eq!(parse_range("items=0-1", 100), Ok(None));
    }

    #[test]
    fn rejects_fixture_path_escape() {
        let root = fixture_root(None);
        assert!(fixture_path(&root, "/image.png").is_some());
        assert!(fixture_path(&root, "/../image.png").is_none());
        assert!(fixture_path(&root, "/%2e%2e/image.png").is_none());
        assert!(fixture_path(&root, "/missing/image.png").is_none());
    }
}
