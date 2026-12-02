//! Rectangles in pixels and in rails, and the rounding of the geometry: what the drawing, the routing's label and lane
//! passes and the kinds of diagrams all measure with.

use crate::slots::Axis;

pub(crate) fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The geometry rounds every coordinate to hundredths of a pixel: two values this close are one.
pub(crate) const EPSILON: f64 = 0.01;

/// A rectangle by its corners: left, top, right, bottom — in rails on the grid of slots, in pixels in the picture.
/// The renderer computes with the same four numbers as an array, `Area`; the tests are the same for both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn of_box(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x0: x, y0: y, x1: x + width, y1: y + height }
    }

    pub fn area(&self) -> Area {
        [self.x0, self.y0, self.x1, self.y1]
    }

    /// `meets` of the two rectangles.
    pub fn meets(&self, other: &Rect, tolerance: f64) -> bool {
        meets(&self.area(), &other.area(), tolerance)
    }

    /// The first and the last coordinate along an axis.
    pub fn span(&self, axis: Axis) -> (f64, f64) {
        axis.pick((self.x0, self.x1), (self.y0, self.y1))
    }

    pub fn set_span(&mut self, axis: Axis, (low, high): (f64, f64)) {
        match axis {
            Axis::Right => (self.x0, self.x1) = (low, high),
            Axis::Down => (self.y0, self.y1) = (low, high),
        }
    }

    /// The smallest rectangle around both.
    pub fn union(self, other: Rect) -> Rect {
        let [x0, y0, x1, y1] = union(self.area(), other.area());
        Rect { x0, y0, x1, y1 }
    }

    /// The rectangle moved by `by` along an axis.
    pub fn moved(&self, axis: Axis, by: f64) -> Rect {
        let (low, high) = self.span(axis);
        let mut moved = *self;
        moved.set_span(axis, (low + by, high + by));
        moved
    }
}

/// A rectangle as the renderer writes it: left, top, right, bottom.
pub type Area = [f64; 4];

/// The rectangle of a box at `x`, `y`.
pub fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
    [x, y, x + width, y + height]
}

/// The rectangle grown by `margin` on every side.
pub fn grown([x0, y0, x1, y1]: Area, margin: f64) -> Area {
    [x0 - margin, y0 - margin, x1 + margin, y1 + margin]
}

/// The smallest rectangle around both.
pub fn union(a: Area, b: Area) -> Area {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The rectangle of a straight piece from `start` to `end`, `half` wide on each side of it.
pub fn piece_area(start: [f64; 2], end: [f64; 2], half: f64) -> Area {
    [start[0].min(end[0]) - half, start[1].min(end[1]) - half, start[0].max(end[0]) + half, start[1].max(end[1]) + half]
}

/// Two rectangles overlap by more than `tolerance` across both axes: 0 — any overlap, edges that touch do not count; a
/// negative tolerance — nearer than it counts too.
pub fn meets(a: &Area, b: &Area, tolerance: f64) -> bool {
    a[0] < b[2] - tolerance && b[0] < a[2] - tolerance && a[1] < b[3] - tolerance && b[1] < a[3] - tolerance
}

/// The area two rectangles share.
pub(crate) fn overlap(a: Area, b: Area) -> f64 {
    let width = a[2].min(b[2]) - a[0].max(b[0]);
    let height = a[3].min(b[3]) - a[1].max(b[1]);
    if width > 0.0 && height > 0.0 { width * height } else { 0.0 }
}

/// Two rectangles share some area; touching edges do not count.
pub(crate) fn overlaps(a: Area, b: Area) -> bool {
    overlap(a, b) > 0.0
}
