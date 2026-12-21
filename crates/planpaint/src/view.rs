//! A stored analysis held in memory for interactive clients (task G0.1).
//!
//! A desktop viewport asks "which region is under the cursor?" on every
//! mouse move, so the label map is loaded once into a [`RegionView`] and
//! queried without touching the disk or PDFium. Coordinates are canonical
//! page points (ADR 0001); a point maps to the canvas pixel that contains
//! it at the analysis resolution.

use crate::{ErrorKind, Result, err, load_stored};
use planpaint_raster::LabelMap;
use planpaint_raster::trace;
use planpaint_vision::Regions;
use std::path::Path;

/// Most boundary edges one outline may trace (about 100 MB of tracing
/// state); larger requests are refused rather than stalling a viewport.
pub const MAX_OUTLINE_EDGES: u64 = 1_000_000;

/// How a box selects regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSelect {
    /// Regions whose pixels all lie inside the box.
    Inside,
    /// Regions with at least one pixel inside the box.
    Touching,
}

/// One analysis of one page, ready for hit testing and outlines.
#[derive(Clone, Debug)]
pub struct RegionView {
    revision: u64,
    page: usize,
    dpi: f64,
    labels: LabelMap,
    regions: Regions,
}

/// One stored analysis, as listed for a client (task G2).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct AnalysisInfo {
    pub revision: u64,
    /// 0-based page index.
    pub page: usize,
    pub dpi: f64,
    /// Segmentation parameters (includes the minimum region area).
    pub parameters: String,
    /// Barriers as [x0, y0, x1, y1] in page points, as the report gives them.
    pub barriers: Vec<[f64; 4]>,
    /// Regions found by segmentation, including those the report leaves out
    /// (too small, or touching the page border).
    pub region_count: usize,
}

/// Every stored analysis of the project, oldest first. Reads records only
/// (no label maps) and needs no PDF engine.
pub fn analyses(dir: &Path) -> Result<Vec<AnalysisInfo>> {
    Ok(planpaint_store_fs::list_analyses(dir)
        .map_err(crate::store_err)?
        .into_iter()
        .map(|s| AnalysisInfo {
            revision: s.revision,
            page: s.page,
            dpi: s.dpi,
            parameters: s.parameters,
            barriers: planpaint_domain::barrier_geometry(&s.barriers),
            region_count: s.region_count,
        })
        .collect())
}

/// Loads the analysis `revision` (the newest if `None`) for interactive use.
/// Needs no PDF engine.
pub fn region_view(dir: &Path, revision: Option<u64>) -> Result<RegionView> {
    let s = load_stored(dir, revision)?;
    Ok(RegionView {
        revision: s.revision,
        page: s.page,
        dpi: s.dpi,
        labels: s.labels,
        regions: s.regions,
    })
}

impl RegionView {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// 0-based page index.
    pub fn page(&self) -> usize {
        self.page
    }

    pub fn dpi(&self) -> f64 {
        self.dpi
    }

    /// Canvas size in pixels at [`Self::dpi`].
    pub fn size_px(&self) -> (u32, u32) {
        (self.labels.width(), self.labels.height())
    }

    /// The label of every canvas pixel, row by row ([`Self::size_px`]): 0 is
    /// ink or paper outside every region, otherwise a region id. Labels of
    /// regions that were not kept may appear; [`Self::hit_test`] skips them.
    /// For drawing region boundaries on screen (task G2).
    pub fn labels(&self) -> &[u32] {
        self.labels.data()
    }

    /// Whether `id` is a kept region of this analysis.
    pub fn is_region(&self, id: u32) -> bool {
        self.live(id)
    }

    fn px(&self, v: f64) -> f64 {
        v * self.dpi / 72.0
    }

    fn pt(&self, v: u32) -> f64 {
        f64::from(v) * 72.0 / self.dpi
    }

    fn live(&self, id: u32) -> bool {
        id != 0
            && self
                .regions
                .as_slice()
                .get(id as usize - 1)
                .is_some_and(|r| r.kept && r.area > 0)
    }

    /// The region whose own pixels contain the page point (the deepest one:
    /// a chair, not the room around it), or `None` on ink, paper outside
    /// every region, or off the canvas.
    pub fn hit_test(&self, x_pt: f64, y_pt: f64) -> Option<u32> {
        let (x, y) = (self.px(x_pt), self.px(y_pt));
        if !(x.is_finite() && y.is_finite()) || x < 0.0 || y < 0.0 {
            return None;
        }
        let id = self.labels.get(x as u32, y as u32)?;
        self.live(id).then_some(id)
    }

    /// `id` and its enclosing regions, innermost first: what repeated clicks
    /// at one point walk through.
    pub fn ancestors(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut at = Some(id);
        while let Some(i) = at.filter(|&i| self.live(i)) {
            out.push(i);
            at = self.regions.as_slice()[i as usize - 1].parent;
        }
        out
    }

    /// Regions selected by the box `[x0, y0, x1, y1]` in page points,
    /// ascending by id.
    pub fn hit_test_rect(&self, bbox_pt: [f64; 4], mode: BoxSelect) -> Vec<u32> {
        let (w, h) = self.size_px();
        let clamp = |v: f64, max: u32| {
            if v.is_nan() {
                0
            } else {
                v.clamp(0.0, f64::from(max)) as u32
            }
        };
        let [a, b, c, d] = bbox_pt;
        // An empty box (a click without a drag) selects nothing.
        if !((a - c).abs() > 0.0 && (b - d).abs() > 0.0) {
            return Vec::new();
        }
        let x0 = clamp(self.px(a.min(c)).floor(), w);
        let y0 = clamp(self.px(b.min(d)).floor(), h);
        let x1 = clamp(self.px(a.max(c)).ceil(), w);
        let y1 = clamp(self.px(b.max(d)).ceil(), h);
        if x0 >= x1 || y0 >= y1 {
            return Vec::new();
        }
        match mode {
            BoxSelect::Inside => self
                .regions
                .as_slice()
                .iter()
                .filter(|r| self.live(r.id))
                .filter(|r| {
                    r.bbox[0] >= x0 && r.bbox[1] >= y0 && r.bbox[2] <= x1 && r.bbox[3] <= y1
                })
                .map(|r| r.id)
                .collect(),
            BoxSelect::Touching => {
                let mut seen = vec![false; self.regions.len() + 1];
                let data = self.labels.data();
                for y in y0..y1 {
                    let row = &data[(y * w) as usize..((y + 1) * w) as usize];
                    for &l in &row[x0 as usize..x1 as usize] {
                        seen[l as usize] = true;
                    }
                }
                (1..seen.len() as u32)
                    .filter(|&id| seen[id as usize] && self.live(id))
                    .collect()
            }
        }
    }

    /// The outline of region `id` as closed rings in page points (outer
    /// rings clockwise on screen, holes counter-clockwise), along pixel
    /// edges. With `children`, the pixels of every region it encloses count
    /// too, so a room is outlined without holes for its furniture.
    pub fn outline(&self, id: u32, children: bool) -> Result<Vec<Vec<[f64; 2]>>> {
        if !self.live(id) {
            return Err(err(
                ErrorKind::Input,
                format!(
                    "region {id} is not a kept region of analysis {}",
                    self.revision
                ),
            ));
        }
        let n = self.regions.len();
        let mut member = vec![false; n + 1];
        member[id as usize] = true;
        let mut bbox = self.regions.as_slice()[id as usize - 1].bbox;
        if children {
            for r in self.regions.as_slice() {
                if self.ancestors(r.id).contains(&id) {
                    member[r.id as usize] = true;
                    bbox = [
                        bbox[0].min(r.bbox[0]),
                        bbox[1].min(r.bbox[1]),
                        bbox[2].max(r.bbox[2]),
                        bbox[3].max(r.bbox[3]),
                    ];
                }
            }
        }
        let w = self.labels.width();
        let data = self.labels.data();
        let inside = |x: u32, y: u32| member[data[(y * w + x) as usize] as usize];
        let edges = trace::edge_count(bbox, inside);
        if edges > MAX_OUTLINE_EDGES {
            return Err(err(
                ErrorKind::Input,
                format!(
                    "the outline of region {id} has {edges} edges, more than {MAX_OUTLINE_EDGES}"
                ),
            ));
        }
        Ok(trace::outline(bbox, inside)
            .into_iter()
            .map(|ring| {
                ring.into_iter()
                    .map(|[x, y]| [self.pt(x), self.pt(y)])
                    .collect()
            })
            .collect())
    }
}
