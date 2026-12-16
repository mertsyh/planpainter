//! Vector and text evidence read from a PDF page (task 2.7).
//!
//! Everything is in canonical page space (ADR 0001: y down, CropBox-relative,
//! points × UserUnit), so evidence lines up with render pixels through
//! [`RasterGrid::page_to_raster`](crate::RasterGrid::page_to_raster).
//! Evidence is a hint, never truth (1.10 findings): consumers must not hide
//! or trust anything solely because of it.

use crate::{Page, Point};

/// One painted path object. Curves are flattened into polylines.
#[derive(Clone, Debug, PartialEq)]
pub struct VectorPath {
    /// One polyline per subpath. A closed subpath repeats its first point
    /// at the end. Every polyline has at least two points.
    pub subpaths: Vec<Vec<Point<Page>>>,
    /// Stroke colour (RGBA) and width in canonical points, if stroked.
    pub stroke: Option<Stroke>,
    /// Fill colour (RGBA), if filled.
    pub fill: Option<[u8; 4]>,
    /// The object is subject to a clipping path; its visible part may be
    /// smaller than these polylines (for example hatch lines).
    pub clipped: bool,
    /// At least one Bézier segment was flattened.
    pub curved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub rgba: [u8; 4],
    /// Line width in canonical points (local width × transform scale).
    pub width: f64,
}

/// One character as PDFium's text layer reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextChar {
    pub ch: char,
    /// Baseline origin.
    pub origin: Point<Page>,
    /// Glyph box `[x0, y0, x1, y1]`, `x0 <= x1`, `y0 <= y1`.
    pub bbox: [f64; 4],
    /// Inserted by PDFium (spaces and line breaks between text objects).
    pub generated: bool,
}

/// Evidence for one page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageEvidence {
    pub paths: Vec<VectorPath>,
    pub chars: Vec<TextChar>,
}

/// A run of non-whitespace characters, in text-layer order.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Union of the glyph boxes.
    pub bbox: [f64; 4],
    /// Origin of the first character.
    pub origin: Point<Page>,
}

impl PageEvidence {
    /// Total number of polyline points, the size budget measure.
    pub fn point_count(&self) -> usize {
        self.paths
            .iter()
            .flat_map(|p| &p.subpaths)
            .map(Vec::len)
            .sum()
    }

    /// Groups characters into words: whitespace (real or generated) ends a
    /// word. Control characters are treated as whitespace.
    pub fn words(&self) -> Vec<Word> {
        let mut out = Vec::new();
        let mut cur: Option<Word> = None;
        for c in &self.chars {
            if c.ch.is_whitespace() || c.ch.is_control() {
                out.extend(cur.take());
                continue;
            }
            match &mut cur {
                Some(w) => {
                    w.text.push(c.ch);
                    w.bbox = [
                        w.bbox[0].min(c.bbox[0]),
                        w.bbox[1].min(c.bbox[1]),
                        w.bbox[2].max(c.bbox[2]),
                        w.bbox[3].max(c.bbox[3]),
                    ];
                }
                None => {
                    cur = Some(Word {
                        text: c.ch.to_string(),
                        bbox: c.bbox,
                        origin: c.origin,
                    })
                }
            }
        }
        out.extend(cur);
        out
    }
}

/// Flattens a cubic Bézier `p0 p1 p2 p3` into points after `p0` (so the
/// result ends with `p3`). The number of pieces grows with the control
/// polygon's length: at most `max_step` points apart, between 1 and 64.
pub fn flatten_cubic(
    p0: Point<Page>,
    p1: Point<Page>,
    p2: Point<Page>,
    p3: Point<Page>,
    max_step: f64,
) -> Vec<Point<Page>> {
    let len = p0.distance(p1) + p1.distance(p2) + p2.distance(p3);
    let n = if len.is_finite() && max_step > 0.0 {
        ((len / max_step).ceil() as usize).clamp(1, 64)
    } else {
        1
    };
    (1..=n)
        .map(|i| {
            if i == n {
                return p3;
            }
            let t = i as f64 / n as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            Point::new(
                a * p0.x + b * p1.x + c * p2.x + d * p3.x,
                a * p0.y + b * p1.y + c * p2.y + d * p3.y,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(c: char, x: f64, generated: bool) -> TextChar {
        TextChar {
            ch: c,
            origin: Point::new(x, 10.0),
            bbox: [x, 2.0, x + 5.0, 10.0],
            generated,
        }
    }

    #[test]
    fn words_split_on_real_and_generated_whitespace() {
        let ev = PageEvidence {
            paths: vec![],
            chars: vec![
                ch('B', 0.0, false),
                ch('A', 5.0, false),
                ch(' ', 10.0, true),
                ch('W', 20.0, false),
                ch('C', 25.0, false),
                ch('\r', 30.0, true),
                ch('\n', 30.0, true),
                ch('1', 40.0, false),
            ],
        };
        let w = ev.words();
        assert_eq!(
            w.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            ["BA", "WC", "1"]
        );
        assert_eq!(w[0].bbox, [0.0, 2.0, 10.0, 10.0]);
        assert_eq!(w[1].origin, Point::new(20.0, 10.0));
        assert!(PageEvidence::default().words().is_empty());
    }

    #[test]
    fn cubic_flattening_ends_exactly_and_stays_on_the_curve() {
        let p = |x, y| Point::<Page>::new(x, y);
        // Straight "curve": all points on the x axis, evenly spaced.
        let pts = flatten_cubic(p(0.0, 0.0), p(10.0, 0.0), p(20.0, 0.0), p(30.0, 0.0), 2.0);
        assert_eq!(pts.len(), 15);
        assert_eq!(*pts.last().unwrap(), p(30.0, 0.0));
        assert!(pts.iter().all(|q| q.y == 0.0));
        // Quarter circle of radius 100: every point within 0.1 of the circle.
        const K: f64 = 0.552_284_749_830_793_4;
        let pts = flatten_cubic(
            p(100.0, 0.0),
            p(100.0, 100.0 * K),
            p(100.0 * K, 100.0),
            p(0.0, 100.0),
            2.0,
        );
        assert_eq!(pts.len(), 64, "capped");
        for q in &pts {
            assert!((q.x.hypot(q.y) - 100.0).abs() < 0.1, "{q:?}");
        }
        // Degenerate input: one piece.
        assert_eq!(
            flatten_cubic(p(1.0, 1.0), p(1.0, 1.0), p(1.0, 1.0), p(1.0, 1.0), 2.0).len(),
            1
        );
        let nan = flatten_cubic(p(0.0, 0.0), p(f64::NAN, 0.0), p(1.0, 0.0), p(2.0, 0.0), 2.0);
        assert_eq!(nan, vec![p(2.0, 0.0)]);
    }
}
