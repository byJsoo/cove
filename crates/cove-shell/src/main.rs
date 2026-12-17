mod db;
mod excerpt_reads;
mod excerpt_text;
mod note_reads;
mod oracle;
mod protocol;
mod system_reads;
mod validation;

use db::DbResult;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Clone)]
struct ShellConfig {
    library_root: PathBuf,
    index_db: PathBuf,
    global_db: Option<PathBuf>,
    renderer_root: PathBuf,
    offscreen: bool,
    profile_dir: Option<PathBuf>,
    report_path: Option<PathBuf>,
    report_ms: u64,
    oracle_report: Option<PathBuf>,
    oracle_renderer_report: Option<PathBuf>,
    oracle_matrix: Option<PathBuf>,
    oracle_timeout_ms: u64,
    bench: bool,
    bench_events_path: Option<PathBuf>,
    bench_settle_ms: u64,
    bench_window_ms: u64,
    bench_previews: u64,
    bench_input: String,
}

struct ShellState {
    config: ShellConfig,
    library_id: String,
    library_name: String,
    connection: Mutex<Connection>,
    started_at: Instant,
    prefs_overlay: Mutex<Value>,
    operations: Mutex<Vec<Value>>,
    reports: Mutex<Vec<Value>>,
    bench_events: Mutex<Vec<Value>>,
}

fn usage() -> &'static str {
    "usage: cove-shell --library-root <pond library> --index-db <index.db> [--global-db <global.db>] [--renderer-root <out/renderer>] [--profile-dir <dir>] [--offscreen] [--report-path <file> --report-ms <ms>] [--oracle-report <file> | --oracle-renderer-report <file>] [--oracle-matrix <file>] [--oracle-timeout-ms <ms>] [--bench --bench-events-path <file> --bench-settle-ms <ms> --bench-window-ms <ms> --bench-previews <n> --bench-input <untrusted|xtest>]"
}

fn parse_args() -> Result<ShellConfig, String> {
    let mut library_root = None;
    let mut index_db = None;
    let mut global_db = None;
    let mut renderer_root = None;
    let mut offscreen = false;
    let mut profile_dir = None;
    let mut report_path = None;
    let mut report_ms = 12_000_u64;
    let mut oracle_report = None;
    let mut oracle_renderer_report = None;
    let mut oracle_matrix = None;
    let mut oracle_timeout_ms = 240_000_u64;
    let mut bench = false;
    let mut bench_events_path = None;
    let mut bench_settle_ms = 20_000_u64;
    let mut bench_window_ms = 15_000_u64;
    let mut bench_previews = 12_u64;
    let mut bench_input = "untrusted".to_string();
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--offscreen" {
            offscreen = true;
            index += 1;
            continue;
        }
        if arg == "--bench" {
            bench = true;
            index += 1;
            continue;
        }
        let Some(value) = args.get(index + 1) else {
            return Err(format!("missing value for {arg}\n{}", usage()));
        };
        match arg.as_str() {
            "--library-root" => library_root = Some(PathBuf::from(value)),
            "--index-db" => index_db = Some(PathBuf::from(value)),
            "--global-db" => global_db = Some(PathBuf::from(value)),
            "--renderer-root" => renderer_root = Some(PathBuf::from(value)),
            "--profile-dir" => profile_dir = Some(PathBuf::from(value)),
            "--report-path" => report_path = Some(PathBuf::from(value)),
            "--oracle-report" => oracle_report = Some(PathBuf::from(value)),
            "--oracle-renderer-report" => oracle_renderer_report = Some(PathBuf::from(value)),
            "--oracle-matrix" => oracle_matrix = Some(PathBuf::from(value)),
            "--oracle-timeout-ms" => {
                oracle_timeout_ms = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid --oracle-timeout-ms {value}: {error}"))?
            }
            "--report-ms" => {
                report_ms = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid --report-ms {value}: {error}"))?
            }
            "--bench-events-path" => bench_events_path = Some(PathBuf::from(value)),
            "--bench-settle-ms" => {
                bench_settle_ms = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid --bench-settle-ms {value}: {error}"))?
            }
            "--bench-window-ms" => {
                bench_window_ms = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid --bench-window-ms {value}: {error}"))?
            }
            "--bench-previews" => {
                bench_previews = value
                    .parse::<u64>()
                    .map_err(|error| format!("invalid --bench-previews {value}: {error}"))?
            }
            "--bench-input" => bench_input = value.to_string(),
            _ => return Err(format!("unknown argument {arg}\n{}", usage())),
        }
        index += 2;
    }
    let library_root = library_root.ok_or_else(|| usage().to_string())?;
    let index_db = index_db.ok_or_else(|| usage().to_string())?;
    let renderer_root = renderer_root.unwrap_or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/out/renderer")
    });
    if bench_window_ms == 0 {
        return Err("--bench-window-ms must be greater than zero".into());
    }
    if bench_previews == 0 {
        return Err("--bench-previews must be greater than zero".into());
    }
    if bench_input != "untrusted" && bench_input != "xtest" {
        return Err("--bench-input must be untrusted or xtest".into());
    }
    if bench && report_path.is_none() {
        return Err("--bench requires --report-path so the automation can finish and exit".into());
    }
    if bench_events_path.is_some() && !bench {
        return Err("--bench-events-path requires --bench".into());
    }
    if oracle_report.is_some() && oracle_renderer_report.is_some() {
        return Err("--oracle-report and --oracle-renderer-report are mutually exclusive".into());
    }
    if oracle_matrix.is_some() && oracle_report.is_none() && oracle_renderer_report.is_none() {
        return Err("--oracle-matrix requires an oracle report mode".into());
    }
    if oracle_timeout_ms == 0 {
        return Err("--oracle-timeout-ms must be greater than zero".into());
    }
    let canonicalize = |path: PathBuf, label: &str| {
        path.canonicalize()
            .map_err(|error| format!("{label} does not exist at {}: {error}", path.display()))
    };
    Ok(ShellConfig {
        library_root: canonicalize(library_root, "Library root")?,
        index_db: canonicalize(index_db, "index database")?,
        global_db: global_db
            .map(|path| canonicalize(path, "global database"))
            .transpose()?,
        renderer_root: if oracle_report.is_some() {
            renderer_root
        } else {
            canonicalize(renderer_root, "renderer root")?
        },
        offscreen,
        profile_dir,
        report_path,
        report_ms,
        oracle_report,
        oracle_renderer_report,
        oracle_matrix: oracle_matrix
            .map(|path| canonicalize(path, "oracle scenario matrix"))
            .transpose()?,
        oracle_timeout_ms,
        bench,
        bench_events_path,
        bench_settle_ms,
        bench_window_ms,
        bench_previews,
        bench_input,
    })
}

fn open_readonly(path: &Path) -> Result<Connection, String> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_FULL_MUTEX,
    )
    .map_err(|error| format!("could not open {} read-only: {error}", path.display()))?;
    connection
        .execute_batch("PRAGMA busy_timeout = 5000;")
        .map_err(|error| format!("could not configure {}: {error}", path.display()))?;
    Ok(connection)
}

fn read_metadata(root: &Path) -> Result<(String, String), String> {
    let text = fs::read_to_string(root.join("metadata.json"))
        .map_err(|error| format!("could not read metadata.json: {error}"))?;
    let metadata = serde_json::from_str::<Value>(&text)
        .map_err(|error| format!("could not parse metadata.json: {error}"))?;
    let id = metadata
        .get("id")
        .and_then(Value::as_str)
        .ok_or("metadata.json has no id")?
        .to_string();
    let fallback = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Pond Library")
        .trim_end_matches(".pond")
        .to_string();
    let name = metadata
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&fallback)
        .to_string();
    Ok((id, name))
}

fn pond_thumbnail_cache_root(global_db: Option<&Path>, library_id: &str) -> Option<PathBuf> {
    global_db?
        .parent()
        .map(|app_data| app_data.join("pond-cache").join("thumbs").join(library_id))
}

fn upstream_replay_root(renderer_root: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(desktop_root) = renderer_root.parent().and_then(|parent| parent.parent()) {
        candidates.push(desktop_root.join("resources").join("replay"));
    }
    candidates
        .push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/resources/replay"));
    candidates
        .into_iter()
        .filter(|candidate| candidate.join("index.html").is_file())
        .find_map(|candidate| candidate.canonicalize().ok().or(Some(candidate)))
}

fn system_locale() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            let base = value.split('.').next().unwrap_or_default();
            if !base.is_empty() && base != "C" && base != "POSIX" {
                return base.replace('_', "-");
            }
        }
    }
    "en-US".to_string()
}

fn merge_json(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (key, value) in patch {
                match base.get_mut(&key) {
                    Some(existing) => merge_json(existing, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, patch) => *base = patch,
    }
}

fn read_bundle_prefs(root: &Path) -> Value {
    let Ok(text) = fs::read_to_string(root.join("settings.json")) else {
        return json!({});
    };
    let Ok(settings) = serde_json::from_str::<Value>(&text) else {
        return json!({});
    };
    let Some(data) = settings.get("data").and_then(Value::as_object) else {
        return json!({});
    };
    let mut prefs = Map::new();
    for (key, value) in data {
        if key != "downloads" {
            prefs.insert(key.clone(), value.clone());
        }
    }
    Value::Object(prefs)
}

fn read_global_app_prefs(path: Option<&Path>) -> Value {
    let Some(path) = path else { return json!({}) };
    let Ok(connection) = open_readonly(path) else {
        return json!({});
    };
    let text = connection
        .query_row(
            "SELECT prefs FROM settings WHERE id = 'singleton'",
            [],
            |row| row.get::<usize, Option<String>>(0),
        )
        .ok()
        .flatten();
    let Some(text) = text else { return json!({}) };
    let Ok(stored) = serde_json::from_str::<Value>(&text) else {
        return json!({});
    };
    stored.get("app").cloned().unwrap_or_else(|| json!({}))
}

impl ShellState {
    fn open(config: ShellConfig) -> Result<Self, String> {
        let (library_id, library_name) = read_metadata(&config.library_root)?;
        let connection = open_readonly(&config.index_db)?;
        db::filters::register_functions(&connection)?;
        Ok(Self {
            config,
            library_id,
            library_name,
            connection: Mutex::new(connection),
            started_at: Instant::now(),
            prefs_overlay: Mutex::new(json!({})),
            operations: Mutex::new(Vec::new()),
            reports: Mutex::new(Vec::new()),
            bench_events: Mutex::new(Vec::new()),
        })
    }

    fn app_data_root(&self) -> Option<PathBuf> {
        if let Some(parent) = self.config.global_db.as_deref().and_then(Path::parent) {
            return Some(parent.to_path_buf());
        }
        self.config
            .index_db
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
    }

    fn prefs(&self) -> Value {
        let mut prefs = json!({});
        merge_json(
            &mut prefs,
            read_global_app_prefs(self.config.global_db.as_deref()),
        );
        merge_json(&mut prefs, read_bundle_prefs(&self.config.library_root));
        merge_json(&mut prefs, self.prefs_overlay.lock().unwrap().clone());
        prefs
    }

    fn record_media(&self, uri: &str, status: u16, range: Option<&str>) {
        let mut operations = self.operations.lock().unwrap();
        if operations.len() >= 2000 {
            operations.remove(0);
        }
        operations.push(json!({
            "kind": "media",
            "at": Instant::now().duration_since(self.started_at).as_secs_f64() * 1000.0,
            "name": uri,
            "status": status,
            "range": range,
            "ok": status < 400,
        }));
    }

    fn record(&self, kind: &str, name: &str, started: Instant, error: Option<&str>) {
        let mut operations = self.operations.lock().unwrap();
        if operations.len() >= 2000 {
            operations.remove(0);
        }
        operations.push(json!({
            "kind": kind,
            "at": started.duration_since(self.started_at).as_secs_f64() * 1000.0,
            "name": name,
            "ms": started.elapsed().as_secs_f64() * 1000.0,
            "ok": error.is_none(),
            "error": error,
        }));
    }

    fn query(&self, name: &str, input: Value) -> DbResult<Value> {
        let started = Instant::now();
        let result = self.query_inner(name, input);
        self.record(
            "query",
            name,
            started,
            result.as_ref().err().map(String::as_str),
        );
        result
    }

    fn library_query_input(&self, input: &Value) -> Value {
        let mut augmented = if input.is_object() {
            input.clone()
        } else {
            json!({})
        };
        let object = augmented.as_object_mut().unwrap();
        let folder_id = input
            .get("orderFolderId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let prefs = self.prefs();
        let view = if folder_id.is_empty() {
            None
        } else {
            prefs
                .get("folderViews")
                .and_then(Value::as_object)
                .and_then(|views| views.get(folder_id))
        };
        let manual_order = if input.get("sortKey").and_then(Value::as_str) == Some("manual") {
            view.and_then(|view| view.get("manualOrder"))
                .cloned()
                .unwrap_or_else(|| json!([]))
        } else {
            json!([])
        };
        let pinned_ids = view
            .and_then(|view| view.get("pinnedIds"))
            .cloned()
            .unwrap_or_else(|| json!([]));
        object.insert("_manualOrder".into(), manual_order);
        object.insert("_pinnedIds".into(), pinned_ids);
        augmented
    }

    fn sidebar_counts_input(&self, input: &Value) -> Value {
        let mut augmented = if input.is_object() {
            input.clone()
        } else {
            json!({})
        };
        let object = augmented.as_object_mut().unwrap();
        if object.contains_key("recentIds") {
            return augmented;
        }
        let prefs = self.prefs();
        let recent_ids = prefs
            .get("saveRecents")
            .and_then(|recents| recents.get("entries"))
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| entry.get("saveId").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        object.insert("recentIds".into(), json!(recent_ids));
        augmented
    }

    fn query_inner(&self, name: &str, input: Value) -> DbResult<Value> {
        match name {
            "library.info" => Ok(json!({
                "path": self.config.library_root.display().to_string(),
                "name": self.library_name,
                "icon": Value::Null,
                "mark": Value::Null,
                "accent": Value::Null,
            })),
            "settings.getPrefs" => Ok(self.prefs()),
            "settings.get"
            | "saves.filePath"
            | "library.recent"
            | "saves.readNote"
            | "saves.listNoteVersions"
            | "saves.readNoteVersion"
            | "saves.mediaTiming"
            | "excerpts.get"
            | "excerpts.getMany"
            | "excerpts.list" => match name {
                "settings.get" => {
                    let Some(global_db) = self.config.global_db.as_deref() else {
                        return Err("settings global database is unavailable".into());
                    };
                    let connection = open_readonly(global_db)?;
                    system_reads::settings_get(&connection, &self.config.library_root)
                }
                "saves.filePath" => {
                    let connection = self.connection.lock().unwrap();
                    Ok(system_reads::save_file_path(
                        &connection,
                        &input,
                        &self.config.library_root,
                    ))
                }
                "library.recent" => {
                    let Some(app_data) = self.app_data_root() else {
                        return Err("application data root is unavailable".into());
                    };
                    system_reads::recent_libraries(&app_data, &self.config.library_root)
                }
                "saves.readNote" => {
                    let connection = self.connection.lock().unwrap();
                    note_reads::read_note(&connection, &input, &self.config.library_root)
                }
                "saves.listNoteVersions" => Ok(note_reads::list_note_versions(
                    &input,
                    &self.config.library_root,
                )),
                "saves.readNoteVersion" => Ok(note_reads::read_note_version(
                    &input,
                    &self.config.library_root,
                )),
                "saves.mediaTiming" => {
                    let connection = self.connection.lock().unwrap();
                    note_reads::media_timing(&connection, &input, &self.config.library_root)
                }
                "excerpts.get" => {
                    let connection = self.connection.lock().unwrap();
                    excerpt_reads::get_excerpt(&connection, &input, &self.config.library_root)
                }
                "excerpts.getMany" => {
                    let connection = self.connection.lock().unwrap();
                    Ok(excerpt_reads::get_many_excerpts(
                        &connection,
                        &input,
                        &self.config.library_root,
                    )?)
                }
                "excerpts.list" => {
                    let connection = self.connection.lock().unwrap();
                    Ok(excerpt_reads::list_excerpts(
                        &connection,
                        &input,
                        &self.config.library_root,
                    )?)
                }
                _ => unreachable!(),
            },
            "settings.setPrefs" => {
                {
                    let mut overlay = self.prefs_overlay.lock().unwrap();
                    merge_json(&mut overlay, input);
                }
                Ok(json!({ "ok": true, "prefs": self.prefs() }))
            }
            "saves.listPage"
            | "saves.queryPage"
            | "saves.queryIds"
            | "saves.queryCount"
            | "saves.list"
            | "saves.query"
            | "saves.searchFts"
            | "saves.getMany"
            | "saves.get"
            | "saves.rawJson"
            | "saves.sidebarCounts"
            | "saves.listBlankDocuments"
            | "saves.splitPosts"
            | "saves.mentionedBy"
            | "queue.summary"
            | "folders.list"
            | "folders.memberships"
            | "folders.metadata.get"
            | "folders.previews"
            | "folders.summaries"
            | "folders.downloading"
            | "tags.list"
            | "tagGroups.list"
            | "savedViews.list" => {
                let input = if matches!(name, "saves.queryPage" | "saves.queryIds") {
                    self.library_query_input(&input)
                } else if name == "saves.sidebarCounts" {
                    self.sidebar_counts_input(&input)
                } else {
                    input
                };
                let connection = self.connection.lock().unwrap();
                match name {
                    "saves.listPage" => db::saves_list_page(&connection, &input),
                    "saves.queryPage" => {
                        db::saves_query_page(&connection, &input, &self.library_id)
                    }
                    "saves.queryIds" => db::saves_query_ids(&connection, &input, &self.library_id),
                    "saves.queryCount" => db::saves_query_count(&connection, &input),
                    "saves.list" => db::saves_list(&connection, &input),
                    "saves.query" => db::saves_query(&connection, &input),
                    "saves.searchFts" => db::saves_search_fts(&connection, &input),
                    "saves.getMany" => db::saves_get_many(&connection, &input),
                    "saves.get" => db::saves_get(&connection, &input),
                    "saves.rawJson" => db::saves_raw_json(&connection, &input),
                    "saves.sidebarCounts" => db::sidebar_counts(&connection, &input),
                    "saves.listBlankDocuments" => db::saves_list_blank_documents(&connection),
                    "saves.splitPosts" => db::split_posts(&connection),
                    "saves.mentionedBy" => db::saves_mentioned_by(&connection, &input),
                    "queue.summary" => db::queue_summary(&connection),
                    "folders.list" => db::list_folders(&connection),
                    "folders.memberships" => db::folder_memberships(&connection),
                    "folders.metadata.get" => db::folder_metadata_get(&connection, &input),
                    "folders.previews" => db::folder_previews(&connection, &input),
                    "folders.summaries" => db::folder_summaries(&connection, &input),
                    "folders.downloading" => db::folder_downloading_count(&connection, &input),
                    "tags.list" => db::list_tags(&connection),
                    "tagGroups.list" => db::list_tag_groups(&connection),
                    "savedViews.list" => db::list_saved_views(&connection),
                    _ => unreachable!(),
                }
            }
            "accounts.list" => Ok(json!({ "accounts": [] })),
            "updates.currentNotice" | "updates.lastInstall" => Ok(Value::Null),
            "canvases.list" | "fish.list" | "fish.sections" | "notifications.list" => Ok(json!([])),
            "libraryHealth.overview" => Ok(json!({
                "check": Value::Null,
                "job": Value::Null,
                "media": {
                    "state": "complete",
                    "prepared": 0,
                    "remaining": 0,
                    "currentTitle": Value::Null,
                    "pauseReason": Value::Null,
                    "lastError": Value::Null,
                    "pendingPosters": 0,
                    "activeSaveIds": [],
                    "discovering": false,
                    "failures": [],
                },
                "missingVideos": [],
                "missingMedia": [],
            })),
            _ => Err(format!(
                "cove-shell does not implement window.pond query {name} yet"
            )),
        }
    }

    fn method(&self, name: &str) -> DbResult<Value> {
        let started = Instant::now();
        let result = match name {
            "appInfo" => Ok(json!({
                "name": "Cove Shell",
                "version": env!("CARGO_PKG_VERSION"),
                "platform": match std::env::consts::OS {
                    "macos" => "darwin",
                    "windows" => "win32",
                    platform => platform,
                },
                "arch": match std::env::consts::ARCH {
                    "x86_64" => "x64",
                    "aarch64" => "arm64",
                    arch => arch,
                },
                "username": std::env::var("USER").unwrap_or_else(|_| "unknown".into()),
                "isPackaged": false,
            })),
            "machinePace" => Ok(json!({
                "thermal": "unknown",
                "onBattery": false,
                "memoryPressure": "normal",
            })),
            "rendererReady" | "sendMenuRecents" | "performHaptic" | "releaseDecodedImages" => {
                Ok(Value::Null)
            }
            _ => Err(format!(
                "cove-shell does not implement window.pond method {name} yet"
            )),
        };
        self.record(
            "method",
            name,
            started,
            result.as_ref().err().map(String::as_str),
        );
        result
    }
}

fn renderer_query_error(message: String) -> String {
    let body = if let Some(message) = message.strip_prefix("library_mismatch: ") {
        format!("PondError: {message}")
    } else if let Some(message) = message.strip_prefix("stale_cursor: ") {
        format!("PondError: {message}")
    } else if message.starts_with("[\n") {
        message
    } else {
        format!("Error: {message}")
    };
    format!("Error invoking remote method 'pond:query': {body}")
}

#[tauri::command]
fn pond_query(
    name: String,
    input: Option<Value>,
    state: tauri::State<'_, ShellState>,
) -> Result<Value, String> {
    state
        .query(&name, input.unwrap_or_else(|| json!({})))
        .map_err(renderer_query_error)
}

#[tauri::command]
fn pond_method(
    name: String,
    args: Option<Value>,
    state: tauri::State<'_, ShellState>,
) -> Result<Value, String> {
    let _ = args;
    state.method(&name)
}

#[tauri::command]
fn pond_report(entry: Value, state: tauri::State<'_, ShellState>) -> Result<(), String> {
    let mut reports = state.reports.lock().unwrap();
    if reports.len() < 1000 {
        reports.push(entry);
    }
    Ok(())
}

#[tauri::command]
fn pond_bench_event(
    name: String,
    phase: String,
    detail: Option<Value>,
    state: tauri::State<'_, ShellState>,
) -> Result<(), String> {
    if !state.config.bench {
        return Err("cove-shell bench mode is not enabled".into());
    }
    let wall_clock_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let event = json!({
        "wallClockMs": wall_clock_ms,
        "monotonicMs": state.started_at.elapsed().as_secs_f64() * 1000.0,
        "name": name,
        "phase": phase,
        "detail": detail.unwrap_or(Value::Null),
    });
    {
        let mut events = state.bench_events.lock().unwrap();
        if events.len() < 500 {
            events.push(event.clone());
        }
    }
    if let Some(path) = &state.config.bench_events_path {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let line = serde_json::to_string(&event).map_err(|error| error.to_string())?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| error.to_string())?;
        writeln!(file, "{line}").map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn pond_boot_report(state: tauri::State<'_, ShellState>) -> Result<Value, String> {
    Ok(json!({
        "libraryId": state.library_id,
        "libraryRoot": state.config.library_root.display().to_string(),
        "indexDb": state.config.index_db.display().to_string(),
        "rendererRoot": state.config.renderer_root.display().to_string(),
        "profileDir": state.config.profile_dir.as_ref().map(|path| path.display().to_string()),
        "operations": state.operations.lock().unwrap().clone(),
        "reports": state.reports.lock().unwrap().clone(),
        "benchEvents": state.bench_events.lock().unwrap().clone(),
    }))
}

#[tauri::command]
fn pond_write_boot_report(
    report: Value,
    state: tauri::State<'_, ShellState>,
) -> Result<(), String> {
    let Some(path) = &state.config.report_path else {
        return Err("no report path configured".into());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    fs::write(path, text).map_err(|error| error.to_string())
}

#[tauri::command]
fn pond_oracle_finish(
    report: Value,
    app: tauri::AppHandle,
    state: tauri::State<'_, ShellState>,
) -> Result<(), String> {
    let Some(path) = state.config.oracle_renderer_report.clone() else {
        return Err("cove-shell renderer oracle mode is not enabled".into());
    };
    let code = match oracle::write_renderer_report(&state, &path, &report) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("cove-shell renderer oracle: {error}");
            2
        }
    };
    app.exit(code);
    Ok(())
}

#[tauri::command]
fn pond_exit(app: tauri::AppHandle) {
    app.exit(0);
}

fn adapter_source(boot: &Value, include_bench_input: bool) -> String {
    let adapter = include_str!("adapter.js").replace(
        "__COVE_BOOT_CONFIG__",
        &serde_json::to_string(boot).expect("boot config serializes"),
    );
    if include_bench_input {
        format!(
            "{}\n{}",
            include_str!("../../../apps/desktop/scripts/bench-input.js"),
            adapter
        )
    } else {
        adapter
    }
}

fn adapter_script(state: &ShellState) -> String {
    let boot = json!({
        "libraryId": state.library_id,
        "systemLocale": system_locale(),
        "shellHint": {
            "theme": "light",
            "background": "#ffffff",
            "foreground": "#1B1B1B",
            "accent": "#0090FF",
            "contrast": 50,
        },
        "reportPath": state.config.report_path.as_ref().map(|path| path.display().to_string()),
        "reportMs": state.config.report_ms,
        "exitAfterReport": state.config.report_path.is_some(),
        "bench": if state.config.bench {
            json!({
                "settleMs": state.config.bench_settle_ms,
                "windowMs": state.config.bench_window_ms,
                "previews": state.config.bench_previews,
                "inputMode": state.config.bench_input,
            })
        } else {
            Value::Null
        },
    });
    adapter_source(&boot, state.config.bench)
}

fn oracle_renderer_script(state: &ShellState, matrix: &Value) -> String {
    let config = json!({
        "libraryId": state.library_id,
        "matrix": matrix,
        "settleTimeoutMs": 20_000_u64,
        "settlePollMs": 750_u64,
        "documentReadyTimeoutMs": 30_000_u64,
    });
    include_str!("oracle-renderer.js")
        .replace(
            "__COVE_ORACLE_FORMAT__",
            include_str!("../../../apps/desktop/scripts/oracle/format.cjs"),
        )
        .replace(
            "__COVE_ORACLE_CONFIG__",
            &serde_json::to_string(&config).expect("oracle renderer config serializes"),
        )
}

fn main() {
    let config = match parse_args() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let state = match ShellState::open(config) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("cove-shell: {error}");
            std::process::exit(2);
        }
    };
    if let Some(report_path) = &state.config.oracle_report {
        if let Err(error) = oracle::write_report(&state, report_path) {
            eprintln!("cove-shell oracle: {error}");
            std::process::exit(2);
        }
        return;
    }
    let oracle_init_script = if state.config.oracle_renderer_report.is_some() {
        let matrix = match oracle::load_matrix(state.config.oracle_matrix.as_deref()) {
            Ok(matrix) => matrix,
            Err(error) => {
                eprintln!("cove-shell renderer oracle: {error}");
                std::process::exit(2);
            }
        };
        let timeout_ms = state.config.oracle_timeout_ms;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(timeout_ms));
            eprintln!(
                "cove-shell renderer oracle timed out after {timeout_ms} ms without a report"
            );
            std::process::exit(2);
        });
        Some(oracle_renderer_script(&state, &matrix))
    } else {
        None
    };
    let init_script = adapter_script(&state);
    let renderer_root = state.config.renderer_root.clone();
    let thumbnail_cache_root =
        pond_thumbnail_cache_root(state.config.global_db.as_deref(), &state.library_id);
    let replay_root = upstream_replay_root(&state.config.renderer_root);
    let profile_dir = state.config.profile_dir.clone();
    let offscreen = state.config.offscreen;
    tauri::Builder::default()
        .manage(state)
        .setup(move |app| {
            let url = url::Url::parse("cove-app://localhost/").expect("cove-app URL");
            let mut builder =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::CustomProtocol(url))
                    .title("Cove Shell — Upstream Renderer Experiment")
                    .inner_size(1440.0, 1000.0)
                    .visible(!offscreen)
                    .initialization_script(init_script.as_str());
            if let Some(oracle_init_script) = oracle_init_script.as_ref() {
                builder = builder.initialization_script(oracle_init_script.as_str());
            }
            if let Some(profile_dir) = profile_dir.as_ref() {
                fs::create_dir_all(profile_dir)?;
                builder = builder.data_directory(profile_dir.clone());
            }
            if offscreen {
                builder = builder.position(-100_000.0, -100_000.0);
            }
            let window = builder.build()?;
            if offscreen {
                window.show()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            pond_query,
            pond_method,
            pond_report,
            pond_bench_event,
            pond_boot_report,
            pond_write_boot_report,
            pond_oracle_finish,
            pond_exit
        ])
        .register_uri_scheme_protocol("cove-app", move |_context, request| {
            protocol::serve_renderer(&renderer_root, request)
        })
        .register_uri_scheme_protocol("pond", move |context, request| {
            let state = context.app_handle().state::<ShellState>();
            let uri = request.uri().to_string();
            let range = request
                .headers()
                .get(http::header::RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let pond = protocol::PondProtocol::new(&state.config.library_root)
                .with_thumbnail_cache_root(thumbnail_cache_root.as_deref())
                .with_replay_root(replay_root.as_deref());
            let response = pond.serve(request);
            state.record_media(&uri, response.status().as_u16(), range.as_deref());
            response
        })
        .run(tauri::generate_context!())
        .expect("run the Cove upstream-renderer shell experiment");
}

#[cfg(test)]
mod tests {
    use super::{adapter_source, renderer_query_error};
    use serde_json::json;

    #[test]
    fn benchmark_input_is_only_embedded_for_benchmark_boots() {
        let boot = json!({ "libraryId": "library", "bench": null });
        let production = adapter_source(&boot, false);
        assert!(!production.contains("const INPUT_EVENT_TYPES"));
        assert!(production.contains("window.__pondBenchInput"));

        let benchmark = adapter_source(&boot, true);
        assert!(benchmark.contains("const INPUT_EVENT_TYPES"));
        assert!(benchmark.len() > production.len());
    }

    #[test]
    fn renderer_errors_match_electron_ipc_wrapping() {
        assert_eq!(
            renderer_query_error(
                "library_mismatch: The active Library changed. Run the search again.".into()
            ),
            "Error invoking remote method 'pond:query': PondError: The active Library changed. Run the search again."
        );
        assert_eq!(
            renderer_query_error(
                "stale_cursor: The sort order changed. Run the search again.".into()
            ),
            "Error invoking remote method 'pond:query': PondError: The sort order changed. Run the search again."
        );
        assert_eq!(
            renderer_query_error("[\n  {\n    \"expected\": \"object\"\n  }\n]".into()),
            "Error invoking remote method 'pond:query': [\n  {\n    \"expected\": \"object\"\n  }\n]"
        );
        assert_eq!(
            renderer_query_error("unknown query: example".into()),
            "Error invoking remote method 'pond:query': Error: unknown query: example"
        );
    }
}
