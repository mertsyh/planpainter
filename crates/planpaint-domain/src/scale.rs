//! Drawing scale (task 3.4, D-023): how many metres of the real building
//! one canonical page point stands for.
//!
//! Canonical page space is in points × UserUnit (ADR 0001), so a page point
//! is already a paper length; a 1:50 drawing has `0.0254 / 72 × 50` metres
//! per point. A scale is either a ratio with its source (declared by the
//! user, detected from the page text, or entered by hand) or a calibration
//! from a known dimension: two page points and the real length between them.

use crate::{Page, Point};
use std::fmt;

/// Metres of paper per point (1/72 inch).
pub const PAPER_METERS_PER_POINT: f64 = 0.0254 / 72.0;
/// Smallest and largest ratio denominator (2:1 details to 1:100 000 maps).
pub const MIN_DENOMINATOR: f64 = 0.01;
pub const MAX_DENOMINATOR: f64 = 100_000.0;
/// Shortest calibration distance on the page, in points.
pub const MIN_CALIBRATION_PT: f64 = 1.0;
/// Largest calibration coordinate, in points (as for barriers).
pub const MAX_CALIBRATION_COORD: f64 = 1.0e7;
/// Longest calibrated real length, in metres.
pub const MAX_CALIBRATION_M: f64 = 100_000.0;

/// Where a ratio came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RatioSource {
    /// Stated by the user ("this drawing is 1:50").
    Declared,
    /// Read from the page text (a scale note such as `1/50`).
    Detected,
    /// Entered by hand without a stated reference.
    Manual,
}

impl RatioSource {
    pub fn name(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Detected => "detected",
            Self::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "declared" => Some(Self::Declared),
            "detected" => Some(Self::Detected),
            "manual" => Some(Self::Manual),
            _ => None,
        }
    }
}

/// A validated drawing scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrawingScale {
    /// `1 : denominator`.
    Ratio {
        denominator: f64,
        source: RatioSource,
    },
    /// `length_m` metres between two page points.
    Calibrated {
        from: Point<Page>,
        to: Point<Page>,
        length_m: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleError {
    /// The denominator is not finite or outside its range.
    Denominator,
    /// A calibration point is not finite or too far out.
    Point,
    /// The calibration points are closer than [`MIN_CALIBRATION_PT`].
    TooShort,
    /// The real length is not finite, not positive or too long.
    Length,
}

impl fmt::Display for ScaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Denominator => "the scale denominator must be between 0.01 and 100 000",
            Self::Point => "calibration points must be finite page coordinates",
            Self::TooShort => "calibration points must be at least 1 pt apart",
            Self::Length => "the calibrated length must be positive and at most 100 km",
        })
    }
}

impl std::error::Error for ScaleError {}

impl DrawingScale {
    pub fn ratio(denominator: f64, source: RatioSource) -> Result<Self, ScaleError> {
        if !(denominator.is_finite() && (MIN_DENOMINATOR..=MAX_DENOMINATOR).contains(&denominator))
        {
            return Err(ScaleError::Denominator);
        }
        Ok(Self::Ratio {
            denominator,
            source,
        })
    }

    pub fn calibrated(
        from: Point<Page>,
        to: Point<Page>,
        length_m: f64,
    ) -> Result<Self, ScaleError> {
        let ok = |v: f64| v.is_finite() && v.abs() <= MAX_CALIBRATION_COORD;
        if ![from.x, from.y, to.x, to.y].into_iter().all(ok) {
            return Err(ScaleError::Point);
        }
        if (to.x - from.x).hypot(to.y - from.y) < MIN_CALIBRATION_PT {
            return Err(ScaleError::TooShort);
        }
        if !(length_m.is_finite() && length_m > 0.0 && length_m <= MAX_CALIBRATION_M) {
            return Err(ScaleError::Length);
        }
        let s = Self::Calibrated { from, to, length_m };
        // The derived ratio must be in range too.
        Self::ratio(s.denominator(), RatioSource::Manual)?;
        Ok(s)
    }

    /// Real metres per canonical page point.
    pub fn meters_per_point(&self) -> f64 {
        match *self {
            Self::Ratio { denominator, .. } => denominator * PAPER_METERS_PER_POINT,
            Self::Calibrated { from, to, length_m } => {
                length_m / (to.x - from.x).hypot(to.y - from.y)
            }
        }
    }

    /// The `N` of `1 : N`.
    pub fn denominator(&self) -> f64 {
        match *self {
            Self::Ratio { denominator, .. } => denominator,
            Self::Calibrated { .. } => self.meters_per_point() / PAPER_METERS_PER_POINT,
        }
    }

    /// `declared`, `detected`, `manual` or `calibrated`.
    pub fn source_name(&self) -> &'static str {
        match self {
            Self::Ratio { source, .. } => source.name(),
            Self::Calibrated { .. } => "calibrated",
        }
    }
}

/// Common architectural scale denominators accepted as text hints.
const COMMON: [u32; 16] = [
    1, 2, 5, 10, 20, 25, 33, 50, 75, 100, 200, 250, 500, 1000, 2000, 5000,
];

/// Scale notes in a word, such as `1/50`, `1:100` or `(Ö:1/50)`: a `1`
/// not preceded by a digit, then `/` or `:`, then a common denominator not
/// followed by a digit. Returns the denominators found.
pub fn scale_notes(text: &str) -> Vec<u32> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    for i in 0..b.len() {
        if b[i] != b'1' || (i > 0 && b[i - 1].is_ascii_digit()) {
            continue;
        }
        if !matches!(b.get(i + 1), Some(b'/' | b':')) {
            continue;
        }
        let start = i + 2;
        let end = (start..b.len())
            .find(|&j| !b[j].is_ascii_digit())
            .unwrap_or(b.len());
        if end == start || end - start > 5 {
            continue;
        }
        // A decimal point or comma after the digits means a number, not a scale.
        if matches!(b.get(end), Some(b'.' | b',')) && b.get(end + 1).is_some_and(u8::is_ascii_digit)
        {
            continue;
        }
        if let Ok(n) = text[start..end].parse::<u32>()
            && COMMON.contains(&n)
            && n > 1
        {
            out.push(n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point<Page> {
        Point::new(x, y)
    }

    #[test]
    fn ratios_and_calibration_agree() {
        let r = DrawingScale::ratio(50.0, RatioSource::Declared).unwrap();
        // 1:50: one point is 0.3528 mm of paper, 17.64 mm of building.
        assert!((r.meters_per_point() - 0.017_638_9).abs() < 1e-6);
        // A 3 m wall drawn 170.08 pt long at 1:50.
        let len = 3.0 / r.meters_per_point();
        let c = DrawingScale::calibrated(p(10.0, 20.0), p(10.0, 20.0 + len), 3.0).unwrap();
        assert!((c.denominator() - 50.0).abs() < 1e-9);
        assert_eq!(c.source_name(), "calibrated");
        assert_eq!(r.source_name(), "declared");
    }

    #[test]
    fn invalid_scales_are_refused() {
        for d in [0.0, -50.0, f64::NAN, f64::INFINITY, 0.001, 200_000.0] {
            assert_eq!(
                DrawingScale::ratio(d, RatioSource::Manual),
                Err(ScaleError::Denominator),
                "{d}"
            );
        }
        let o = p(0.0, 0.0);
        assert_eq!(
            DrawingScale::calibrated(o, p(0.5, 0.0), 1.0),
            Err(ScaleError::TooShort)
        );
        assert_eq!(
            DrawingScale::calibrated(o, p(f64::NAN, 0.0), 1.0),
            Err(ScaleError::Point)
        );
        for l in [0.0, -1.0, f64::NAN, 1e9] {
            assert_eq!(
                DrawingScale::calibrated(o, p(100.0, 0.0), l),
                Err(ScaleError::Length),
                "{l}"
            );
        }
        // 1 km over 1 pt is far beyond 1:100 000.
        assert_eq!(
            DrawingScale::calibrated(o, p(1.0, 0.0), 1000.0),
            Err(ScaleError::Denominator)
        );
    }

    #[test]
    fn scale_notes_in_text() {
        assert_eq!(scale_notes("1/50"), [50]);
        assert_eq!(scale_notes("ÖLÇEK:1/100"), [100]);
        assert_eq!(scale_notes("(1:200)"), [200]);
        assert_eq!(scale_notes("M1/50"), [50]);
        for none in ["11/12", "1/3", "1/50.5", "21:50", "1/", "1/123456", "1/1"] {
            assert!(scale_notes(none).is_empty(), "{none}");
        }
    }
}
