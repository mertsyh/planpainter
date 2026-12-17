//! Quality validation of a painted page (task 3.10, QUALITY_METRICS).
//!
//! Measured on the composed image itself (the PNG/TIFF output, with its
//! layers and labels) against the page as rendered, from the same history
//! snapshot, without ground truth, so it works on any plan:
//!
//! - **boundary safety:** no pixel outside the paint areas may change;
//! - **line preservation:** dark pixels (any channel below 200, the
//!   QUALITY_METRICS ink test) must not get lighter, and their total
//!   darkness is reported as a ratio to the original;
//! - **line contrast:** per paint, the difference between its floor and the
//!   lines on and around it, after over before. A dark paint can keep every
//!   line exactly as dark and still hide it (Codex 3D review);
//! - **dark pixels under paint:** those touching unpainted pixels are the
//!   anti-aliased rims of lines (tinted, expected); those with paint on all
//!   four sides are lines, hatching or text the analysis took for floor,
//!   reported as a warning.
//!
//! With the drawing layer hidden the reference is white paper: there are no
//! lines to check (`drawing: false`). The PDF export runs its own check
//! against this composition ([`crate::PdfExport`]).

use crate::paint::{Layers, LegendEntry};
use crate::{Engine, Result};
use planpaint_raster::{Gray8, Rgb8};
use serde::Serialize;
use std::path::Path;

/// A pixel is dark when any channel is below this (QUALITY_METRICS §1.3).
pub const DARK_BELOW: u8 = 200;
/// Larger brightening of a dark pixel counts as a lightened line.
pub const LIGHTEN_TOLERANCE: u8 = 6;
/// Below this share of the original line contrast a paint gets a warning.
/// Grey CAD lines lose about half their contrast under a light paint even
/// though they stay well visible (measured on the private real plan), so
/// the thresholds are low.
pub const CONTRAST_WARN: f64 = 0.35;
/// Below this share the lines are hidden: not safe. A `#303030` floor under
/// black lines keeps about 11 % (task 4.6), visually lost.
pub const CONTRAST_MIN: f64 = 0.2;
pub const QUALITY_VERSION: &str = "planpaint/quality/2";

/// One visible paint.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaintQuality {
    /// As in the legend of [`Engine::compose_layers`].
    pub number: u32,
    pub op: String,
    pub visible_pixels: u64,
    /// Dark pixels under this paint with paint on all four sides.
    pub enclosed_dark_pixels: u64,
    /// Line contrast kept: (floor − lines) after over before, where lines
    /// are the dark pixels on the paint and bordering it. `None` without
    /// lines or floor.
    pub line_contrast: Option<f64>,
}

/// The result of [`Engine::quality`], also part of every
/// [`crate::Composition`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityReport {
    pub version: &'static str,
    /// 1-based.
    pub page: usize,
    pub dpi: f64,
    /// The project revision measured.
    pub revision: u64,
    /// The drawing layer was shown, so lines were checked.
    pub drawing: bool,
    pub painted_pixels: u64,
    /// Pixels outside every paint area whose colour changed (must be 0).
    pub changed_outside_paint: u64,
    pub dark_pixels: u64,
    /// Dark pixels that got lighter by more than `LIGHTEN_TOLERANCE`
    /// (must be 0).
    pub dark_lightened: u64,
    /// Sum of `765 − (r + g + b)` over dark pixels, output over original;
    /// at least 1 when lines keep their weight.
    pub dark_darkness_ratio: Option<f64>,
    /// Dark pixels inside paint areas next to unpainted pixels (line rims).
    pub dark_rim_painted: u64,
    /// Dark pixels with paint on all four sides.
    pub dark_enclosed_painted: u64,
    pub paints: Vec<PaintQuality>,
    /// Boundary safety and line preservation hold, and no paint keeps less
    /// than `CONTRAST_MIN` of its line contrast.
    pub safe: bool,
    pub warnings: Vec<String>,
}

/// Grey from which a pixel is paper for the floor side of line contrast
/// (the paint's ink bleed stops below it).
const PAPER_FROM: u8 = 250;

fn dark(p: [u8; 3]) -> bool {
    p.iter().any(|&v| v < DARK_BELOW)
}

fn sum(p: [u8; 3]) -> u64 {
    p.iter().map(|&v| u64::from(v)).sum()
}

/// Per paint: sums of channel sums and counts, before and after, for its
/// floor and its lines.
#[derive(Default, Clone, Copy)]
struct Contrast {
    floor: [u64; 2],
    floor_n: u64,
    line: [u64; 2],
    line_n: u64,
}

impl Contrast {
    fn kept(&self) -> Option<f64> {
        if self.floor_n == 0 || self.line_n == 0 {
            return None;
        }
        let mean = |s: u64, n: u64| s as f64 / n as f64;
        let before = mean(self.floor[0], self.floor_n) - mean(self.line[0], self.line_n);
        let after = mean(self.floor[1], self.floor_n) - mean(self.line[1], self.line_n);
        (before > 0.0).then(|| after.max(0.0) / before)
    }
}

/// Measures a composed page (see the module docs). `base` is the grey page
/// the paints were composed over (white paper when the drawing is hidden),
/// `top` the 1-based legend index per pixel (0 unpainted), `out` the image.
#[allow(clippy::too_many_arguments)]
pub(crate) fn measure(
    page: usize,
    revision: u64,
    dpi: f64,
    layers: Layers,
    base: &Gray8,
    top: &[u32],
    legend: &[LegendEntry],
    out: &Rgb8,
) -> QualityReport {
    let (w, h) = (base.width() as usize, base.height() as usize);
    let mut r = QualityReport {
        version: QUALITY_VERSION,
        page: page + 1,
        dpi,
        revision,
        drawing: layers.drawing,
        painted_pixels: 0,
        changed_outside_paint: 0,
        dark_pixels: 0,
        dark_lightened: 0,
        dark_darkness_ratio: None,
        dark_rim_painted: 0,
        dark_enclosed_painted: 0,
        paints: legend
            .iter()
            .map(|e| PaintQuality {
                number: e.number,
                op: e.op.clone(),
                visible_pixels: 0,
                enclosed_dark_pixels: 0,
                line_contrast: None,
            })
            .collect(),
        safe: false,
        warnings: Vec::new(),
    };
    let mut contrast = vec![Contrast::default(); legend.len()];
    let slot = |t: u32| (t as usize).checked_sub(1).filter(|&k| k < legend.len());
    let (mut before, mut after) = (0u64, 0u64);
    for (i, (&g, &o)) in base.data().iter().zip(out.data()).enumerate() {
        let original = [g; 3];
        let t = top[i];
        let (x, y) = (i % w, i / w);
        let neighbours = [
            (x > 0).then(|| i - 1),
            (x + 1 < w).then(|| i + 1),
            (y > 0).then(|| i - w),
            (y + 1 < h).then(|| i + w),
        ];
        if t == 0 {
            r.changed_outside_paint += u64::from(o != original);
        } else {
            r.painted_pixels += 1;
            if let Some(k) = slot(t) {
                r.paints[k].visible_pixels += 1;
                // Paper only: paint also reaches the anti-aliased edges of
                // lines, which are neither floor nor dark.
                if g >= PAPER_FROM {
                    let c = &mut contrast[k];
                    c.floor[0] += sum(original);
                    c.floor[1] += sum(o);
                    c.floor_n += 1;
                }
            }
        }
        if !dark(original) {
            continue;
        }
        r.dark_pixels += 1;
        before += 765 - sum(original);
        after += 765 - sum(o);
        if (0..3).any(|k| o[k] > original[k].saturating_add(LIGHTEN_TOLERANCE)) {
            r.dark_lightened += 1;
        }
        // The paint this line pixel belongs to or borders.
        let owner = if t != 0 {
            slot(t)
        } else {
            neighbours.iter().flatten().find_map(|&j| slot(top[j]))
        };
        if let Some(k) = owner {
            let c = &mut contrast[k];
            c.line[0] += sum(original);
            c.line[1] += sum(o);
            c.line_n += 1;
        }
        if t != 0 {
            let enclosed = neighbours.iter().all(|n| n.is_some_and(|j| top[j] != 0));
            if enclosed {
                r.dark_enclosed_painted += 1;
                if let Some(k) = slot(t) {
                    r.paints[k].enclosed_dark_pixels += 1;
                }
            } else {
                r.dark_rim_painted += 1;
            }
        }
    }
    for (q, c) in r.paints.iter_mut().zip(&contrast) {
        q.line_contrast = c.kept();
    }
    r.dark_darkness_ratio = (before > 0).then(|| after as f64 / before as f64);
    let hidden = r
        .paints
        .iter()
        .any(|q| q.line_contrast.is_some_and(|c| c < CONTRAST_MIN));
    r.safe = r.changed_outside_paint == 0 && r.dark_lightened == 0 && !hidden;
    if r.changed_outside_paint > 0 {
        r.warnings.push(format!(
            "{} pixels outside the paint areas changed",
            r.changed_outside_paint
        ));
    }
    if r.dark_lightened > 0 {
        r.warnings.push(format!(
            "{} dark pixels got lighter (covered by paint or a label)",
            r.dark_lightened
        ));
    }
    if !r.drawing {
        r.warnings
            .push("the drawing layer is hidden: lines were not checked".into());
    }
    for q in &r.paints {
        if let Some(c) = q.line_contrast.filter(|&c| c < CONTRAST_WARN) {
            r.warnings.push(format!(
                "paint {} ({}): lines keep {:.0} % of their contrast{}; use a lighter colour or \
                 lower opacity",
                q.number,
                q.op,
                c * 100.0,
                if c < CONTRAST_MIN {
                    ", they are hidden"
                } else {
                    ""
                }
            ));
        }
        if q.enclosed_dark_pixels > 0 {
            r.warnings.push(format!(
                "paint {} ({}): {} dark pixels inside its area (faint lines, hatching or text \
                 taken for floor), check the preview",
                q.number, q.op, q.enclosed_dark_pixels
            ));
        }
        if q.visible_pixels == 0 {
            r.warnings.push(format!(
                "paint {} ({}) is not visible (covered by later paints or on a hidden layer)",
                q.number, q.op
            ));
        }
    }
    r
}

impl Engine {
    /// The quality report of one page's painting with the default layers
    /// (see the module docs), at `dpi` or the resolution of its newest
    /// painted analysis. Writes nothing. An export gets the report of its
    /// own image in [`crate::Composition::quality`].
    pub fn quality(
        &self,
        dir: &Path,
        page: usize,
        dpi: Option<u32>,
        budget_bytes: u64,
    ) -> Result<QualityReport> {
        Ok(self
            .compose_layers(dir, page, dpi, Layers::default(), budget_bytes)?
            .quality)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Fill, PaintLayer, paints};
    use std::collections::BTreeMap;

    fn legend() -> Vec<LegendEntry> {
        vec![LegendEntry {
            number: 1,
            op: "op-1".into(),
            layer: PaintLayer::Solid,
            color: None,
            material: None,
            opacity: 1.0,
            visible_pixels: 0,
            label_box: None,
        }]
    }

    // 5 x 3: paint over the middle 3 x 3; a dark pixel in its centre
    // (enclosed) and one on its rim; ink outside on the left.
    #[rustfmt::skip]
    const BASE: [u8; 15] = [
        0, 255, 255, 255, 255,
        0, 150, 100, 255, 255,
        0, 255, 255, 255, 255,
    ];
    #[rustfmt::skip]
    const TOP: [u32; 15] = [
        0, 1, 1, 1, 0,
        0, 1, 1, 1, 0,
        0, 1, 1, 1, 0,
    ];

    fn run(color: [u8; 3], edit: impl FnOnce(&mut Rgb8)) -> QualityReport {
        let base = Gray8::new(5, 3, BASE.to_vec()).unwrap();
        let fills = vec![Fill::Solid(color, 1.0)];
        let textures = BTreeMap::new();
        let raster = paints(&fills, &textures);
        let mut out = planpaint_raster::compose::compose_paints(&base, &TOP, &raster).unwrap();
        edit(&mut out);
        measure(0, 7, 72.0, Layers::default(), &base, &TOP, &legend(), &out)
    }

    #[test]
    fn classes_and_verdict() {
        let r = run([200, 100, 50], |_| {});
        assert_eq!((r.painted_pixels, r.changed_outside_paint), (9, 0));
        assert_eq!((r.dark_pixels, r.dark_lightened), (5, 0));
        assert_eq!((r.dark_rim_painted, r.dark_enclosed_painted), (1, 1));
        assert_eq!(r.paints[0].visible_pixels, 9);
        assert!(r.dark_darkness_ratio.unwrap() >= 1.0);
        let c = r.paints[0].line_contrast.unwrap();
        assert!((0.4..0.6).contains(&c), "{c}");
        assert!(r.safe);
        // The enclosed pixel.
        assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);

        // Negative controls: a changed pixel outside, a lightened line.
        let r = run([200, 100, 50], |out| {
            out.set(4, 0, [250, 250, 250]).unwrap();
            out.set(0, 1, [40, 40, 40]).unwrap();
        });
        assert_eq!((r.changed_outside_paint, r.dark_lightened), (2, 1));
        assert!(!r.safe);
    }

    #[test]
    fn dark_paint_hides_lines() {
        // Every line stays as dark, yet a near-black floor hides it.
        let r = run([20, 20, 20], |_| {});
        assert_eq!((r.changed_outside_paint, r.dark_lightened), (0, 0));
        assert!(r.paints[0].line_contrast.unwrap() < CONTRAST_MIN);
        assert!(!r.safe);
        // A light paint keeps the lines.
        let r = run([240, 220, 200], |_| {});
        assert!(r.paints[0].line_contrast.unwrap() > CONTRAST_WARN);
        assert!(r.safe, "{:?}", r.warnings);
    }
}
