//! Delivery checks (task Q4): what a painter must look at before export,
//! per region of the page's newest analysis, on the painted grid at the
//! analysis resolution:
//!
//! - **unpainted regions:** rooms, stairs and walls of a useful size and
//!   every piece of furniture that is neither painted nor protected
//!   (white furniture, a forgotten room);
//! - **white islands:** small unpainted paper shapes that are not regions
//!   (below the analysis's minimum area) with paint all around them;
//! - **mixed kinds:** a kind painted with more than one fill where the
//!   style asks for one (every stair one tone); the fills of every kind are
//!   listed so the painter can compare rooms of one kind.
//!
//! A region counts as painted when at least half of its pixels show a
//! visible paint, as protected when at least half are protected (a
//! deliberate white). Strips and symbols are optional and never reported
//! as unpainted.

use crate::paint::{Layers, PaintLayer, Prepared, history_err};
use crate::{Engine, ErrorKind, RegionKind, Result, err, store_err};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

pub const DELIVERY_VERSION: &str = "planpaint/delivery/1";
/// Rooms and stairs smaller than this are not reported unpainted (pt²).
pub const UNPAINTED_MIN_PT2: f64 = 200.0;

/// A region a painter should have painted.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnpaintedRegion {
    pub id: u32,
    pub kind: &'static str,
    pub area_pt2: f64,
    /// Share of its pixels with visible paint.
    pub painted: f64,
}

/// One fill and the regions it covers (by their dominant paint).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FillUse {
    /// `#RRGGBB` or `material <id>`.
    pub fill: String,
    pub regions: Vec<u32>,
}

/// The fills of one kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindFills {
    pub kind: &'static str,
    pub fills: Vec<FillUse>,
}

/// The result of [`Engine::delivery_check`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeliveryReport {
    pub version: &'static str,
    /// 1-based.
    pub page: usize,
    /// Project revision checked.
    pub revision: u64,
    pub analysis_revision: u64,
    pub regions: usize,
    pub painted_regions: usize,
    pub protected_regions: usize,
    pub unpainted: Vec<UnpaintedRegion>,
    pub kinds: Vec<KindFills>,
    /// No unpainted region and no kind that must be one fill painted with
    /// several.
    pub ok: bool,
    /// Small unpainted paper shapes that are not regions (below the
    /// analysis's minimum area) with paint all around them: stools, stair
    /// treads, fixtures left white. Re-analyse with a lower minimum area to
    /// paint them. At most [`MAX_ISLANDS`], largest first.
    pub white_islands: Vec<WhiteIsland>,
    pub white_islands_total: usize,
    pub warnings: Vec<String>,
}

/// An unpainted paper shape inside paint.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WhiteIsland {
    /// [x0, y0, x1, y1] in page points.
    pub bbox_pt: [f64; 4],
    pub area_pt2: f64,
}

pub const MAX_ISLANDS: usize = 50;
/// Islands from this area (pt²): smaller ones are letter counters and
/// line gaps.
pub const ISLAND_MIN_PT2: f64 = 15.0;
pub const ISLAND_MAX_PT2: f64 = 2000.0;
/// Narrower islands are gaps between double lines, not shapes.
pub const ISLAND_MIN_SIDE_PT: f64 = 2.0;
/// Paper is at least this light.
const PAPER_FROM: u8 = 200;
/// Share of the ring around an island (3 pt out) that must be painted.
const ISLAND_RING_PAINTED: f64 = 0.6;

/// Unpainted, unlabelled paper components inside paint (see
/// [`DeliveryReport::white_islands`]).
fn white_islands(
    base: &planpaint_raster::Gray8,
    labels: &planpaint_raster::LabelMap,
    top: &[u32],
    protected: &[u64],
    dpi: f64,
) -> Vec<WhiteIsland> {
    let (w, h) = (base.width() as usize, base.height() as usize);
    let k = 72.0 / dpi;
    let px2 = k * k;
    let is_prot = |i: usize| !protected.is_empty() && protected[i / 64] >> (i % 64) & 1 == 1;
    let g = base.data();
    let l = labels.data();
    let candidate = |i: usize| g[i] >= PAPER_FROM && l[i] == 0 && top[i] == 0 && !is_prot(i);
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let ring = (3.0 / k).ceil() as usize;
    for start in 0..w * h {
        if seen[start] || !candidate(start) {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut n, mut border) = (0usize, false);
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            n += 1;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                border = true;
            }
            let mut push = |j: usize| {
                if !seen[j] && candidate(j) {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        let area = n as f64 * px2;
        let thin = ((x1 - x0 + 1).min(y1 - y0 + 1)) as f64 * k < ISLAND_MIN_SIDE_PT;
        if border || thin || !(ISLAND_MIN_PT2..=ISLAND_MAX_PT2).contains(&area) {
            continue;
        }
        // The ring around the box, `ring` pixels out: mostly painted.
        let (rx0, ry0) = (x0.saturating_sub(ring), y0.saturating_sub(ring));
        let (rx1, ry1) = ((x1 + ring).min(w - 1), (y1 + ring).min(h - 1));
        let (mut painted, mut all) = (0usize, 0usize);
        let mut look = |x: usize, y: usize| {
            all += 1;
            if top[y * w + x] != 0 {
                painted += 1;
            }
        };
        for x in rx0..=rx1 {
            look(x, ry0);
            look(x, ry1);
        }
        for y in ry0 + 1..ry1 {
            look(rx0, y);
            look(rx1, y);
        }
        if all > 0 && painted as f64 / all as f64 >= ISLAND_RING_PAINTED {
            out.push(WhiteIsland {
                bbox_pt: [
                    crate::cpt(x0 as f64 * k),
                    crate::cpt(y0 as f64 * k),
                    crate::cpt((x1 + 1) as f64 * k),
                    crate::cpt((y1 + 1) as f64 * k),
                ],
                area_pt2: crate::cpt(area),
            });
        }
    }
    out.sort_by(|a, b| b.area_pt2.total_cmp(&a.area_pt2));
    out
}

/// Kinds the style paints in one fill everywhere.
const ONE_FILL: [RegionKind; 1] = [RegionKind::Stair];

impl Engine {
    /// Checks the painted page against the regions of its newest analysis
    /// (task Q4). Writes nothing.
    pub fn delivery_check(
        &self,
        dir: &Path,
        page: usize,
        budget_bytes: u64,
    ) -> Result<DeliveryReport> {
        let (history, revision) = planpaint_store_fs::load_history_at(dir).map_err(history_err)?;
        let analysis_revision = planpaint_store_fs::list_analyses(dir)
            .map_err(store_err)?
            .iter()
            .filter(|s| s.page == page)
            .map(|s| s.revision)
            .max()
            .ok_or_else(|| {
                err(
                    ErrorKind::Input,
                    format!("page {} has no analysis", page + 1),
                )
            })?;
        let stored = crate::load_stored(dir, Some(analysis_revision))?;
        let report = self.regions(dir, Some(analysis_revision))?;
        let layers = Layers {
            annotations: false,
            ..Layers::default()
        };
        let Prepared {
            top,
            legend,
            protected,
            base,
            ..
        } = self.prepare(
            dir,
            &history,
            page,
            Some(stored.dpi.round() as u32),
            layers,
            0,
            budget_bytes,
        )?;
        let labels = &stored.labels;
        if (base.width(), base.height()) != (labels.width(), labels.height()) {
            return Err(err(
                ErrorKind::Engine,
                "the painted grid does not match the analysis canvas",
            ));
        }
        // Per region: pixels, protected pixels, and pixels per paint.
        let n = stored.regions.len() + 1;
        let mut total = vec![0u64; n];
        let mut prot = vec![0u64; n];
        let mut by_paint: Vec<BTreeMap<u32, u64>> = vec![BTreeMap::new(); n];
        for (i, (&label, &t)) in labels.data().iter().zip(&top).enumerate() {
            let l = label as usize;
            if l == 0 || l >= n {
                continue;
            }
            total[l] += 1;
            if !protected.is_empty() && protected[i / 64] >> (i % 64) & 1 == 1 {
                prot[l] += 1;
            } else if t != 0 {
                *by_paint[l].entry(t).or_default() += 1;
            }
        }
        let fill_name = |t: u32| {
            legend
                .get(t as usize - 1)
                .map_or_else(String::new, |e| match e.layer {
                    PaintLayer::Solid => e.color.clone().unwrap_or_default().to_uppercase(),
                    PaintLayer::Material => {
                        format!("material {}", e.material.clone().unwrap_or_default())
                    }
                })
        };
        let mut unpainted = Vec::new();
        let mut kinds: BTreeMap<&'static str, BTreeMap<String, Vec<u32>>> = BTreeMap::new();
        let (mut painted_regions, mut protected_regions) = (0, 0);
        for r in &report.regions {
            let id = r.id as usize;
            let all = total.get(id).copied().unwrap_or(0).max(1) as f64;
            let painted: u64 = by_paint[id].values().sum();
            let share = painted as f64 / all;
            if prot[id] as f64 / all >= 0.5 {
                protected_regions += 1;
                continue;
            }
            if share >= 0.5 {
                painted_regions += 1;
                let (&dominant, _) = by_paint[id]
                    .iter()
                    .max_by_key(|&(_, c)| *c)
                    .expect("painted");
                kinds
                    .entry(r.kind.name())
                    .or_default()
                    .entry(fill_name(dominant))
                    .or_default()
                    .push(r.id);
                continue;
            }
            let report = match r.kind {
                RegionKind::Room | RegionKind::Stair | RegionKind::Wall => {
                    r.area_pt2 >= UNPAINTED_MIN_PT2
                }
                RegionKind::Furniture => true,
                RegionKind::Strip | RegionKind::Symbol => false,
            };
            if report {
                unpainted.push(UnpaintedRegion {
                    id: r.id,
                    kind: r.kind.name(),
                    area_pt2: r.area_pt2,
                    painted: crate::cpt(share),
                });
            }
        }
        let mut warnings = Vec::new();
        let mut by_kind: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
        for u in &unpainted {
            by_kind.entry(u.kind).or_default().push(u.id);
        }
        for (kind, ids) in &by_kind {
            warnings.push(format!("{} unpainted {kind} region(s): {ids:?}", ids.len()));
        }
        let mut islands = white_islands(&base, labels, &top, &protected, stored.dpi);
        let islands_total = islands.len();
        islands.truncate(MAX_ISLANDS);
        if islands_total > 0 {
            warnings.push(format!(
                "{islands_total} small white shape(s) inside paint that are not regions (stools, treads, fixtures?): analyse with a lower minimum area to paint them"
            ));
        }
        let mut mixed = false;
        for kind in ONE_FILL {
            if let Some(fills) = kinds.get(kind.name())
                && fills.len() > 1
            {
                mixed = true;
                let list: Vec<String> = fills
                    .iter()
                    .map(|(f, ids)| format!("{f} {ids:?}"))
                    .collect();
                warnings.push(format!(
                    "{} regions are painted with {} fills (one expected): {}",
                    kind.name(),
                    fills.len(),
                    list.join(", ")
                ));
            }
        }
        Ok(DeliveryReport {
            version: DELIVERY_VERSION,
            page: page + 1,
            revision,
            analysis_revision,
            regions: report.regions.len(),
            painted_regions,
            protected_regions,
            ok: unpainted.is_empty() && !mixed && islands_total == 0,
            white_islands: islands,
            white_islands_total: islands_total,
            unpainted,
            kinds: kinds
                .into_iter()
                .map(|(kind, fills)| KindFills {
                    kind,
                    fills: fills
                        .into_iter()
                        .map(|(fill, regions)| FillUse { fill, regions })
                        .collect(),
                })
                .collect(),
            warnings,
        })
    }
}
