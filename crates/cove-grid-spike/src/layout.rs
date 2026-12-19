use crate::scan::GridItem;

pub const COLUMN_MINIMUM: f32 = 130.0;
pub const GAP: f32 = 16.0;
pub const CHROME_HEIGHT: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationDirection {
    Left,
    Right,
    Up,
    Down,
}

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

    pub fn nearest_index(&self, current: usize, direction: NavigationDirection) -> Option<usize> {
        let current = self.placements.get(current)?;
        let current_x = current.x + current.width / 2.0;
        let current_y = current.y + current.height / 2.0;
        let mut best: Option<(usize, f32)> = None;

        for (index, candidate) in self.placements.iter().enumerate() {
            let candidate_x = candidate.x + candidate.width / 2.0;
            let candidate_y = candidate.y + candidate.height / 2.0;
            let dx = candidate_x - current_x;
            let dy = candidate_y - current_y;
            let in_direction = match direction {
                NavigationDirection::Left => dx < -1.0,
                NavigationDirection::Right => dx > 1.0,
                NavigationDirection::Up => dy < -1.0,
                NavigationDirection::Down => dy > 1.0,
            };

            if !in_direction {
                continue;
            }

            let primary = match direction {
                NavigationDirection::Left | NavigationDirection::Right => dx.abs(),
                NavigationDirection::Up | NavigationDirection::Down => dy.abs(),
            };
            let secondary = match direction {
                NavigationDirection::Left | NavigationDirection::Right => dy.abs(),
                NavigationDirection::Up | NavigationDirection::Down => dx.abs(),
            };
            let score = primary + secondary * 4.0;

            if best.is_none_or(|(_, best_score)| score < best_score) {
                best = Some((index, score));
            }
        }

        best.map(|(index, _)| index)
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

    #[test]
    fn nearest_index_uses_spatial_direction() {
        let items = (0..20)
            .map(|index| item(&format!("item-{index}"), 1000, 1000))
            .collect::<Vec<_>>();
        let layout = GridLayout::packed(&items, 718.0);
        let first = 0;

        let right = layout
            .nearest_index(first, NavigationDirection::Right)
            .expect("a card to the right");
        let down = layout
            .nearest_index(first, NavigationDirection::Down)
            .expect("a card below");
        let first_center_x = layout.placements[first].x + layout.placements[first].width / 2.0;
        let first_center_y = layout.placements[first].y + layout.placements[first].height / 2.0;
        let right_center_x = layout.placements[right].x + layout.placements[right].width / 2.0;
        let down_center_y = layout.placements[down].y + layout.placements[down].height / 2.0;

        assert!(right_center_x > first_center_x);
        assert!(down_center_y > first_center_y);
        assert_eq!(layout.nearest_index(first, NavigationDirection::Up), None);
    }
}
