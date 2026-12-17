//! Drawing scale per page (task 3.4, D-023).

use crate::paint::history_err;
use crate::{Engine, ErrorKind, Result, err, pdf_err};
use planpaint_domain::{Actor, DrawingScale, OperationKind, Point, RatioSource, scale_notes};
use serde::Serialize;
use std::path::Path;

/// Most scale hints reported for a page.
pub const MAX_SCALE_HINTS: usize = 100;
/// Longest word text reported with a hint, in characters.
pub const MAX_HINT_TEXT: usize = 64;

/// The active scale of a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScaleReport {
    /// The operation that set it.
    pub op: String,
    /// Project revision after the write; only on the write's report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    pub page: usize,
    /// `declared`, `detected`, `manual` or `calibrated`.
    pub source: &'static str,
    /// The `N` of `1 : N`.
    pub denominator: f64,
    /// Real metres per canonical page point.
    pub meters_per_point: f64,
    /// For a calibration: the two page points and the real length.
    pub calibration: Option<([f64; 2], [f64; 2], f64)>,
}

/// A scale note found in the page text, for example `1/50`. A hint only:
/// a sheet can hold several drawings at different scales.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScaleHint {
    pub text: String,
    pub denominator: u32,
    /// [x0, y0, x1, y1] of the word, canonical page points.
    pub bbox_pt: [f64; 4],
}

fn report(op: String, page: usize, scale: &DrawingScale) -> ScaleReport {
    ScaleReport {
        op,
        revision: None,
        page,
        source: scale.source_name(),
        denominator: scale.denominator(),
        meters_per_point: scale.meters_per_point(),
        calibration: match *scale {
            DrawingScale::Calibrated { from, to, length_m } => {
                Some(([from.x, from.y], [to.x, to.y], length_m))
            }
            DrawingScale::Ratio { .. } => None,
        },
    }
}

/// Builds a calibration: `length_m` metres between two page points.
pub fn calibration(from: [f64; 2], to: [f64; 2], length_m: f64) -> Result<DrawingScale> {
    DrawingScale::calibrated(
        Point::new(from[0], from[1]),
        Point::new(to[0], to[1]),
        length_m,
    )
    .map_err(|e| err(ErrorKind::Input, e))
}

/// Builds a ratio scale `1 : denominator`.
pub fn ratio(denominator: f64, source: RatioSource) -> Result<DrawingScale> {
    DrawingScale::ratio(denominator, source).map_err(|e| err(ErrorKind::Input, e))
}

/// The active scale of `page`, if one is set.
pub fn page_scale(dir: &Path, page: usize) -> Result<Option<ScaleReport>> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    Ok(scale_in(&history, page))
}

/// The active scale of `page` in a loaded history.
pub(crate) fn scale_in(history: &planpaint_domain::History, page: usize) -> Option<ScaleReport> {
    history
        .active()
        .into_iter()
        .rev()
        .find_map(|op| match &op.kind {
            OperationKind::SetScale { page: p, scale } if *p as usize == page => {
                Some(report(op.id.to_string(), page, scale))
            }
            _ => None,
        })
}

impl Engine {
    /// Records the drawing scale of `page`. Undo restores the previous one.
    pub fn set_scale(
        &self,
        dir: &Path,
        actor: Actor,
        page: usize,
        scale: DrawingScale,
        expected_revision: Option<u64>,
    ) -> Result<ScaleReport> {
        let (_, bytes) = crate::open_with_source(dir)?;
        let count = self.with_doc(bytes, |doc| self.worker.page_count(doc).map_err(pdf_err))?;
        if page >= count {
            return Err(crate::Error {
                page_out_of_range: Some((page, count)),
                ..err(ErrorKind::Input, format!("page {page} out of range"))
            });
        }
        let page32 = u32::try_from(page).map_err(|_| err(ErrorKind::Input, "page too large"))?;
        let (op, revision) = planpaint_store_fs::append(
            dir,
            actor,
            OperationKind::SetScale {
                page: page32,
                scale,
            },
            expected_revision,
        )
        .map_err(history_err)?;
        Ok(ScaleReport {
            revision: Some(revision),
            ..report(op.to_string(), page, &scale)
        })
    }

    /// Scale notes such as `1/50` in the page text, in text order: at most
    /// [`MAX_SCALE_HINTS`], one per word, with the word cut to
    /// [`MAX_HINT_TEXT`] characters (Codex 3B review).
    pub fn scale_hints(&self, dir: &Path, page: usize) -> Result<Vec<ScaleHint>> {
        let words = self.evidence(dir, page)?.words();
        Ok(words
            .into_iter()
            .filter_map(|w| {
                let d = *scale_notes(&w.text).first()?;
                Some(ScaleHint {
                    text: w.text.chars().take(MAX_HINT_TEXT).collect(),
                    denominator: d,
                    bbox_pt: w.bbox,
                })
            })
            .take(MAX_SCALE_HINTS)
            .collect())
    }
}
