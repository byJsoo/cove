use crate::scan::GridItem;

pub const COLUMN_MINIMUM: f32 = 130.0;
pub const GAP: f32 = 16.0;
pub const CHROME_HEIGHT: f32 = 44.0;

#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub media_height: f32,
}

#[derive(Clone, Debug)]
pub struct GridLayout {
    pub width: f32,
    pub total_height: f32,
    pub columns: usize,
    pub column_width: f32,
    pub placements: Vec<Placement>,
}

impl GridLayout {
    pub fn packed(items: &[GridItem], width: f32) -> Self {
        if width <= 0.0 || items.is_empty() {
            return Self {
                width,
                total_height: 0.0,
                columns: 0,
                column_width: 0.0,
                placements: Vec::new(),
            };
        }

        let columns = ((width + GAP) / (COLUMN_MINIMUM + GAP)).floor().max(1.0) as usize;
        let column_width = (width - GAP * (columns.saturating_sub(1) as f32)) / columns as f32;
        let mut heights = vec![0.0; columns];
        let mut placements = Vec::with_capacity(items.len());

        for item in items {
            let aspect = if item.height > 0 {
                item.width as f32 / item.height as f32
            } else {
                1.0
            };
            let aspect = if aspect.is_finite() && aspect > 0.0 {
                aspect
            } else {
                1.0
            };
            let media_height = column_width / aspect;
            let mut target = 0;

            for column in 1..columns {
                if heights[column] < heights[target] {
                    target = column;
                }
            }

            let y = heights[target];
            placements.push(Placement {
                x: target as f32 * (column_width + GAP),
                y,
                width: column_width,
                height: media_height + CHROME_HEIGHT,
                media_height,
            });
            heights[target] = y + media_height + CHROME_HEIGHT + GAP;
        }

        let total_height = heights.iter().copied().fold(0.0, f32::max).max(GAP) - GAP;

        Self {
            width,
            total_height,
            columns,
            column_width,
            placements,
        }
    }

    pub fn visible_indices(
        &self,
        scroll_y: f32,
        viewport_height: f32,
        overscan: f32,
    ) -> Vec<usize> {
        let top = (scroll_y - overscan).max(0.0);
        let bottom = scroll_y + viewport_height + overscan;

        self.placements
            .iter()
            .enumerate()
            .filter_map(|(index, placement)| {
                (placement.y < bottom && placement.y + placement.height > top).then_some(index)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::GridItem;
    use std::path::PathBuf;

    fn item(id: &str, width: u64, height: u64) -> GridItem {
        GridItem {
            id: id.to_string(),
            title: id.to_string(),
            date_label: "2026-12-17".to_string(),
            saved_at: "2026-12-17T00:00:00.000Z".to_string(),
            width,
            height,
            thumbnail_path: PathBuf::new(),
            thumbnail_size: 0,
        }
    }

    #[test]
    fn matches_pond_waterfall_shape() {
        let items = vec![
            item("a", 1000, 1400),
            item("b", 1600, 900),
            item("c", 1200, 1200),
        ];
        let layout = GridLayout::packed(&items, 718.0);

        assert_eq!(layout.columns, 5);
        assert!((layout.column_width - 130.8).abs() < 0.001);
        assert_eq!(layout.placements.len(), 3);
        assert!(
            layout
                .placements
                .iter()
                .all(|placement| placement.height >= 44.0)
        );
    }
}
