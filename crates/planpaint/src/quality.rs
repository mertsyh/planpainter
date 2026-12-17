//! Quality validation of a painted page (task 3.10, QUALITY_METRICS).
//!
//! Measured on the reference composition (the PNG/TIFF output) against the
//! page as rendered, without ground truth, so it works on any plan:
//!
//! - **boundary safety:** no pixel outside the paint areas may change;
//! - **line preservation:** dark pixels (any channel below 200, the
//!   QUALITY_METRICS ink test) must not get lighter, and their total
//!   darkness is reported as a ratio to the original;
//! - **dark pixels under paint:** dark pixels inside a paint area. Those
//!   touching unpainted pixels are the anti-aliased rims of lines (tinted by
//!   Multiply, expected); those with paint on all four sides are lines,
//!   hatching or text the analysis took for floor, reported as a warning.
//!
//! The PDF export runs its own check against this composition
//! ([`crate::PdfExport`]), so the two together cover the exported PDF.

use crate::paint::{Layers, Prepared, history_err, paints};
use crate::{Engine, ErrorKind, Result, err};
use serde::Serialize;
use std::path::Path;

/// A pixel is dark when any channel is below this (QUALITY_METRICS §1.3).
pub const DARK_BELOW: u8 = 200;
/// Larger brightening of a dark pixel counts as a lightened line.
pub const LIGHTEN_TOLERANCE: u8 = 6;
pub const QUALITY_VERSION: &str = "planpaint/quality/1";

/// One visible paint.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PaintQuality {
    /// As in the legend of [`Engine::compose_layers`].
    pub number: u32,
    pub op: String,
    pub visible_pixels: u64,
    /// Dark pixels under this paint with paint on all four sides.
    pub enclosed_dark_pixels: u64,
}

/// The result of [`Engine::quality`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityReport {
    pub version: &'static str,
    /// 1-based.
    pub page: usize,
    pub dpi: f64,
    /// The project revision measured.
    pub revision: u64,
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
    /// Boundary safety and line preservation hold.
    pub safe: bool,
    pub warnings: Vec<String>,
}

fn dark(p: [u8; 3]) -> bool {
    p.iter().any(|&v| v < DARK_BELOW)
}

fn sum(p: [u8; 3]) -> u64 {
    p.iter().map(|&v| u64::from(v)).sum()
}

/// Measures a composed page (see the module docs).
fn measure(
    page: usize,
    revision: u64,
    p: &Prepared,
    out: &planpaint_raster::Rgb8,
) -> QualityReport {
    let (w, h) = (p.base.width() as usize, p.base.height() as usize);
    let top = &p.top;
    let mut r = QualityReport {
        version: QUALITY_VERSION,
        page: page + 1,
        dpi: p.dpi,
        revision,
        painted_pixels: 0,
        changed_outside_paint: 0,
        dark_pixels: 0,
        dark_lightened: 0,
        dark_darkness_ratio: None,
        dark_rim_painted: 0,
        dark_enclosed_painted: 0,
        paints: p
            .legend
            .iter()
            .map(|e| PaintQuality {
                number: e.number,
                op: e.op.clone(),
                visible_pixels: 0,
                enclosed_dark_pixels: 0,
            })
            .collect(),
        safe: false,
        warnings: Vec::new(),
    };
    let (mut before, mut after) = (0u64, 0u64);
    for (i, (&g, &o)) in p.base.data().iter().zip(out.data()).enumerate() {
        let original = [g; 3];
        let t = top[i];
        if t == 0 {
            r.changed_outside_paint += u64::from(o != original);
        } else {
            r.painted_pixels += 1;
            if let Some(q) = r.paints.get_mut(t as usize - 1) {
                q.visible_pixels += 1;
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
        if t != 0 {
            let (x, y) = (i % w, i / w);
            let enclosed = x > 0
                && y > 0
                && x + 1 < w
                && y + 1 < h
                && [i - 1, i + 1, i - w, i + w].iter().all(|&j| top[j] != 0);
            if enclosed {
                r.dark_enclosed_painted += 1;
                if let Some(q) = r.paints.get_mut(t as usize - 1) {
                    q.enclosed_dark_pixels += 1;
                }
            } else {
                r.dark_rim_painted += 1;
            }
        }
    }
    r.dark_darkness_ratio = (before > 0).then(|| after as f64 / before as f64);
    r.safe = r.changed_outside_paint == 0 && r.dark_lightened == 0;
    if r.changed_outside_paint > 0 {
        r.warnings.push(format!(
            "{} pixels outside the paint areas changed",
            r.changed_outside_paint
        ));
    }
    if r.dark_lightened > 0 {
        r.warnings
            .push(format!("{} dark pixels got lighter", r.dark_lightened));
    }
    for q in &r.paints {
        if q.enclosed_dark_pixels > 0 {
            r.warnings.push(format!(
                "paint {} ({}): {} dark pixels inside its area (faint lines, hatching or text \
                 taken for floor); they stay visible under Multiply, check the preview",
                q.number, q.op, q.enclosed_dark_pixels
            ));
        }
        if q.visible_pixels == 0 {
            r.warnings.push(format!(
                "paint {} ({}) is covered by later paints everywhere",
                q.number, q.op
            ));
        }
    }
    r
}

impl Engine {
    /// The quality report of one page's painting (see the module docs), at
    /// `dpi` or the resolution of its newest painted analysis. Writes
    /// nothing.
    pub fn quality(
        &self,
        dir: &Path,
        page: usize,
        dpi: Option<u32>,
        budget_bytes: u64,
    ) -> Result<QualityReport> {
        let (history, revision) = planpaint_store_fs::load_history_at(dir).map_err(history_err)?;
        // Beside the index grid: the grey page and the composed image.
        let p = self.prepare(dir, &history, page, dpi, Layers::default(), 4, budget_bytes)?;
        let raster = paints(&p.fills, &p.textures);
        let out = planpaint_raster::compose::compose_paints(&p.base, &p.top, &raster)
            .map_err(|e| err(ErrorKind::Engine, e))?;
        Ok(measure(page, revision, &p, &out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Fill, LegendEntry, PaintLayer};
    use std::collections::BTreeMap;

    fn prepared(base: Vec<u8>, top: Vec<u32>, w: u32) -> Prepared {
        let h = base.len() as u32 / w;
        Prepared {
            dpi: 72.0,
            base: planpaint_raster::Gray8::new(w, h, base).unwrap(),
            top,
            fills: vec![Fill::Solid([200, 100, 50], 1.0)],
            textures: BTreeMap::new(),
            legend: vec![LegendEntry {
                number: 1,
                op: "op-1".into(),
                layer: PaintLayer::Solid,
                color: None,
                material: None,
                opacity: 1.0,
                visible_pixels: 0,
                label_box: None,
            }],
        }
    }

    #[test]
    fn classes_and_verdict() {
        // 5 x 3: paint over the middle 3 x 3; a dark pixel in its centre
        // (enclosed) and one on its rim; ink outside on the left.
        #[rustfmt::skip]
        let base = vec![
            0, 255, 255, 255, 255,
            0, 150, 100, 255, 255,
            0, 255, 255, 255, 255,
        ];
        #[rustfmt::skip]
        let top = vec![
            0, 1, 1, 1, 0,
            0, 1, 1, 1, 0,
            0, 1, 1, 1, 0,
        ];
        let p = prepared(base, top, 5);
        let raster = paints(&p.fills, &p.textures);
        let out = planpaint_raster::compose::compose_paints(&p.base, &p.top, &raster).unwrap();
        let r = measure(0, 7, &p, &out);
        assert_eq!((r.painted_pixels, r.changed_outside_paint), (9, 0));
        assert_eq!((r.dark_pixels, r.dark_lightened), (5, 0));
        assert_eq!((r.dark_rim_painted, r.dark_enclosed_painted), (1, 1));
        assert_eq!(r.paints[0].visible_pixels, 9);
        assert!(r.dark_darkness_ratio.unwrap() >= 1.0);
        assert!(r.safe);
        assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);

        // Negative controls: a changed pixel outside, a lightened line.
        let mut bad = out.clone();
        bad.set(4, 0, [250, 250, 250]).unwrap();
        bad.set(0, 1, [40, 40, 40]).unwrap();
        let r = measure(0, 7, &p, &bad);
        assert_eq!((r.changed_outside_paint, r.dark_lightened), (2, 1));
        assert!(!r.safe);
    }
}
