mod layout;
mod native_grid;
mod scan;
mod webp_decode;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Parser;
use iced::keyboard::{self, key};
use iced::time::Instant;
use iced::widget::image::Handle;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::scrollable::Viewport;
use iced::widget::{column, container, row, scrollable, text};
use iced::window;
use iced::{Color, Element, Fill, Padding, Size, Subscription, Task, Theme};
use serde::Serialize;
use tokio::sync::Semaphore;

use crate::layout::{GridLayout, NavigationDirection, ScrollAnchor};
use crate::native_grid::{
    NativeGrid, NativeGridProbes, RenderedStateEntry, RenderedStateTracker, VisibleMissingLogEntry,
};
use crate::scan::{GridItem, ScanReport, scan_library};

const WINDOW_WIDTH: f32 = 1440.0;
const WINDOW_HEIGHT: f32 = 1000.0;
const HORIZONTAL_SHELL_CHROME: f32 = 682.0;
const VERTICAL_SHELL_CHROME: f32 = 98.0;
const GRID_HORIZONTAL_PADDING: f32 = 40.0;
const PREFETCH_LEADING_PX: f32 = 300.0;
const PREFETCH_TRAILING_PX: f32 = 60.0;
const ALLOCATION_CACHE_OVERSCAN_PX: f32 = 1_800.0;
const THUMBNAIL_CACHE_CAPACITY: usize = 384;
const THUMBNAIL_SCALE_FACTOR: f32 = 1.0;
const THUMBNAIL_WIDTH_QUANTUM: f32 = 16.0;
const GRID_SCROLLABLE_ID: &str = "grid-scrollable";
const DETAILS_PANEL_WIDTH: f32 = 360.0;
const DETAILS_PANEL_PADDING: f32 = 20.0;
const PREVIEW_TARGET_WIDTH: u32 = 320;
const DOUBLE_CLICK_WINDOW_MS: u128 = 500;
const BENCHMARK_WATCHDOG_GRACE_MS: u64 = 8_000;

#[derive(Clone, Debug, Parser)]
#[command(about = "Read-only native Rust media-grid spike for Cove")]
struct Config {
    /// Path to a synthetic Pond .pond Library directory
    #[arg(long)]
    library: PathBuf,

    /// Write benchmark telemetry to this JSON path and close after the measured scroll window
    #[arg(long)]
    benchmark_output: Option<PathBuf>,

    /// Benchmark duration after measurement is armed, in milliseconds
    #[arg(long, default_value_t = 15_000)]
    benchmark_duration_ms: u64,

    /// Arm benchmark measurement when this file appears
    #[arg(long)]
    benchmark_arm_file: Option<PathBuf>,

    /// Drive a 60 Hz repaint clock for conservative frame-timing measurements
    #[arg(long)]
    frame_clock: bool,

    /// Initial logical window width used before any harness-driven resize
    #[arg(long, default_value_t = WINDOW_WIDTH)]
    window_width: f32,

    /// Initial logical window height used before any harness-driven resize
    #[arg(long, default_value_t = WINDOW_HEIGHT)]
    window_height: f32,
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
    decode_scroll_y: f32,
    pending_anchor_scroll: Option<f32>,
    prefetch_direction: f32,
    viewport_height: f32,
    thumbnails: HashMap<usize, Handle>,
    thumbnail_generations: HashMap<usize, u64>,
    thumbnail_recency: HashMap<usize, u64>,
    thumbnail_clock: u64,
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
    prearm_scroll_events: usize,
    prearm_scroll_movement_px: f64,
    prearm_scroll_max_top: f32,
    prearm_scroll_end_top: f32,
    benchmark_reset_pending: bool,
    min_visible_cards: Option<usize>,
    max_visible_cards: usize,
    decode_started: usize,
    decode_completed: usize,
    decode_errors: usize,
    thumbnails_decoded: usize,
    decode_cancelled: usize,
    allocation_high_water: usize,
    thumbnail_evictions: usize,
    selected_index: Option<usize>,
    details_open: bool,
    interaction_log: Vec<InteractionLogEntry>,
    last_click: Option<(usize, Instant)>,
    decode_generation: u64,
    thumbnail_width: u32,
    preview_handle: Option<(usize, Handle)>,
    preview_pending: HashSet<usize>,
    selection_events: usize,
    keyboard_selection_events: usize,
    details_opened: usize,
    details_closed: usize,
    preview_decode_started: usize,
    preview_decode_completed: usize,
    preview_decode_errors: usize,
    preview_decode_cancelled: usize,
    resize_events: usize,
    relayouts: usize,
    thumbnail_decode_invalidations: usize,
    scroll_anchor_adjustments: usize,
    scroll_anchor_log: Vec<ResizeAnchorLogEntry>,
    redraw_draws: Arc<Mutex<Vec<Instant>>>,
    rendered_state: Arc<Mutex<RenderedStateTracker>>,
}

#[derive(Debug, Clone)]
enum Message {
    Scrolled(Viewport),
    WindowResized(Size),
    GridItemPressed(usize),
    CloseDetails,
    Keyboard(keyboard::Event),
    ThumbnailDecoded {
        generation: u64,
        index: usize,
        result: Result<Handle, String>,
    },
    PreviewDecoded(usize, Result<Handle, String>),
    Frame,
    BenchmarkArm,
    BenchmarkElapsed,
}

impl Spike {
    fn new(config: Config) -> (Self, Task<Message>) {
        let process_started = Instant::now();
        let window_size = Size::new(config.window_width, config.window_height);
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
        let initial_thumbnail_width = thumbnail_target_width(grid_layout.column_width);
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
            decode_scroll_y: 0.0,
            pending_anchor_scroll: None,
            prefetch_direction: 1.0,
            viewport_height,
            thumbnails: HashMap::new(),
            thumbnail_generations: HashMap::new(),
            thumbnail_recency: HashMap::new(),
            thumbnail_clock: 0,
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
            prearm_scroll_events: 0,
            prearm_scroll_movement_px: 0.0,
            prearm_scroll_max_top: 0.0,
            prearm_scroll_end_top: 0.0,
            benchmark_reset_pending: false,
            min_visible_cards: None,
            max_visible_cards: 0,
            decode_started: 0,
            decode_completed: 0,
            decode_errors: 0,
            thumbnails_decoded: 0,
            decode_cancelled: 0,
            allocation_high_water: 0,
            thumbnail_evictions: 0,
            selected_index: None,
            details_open: false,
            interaction_log: Vec::new(),
            last_click: None,
            decode_generation: 0,
            thumbnail_width: initial_thumbnail_width,
            preview_handle: None,
            preview_pending: HashSet::new(),
            selection_events: 0,
            keyboard_selection_events: 0,
            details_opened: 0,
            details_closed: 0,
            preview_decode_started: 0,
            preview_decode_completed: 0,
            preview_decode_errors: 0,
            preview_decode_cancelled: 0,
            resize_events: 0,
            relayouts: 0,
            thumbnail_decode_invalidations: 0,
            scroll_anchor_adjustments: 0,
            scroll_anchor_log: Vec::new(),
            redraw_draws: Arc::new(Mutex::new(Vec::new())),
            rendered_state: Arc::new(Mutex::new(RenderedStateTracker::new())),
        };

        let load_initial = spike.reconcile_visible();
        let watchdog_ms = spike.config.benchmark_duration_ms + BENCHMARK_WATCHDOG_GRACE_MS;
        if spike.config.benchmark_output.is_some() {
            let mut startup_tasks = vec![load_initial, benchmark_timeout(watchdog_ms)];
            if let Some(path) = spike.config.benchmark_arm_file.clone() {
                startup_tasks.push(benchmark_arm_file(path));
            }
            (spike, Task::batch(startup_tasks))
        } else {
            (spike, load_initial)
        }
    }

    fn title(&self) -> String {
        "Cove Native Grid Spike".to_string()
    }

    fn theme(&self) -> Theme {
        Theme::Dark
    }

    fn subscription(&self) -> Subscription<Message> {
        let resize = window::resize_events().map(|(_, size)| Message::WindowResized(size));
        let frame_clock = if self.frame_clock_active && !self.benchmark_finished {
            iced::time::every(Duration::from_nanos(16_666_667)).map(|_| Message::Frame)
        } else {
            Subscription::none()
        };
        let keyboard = keyboard::listen().map(Message::Keyboard);

        Subscription::batch([resize, frame_clock, keyboard])
    }

    fn update(&mut self, message: Message, now: Instant) -> Task<Message> {
        match message {
            Message::Scrolled(viewport) => {
                let next_y = viewport.absolute_offset().y;
                let movement = (next_y - self.scroll_y).abs();
                let direction = (next_y - self.scroll_y).signum();

                let anchor_movement = self
                    .pending_anchor_scroll
                    .is_some_and(|target| (next_y - target).abs() <= 1.0);
                if anchor_movement {
                    self.pending_anchor_scroll = None;
                }
                self.scroll_y = next_y;
                self.decode_scroll_y = next_y;
                self.viewport_height = viewport.bounds().height;
                let counted_movement = if anchor_movement { 0.0 } else { movement };

                if self.benchmark_reset_pending {
                    if next_y <= 0.5 {
                        self.benchmark_reset_pending = false;
                        self.max_scroll_y = 0.0;
                    }
                    return self.reconcile_visible();
                }

                if self.config.benchmark_output.is_some() && self.benchmark_started.is_none() {
                    self.prearm_scroll_events += 1;
                    self.prearm_scroll_movement_px += f64::from(movement);
                    self.prearm_scroll_max_top = self.prearm_scroll_max_top.max(next_y);
                    self.prearm_scroll_end_top = next_y;
                    return self.reconcile_visible();
                }

                self.scroll_events += 1;
                self.scroll_movement_px += f64::from(counted_movement);
                self.max_scroll_y = self.max_scroll_y.max(next_y);

                self.scroll_log.push(ScrollLogEntry {
                    system_time_ms: system_time_ms(),
                    top: next_y,
                });

                if counted_movement > 0.5 {
                    self.last_movement_at = Some(now);
                    self.prefetch_direction = direction;
                    if self.config.benchmark_output.is_some() && self.config.frame_clock {
                        if !self.frame_clock_active {
                            self.last_frame = None;
                        }
                        self.frame_clock_active = true;
                    }
                }

                self.reconcile_visible()
            }
            Message::WindowResized(size) => {
                self.resize_events += 1;
                self.interaction_log.push(InteractionLogEntry {
                    system_time_ms: system_time_ms_f64(),
                    action: "resize",
                    key: None,
                    index: None,
                });

                let relayout = if (size.width - self.window_size.width).abs() > 0.5
                    || (size.height - self.window_size.height).abs() > 0.5
                {
                    let anchor = self
                        .grid_layout
                        .center_scroll_anchor(self.scroll_y, self.viewport_height);
                    self.window_size = size;
                    self.viewport_height = grid_viewport_height(size);
                    self.relayout(anchor)
                } else {
                    Task::none()
                };

                Task::batch([relayout, self.reconcile_visible()])
            }
            Message::GridItemPressed(index) => {
                if index >= self.items.len() {
                    return Task::none();
                }

                self.selection_events += 1;
                self.selected_index = Some(index);
                self.interaction_log.push(InteractionLogEntry {
                    system_time_ms: system_time_ms_f64(),
                    action: "click",
                    key: None,
                    index: Some(index),
                });
                let is_double_click = self.last_click.is_some_and(|(last_index, at)| {
                    last_index == index
                        && now.duration_since(at).as_millis() <= DOUBLE_CLICK_WINDOW_MS
                });
                self.last_click = Some((index, now));

                let mut tasks = Vec::new();
                if self.details_open {
                    tasks.push(self.ensure_preview());
                }
                if is_double_click {
                    tasks.push(self.open_details());
                }

                Task::batch(tasks)
            }
            Message::CloseDetails => self.close_details(),
            Message::Keyboard(event) => {
                if let keyboard::Event::KeyPressed { key, .. } = event {
                    if matches!(key.as_ref(), keyboard::Key::Named(key::Named::Insert)) {
                        return self.arm_benchmark(now);
                    }
                    if let Some(key_name) = interaction_key_name(key.as_ref()) {
                        self.interaction_log.push(InteractionLogEntry {
                            system_time_ms: system_time_ms_f64(),
                            action: "key",
                            key: Some(key_name),
                            index: self.selected_index,
                        });
                    }
                    self.handle_key(key.as_ref())
                } else {
                    Task::none()
                }
            }
            Message::ThumbnailDecoded {
                generation,
                index,
                result,
            } => {
                if generation != self.decode_generation {
                    self.decode_cancelled += 1;
                    return Task::none();
                }

                self.pending.remove(&index);

                match result {
                    Ok(handle) => {
                        self.thumbnails_decoded += 1;

                        if self.first_image_ms.is_none() {
                            self.first_image_ms = Some(
                                now.duration_since(self.process_started).as_secs_f64() * 1000.0,
                            );
                        }

                        self.thumbnails.insert(index, handle);
                        self.thumbnail_generations
                            .insert(index, self.decode_generation);
                        self.touch_thumbnail(index);
                        self.enforce_thumbnail_cache_limit();
                        self.decode_completed += 1;
                        self.allocation_high_water =
                            self.allocation_high_water.max(self.thumbnails.len());
                    }
                    Err(_error) => {
                        self.decode_errors += 1;
                    }
                }

                Task::none()
            }
            Message::PreviewDecoded(index, result) => {
                self.preview_pending.remove(&index);
                let is_current = self.details_open && self.selected_index == Some(index);

                if !is_current {
                    self.preview_decode_cancelled += 1;
                    return Task::none();
                }

                match result {
                    Ok(handle) => {
                        self.preview_handle = Some((index, handle));
                        self.preview_decode_completed += 1;
                    }
                    Err(_error) => {
                        self.preview_decode_errors += 1;
                    }
                }

                Task::none()
            }
            Message::Frame => {
                if self.benchmark_finished || self.benchmark_started.is_none() {
                    return Task::none();
                }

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
            Message::BenchmarkArm => self.arm_benchmark(now),
            Message::BenchmarkElapsed => {
                if self.benchmark_finished {
                    return Task::none();
                }

                if let Some(started) = self.benchmark_started {
                    if now.duration_since(started).as_millis()
                        >= u128::from(self.config.benchmark_duration_ms)
                    {
                        return self.finish_benchmark();
                    }
                } else if self.config.benchmark_output.is_some()
                    && now.duration_since(self.process_started).as_millis()
                        >= u128::from(
                            self.config.benchmark_duration_ms + BENCHMARK_WATCHDOG_GRACE_MS,
                        )
                {
                    return self.finish_benchmark();
                }

                Task::none()
            }
        }
    }

    fn arm_benchmark(&mut self, now: Instant) -> Task<Message> {
        if self.config.benchmark_output.is_none() || self.benchmark_started.is_some() {
            return Task::none();
        }

        self.benchmark_started = Some(now);
        self.last_frame = None;
        self.last_movement_at = None;
        self.frame_clock_active = false;
        self.frame_intervals_ms.clear();
        if let Ok(mut redraw_draws) = self.redraw_draws.lock() {
            redraw_draws.clear();
        }

        self.scroll_events = 0;
        self.scroll_movement_px = 0.0;
        self.max_scroll_y = 0.0;
        self.scroll_log.clear();
        self.pending_anchor_scroll = None;
        self.resize_events = 0;
        self.relayouts = 0;
        self.thumbnail_decode_invalidations = 0;
        self.scroll_anchor_adjustments = 0;
        self.scroll_anchor_log.clear();

        let reset_scroll = if self.scroll_y > 0.5 {
            self.benchmark_reset_pending = true;
            operation::scroll_to(
                GRID_SCROLLABLE_ID,
                AbsoluteOffset {
                    x: None,
                    y: Some(0.0),
                },
            )
        } else {
            Task::none()
        };

        Task::batch([
            reset_scroll,
            benchmark_timeout(self.config.benchmark_duration_ms),
        ])
    }

    fn relayout(&mut self, anchor: Option<ScrollAnchor>) -> Task<Message> {
        let previous_columns = self.grid_layout.columns;
        let previous_width = self.grid_layout.width;
        let next_layout = GridLayout::packed(&self.items, grid_content_width(self.window_size));
        let next_thumbnail_width = thumbnail_target_width(next_layout.column_width);

        if next_thumbnail_width != self.thumbnail_width {
            self.decode_generation += 1;
            self.thumbnail_decode_invalidations += 1;
            self.pending.clear();
            self.thumbnail_width = next_thumbnail_width;
        }

        self.grid_layout = next_layout;
        self.relayouts += 1;

        let Some(anchor) = anchor else {
            return Task::none();
        };
        let target = self
            .grid_layout
            .scroll_top_preserving_center_anchor(anchor, self.viewport_height);
        if (target - self.scroll_y).abs() <= 0.5 {
            return Task::none();
        }

        self.scroll_anchor_adjustments += 1;
        self.scroll_anchor_log.push(ResizeAnchorLogEntry {
            system_time_ms: system_time_ms_f64(),
            index: anchor.index,
            center_offset: anchor.center_offset,
            previous_scroll_y: self.scroll_y,
            target_scroll_y: target,
            previous_columns,
            columns: self.grid_layout.columns,
            previous_width,
            width: self.grid_layout.width,
        });
        self.pending_anchor_scroll = Some(target);
        self.decode_scroll_y = target;

        operation::scroll_to(
            GRID_SCROLLABLE_ID,
            AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    fn handle_key(&mut self, key: keyboard::Key<&str>) -> Task<Message> {
        match key {
            keyboard::Key::Named(key::Named::ArrowLeft) => {
                self.move_selection(NavigationDirection::Left)
            }
            keyboard::Key::Named(key::Named::ArrowRight) => {
                self.move_selection(NavigationDirection::Right)
            }
            keyboard::Key::Named(key::Named::ArrowUp) => {
                self.move_selection(NavigationDirection::Up)
            }
            keyboard::Key::Named(key::Named::ArrowDown) => {
                self.move_selection(NavigationDirection::Down)
            }
            keyboard::Key::Named(key::Named::Home) => self.select_index(0, true),
            keyboard::Key::Named(key::Named::End) => {
                self.select_index(self.items.len().saturating_sub(1), true)
            }
            keyboard::Key::Named(key::Named::Enter) => self.open_details(),
            keyboard::Key::Named(key::Named::Escape) => self.close_details(),
            _ => Task::none(),
        }
    }

    fn move_selection(&mut self, direction: NavigationDirection) -> Task<Message> {
        if self.items.is_empty() {
            return Task::none();
        }

        let next = match self.selected_index {
            Some(current) => self
                .grid_layout
                .nearest_index(current, direction)
                .unwrap_or(current),
            None => 0,
        };

        self.select_index(next, true)
    }

    fn select_index(&mut self, index: usize, keyboard_initiated: bool) -> Task<Message> {
        if self.items.is_empty() {
            return Task::none();
        }

        let index = index.min(self.items.len() - 1);
        self.selected_index = Some(index);
        if keyboard_initiated {
            self.keyboard_selection_events += 1;
        }

        let mut tasks = vec![self.ensure_selected_visible()];
        if self.details_open {
            tasks.push(self.ensure_preview());
        }

        Task::batch(tasks)
    }

    fn ensure_selected_visible(&self) -> Task<Message> {
        let Some(index) = self.selected_index else {
            return Task::none();
        };
        let Some(placement) = self.grid_layout.placements.get(index) else {
            return Task::none();
        };

        let margin = 8.0;
        let viewport_top = self.scroll_y;
        let viewport_bottom = self.scroll_y + self.viewport_height;
        let card_top = placement.y;
        let card_bottom = placement.y + placement.height;
        let target = if card_top < viewport_top + margin {
            Some((card_top - margin).max(0.0))
        } else if card_bottom > viewport_bottom - margin {
            Some((card_bottom - self.viewport_height + margin).max(0.0))
        } else {
            None
        };

        target.map_or(Task::none(), |y| {
            operation::scroll_to(
                GRID_SCROLLABLE_ID,
                AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            )
        })
    }

    fn open_details(&mut self) -> Task<Message> {
        if self.selected_index.is_none() {
            return Task::none();
        }

        if !self.details_open {
            self.details_open = true;
            self.details_opened += 1;
        }

        self.ensure_preview()
    }

    fn close_details(&mut self) -> Task<Message> {
        if self.details_open {
            self.details_open = false;
            self.details_closed += 1;
        }
        self.preview_handle = None;

        Task::none()
    }

    fn ensure_preview(&mut self) -> Task<Message> {
        if !self.details_open {
            return Task::none();
        }

        let Some(index) = self.selected_index else {
            return Task::none();
        };
        let Some(item) = self.items.get(index) else {
            return Task::none();
        };

        if self
            .preview_handle
            .as_ref()
            .is_some_and(|(handle_index, _)| *handle_index == index)
            || self.preview_pending.contains(&index)
        {
            return Task::none();
        }

        self.preview_pending.insert(index);
        self.preview_decode_started += 1;
        Task::perform(
            decode_thumbnail(item.thumbnail_path.clone(), PREVIEW_TARGET_WIDTH),
            move |result| Message::PreviewDecoded(index, result),
        )
    }

    fn touch_thumbnail(&mut self, index: usize) {
        self.thumbnail_clock += 1;
        self.thumbnail_recency.insert(index, self.thumbnail_clock);
    }

    fn enforce_thumbnail_cache_limit(&mut self) {
        if self.thumbnails.len() <= THUMBNAIL_CACHE_CAPACITY {
            return;
        }

        let excess = self.thumbnails.len() - THUMBNAIL_CACHE_CAPACITY;
        let entries = self
            .thumbnails
            .keys()
            .map(|index| {
                (
                    *index,
                    self.thumbnail_recency.get(index).copied().unwrap_or(0),
                )
            })
            .collect::<Vec<_>>();

        for index in thumbnail_eviction_candidates(&entries, &self.allocation_window, excess) {
            self.thumbnails.remove(&index);
            self.thumbnail_generations.remove(&index);
            self.thumbnail_recency.remove(&index);
            self.thumbnail_evictions += 1;
        }
    }

    fn reconcile_visible(&mut self) -> Task<Message> {
        if self.items.is_empty() {
            return Task::none();
        }

        let desired: HashSet<usize> = self
            .grid_layout
            .visible_indices(
                self.decode_scroll_y + directional_prefetch_offset(self.prefetch_direction),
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
                self.decode_scroll_y,
                self.viewport_height,
                ALLOCATION_CACHE_OVERSCAN_PX,
            )
            .into_iter()
            .collect();

        let cached_visible = self
            .visible
            .iter()
            .copied()
            .filter(|index| self.thumbnails.contains_key(index))
            .collect::<Vec<_>>();
        for index in cached_visible {
            self.touch_thumbnail(index);
        }
        self.enforce_thumbnail_cache_limit();

        let mut tasks = Vec::new();
        for &index in &self.visible {
            let has_current_thumbnail = self
                .thumbnail_generations
                .get(&index)
                .is_some_and(|generation| *generation == self.decode_generation);
            if has_current_thumbnail || self.pending.contains(&index) {
                continue;
            }

            let Some(item) = self.items.get(index) else {
                continue;
            };

            self.pending.insert(index);
            self.decode_started += 1;
            let path = item.thumbnail_path.clone();
            let target_width = self.thumbnail_width;
            let generation = self.decode_generation;
            tasks.push(Task::perform(
                decode_thumbnail(path, target_width),
                move |result| Message::ThumbnailDecoded {
                    generation,
                    index,
                    result,
                },
            ));
        }

        Task::batch(tasks)
    }

    fn finish_benchmark(&mut self) -> Task<Message> {
        if self.benchmark_finished {
            return Task::none();
        }

        self.benchmark_finished = true;
        self.frame_clock_active = false;
        if let Err(error) = self.write_benchmark_report() {
            eprintln!("failed to write benchmark report: {error}");
        }

        iced::exit()
    }

    fn view(&self) -> Element<'_, Message> {
        if let Some(error) = &self.scan_error {
            return iced::widget::center(text(format!("Failed to scan Library: {error}"))).into();
        }

        let grid = NativeGrid::new(
            &self.items,
            &self.grid_layout,
            &self.thumbnails,
            self.selected_index,
            self.details_open,
            NativeGridProbes {
                redraw_draws: Arc::clone(&self.redraw_draws),
                rendered_state: Arc::clone(&self.rendered_state),
                benchmark_active: self.benchmark_started.is_some() && !self.benchmark_finished,
                decode_generation: self.decode_generation,
                pending: self.pending.len(),
            },
        );
        let padded_grid = container(grid).padding(Padding {
            top: 0.0,
            right: 20.0,
            bottom: 0.0,
            left: 20.0,
        });

        let scroller = scrollable(padded_grid)
            .id(GRID_SCROLLABLE_ID)
            .width(grid_viewport_width(self.window_size))
            .height(grid_viewport_height(self.window_size))
            .on_scroll(Message::Scrolled);

        let content = if self.details_open {
            row![scroller, self.details_view()]
        } else {
            row![scroller]
        };

        container(content)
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

    fn details_view(&self) -> Element<'_, Message> {
        let Some(index) = self.selected_index else {
            return container(text("No Save selected"))
                .width(DETAILS_PANEL_WIDTH)
                .height(Fill)
                .padding(DETAILS_PANEL_PADDING)
                .into();
        };
        let Some(item) = self.items.get(index) else {
            return container(text("No Save selected"))
                .width(DETAILS_PANEL_WIDTH)
                .height(Fill)
                .padding(DETAILS_PANEL_PADDING)
                .into();
        };

        let preview_width = DETAILS_PANEL_WIDTH - DETAILS_PANEL_PADDING * 2.0;
        let aspect = if item.width > 0 {
            item.height as f32 / item.width as f32
        } else {
            1.0
        };
        let preview_height = (preview_width * aspect).clamp(120.0, 520.0);
        let preview: Element<'_, Message> = if self
            .preview_handle
            .as_ref()
            .is_some_and(|(handle_index, _)| *handle_index == index)
        {
            let (_, handle) = self.preview_handle.as_ref().expect("preview handle");
            iced::widget::image(handle.clone())
                .width(preview_width)
                .height(preview_height)
                .into()
        } else {
            container(text("Loading preview"))
                .width(preview_width)
                .height(preview_height)
                .padding(12.0)
                .style(|_theme| container::Style {
                    background: Some(Color::from_rgb(0.075, 0.075, 0.085).into()),
                    ..container::Style::default()
                })
                .into()
        };

        let close = iced::widget::button(text("Close")).on_press(Message::CloseDetails);
        let content = column![
            text("Details").size(18),
            close,
            preview,
            text(item.title.clone()).size(15),
            text(format!("Saved {}", item.date_label)).size(12),
            text(format!("{} × {} px", item.width, item.height)).size(12),
            text(format!("{} bytes thumbnail", item.thumbnail_size)).size(12),
            text("Enter opens · Escape closes · arrows navigate").size(11),
        ]
        .spacing(10)
        .padding(DETAILS_PANEL_PADDING);

        container(content)
            .width(DETAILS_PANEL_WIDTH)
            .height(Fill)
            .style(|_theme| container::Style {
                background: Some(Color::from_rgb(0.04, 0.04, 0.048).into()),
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

fn benchmark_arm_file(path: PathBuf) -> Task<Message> {
    let (sender, receiver) = tokio::sync::oneshot::channel::<()>();
    thread::spawn(move || {
        for _ in 0..3_000 {
            if path.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = sender.send(());
    });

    Task::perform(receiver, |_| Message::BenchmarkArm)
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
    ((column_width * THUMBNAIL_SCALE_FACTOR / THUMBNAIL_WIDTH_QUANTUM)
        .ceil()
        .max(1.0)
        * THUMBNAIL_WIDTH_QUANTUM) as u32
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

fn thumbnail_eviction_candidates(
    entries: &[(usize, u64)],
    protected: &HashSet<usize>,
    excess: usize,
) -> Vec<usize> {
    let mut candidates = entries
        .iter()
        .copied()
        .filter(|(index, _)| !protected.contains(index))
        .collect::<Vec<_>>();
    candidates.sort_unstable_by_key(|(index, recency)| (*recency, *index));
    candidates
        .into_iter()
        .take(excess)
        .map(|(index, _)| index)
        .collect()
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

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResizeAnchorLogEntry {
    system_time_ms: f64,
    index: usize,
    center_offset: f32,
    previous_scroll_y: f32,
    target_scroll_y: f32,
    previous_columns: usize,
    columns: usize,
    previous_width: f32,
    width: f32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InteractionLogEntry {
    system_time_ms: f64,
    action: &'static str,
    key: Option<&'static str>,
    index: Option<usize>,
}

fn system_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn system_time_ms_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkReport {
    schema_version: u32,
    implementation: &'static str,
    benchmark_armed: bool,
    window: WindowReport,
    corpus: CorpusReport,
    layout: LayoutReport,
    scroll: ScrollReport,
    frames: FrameReport,
    redraws: FrameReport,
    images: ImageReport,
    interaction: InteractionReport,
    resize: ResizeReport,
    preview: PreviewReport,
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
    thumbnail_cache_capacity: usize,
    thumbnail_scale_factor: f32,
    thumbnail_width_quantum_px: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScrollReport {
    events: usize,
    movement_px: f64,
    end_top: f32,
    max_top: f32,
    prearm_events: usize,
    prearm_movement_px: f64,
    prearm_end_top: f32,
    prearm_max_top: f32,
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
struct InteractionReport {
    selection_events: usize,
    keyboard_selection_events: usize,
    details_opened: usize,
    details_closed: usize,
    selected_index_at_end: Option<usize>,
    details_open_at_end: bool,
    log: Vec<InteractionLogEntry>,
    rendered_log: Vec<RenderedStateEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResizeReport {
    events: usize,
    relayouts: usize,
    thumbnail_decode_invalidations: usize,
    scroll_anchor_adjustments: usize,
    scroll_anchor_log: Vec<ResizeAnchorLogEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewReport {
    decode_started: usize,
    decode_completed: usize,
    decode_errors: usize,
    decode_cancelled: usize,
    ready_at_end: bool,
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
    thumbnail_cache_evictions: usize,
    thumbnails_at_end: usize,
    pending_at_end: usize,
    visible_missing_samples: usize,
    visible_frames_with_missing: usize,
    mean_visible_missing: f64,
    max_visible_missing: usize,
    visible_missing_log: Vec<VisibleMissingLogEntry>,
}

impl BenchmarkReport {
    fn from_spike(spike: &Spike) -> Self {
        let maximum = (spike.grid_layout.total_height - spike.viewport_height).max(0.0);
        let frame_clock_stats = frame_stats(&spike.frame_intervals_ms);
        let redraw_stats = frame_stats(&redraw_intervals(spike));
        let (rendered_log, completeness) = spike
            .rendered_state
            .lock()
            .map(|tracker| (tracker.log.clone(), tracker.completeness.clone()))
            .unwrap_or_default();

        Self {
            schema_version: 4,
            implementation: "iced-0.14 interactive native waterfall grid slice",
            benchmark_armed: spike.benchmark_started.is_some(),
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
                thumbnail_cache_capacity: THUMBNAIL_CACHE_CAPACITY,
                thumbnail_scale_factor: THUMBNAIL_SCALE_FACTOR,
                thumbnail_width_quantum_px: THUMBNAIL_WIDTH_QUANTUM,
            },
            scroll: ScrollReport {
                events: spike.scroll_events,
                movement_px: spike.scroll_movement_px,
                end_top: spike.scroll_y,
                max_top: spike.max_scroll_y,
                prearm_events: spike.prearm_scroll_events,
                prearm_movement_px: spike.prearm_scroll_movement_px,
                prearm_end_top: spike.prearm_scroll_end_top,
                prearm_max_top: spike.prearm_scroll_max_top,
                maximum,
                min_visible_cards: spike.min_visible_cards.unwrap_or(0),
                max_visible_cards: spike.max_visible_cards,
            },
            frames: frame_clock_stats,
            redraws: redraw_stats,
            scroll_log: spike.scroll_log.clone(),
            images: ImageReport {
                first_image_ms: spike.first_image_ms,
                decode_started: spike.decode_started,
                decode_completed: spike.decode_completed,
                decode_errors: spike.decode_errors,
                thumbnails_decoded: spike.thumbnails_decoded,
                decode_cancelled: spike.decode_cancelled,
                thumbnail_cache_high_water: spike.allocation_high_water,
                thumbnail_cache_evictions: spike.thumbnail_evictions,
                thumbnails_at_end: spike.thumbnails.len(),
                pending_at_end: spike.pending.len(),
                visible_missing_samples: completeness.samples,
                visible_frames_with_missing: completeness.frames_with_missing,
                mean_visible_missing: if completeness.samples == 0 {
                    0.0
                } else {
                    completeness.missing_total as f64 / completeness.samples as f64
                },
                max_visible_missing: completeness.max_missing,
                visible_missing_log: completeness.missing_log.clone(),
            },
            interaction: InteractionReport {
                selection_events: spike.selection_events,
                keyboard_selection_events: spike.keyboard_selection_events,
                details_opened: spike.details_opened,
                details_closed: spike.details_closed,
                selected_index_at_end: spike.selected_index,
                details_open_at_end: spike.details_open,
                log: spike.interaction_log.clone(),
                rendered_log,
            },
            resize: ResizeReport {
                events: spike.resize_events,
                relayouts: spike.relayouts,
                thumbnail_decode_invalidations: spike.thumbnail_decode_invalidations,
                scroll_anchor_adjustments: spike.scroll_anchor_adjustments,
                scroll_anchor_log: spike.scroll_anchor_log.clone(),
            },
            preview: PreviewReport {
                decode_started: spike.preview_decode_started,
                decode_completed: spike.preview_decode_completed,
                decode_errors: spike.preview_decode_errors,
                decode_cancelled: spike.preview_decode_cancelled,
                ready_at_end: spike.preview_handle.is_some(),
            },
        }
    }
}

fn interaction_key_name(key: keyboard::Key<&str>) -> Option<&'static str> {
    match key {
        keyboard::Key::Named(key::Named::ArrowLeft) => Some("Left"),
        keyboard::Key::Named(key::Named::ArrowRight) => Some("Right"),
        keyboard::Key::Named(key::Named::ArrowUp) => Some("Up"),
        keyboard::Key::Named(key::Named::ArrowDown) => Some("Down"),
        keyboard::Key::Named(key::Named::Enter) => Some("Return"),
        keyboard::Key::Named(key::Named::Escape) => Some("Escape"),
        keyboard::Key::Named(key::Named::Home) => Some("Home"),
        keyboard::Key::Named(key::Named::End) => Some("End"),
        _ => None,
    }
}

fn redraw_intervals(spike: &Spike) -> Vec<f64> {
    let Ok(redraw_draws) = spike.redraw_draws.lock() else {
        return Vec::new();
    };

    redraw_draws
        .windows(2)
        .map(|pair| pair[1].duration_since(pair[0]).as_secs_f64() * 1000.0)
        .collect()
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
    let initial_window_size = (config.window_width, config.window_height);

    iced::application::timed(
        move || Spike::new(boot_config.clone()),
        Spike::update,
        Spike::subscription,
        Spike::view,
    )
    .title(Spike::title)
    .theme(Spike::theme)
    .window_size(initial_window_size)
    .run()
}

#[cfg(test)]
mod cache_tests {
    use std::collections::HashSet;

    use super::thumbnail_eviction_candidates;

    #[test]
    fn eviction_prefers_the_oldest_unprotected_thumbnails() {
        let protected = HashSet::from([1]);
        let entries = vec![(1, 0), (2, 3), (3, 1), (4, 2)];

        assert_eq!(
            thumbnail_eviction_candidates(&entries, &protected, 2),
            vec![3, 4]
        );
    }

    #[test]
    fn eviction_keeps_protected_entries_even_when_they_are_oldest() {
        let protected = HashSet::from([1, 2]);
        let entries = vec![(1, 0), (2, 1), (3, 2)];

        assert_eq!(
            thumbnail_eviction_candidates(&entries, &protected, 2),
            vec![3]
        );
    }
}
