use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use iced::advanced::image::Image as AdvancedImage;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::Renderer as _;
use iced::advanced::text::{self, Text};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Renderer as _, Shell, image, mouse};
use iced::time::Instant;
use iced::widget::image::{FilterMethod, Handle};
use iced::{
    Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Theme, alignment, border,
};
use serde::Serialize;

use crate::Message;
use crate::layout::GridLayout;
use crate::scan::GridItem;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedStateEntry {
    pub system_time_ms: f64,
    pub kind: &'static str,
    pub index: Option<usize>,
    pub details_open: Option<bool>,
    pub width: Option<f32>,
    pub viewport_y: Option<f32>,
}

#[derive(Debug, Default)]
pub struct RenderedStateTracker {
    initialized: bool,
    selected_index: Option<usize>,
    details_open: bool,
    layout_width: f32,
    viewport_y: f32,
    pub log: Vec<RenderedStateEntry>,
}

impl RenderedStateTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn entry(
        system_time_ms: f64,
        kind: &'static str,
        index: Option<usize>,
        details_open: Option<bool>,
        width: Option<f32>,
        viewport_y: Option<f32>,
    ) -> RenderedStateEntry {
        RenderedStateEntry {
            system_time_ms,
            kind,
            index,
            details_open,
            width,
            viewport_y,
        }
    }

    pub fn observe(
        &mut self,
        selected_index: Option<usize>,
        details_open: bool,
        layout_width: f32,
        viewport_y: f32,
    ) {
        let system_time_ms = crate::system_time_ms_f64();
        if !self.initialized {
            self.initialized = true;
            self.selected_index = selected_index;
            self.details_open = details_open;
            self.layout_width = layout_width;
            self.viewport_y = viewport_y;
            return;
        }

        if self.selected_index != selected_index {
            self.selected_index = selected_index;
            self.log.push(Self::entry(
                system_time_ms,
                "selection",
                selected_index,
                None,
                None,
                None,
            ));
        }
        if self.details_open != details_open {
            self.details_open = details_open;
            self.log.push(Self::entry(
                system_time_ms,
                "details",
                None,
                Some(details_open),
                None,
                None,
            ));
        }
        if (self.layout_width - layout_width).abs() > 0.5 {
            self.layout_width = layout_width;
            self.log.push(Self::entry(
                system_time_ms,
                "resize",
                None,
                None,
                Some(layout_width),
                None,
            ));
        }
        if (self.viewport_y - viewport_y).abs() > 0.5 {
            self.viewport_y = viewport_y;
            self.log.push(Self::entry(
                system_time_ms,
                "scroll",
                None,
                None,
                None,
                Some(viewport_y),
            ));
        }
    }
}

pub struct NativeGrid<'a> {
    items: &'a [GridItem],
    layout: &'a GridLayout,
    thumbnails: &'a HashMap<usize, Handle>,
    selected_index: Option<usize>,
    details_open: bool,
    redraw_draws: Arc<Mutex<Vec<Instant>>>,
    rendered_state: Arc<Mutex<RenderedStateTracker>>,
}

impl<'a> NativeGrid<'a> {
    pub fn new(
        items: &'a [GridItem],
        layout: &'a GridLayout,
        thumbnails: &'a HashMap<usize, Handle>,
        selected_index: Option<usize>,
        details_open: bool,
        redraw_draws: Arc<Mutex<Vec<Instant>>>,
        rendered_state: Arc<Mutex<RenderedStateTracker>>,
    ) -> Self {
        Self {
            items,
            layout,
            thumbnails,
            selected_index,
            details_open,
            redraw_draws,
            rendered_state,
        }
    }

    fn hit_test(&self, position: Point) -> Option<usize> {
        self.layout
            .placements
            .iter()
            .enumerate()
            .find_map(|(index, placement)| {
                (position.x >= placement.x
                    && position.x < placement.x + placement.width
                    && position.y >= placement.y
                    && position.y < placement.y + placement.height)
                    .then_some(index)
            })
    }
}

impl Widget<Message, Theme, iced::Renderer> for NativeGrid<'_> {
    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fixed(self.layout.width),
            height: Length::Fixed(self.layout.total_height),
        }
    }

    fn layout(
        &mut self,
        _tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(self.layout.width, self.layout.total_height))
    }

    fn update(
        &mut self,
        _tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if !matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            return;
        }

        let Some(position) = cursor.position_in(layout.bounds()) else {
            return;
        };

        if let Some(index) = self.hit_test(position) {
            shell.publish(Message::GridItemPressed(index));
            shell.capture_event();
            shell.request_redraw();
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor
            .position_in(layout.bounds())
            .and_then(|position| self.hit_test(position))
            .is_some()
        {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        _tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Ok(mut redraw_draws) = self.redraw_draws.lock() {
            redraw_draws.push(Instant::now());
        }
        if let Ok(mut rendered_state) = self.rendered_state.lock() {
            rendered_state.observe(
                self.selected_index,
                self.details_open,
                self.layout.width,
                viewport.y,
            );
        }

        let origin = layout.bounds();

        for (index, placement) in self.layout.placements.iter().enumerate() {
            let card_bounds = Rectangle {
                x: origin.x + placement.x,
                y: origin.y + placement.y,
                width: placement.width,
                height: placement.height,
            };

            if !card_bounds.intersects(viewport) {
                continue;
            }

            let Some(card_clip) = card_bounds.intersection(viewport) else {
                continue;
            };

            let is_selected = self.selected_index == Some(index);
            let card_border = if is_selected {
                border::rounded(8.0)
                    .width(2.0)
                    .color(Color::from_rgb(0.38, 0.57, 1.0))
            } else {
                border::rounded(8.0)
            };

            renderer.fill_quad(
                renderer::Quad {
                    bounds: card_bounds,
                    border: card_border,
                    ..renderer::Quad::default()
                },
                if is_selected {
                    Color::from_rgb(0.09, 0.105, 0.14)
                } else {
                    Color::from_rgb(0.075, 0.075, 0.085)
                },
            );

            let media_bounds = Rectangle {
                height: placement.media_height,
                ..card_bounds
            };

            if let Some(handle) = self.thumbnails.get(&index) {
                let mut advanced_image = AdvancedImage::new(handle.clone());
                advanced_image.filter_method = FilterMethod::Nearest;
                advanced_image.snap = true;

                image::Renderer::draw_image(
                    renderer,
                    advanced_image,
                    media_bounds,
                    media_bounds.intersection(viewport).unwrap_or(card_clip),
                );
            } else {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: media_bounds,
                        border: border::rounded(8.0),
                        ..renderer::Quad::default()
                    },
                    Color::from_rgb(0.12, 0.12, 0.14),
                );
            }

            let Some(item) = self.items.get(index) else {
                continue;
            };

            let text_clip = Rectangle {
                y: card_bounds.y + placement.media_height,
                height: placement.height - placement.media_height,
                ..card_bounds
            }
            .intersection(viewport)
            .unwrap_or(card_clip);

            draw_label(
                renderer,
                &item.title,
                Size::new(placement.width, 14.0),
                Point::new(card_bounds.x, card_bounds.y + placement.media_height + 11.0),
                Color::from_rgb(0.86, 0.86, 0.88),
                text_clip,
            );
            draw_label(
                renderer,
                &item.date_label,
                Size::new(placement.width, 14.0),
                Point::new(card_bounds.x, card_bounds.y + placement.media_height + 29.0),
                Color::from_rgb(0.48, 0.48, 0.54),
                text_clip,
            );
        }
    }
}

fn draw_label(
    renderer: &mut iced::Renderer,
    content: &str,
    bounds: Size,
    position: Point,
    color: Color,
    clip_bounds: Rectangle,
) {
    renderer.fill_text(
        Text {
            content: content.to_string(),
            bounds,
            size: Pixels(11.0),
            line_height: text::LineHeight::Absolute(Pixels(14.0)),
            font: Font::DEFAULT,
            align_x: text::Alignment::Left,
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Basic,
            wrapping: text::Wrapping::None,
        },
        position,
        color,
        clip_bounds,
    );
}

impl<'a> From<NativeGrid<'a>> for Element<'a, Message, Theme, iced::Renderer> {
    fn from(grid: NativeGrid<'a>) -> Self {
        Self::new(grid)
    }
}
