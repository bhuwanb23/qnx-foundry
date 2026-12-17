//! Layout engine (spec 10.1): pure rect computation for the 2×2
//! panel grid + action bar, with the 80×24 minimum-size rule.

use ratatui::layout::Rect;

/// Minimum terminal width (spec 10.1).
pub const MIN_WIDTH: u16 = 80;
/// Minimum terminal height (spec 10.1).
pub const MIN_HEIGHT: u16 = 24;
/// Action bar height in rows (spec 10.1/10.8).
pub const ACTION_BAR_ROWS: u16 = 3;

/// Computed frame layout: four panel rects in spec order
/// (health, qemu, port, build) plus the action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub health: Rect,
    pub qemu: Rect,
    pub port: Rect,
    pub build: Rect,
    pub action_bar: Rect,
    /// True below 80×24: render only the centered warning.
    pub too_small: bool,
}

impl Layout {
    /// Panel rects in tab order (1→2→3→4→1, spec 10.8).
    pub fn panels(&self) -> [Rect; 4] {
        [self.health, self.qemu, self.port, self.build]
    }
}

/// Pure layout for a terminal `area`: 50/50 horizontal split,
/// vertical split of (height − 3) into equal halves (top gets the
/// floor), action bar pinned to the last 3 rows.
pub fn compute_layout(area: Rect) -> Layout {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return Layout {
            health: Rect::default(),
            qemu: Rect::default(),
            port: Rect::default(),
            build: Rect::default(),
            action_bar: Rect {
                x: area.x,
                y: area.y.saturating_add(area.height.saturating_sub(ACTION_BAR_ROWS)),
                width: area.width,
                height: ACTION_BAR_ROWS.min(area.height),
            },
            too_small: true,
        };
    }
    let avail_h = area.height - ACTION_BAR_ROWS;
    let top_h = avail_h / 2;
    let bottom_h = avail_h - top_h;
    let left_w = area.width / 2;
    let right_w = area.width - left_w;
    let (x, y) = (area.x, area.y);
    Layout {
        health: Rect {
            x,
            y,
            width: left_w,
            height: top_h,
        },
        qemu: Rect {
            x: x + left_w,
            y,
            width: right_w,
            height: top_h,
        },
        port: Rect {
            x,
            y: y + top_h,
            width: left_w,
            height: bottom_h,
        },
        build: Rect {
            x: x + left_w,
            y: y + top_h,
            width: right_w,
            height: bottom_h,
        },
        action_bar: Rect {
            x,
            y: y + avail_h,
            width: area.width,
            height: ACTION_BAR_ROWS,
        },
        too_small: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn layout_120x40_matches_dod_coordinates() {
        // DoD: at 120×40 Panel 1 = cols 0–59 rows 0–17, Panel 2 =
        // cols 60–119 rows 0–17, action bar last 3 rows.
        let layout = compute_layout(rect(0, 0, 120, 40));
        assert!(!layout.too_small);
        assert_eq!(layout.health, rect(0, 0, 60, 18));
        assert_eq!(layout.qemu, rect(60, 0, 60, 18));
        assert_eq!(layout.port, rect(0, 18, 60, 19));
        assert_eq!(layout.build, rect(60, 18, 60, 19));
        assert_eq!(layout.action_bar, rect(0, 37, 120, 3));
    }

    #[test]
    fn layout_below_minimum_is_too_small() {
        assert!(compute_layout(rect(0, 0, 79, 24)).too_small);
        assert!(compute_layout(rect(0, 0, 80, 23)).too_small);
        assert!(compute_layout(rect(0, 0, 79, 23)).too_small);
        assert!(compute_layout(rect(0, 0, 40, 10)).too_small);
        assert!(!compute_layout(rect(0, 0, 80, 24)).too_small);
    }

    #[test]
    fn layout_odd_dimensions_split_floor_to_top_and_left() {
        // 81×25: avail_h=22 → top 11/bottom 11; left_w=40, right 41.
        let layout = compute_layout(rect(0, 0, 81, 25));
        assert_eq!(layout.health, rect(0, 0, 40, 11));
        assert_eq!(layout.qemu, rect(40, 0, 41, 11));
        assert_eq!(layout.port, rect(0, 11, 40, 11));
        assert_eq!(layout.build, rect(40, 11, 41, 11));
        assert_eq!(layout.action_bar, rect(0, 22, 81, 3));
    }

    #[test]
    fn layout_panels_tile_the_available_area() {
        let layout = compute_layout(rect(0, 0, 100, 30));
        let panels_area: u32 = layout
            .panels()
            .iter()
            .map(|r| u32::from(r.width) * u32::from(r.height))
            .sum();
        assert_eq!(panels_area, 100 * 27);
    }
}
