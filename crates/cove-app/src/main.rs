use cove_domain::SaveSummary;
use cove_store::{LibrarySnapshot, scan_library};
use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, Focusable, Render, SharedString, Task,
    TitlebarOptions, Window, WindowBounds, WindowOptions,
    component::{
        ActiveTheme, IndexPath, StyledExt,
        list::{List, ListDelegate, ListItem, ListState},
    },
    div, point,
    prelude::*,
    px, size,
};
use std::{env, path::PathBuf};

struct LoadedLibrary {
    saves: Vec<SaveSummary>,
    folders: usize,
    warnings: usize,
    source: String,
    scan_ms: Option<f64>,
}

fn load_library() -> LoadedLibrary {
    if let Ok(path) = env::var("COVE_LIBRARY") {
        let path = PathBuf::from(path);
        match scan_library(&path) {
            Ok(snapshot) => return loaded_snapshot(snapshot),
            Err(error) => {
                return LoadedLibrary {
                    saves: Vec::new(),
                    folders: 0,
                    warnings: 1,
                    source: format!("Could not open {}: {error}", path.display()),
                    scan_ms: None,
                };
            }
        }
    }

    let saves = (0..1_000)
        .map(|index| SaveSummary::from(cove_harness::synthetic_info(index)))
        .collect();
    LoadedLibrary {
        saves,
        folders: 2,
        warnings: 0,
        source: "Synthetic in-memory Library".to_string(),
        scan_ms: None,
    }
}

fn loaded_snapshot(snapshot: LibrarySnapshot) -> LoadedLibrary {
    let scan_ms = snapshot.scan_duration.as_secs_f64() * 1000.0;
    LoadedLibrary {
        source: format!("{} (read-only)", snapshot.root.display()),
        saves: snapshot.saves,
        folders: snapshot.folders.len(),
        warnings: snapshot.warnings.len(),
        scan_ms: Some(scan_ms),
    }
}

fn visible_indices(saves: &[SaveSummary], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    saves
        .iter()
        .enumerate()
        .filter(|(_, save)| query.is_empty() || save.search_text().contains(query.as_str()))
        .map(|(index, _)| index)
        .collect()
}

fn live_saves(saves: &[SaveSummary]) -> Vec<SaveSummary> {
    saves
        .iter()
        .filter(|save| !save.is_deleted())
        .cloned()
        .collect()
}

const GRID_COLUMNS: usize = 4;
const CARD_HEIGHT: f32 = 176.;

struct SavesDelegate {
    all_saves: Vec<SaveSummary>,
    visible: Vec<usize>,
    selected: Option<IndexPath>,
}

impl SavesDelegate {
    fn new(saves: Vec<SaveSummary>) -> Self {
        let visible = (0..saves.len()).collect();
        Self {
            all_saves: saves,
            visible,
            selected: None,
        }
    }

    fn visible_count(&self) -> usize {
        self.visible.len()
    }
}

impl ListDelegate for SavesDelegate {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.visible_count().div_ceil(GRID_COLUMNS)
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        if ix.row >= self.visible_count().div_ceil(GRID_COLUMNS) {
            return None;
        }

        let foreground = cx.theme().foreground;
        let muted_foreground = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let background = cx.theme().background;
        let radius = cx.theme().radius_lg;
        let palette = [cx.theme().info, cx.theme().success, cx.theme().warning];

        let cards = (0..GRID_COLUMNS)
            .map(|column| {
                let visible_index = ix.row * GRID_COLUMNS + column;
                let Some(save_index) = self.visible.get(visible_index).copied() else {
                    return div().flex_1().h(px(CARD_HEIGHT)).into_any_element();
                };
                let Some(save) = self.all_saves.get(save_index) else {
                    return div().flex_1().h(px(CARD_HEIGHT)).into_any_element();
                };

                let title = save.title.clone();
                let initial = title
                    .chars()
                    .next()
                    .unwrap_or('S')
                    .to_uppercase()
                    .collect::<String>();
                let media = save
                    .media_type
                    .clone()
                    .unwrap_or_else(|| "save".to_string());
                let files = if save.file_count == 1 {
                    "1 file".to_string()
                } else {
                    format!("{} files", save.file_count)
                };
                let meta = format!(
                    "{} · {media} · {files} · {}",
                    save.source,
                    format_bytes(save.byte_size)
                );
                let color_index = save
                    .id
                    .bytes()
                    .fold(0usize, |total, byte| total + byte as usize)
                    % palette.len();
                let color = palette[color_index];

                div()
                    .flex_1()
                    .h(px(CARD_HEIGHT))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(background)
                    .child(
                        div()
                            .h(px(92.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(color.opacity(0.16))
                            .child(
                                div()
                                    .text_xl()
                                    .font_semibold()
                                    .text_color(color)
                                    .child(initial),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .overflow_hidden()
                            .p_3()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(foreground)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_foreground)
                                    .truncate()
                                    .child(meta),
                            ),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        let first = ix.row * GRID_COLUMNS + 1;
        let last = ((ix.row + 1) * GRID_COLUMNS).min(self.visible_count());
        Some(
            ListItem::new(("save-row", ix.row))
                .accessibility_label(format!(
                    "Saves {first} through {last} of {}",
                    self.visible_count()
                ))
                .child(div().w_full().flex().gap_3().children(cards)),
        )
    }

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.visible = visible_indices(&self.all_saves, query);
        self.selected = None;
        cx.notify();
        Task::ready(())
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
}

struct CoveWindow {
    list: Entity<ListState<SavesDelegate>>,
    live: usize,
    inbox: usize,
    trash: usize,
    folders: usize,
    warnings: usize,
    source: String,
    scan_ms: Option<f64>,
}

impl CoveWindow {
    fn sidebar_row(label: &'static str, count: usize, cx: &App) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .py_2()
            .rounded(cx.theme().radius)
            .child(div().text_sm().child(label))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(count.to_string()),
            )
    }
}

impl Render for CoveWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scan = self
            .scan_ms
            .map(|ms| format!("Scanned in {ms:.1} ms"))
            .unwrap_or_else(|| "No filesystem scan".to_string());
        let status = format!("{} Saves · {} folders · {scan}", self.live, self.folders);
        let warnings = if self.warnings == 0 {
            "No compatibility warnings".to_string()
        } else {
            format!("{} compatibility warnings", self.warnings)
        };

        div()
            .size_full()
            .flex()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .w(px(248.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_4()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_lg().font_semibold().child("Cove"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Experimental native architecture"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Self::sidebar_row("Library", self.live, cx))
                            .child(Self::sidebar_row("Inbox", self.inbox, cx))
                            .child(Self::sidebar_row("Trash", self.trash, cx)),
                    )
                    .child(
                        div()
                            .mt_auto()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Read-only slice"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(warnings),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_5()
                            .py_4()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(div().text_xl().font_semibold().child("Library"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(status),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(self.source.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .p_2()
                            .child(List::new(&self.list).search_placeholder("Search…")),
                    ),
            )
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1_024 {
        format!("{:.1} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{bytes} B")
    }
}

fn main() {
    let loaded = load_library();
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::sync_system_appearance(None, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(120.), px(80.)),
                size: size(px(1120.), px(720.)),
            })),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from("Cove")),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let all_saves = loaded.saves.clone();
                let saves = live_saves(&all_saves);
                let live = saves.len();
                let inbox = saves
                    .iter()
                    .filter(|save| {
                        !save.is_deleted()
                            && matches!(
                                save.inbox_state,
                                Some(
                                    cove_domain::InboxState::Review
                                        | cove_domain::InboxState::Snoozed
                                )
                            )
                    })
                    .count();
                let trash = all_saves.iter().filter(|save| save.is_deleted()).count();
                let list = cx.new(|cx| {
                    let list = ListState::new(SavesDelegate::new(saves), window, cx)
                        .selectable(false)
                        .searchable(true);
                    list.focus_handle(cx).focus(window, cx);
                    list
                });
                CoveWindow {
                    list,
                    live,
                    inbox,
                    trash,
                    folders: loaded.folders,
                    warnings: loaded.warnings,
                    source: loaded.source.clone(),
                    scan_ms: loaded.scan_ms,
                }
            })
        })
        .expect("failed to open Cove window");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summaries(count: usize) -> Vec<SaveSummary> {
        (0..count)
            .map(|index| SaveSummary::from(cove_harness::synthetic_info(index)))
            .collect()
    }

    #[test]
    fn visible_indices_matches_titles_case_insensitively() {
        let saves = summaries(20);
        assert_eq!(visible_indices(&saves, ""), (0..20).collect::<Vec<_>>());
        assert_eq!(visible_indices(&saves, "ARTICLE 00003"), vec![3]);
        assert!(visible_indices(&saves, "not present").is_empty());
    }

    #[test]
    fn live_saves_excludes_trash() {
        let saves = summaries(30);
        let live = live_saves(&saves);
        assert_eq!(live.len(), 29);
        assert!(live.iter().all(|save| !save.is_deleted()));
    }
}
