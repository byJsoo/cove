use std::collections::HashMap;

use iced::advanced::Renderer as _;
use iced::advanced::image::Image as AdvancedImage;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::Renderer as _;
use iced::advanced::text::{self, Text};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{image, mouse};
use iced::widget::image::{FilterMethod, Handle};
use iced::{
    Color, Element, Font, Length, Pixels, Point, Rectangle, Size, Theme, alignment, border,
};

use crate::layout::GridLayout;
use crate::scan::GridItem;

pub struct NativeGrid<'a> {
    items: &'a [GridItem],
    layout: &'a GridLayout,
    thumbnails: &'a HashMap<usize, Handle>,
}

impl<'a> NativeGrid<'a> {
    pub fn new(
        items: &'a [GridItem],
        layout: &'a GridLayout,
        thumbnails: &'a HashMap<usize, Handle>,
    ) -> Self {
        Self {
            items,
            layout,
            thumbnails,
        }
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for NativeGrid<'_> {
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

            renderer.fill_quad(
                renderer::Quad {
                    bounds: card_bounds,
                    border: border::rounded(8.0),
                    ..renderer::Quad::default()
                },
                Color::from_rgb(0.075, 0.075, 0.085),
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

impl<'a, Message> From<NativeGrid<'a>> for Element<'a, Message, Theme, iced::Renderer>
where
    Message: 'a,
{
    fn from(grid: NativeGrid<'a>) -> Self {
        Self::new(grid)
    }
}
