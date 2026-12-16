//! Geometry in canonical page space.
//!
//! Canonical page space follows the direction approved in D-017 (draft):
//! the displayed page (after `/Rotate`), CropBox-relative, origin at the top-left,
//! y pointing down, unit = PDF point × UserUnit.

use serde::Serialize;

/// A point in canonical page space (see module docs).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PagePoint {
    pub x: f64,
    pub y: f64,
}

impl PagePoint {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Axis-aligned bounds in canonical page space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Bounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

/// A simple polygon in canonical page space. The closing edge is implicit.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Polygon {
    pub points: Vec<PagePoint>,
}

impl Polygon {
    pub fn new(points: Vec<PagePoint>) -> Self {
        Self { points }
    }

    /// Axis-aligned rectangle with its top-left corner at (`x`, `y`).
    pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self::new(vec![
            PagePoint::new(x, y),
            PagePoint::new(x + width, y),
            PagePoint::new(x + width, y + height),
            PagePoint::new(x, y + height),
        ])
    }

    /// Absolute area (shoelace formula), in square canonical units.
    pub fn area(&self) -> f64 {
        let n = self.points.len();
        let mut twice = 0.0;
        for i in 0..n {
            let p = self.points[i];
            let q = self.points[(i + 1) % n];
            twice += p.x * q.y - q.x * p.y;
        }
        twice.abs() / 2.0
    }

    pub fn bounds(&self) -> Bounds {
        let mut b = Bounds {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        };
        for p in &self.points {
            b.min_x = b.min_x.min(p.x);
            b.min_y = b.min_y.min(p.y);
            b.max_x = b.max_x.max(p.x);
            b.max_y = b.max_y.max(p.y);
        }
        b
    }

    /// Edges as (start, end) pairs, including the implicit closing edge.
    pub fn edges(&self) -> impl Iterator<Item = (PagePoint, PagePoint)> + '_ {
        let n = self.points.len();
        (0..n).map(move |i| (self.points[i], self.points[(i + 1) % n]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_area_and_bounds() {
        let r = Polygon::rect(10.0, 20.0, 30.0, 40.0);
        assert_eq!(r.area(), 1200.0);
        let b = r.bounds();
        assert_eq!(
            (b.min_x, b.min_y, b.max_x, b.max_y),
            (10.0, 20.0, 40.0, 60.0)
        );
    }

    #[test]
    fn l_shape_area() {
        // 10x10 square minus a 5x5 corner.
        let l = Polygon::new(vec![
            PagePoint::new(0.0, 0.0),
            PagePoint::new(5.0, 0.0),
            PagePoint::new(5.0, 5.0),
            PagePoint::new(10.0, 5.0),
            PagePoint::new(10.0, 10.0),
            PagePoint::new(0.0, 10.0),
        ]);
        assert_eq!(l.area(), 75.0);
    }
}
