mod layout;
mod native_grid;
mod scan;
mod webp_decode;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use iced::time::Instant;
use iced::widget::image::Handle;
use iced::widget::scrollable::Viewport;
use iced::widget::{container, scrollable, text};
use iced::window;
use iced::{Color, Element, Fill, Padding, Size, Subscription, Task, Theme};
use serde::Serialize;
use tokio::sync::Semaphore;

use crate::layout::GridLayout;
use crate::native_grid::NativeGrid;
use crate::scan::{GridItem, ScanReport, scan_library};

const WINDOW_WIDTH: f32 = 1440.0;
const WINDOW_HEIGHT: f32 = 1000.0;
const HORIZONTAL_SHELL_CHROME: f32 = 682.0;
const VERTICAL_SHELL_CHROME: f32 = 98.0;
const GRID_HORIZONTAL_PADDING: f32 = 40.0;
const PREFETCH_LEADING_PX: f32 = 300.0;
const PREFETCH_TRAILING_PX: f32 = 60.0;
const ALLOCATION_CACHE_OVERSCAN_PX: f32 = 1_800.0;
const THUMBNAIL_SCALE_FACTOR: f32 = 1.0;

#[derive(Clone, Debug, Parser)]
#[command(about = "Read-only native Rust media-grid spike for Cove")]
struct Config {
    /// Path to a synthetic Pond .pond Library directory
    #[arg(long)]
    library: PathBuf,

    /// Write benchmark telemetry to this JSON path and close after the measured scroll window
    #[arg(long)]
    benchmark_output: Option<PathBuf>,

    /// Benchmark duration after the first observed scroll, in milliseconds
    #[arg(long, default_value_t = 15_000)]
    benchmark_duration_ms: u64,

    /// Drive a 60 Hz repaint clock for conservative frame-timing measurements
    #[arg(long)]
    frame_clock: bool,
}

#[derive(Debug)]
struct Spike {
    config: Config,
    process_started: Instant,
    scan_elapsed_ms: f64,
    scan_folders_seen: usize,
    scan_skipped: usize,
    scan_error: Option<String>,
    items: Vec<GridItem>,
    grid_layout: GridLayout,
    window_size: Size,
    scroll_y: f32,
    prefetch_direction: f32,
    viewport_height: f32,
    thumbnails: HashMap<usize, Handle>,
    pending: HashSet<usize>,
    visible: HashSet<usize>,
    allocation_window: HashSet<usize>,
    benchmark_started: Option<Instant>,
    benchmark_finished: bool,
    frame_clock_active: bool,
    last_movement_at: Option<Instant>,
    last_frame: Option<Instant>,
    frame_intervals_ms: Vec<f64>,
    scroll_log: Vec<ScrollLogEntry>,
    first_image_ms: Option<f64>,
    scroll_events: usize,
    scroll_movement_px: f64,
    max_scroll_y: f32,
    min_visible_cards: Option<usize>,
    max_visible_cards: usize,
    decode_started: usize,
    decode_completed: usize,
    decode_errors: usize,
    thumbnails_decoded: usize,
    decode_cancelled: usize,
    allocation_high_water: usize,
    visible_missing_samples: usize,
    visible_frames_with_missing: usize,
    visible_missing_total: usize,
    max_visible_missing: usize,
}

#[derive(Debug, Clone)]
enum Message {
    Scrolled(Viewport),
    WindowResized(Size),
    ThumbnailDecoded(usize, Result<Handle, String>),
    Frame,
    BenchmarkElapsed,
}

impl Spike {
    fn new(config: Config) -> (Self, Task<Message>) {
        let process_started = Instant::now();
        let window_size = Size::new(WINDOW_WIDTH, WINDOW_HEIGHT);
        let viewport_height = grid_viewport_height(window_size);
        let grid_width = grid_content_width(window_size);

        let scan = scan_library(&config.library);
        let (scan_elapsed_ms, scan_folders_seen, scan_skipped, scan_error, items) = match scan {
            Ok(ScanReport {
                items,
                elapsed_ms,
                folders_seen,
                skipped,
                ..
            }) => (elapsed_ms, folders_seen, skipped, None, items),
            Err(error) => (0.0, 0, 0, Some(error.to_string()), Vec::new()),
        };

        let grid_layout = GridLayout::packed(&items, grid_width);
        let mut spike = Self {
            config,
            process_started,
            scan_elapsed_ms,
            scan_folders_seen,
            scan_skipped,
            scan_error,
            items,
            grid_layout,
            window_size,
            scroll_y: 0.0,
            prefetch_direction: 1.0,
            viewport_height,
            thumbnails: HashMap::new(),
            pending: HashSet::new(),
            visible: HashSet::new(),
            allocation_window: HashSet::new(),
            benchmark_started: None,
            benchmark_finished: false,
            frame_clock_active: false,
            last_movement_at: None,
            last_frame: None,
            frame_intervals_ms: Vec::new(),
            scroll_log: Vec::new(),
            first_image_ms: None,
            scroll_events: 0,
            scroll_movement_px: 0.0,
            max_scroll_y: 0.0,
            min_visible_cards: None,
            max_visible_cards: 0,
            decode_started: 0,
            decode_completed: 0,
            decode_errors: 0,
            thumbnails_decoded: 0,
            decode_cancelled: 0,
            allocation_high_water: 0,
            visible_missing_samples: 0,
            visible_frames_with_missing: 0,
            visible_missing_total: 0,
            max_visible_missing: 0,
        };

        let load_initial = spike.reconcile_visible();
        (spike, load_initial)
    }

    fn title(&self) -> String {
        "Cove Native Grid Spike".to_string()
    }

    fn theme(&self) -> Theme {
        Theme::Dark
    }

    fn subscription(&self) -> Subscription<Message> {
        let resize = window::resize_events().map(|(_, size)| Message::WindowResized(size));
        let frames = if self.frame_clock_active && !self.benchmark_finished {
            iced::time::every(Duration::from_nanos(16_666_667)).map(|_| Message::Frame)
        } else {
            Subscription::none()
        };

        Subscription::batch([resize, frames])
    }

    fn update(&mut self, message: Message, now: Instant) -> Task<Message> {
        match message {
            Message::Scrolled(viewport) => {
                let next_y = viewport.absolute_offset().y;
                let movement = (next_y - self.scroll_y).abs();
                let direction = (next_y - self.scroll_y).signum();

                self.scroll_y = next_y;
                self.viewport_height = viewport.bounds().height;
                self.scroll_events += 1;
                self.scroll_movement_px += f64::from(movement);
                self.max_scroll_y = self.max_scroll_y.max(next_y);

                self.scroll_log.push(ScrollLogEntry {
                    system_time_ms: system_time_ms(),
                    top: next_y,
                });

                if movement > 0.5 {
                    self.last_movement_at = Some(now);
                    self.prefetch_direction = direction;
                    if self.config.benchmark_output.is_some() && self.config.frame_clock {
                        if !self.frame_clock_active {
                            self.last_frame = None;
                        }
                        self.frame_clock_active = true;
                    }
                }

                let just_started = self.config.benchmark_output.is_some()
                    && self.benchmark_started.is_none()
                    && movement > 0.5;
                if just_started {
                    self.benchmark_started = Some(now);
                    self.last_frame = None;
                }

                let reconcile = self.reconcile_visible();
                if just_started {
                    Task::batch([
                        reconcile,
                        benchmark_timeout(self.config.benchmark_duration_ms),
                    ])
                } else {
                    reconcile
                }
            }
            Message::WindowResized(size) => {
                if (size.width - self.window_size.width).abs() > 0.5
                    || (size.height - self.window_size.height).abs() > 0.5
                {
                    self.window_size = size;
                    self.viewport_height = grid_viewport_height(size);
                    self.grid_layout = GridLayout::packed(&self.items, grid_content_width(size));
                }

                self.reconcile_visible()
            }
            Message::ThumbnailDecoded(index, result) => {
                self.pending.remove(&index);

                match result {
                    Ok(handle) => {
                        self.thumbnails_decoded += 1;

                        if self.first_image_ms.is_none() {
                            self.first_image_ms = Some(
                                now.duration_since(self.process_started).as_secs_f64() * 1000.0,
                            );
                        }

                        if self.allocation_window.contains(&index) {
                            self.thumbnails.insert(index, handle);
                            self.decode_completed += 1;
                            self.allocation_high_water =
                                self.allocation_high_water.max(self.thumbnails.len());
                        } else {
                            self.decode_cancelled += 1;
                        }
                    }
                    Err(_error) => {
                        self.decode_errors += 1;
                    }
                }

                Task::none()
            }
            Message::Frame => {
                if self.benchmark_finished || self.benchmark_started.is_none() {
                    return Task::none();
                }

                self.sample_visible_completeness();

                if let Some(last) = self.last_frame.replace(now) {
                    self.frame_intervals_ms
                        .push(now.duration_since(last).as_secs_f64() * 1000.0);
                }

                if self
                    .last_movement_at
                    .is_some_and(|last| now.duration_since(last).as_millis() > 200)
                {
                    self.frame_clock_active = false;
                    self.last_frame = None;
                }

                Task::none()
            }
            Message::BenchmarkElapsed => {
                if self.benchmark_finished {
                    return Task::none();
                }

                let Some(started) = self.benchmark_started else {
                    return Task::none();
                };

                if now.duration_since(started).as_millis()
                    >= u128::from(self.config.benchmark_duration_ms)
                {
                    self.benchmark_finished = true;
                    self.frame_clock_active = false;
                    if let Err(error) = self.write_benchmark_report() {
                        eprintln!("failed to write benchmark report: {error}");
                    }

                    return iced::exit();
                }

                Task::none()
            }
        }
    }

    fn reconcile_visible(&mut self) -> Task<Message> {
        if self.items.is_empty() {
            return Task::none();
        }

        let desired: HashSet<usize> = self
            .grid_layout
            .visible_indices(
                self.scroll_y + directional_prefetch_offset(self.prefetch_direction),
                self.viewport_height,
                decode_overscan(),
            )
            .into_iter()
            .collect();

        self.min_visible_cards = Some(
            self.min_visible_cards
                .map_or(desired.len(), |current| current.min(desired.len())),
        );
        self.max_visible_cards = self.max_visible_cards.max(desired.len());
        self.visible = desired;
        self.allocation_window = self
            .grid_layout
            .visible_indices(
                self.scroll_y,
                self.viewport_height,
                ALLOCATION_CACHE_OVERSCAN_PX,
            )
            .into_iter()
            .collect();

        let allocation_window = &self.allocation_window;
        self.thumbnails
            .retain(|index, _allocation| allocation_window.contains(index));

        let mut tasks = Vec::new();
        for &index in &self.visible {
            if self.thumbnails.contains_key(&index) || self.pending.contains(&index) {
                continue;
            }

            let Some(item) = self.items.get(index) else {
                continue;
            };

            self.pending.insert(index);
            self.decode_started += 1;
            let path = item.thumbnail_path.clone();
            let target_width = thumbnail_target_width(self.grid_layout.column_width);
            tasks.push(Task::perform(
                decode_thumbnail(path, target_width),
                move |result| Message::ThumbnailDecoded(index, result),
            ));
        }

        Task::batch(tasks)
    }

    fn sample_visible_completeness(&mut self) {
        if self.config.benchmark_output.is_some() && self.benchmark_started.is_none() {
            return;
        }

        let visible_indices =
            self.grid_layout
                .visible_indices(self.scroll_y, self.viewport_height, 0.0);
        let missing = visible_indices
            .iter()
            .filter(|index| !self.thumbnails.contains_key(*index))
            .count();

        self.visible_missing_samples += 1;
        self.visible_missing_total += missing;
        self.max_visible_missing = self.max_visible_missing.max(missing);
        if missing > 0 {
            self.visible_frames_with_missing += 1;
        }
    }

    fn view(&self) -> Element<'_, Message> {
        if let Some(error) = &self.scan_error {
            return iced::widget::center(text(format!("Failed to scan Library: {error}"))).into();
        }

        let grid = NativeGrid::new(&self.items, &self.grid_layout, &self.thumbnails);
        let padded_grid = container(grid).padding(Padding {
            top: 0.0,
            right: 20.0,
            bottom: 0.0,
            left: 20.0,
        });

        let scroller = scrollable(padded_grid)
            .width(grid_viewport_width(self.window_size))
            .height(grid_viewport_height(self.window_size))
            .on_scroll(Message::Scrolled);

        container(scroller)
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: VERTICAL_SHELL_CHROME,
                right: 0.0,
                bottom: 0.0,
                left: 240.0,
            })
            .style(|_theme| container::Style {
                background: Some(Color::from_rgb(0.025, 0.025, 0.032).into()),
                ..container::Style::default()
            })
            .into()
    }

    fn write_benchmark_report(&self) -> anyhow::Result<()> {
        let Some(path) = &self.config.benchmark_output else {
            return Ok(());
        };

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let report = BenchmarkReport::from_spike(self);
        fs::write(path, serde_json::to_string_pretty(&report)?)?;
        Ok(())
    }
}

static DECODE_PERMITS: OnceLock<Semaphore> = OnceLock::new();

fn decode_permits() -> &'static Semaphore {
    DECODE_PERMITS.get_or_init(|| Semaphore::new(4))
}

fn decode_overscan() -> f32 {
    (PREFETCH_LEADING_PX + PREFETCH_TRAILING_PX) / 2.0
}

fn directional_prefetch_offset(direction: f32) -> f32 {
    direction * (PREFETCH_LEADING_PX - PREFETCH_TRAILING_PX) / 2.0
}

fn benchmark_timeout(duration_ms: u64) -> Task<Message> {
    let (sender, receiver) = tokio::sync::oneshot::channel::<()>();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(duration_ms));
        let _ = sender.send(());
    });

    Task::perform(receiver, |_| Message::BenchmarkElapsed)
}

fn thumbnail_target_width(column_width: f32) -> u32 {
    (column_width * THUMBNAIL_SCALE_FACTOR).ceil().max(1.0) as u32
}

fn scaled_height(source_width: u32, source_height: u32, target_width: u32) -> u32 {
    ((u64::from(source_height) * u64::from(target_width)) / u64::from(source_width.max(1))).max(1)
        as u32
}

fn decode_webp_scaled(path: &Path, target_width: u32) -> Result<(u32, u32, Vec<u8>), String> {
    webp_decode::decode_scaled_width_rgba(path, target_width)
}

fn decode_thumbnail_sync(path: PathBuf, target_width: u32) -> Result<Handle, String> {
    if path
        .extension()
        .is_some_and(|extension| extension == "webp")
        && let Ok((width, height, pixels)) = decode_webp_scaled(&path, target_width)
    {
        return Ok(Handle::from_rgba(width, height, pixels));
    }

    let decoded = ::image::ImageReader::open(&path)
        .map_err(|error| format!("open {}: {error}", path.display()))?
        .decode()
        .map_err(|error| format!("decode {}: {error}", path.display()))?;

    let source_width = decoded.width().max(1);
    let source_height = decoded.height().max(1);
    let target_height = scaled_height(source_width, source_height, target_width);
    let resized = if source_width > target_width {
        decoded.thumbnail(target_width, target_height)
    } else {
        decoded
    };
    let rgba = resized.into_rgba8();
    let width = rgba.width();
    let height = rgba.height();

    Ok(Handle::from_rgba(width, height, rgba.into_vec()))
}

async fn decode_thumbnail(path: PathBuf, target_width: u32) -> Result<Handle, String> {
    let _permit = decode_permits()
        .acquire()
        .await
        .map_err(|error| format!("decode permit: {error}"))?;

    tokio::task::spawn_blocking(move || decode_thumbnail_sync(path, target_width))
        .await
        .map_err(|error| format!("decode worker: {error}"))?
}

fn grid_viewport_width(window_size: Size) -> f32 {
    (window_size.width - HORIZONTAL_SHELL_CHROME).max(320.0)
}

fn grid_viewport_height(window_size: Size) -> f32 {
    (window_size.height - VERTICAL_SHELL_CHROME).max(320.0)
}

fn grid_content_width(window_size: Size) -> f32 {
    grid_viewport_width(window_size) - GRID_HORIZONTAL_PADDING
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScrollLogEntry {
    system_time_ms: u64,
    top: f32,
}

fn system_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkReport {
    schema_version: u32,
    implementation: &'static str,
    window: WindowReport,
    corpus: CorpusReport,
    layout: LayoutReport,
    scroll: ScrollReport,
    frames: FrameReport,
    images: ImageReport,
    scroll_log: Vec<ScrollLogEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowReport {
    width: f32,
    height: f32,
    grid_viewport_width: f32,
    grid_viewport_height: f32,
    grid_content_width: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CorpusReport {
    scan_ms: f64,
    folders_seen: usize,
    images_used: usize,
    skipped: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LayoutReport {
    columns: usize,
    column_width: f32,
    total_height: f32,
    chrome_height: f32,
    decode_overscan_px: f32,
    prefetch_leading_px: f32,
    prefetch_trailing_px: f32,
    allocation_cache_overscan_px: f32,
    thumbnail_scale_factor: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScrollReport {
    events: usize,
    movement_px: f64,
    end_top: f32,
    max_top: f32,
    maximum: f32,
    min_visible_cards: usize,
    max_visible_cards: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FrameReport {
    count: usize,
    mean_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    gaps_over32_ms: usize,
    gaps_over50_ms: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImageReport {
    first_image_ms: Option<f64>,
    decode_started: usize,
    decode_completed: usize,
    decode_errors: usize,
    thumbnails_decoded: usize,
    decode_cancelled: usize,
    thumbnail_cache_high_water: usize,
    thumbnails_at_end: usize,
    pending_at_end: usize,
    visible_missing_samples: usize,
    visible_frames_with_missing: usize,
    mean_visible_missing: f64,
    max_visible_missing: usize,
}

impl BenchmarkReport {
    fn from_spike(spike: &Spike) -> Self {
        let maximum = (spike.grid_layout.total_height - spike.viewport_height).max(0.0);
        let frame_stats = frame_stats(&spike.frame_intervals_ms);

        Self {
            schema_version: 1,
            implementation: "iced-0.14 read-only native waterfall grid spike",
            window: WindowReport {
                width: spike.window_size.width,
                height: spike.window_size.height,
                grid_viewport_width: grid_viewport_width(spike.window_size),
                grid_viewport_height: grid_viewport_height(spike.window_size),
                grid_content_width: grid_content_width(spike.window_size),
            },
            corpus: CorpusReport {
                scan_ms: spike.scan_elapsed_ms,
                folders_seen: spike.scan_folders_seen,
                images_used: spike.items.len(),
                skipped: spike.scan_skipped,
            },
            layout: LayoutReport {
                columns: spike.grid_layout.columns,
                column_width: spike.grid_layout.column_width,
                total_height: spike.grid_layout.total_height,
                chrome_height: layout::CHROME_HEIGHT,
                decode_overscan_px: decode_overscan(),
                prefetch_leading_px: PREFETCH_LEADING_PX,
                prefetch_trailing_px: PREFETCH_TRAILING_PX,
                allocation_cache_overscan_px: ALLOCATION_CACHE_OVERSCAN_PX,
                thumbnail_scale_factor: THUMBNAIL_SCALE_FACTOR,
            },
            scroll: ScrollReport {
                events: spike.scroll_events,
                movement_px: spike.scroll_movement_px,
                end_top: spike.scroll_y,
                max_top: spike.max_scroll_y,
                maximum,
                min_visible_cards: spike.min_visible_cards.unwrap_or(0),
                max_visible_cards: spike.max_visible_cards,
            },
            frames: frame_stats,
            scroll_log: spike.scroll_log.clone(),
            images: ImageReport {
                first_image_ms: spike.first_image_ms,
                decode_started: spike.decode_started,
                decode_completed: spike.decode_completed,
                decode_errors: spike.decode_errors,
                thumbnails_decoded: spike.thumbnails_decoded,
                decode_cancelled: spike.decode_cancelled,
                thumbnail_cache_high_water: spike.allocation_high_water,
                thumbnails_at_end: spike.thumbnails.len(),
                pending_at_end: spike.pending.len(),
                visible_missing_samples: spike.visible_missing_samples,
                visible_frames_with_missing: spike.visible_frames_with_missing,
                mean_visible_missing: if spike.visible_missing_samples == 0 {
                    0.0
                } else {
                    spike.visible_missing_total as f64 / spike.visible_missing_samples as f64
                },
                max_visible_missing: spike.max_visible_missing,
            },
        }
    }
}

fn frame_stats(intervals: &[f64]) -> FrameReport {
    let mut sorted = intervals.to_vec();
    sorted.sort_by(f64::total_cmp);

    let mean = if intervals.is_empty() {
        0.0
    } else {
        intervals.iter().sum::<f64>() / intervals.len() as f64
    };

    FrameReport {
        count: intervals.len(),
        mean_ms: mean,
        p50_ms: percentile(&sorted, 50.0),
        p95_ms: percentile(&sorted, 95.0),
        p99_ms: percentile(&sorted, 99.0),
        max_ms: sorted.last().copied().unwrap_or(0.0),
        gaps_over32_ms: intervals
            .iter()
            .filter(|interval| **interval > 32.0)
            .count(),
        gaps_over50_ms: intervals
            .iter()
            .filter(|interval| **interval > 50.0)
            .count(),
    }
}

fn percentile(sorted: &[f64], percentile: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }

    let rank = ((percentile / 100.0) * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

fn main() -> iced::Result {
    let config = Config::parse();
    let boot_config = config.clone();

    iced::application::timed(
        move || Spike::new(boot_config.clone()),
        Spike::update,
        Spike::subscription,
        Spike::view,
    )
    .title(Spike::title)
    .theme(Spike::theme)
    .window_size((WINDOW_WIDTH, WINDOW_HEIGHT))
    .run()
}
