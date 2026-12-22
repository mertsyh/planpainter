//! Manual shapes (ADR 0008): rectangles and simple polygons the user draws
//! in page points, recorded in the history and painted like regions.

use std::fmt;

/// Most polygon points.
pub const MAX_SHAPE_POINTS: usize = 1024;
/// Coordinates lie within ±this many points.
pub const MAX_SHAPE_COORD: f64 = 100_000.0;
/// Longest shape name, in characters.
pub const MAX_SHAPE_NAME: usize = 80;

/// A shape's outline in canonical page points (ADR 0001, y down).
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeGeometry {
    Rect { x0: f64, y0: f64, x1: f64, y1: f64 },
    Polygon { points: Vec<[f64; 2]> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeError {
    /// Not finite, or outside ±`MAX_SHAPE_COORD`.
    Coordinates,
    /// A rectangle without width or height.
    EmptyRect,
    /// Fewer than 3 or more than `MAX_SHAPE_POINTS` points.
    PointCount,
    /// Two edges cross or touch away from their shared corner.
    SelfIntersecting,
    /// The polygon encloses no area.
    NoArea,
    /// The name is too long or holds control characters.
    Name,
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Coordinates => "shape coordinates must be finite and within ±100 000 pt",
            Self::EmptyRect => "a rectangle needs x0 < x1 and y0 < y1",
            Self::PointCount => "a polygon needs 3 to 1024 points",
            Self::SelfIntersecting => "polygon edges must not cross",
            Self::NoArea => "the polygon encloses no area",
            Self::Name => "a shape name is at most 80 characters without control characters",
        })
    }
}

impl std::error::Error for ShapeError {}

impl ShapeGeometry {
    pub fn validate(&self) -> Result<(), ShapeError> {
        let ok = |v: f64| v.is_finite() && v.abs() <= MAX_SHAPE_COORD;
        match self {
            Self::Rect { x0, y0, x1, y1 } => {
                if ![*x0, *y0, *x1, *y1].into_iter().all(ok) {
                    return Err(ShapeError::Coordinates);
                }
                if x0 >= x1 || y0 >= y1 {
                    return Err(ShapeError::EmptyRect);
                }
            }
            Self::Polygon { points } => {
                if !(3..=MAX_SHAPE_POINTS).contains(&points.len()) {
                    return Err(ShapeError::PointCount);
                }
                if !points.iter().all(|p| ok(p[0]) && ok(p[1])) {
                    return Err(ShapeError::Coordinates);
                }
                // Crossings first: a bow tie's signed areas cancel out.
                if self_intersects(points) {
                    return Err(ShapeError::SelfIntersecting);
                }
                if self.area() <= 1e-9 {
                    return Err(ShapeError::NoArea);
                }
            }
        }
        Ok(())
    }

    /// The outline as a closed ring (the last point joins the first).
    pub fn ring(&self) -> Vec<[f64; 2]> {
        match self {
            Self::Rect { x0, y0, x1, y1 } => {
                vec![[*x0, *y0], [*x1, *y0], [*x1, *y1], [*x0, *y1]]
            }
            Self::Polygon { points } => points.clone(),
        }
    }

    /// Enclosed area in square points.
    pub fn area(&self) -> f64 {
        let r = self.ring();
        let n = r.len();
        let twice: f64 = (0..n)
            .map(|i| {
                let (a, b) = (r[i], r[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        twice.abs() / 2.0
    }

    /// `[x0, y0, x1, y1]` in page points.
    pub fn bbox(&self) -> [f64; 4] {
        let r = self.ring();
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for p in &r {
            b[0] = b[0].min(p[0]);
            b[1] = b[1].min(p[1]);
            b[2] = b[2].max(p[0]);
            b[3] = b[3].max(p[1]);
        }
        b
    }

    /// Moved by `d` page points.
    pub fn translated(&self, d: [f64; 2]) -> Self {
        match self {
            Self::Rect { x0, y0, x1, y1 } => Self::Rect {
                x0: x0 + d[0],
                y0: y0 + d[1],
                x1: x1 + d[0],
                y1: y1 + d[1],
            },
            Self::Polygon { points } => Self::Polygon {
                points: points.iter().map(|p| [p[0] + d[0], p[1] + d[1]]).collect(),
            },
        }
    }
}

/// Whether two non-adjacent edges of the closed ring touch or cross, or two
/// adjacent edges fold back onto each other. O(n²); n ≤ 1024, so at most
/// about half a million edge pairs, also when every history load checks it.
fn self_intersects(r: &[[f64; 2]]) -> bool {
    let n = r.len();
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let on = |p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        p[0] >= a[0].min(b[0])
            && p[0] <= a[0].max(b[0])
            && p[1] >= a[1].min(b[1])
            && p[1] <= a[1].max(b[1])
    };
    let touch = |a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]| {
        let (d1, d2) = (cross(c, d, a), cross(c, d, b));
        let (d3, d4) = (cross(a, b, c), cross(a, b, d));
        if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
            && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
        {
            return true;
        }
        (d1 == 0.0 && on(a, c, d))
            || (d2 == 0.0 && on(b, c, d))
            || (d3 == 0.0 && on(c, a, b))
            || (d4 == 0.0 && on(d, a, b))
    };
    // Repeated points make zero-length edges.
    if (0..n).any(|i| r[i] == r[(i + 1) % n]) {
        return true;
    }
    for i in 0..n {
        let (a, b) = (r[i], r[(i + 1) % n]);
        for j in i + 1..n {
            let (c, d) = (r[j], r[(j + 1) % n]);
            let adjacent = j == i + 1 || (i == 0 && j == n - 1);
            if adjacent {
                // Neighbours share one corner; they must not overlap along
                // a line (a spike folding back on itself).
                let shared = if j == i + 1 { b } else { a };
                let (p, q) = if j == i + 1 { (a, d) } else { (b, c) };
                if cross(shared, p, q) == 0.0 {
                    let (u, v) = (
                        [p[0] - shared[0], p[1] - shared[1]],
                        [q[0] - shared[0], q[1] - shared[1]],
                    );
                    if u[0] * v[0] + u[1] * v[1] > 0.0 {
                        return true;
                    }
                }
                continue;
            }
            if touch(a, b, c, d) {
                return true;
            }
        }
    }
    false
}

/// A shape as recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct ManualShape {
    pub id: u32,
    /// 0-based page index.
    pub page: u32,
    pub name: String,
    pub z_order: i32,
    pub geometry: ShapeGeometry,
}

impl ManualShape {
    pub fn validate(&self) -> Result<(), ShapeError> {
        validate_name(&self.name)?;
        self.geometry.validate()
    }
}

pub fn validate_name(name: &str) -> Result<(), ShapeError> {
    if name.chars().count() > MAX_SHAPE_NAME || name.chars().any(char::is_control) {
        return Err(ShapeError::Name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poly(p: &[[f64; 2]]) -> ShapeGeometry {
        ShapeGeometry::Polygon { points: p.to_vec() }
    }

    #[test]
    fn rectangles_and_polygons_validate() {
        let r = ShapeGeometry::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 10.0,
            y1: 5.0,
        };
        assert_eq!(r.validate(), Ok(()));
        assert_eq!(r.area(), 50.0);
        assert_eq!(r.bbox(), [0.0, 0.0, 10.0, 5.0]);
        let flat = ShapeGeometry::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: 5.0,
        };
        assert_eq!(flat.validate(), Err(ShapeError::EmptyRect));
        let l = poly(&[
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 4.0],
            [4.0, 4.0],
            [4.0, 10.0],
            [0.0, 10.0],
        ]);
        assert_eq!(l.validate(), Ok(()));
        assert_eq!(l.area(), 64.0);
        assert_eq!(
            poly(&[[0.0, 0.0], [1.0, 1.0]]).validate(),
            Err(ShapeError::PointCount)
        );
        assert_eq!(
            // Three points on a line fold back on themselves.
            poly(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]).validate(),
            Err(ShapeError::SelfIntersecting)
        );
        assert_eq!(
            poly(&[[0.0, 0.0], [f64::NAN, 1.0], [2.0, 0.0]]).validate(),
            Err(ShapeError::Coordinates)
        );
    }

    #[test]
    fn crossing_polygons_are_refused() {
        // A bow tie.
        let bow = poly(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]);
        assert_eq!(bow.validate(), Err(ShapeError::SelfIntersecting));
        // A corner touching another edge.
        let touch = poly(&[
            [0.0, 0.0],
            [10.0, 0.0],
            [5.0, 0.0001],
            [5.0, 0.0],
            [0.0, 10.0],
        ]);
        assert_eq!(touch.validate(), Err(ShapeError::SelfIntersecting));
        // A repeated point.
        let rep = poly(&[[0.0, 0.0], [10.0, 0.0], [10.0, 0.0], [0.0, 10.0]]);
        assert_eq!(rep.validate(), Err(ShapeError::SelfIntersecting));
        // A spike folding back along its own edge.
        let spike = poly(&[[0.0, 0.0], [10.0, 0.0], [5.0, 0.0], [5.0, 5.0]]);
        assert_eq!(spike.validate(), Err(ShapeError::SelfIntersecting));
    }

    #[test]
    fn names_are_short_and_printable() {
        assert!(validate_name("açık ofis").is_ok());
        assert_eq!(validate_name("a\nb"), Err(ShapeError::Name));
        assert_eq!(validate_name(&"x".repeat(81)), Err(ShapeError::Name));
    }
}
