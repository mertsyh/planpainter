//! PDF overlay export with reopen and alignment validation (task 3.9,
//! ADR 0002).
//!
//! What is painted is the composition's visible area of each paint (the
//! same index grid the PNG export uses, so later paints replace earlier
//! ones and ink is never covered). Each area becomes an exact pixel-edge
//! outline at the composition dpi (`planpaint_raster::trace`), so the
//! outline is always a faithful representation of the mask:
//!
//! - solid paints are vector fills with `/BM /Multiply`;
//! - material paints are the texture as an RGB image at the composition
//!   dpi, clipped by the outline, with `/Multiply` or, for the `normal`
//!   blend, `/Darken` (which equals the PNG's `min(mix, page)`).
//!
//! The PDF is checked before it is written: the original bytes must be a
//! prefix, PDFium must reopen it with the same page count and geometry, and
//! each painted page is re-rendered in colour and compared, by pixel class,
//! with the reference composition over the source page rendered in colour
//! (CAD plots often have coloured pens, which the grey PNG pipeline drops) (QUALITY_METRICS §1.3: core pixels
//! have a uniform `(2r+1)²` neighbourhood, `r = max(1, floor(dpi / 75))`).

use crate::paint::{Fill, Layers, Prepared, history_err, paints};
use crate::{Engine, ErrorKind, Result, err, open_with_source, pdf_err, store_err};
use planpaint_domain::{OperationKind, Window};
use planpaint_pdf_export::{Blend, Item, PageOverlay};
use planpaint_raster::compose::PatternBlend;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Largest channel difference counted as a match (QUALITY_METRICS §1.3).
pub const TOLERANCE: u8 = 6;
/// Largest share of failing core pixels a page may have, per mille.
pub const MAX_FAILING_PER_MILLE: u64 = 1;

/// Texture images are drawn this many pixels inside their box (see
/// [`items`]); the clip outline stays exact.
const IMAGE_INSET: f64 = 0.01;

/// Per-page result of the re-render comparison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageCheck {
    /// 1-based.
    pub page: usize,
    pub dpi: f64,
    pub fills: usize,
    pub images: usize,
    /// Painted pixels with a uniform neighbourhood.
    pub area_core: u64,
    /// Of those, pixels off the reference by more than the tolerance.
    pub area_core_failures: u64,
    /// Largest channel error on painted core pixels.
    pub area_core_max_error: u8,
    /// Unpainted pixels (paper and ink) with a uniform neighbourhood.
    pub outside_core: u64,
    /// Of those, pixels the export changed by more than the tolerance.
    pub outside_core_changed: u64,
    /// Pixels near a paint boundary.
    pub edge: u64,
    pub edge_failures: u64,
    /// Both failure shares are within `MAX_FAILING_PER_MILLE`.
    pub aligned: bool,
}

/// The result of [`Engine::export_pdf`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PdfExport {
    pub path: String,
    /// The project revision whose history was exported.
    pub revision: u64,
    pub source_bytes: u64,
    pub output_bytes: u64,
    /// The source carries a digital signature; it stays valid for the
    /// signed revision only.
    pub signed_source: bool,
    /// Textures are embedded as raster images at the composition dpi.
    pub rasterized_textures: bool,
    pub pages: Vec<PageCheck>,
    /// Every page is aligned.
    pub aligned: bool,
}

/// Output pixels per uniform-neighbourhood radius at `dpi`.
fn core_radius(dpi: f64) -> u32 {
    ((dpi / 75.0).floor() as u32).max(1)
}

/// Whether each pixel's `(2r+1)²` neighbourhood lies on the image and has
/// one index throughout (separable: horizontal runs, then vertical runs).
fn core_mask(top: &[u32], w: u32, h: u32, r: u32) -> Vec<bool> {
    let (w, h, r) = (w as usize, h as usize, r as usize);
    let mut row_ok = vec![false; top.len()];
    for y in 0..h {
        let row = &top[y * w..][..w];
        let mut s = 0;
        while s < w {
            let mut e = s + 1;
            while e < w && row[e] == row[s] {
                e += 1;
            }
            for x in s..e {
                row_ok[y * w + x] = x >= s + r && x + r < e;
            }
            s = e;
        }
    }
    let mut core = vec![false; top.len()];
    for x in 0..w {
        let mut s = 0;
        while s < h {
            let ok = |y: usize| row_ok[y * w + x];
            if !ok(s) {
                s += 1;
                continue;
            }
            let v = top[s * w + x];
            let mut e = s + 1;
            while e < h && ok(e) && top[e * w + x] == v {
                e += 1;
            }
            for y in s..e {
                core[y * w + x] = y >= s + r && y + r < e;
            }
            s = e;
        }
    }
    core
}

/// For each index `1..=n`: its bounding box `[x0, y0, x1, y1)`, if any.
fn boxes(top: &[u32], w: u32, n: usize) -> Vec<Option<[u32; 4]>> {
    let mut out: Vec<Option<[u32; 4]>> = vec![None; n];
    for (i, &t) in top.iter().enumerate() {
        if let Some(b) = (t as usize).checked_sub(1).and_then(|k| out.get_mut(k)) {
            let (x, y) = ((i as u32) % w, (i as u32) / w);
            *b = Some(match *b {
                None => [x, y, x + 1, y + 1],
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)],
            });
        }
    }
    out
}

/// The overlay items of one prepared page.
fn items(p: &Prepared) -> Vec<Item> {
    let w = p.base.width();
    let k = 72.0 / p.dpi;
    let raster = paints(&p.fills, &p.textures);
    let mut out = Vec::new();
    for (i, b) in boxes(&p.top, w, p.fills.len()).into_iter().enumerate() {
        let Some(bbox) = b else {
            continue; // covered by later paints everywhere
        };
        let index = i as u32 + 1;
        let area: Vec<Vec<[f64; 2]>> =
            planpaint_raster::trace::outline(bbox, |x, y| p.top[(y * w + x) as usize] == index)
                .into_iter()
                .map(|ring| {
                    ring.into_iter()
                        .map(|[x, y]| [f64::from(x) * k, f64::from(y) * k])
                        .collect()
                })
                .collect();
        match &p.fills[i] {
            Fill::Solid(color, opacity) => out.push(Item::Fill {
                area,
                color: *color,
                opacity: *opacity,
                blend: Blend::Multiply,
            }),
            Fill::Pattern { opacity, blend, .. } => {
                let planpaint_raster::compose::Paint::Pattern(pattern) = raster[i] else {
                    unreachable!("pattern fills map to pattern paints");
                };
                let [x0, y0, x1, y1] = bbox;
                let mut rgb = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 3) as usize);
                for y in y0..y1 {
                    for x in x0..x1 {
                        rgb.extend(pattern.sample(x, y));
                    }
                }
                out.push(Item::Image {
                    area,
                    // Inset by a hundredth of a pixel: PDFium rounds the
                    // image's device box outward, and single-precision
                    // error on an exact edge adds a pixel and stretches the
                    // whole image by one.
                    rect: [
                        (f64::from(x0) + IMAGE_INSET) * k,
                        (f64::from(y0) + IMAGE_INSET) * k,
                        (f64::from(x1) - IMAGE_INSET) * k,
                        (f64::from(y1) - IMAGE_INSET) * k,
                    ],
                    width: x1 - x0,
                    height: y1 - y0,
                    rgb,
                    opacity: *opacity,
                    blend: match blend {
                        PatternBlend::Multiply => Blend::Multiply,
                        PatternBlend::Normal => Blend::Darken,
                    },
                });
            }
        }
    }
    out
}

/// Compares a re-rendered page with the reference composition.
fn check(
    page: usize,
    p: &Prepared,
    source: &planpaint_raster::Rgb8,
    rendered: &planpaint_raster::Rgb8,
    fills: usize,
    images: usize,
) -> Result<PageCheck> {
    let (w, h) = (p.base.width(), p.base.height());
    if (rendered.width(), rendered.height()) != (w, h)
        || (source.width(), source.height()) != (w, h)
    {
        return Err(err(
            ErrorKind::Engine,
            format!(
                "page {}: the exported page renders at another size",
                page + 1
            ),
        ));
    }
    let raster = paints(&p.fills, &p.textures);
    let reference = planpaint_raster::compose::compose_paints_rgb(source, &p.top, &raster)
        .map_err(|e| err(ErrorKind::Engine, e))?;
    let core = core_mask(&p.top, w, h, core_radius(p.dpi));
    let mut c = PageCheck {
        page: page + 1,
        dpi: p.dpi,
        fills,
        images,
        area_core: 0,
        area_core_failures: 0,
        area_core_max_error: 0,
        outside_core: 0,
        outside_core_changed: 0,
        edge: 0,
        edge_failures: 0,
        aligned: false,
    };
    for (i, ((a, b), &t)) in rendered
        .data()
        .iter()
        .zip(reference.data())
        .zip(&p.top)
        .enumerate()
    {
        let e = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
        let bad = u64::from(e > TOLERANCE);
        match (core[i], t != 0) {
            (true, true) => {
                c.area_core += 1;
                c.area_core_failures += bad;
                c.area_core_max_error = c.area_core_max_error.max(e);
            }
            (true, false) => {
                c.outside_core += 1;
                c.outside_core_changed += bad;
            }
            (false, _) => {
                c.edge += 1;
                c.edge_failures += bad;
            }
        }
    }
    let within = |bad: u64, n: u64| bad * 1000 <= n * MAX_FAILING_PER_MILLE;
    c.aligned =
        within(c.area_core_failures, c.area_core) && within(c.outside_core_changed, c.outside_core);
    Ok(c)
}

impl Engine {
    /// Writes `exports/<stem>.pdf`: the source PDF with every page's active
    /// paints as an overlay (see the module docs), composed at `dpi` or,
    /// per page, at the resolution of its newest painted analysis. The
    /// output is reopened and compared before it is written; a misaligned
    /// page is reported (`aligned: false`), not refused.
    pub fn export_pdf(
        &self,
        dir: &Path,
        dpi: Option<u32>,
        stem: &str,
        budget_bytes: u64,
    ) -> Result<PdfExport> {
        let (history, revision) = planpaint_store_fs::load_history_at(dir).map_err(history_err)?;
        let (_, source) = open_with_source(dir)?;
        let analysis_pages: BTreeMap<u64, usize> = planpaint_store_fs::list_analyses(dir)
            .map_err(store_err)?
            .into_iter()
            .map(|s| (s.revision, s.page))
            .collect();
        let painted: BTreeSet<usize> = history
            .active()
            .into_iter()
            .filter(|op| {
                matches!(
                    op.kind,
                    OperationKind::PaintSolid { .. } | OperationKind::PaintMaterial { .. }
                )
            })
            .filter_map(|op| op.kind.targets().first().map(|t| t.analysis_revision))
            .filter_map(|rev| analysis_pages.get(&rev).copied())
            .collect();
        if painted.is_empty() {
            return Err(err(ErrorKind::Input, "nothing is painted"));
        }
        // Beside the index grid: the colour source render and the output
        // render (each BGRx words while rendering, then RGB), the reference
        // composition and the core mask: 3 + 3 + 4 + 3 + 1 bytes a pixel.
        let extra = 14;
        let layers = Layers::default();
        let geometries = self.with_doc(source.clone(), |doc| {
            painted
                .iter()
                .map(|&p| Ok((p, self.worker.inspect(doc, p).map_err(pdf_err)?.geometry)))
                .collect::<Result<BTreeMap<_, _>>>()
        })?;
        let mut overlays = Vec::new();
        let mut counts = Vec::new();
        for &page in &painted {
            let p = self.prepare(dir, &history, page, dpi, layers, extra, budget_bytes)?;
            let items = items(&p);
            let images = items
                .iter()
                .filter(|i| matches!(i, Item::Image { .. }))
                .count();
            counts.push((items.len() - images, images));
            overlays.push(PageOverlay {
                page,
                page_to_user: geometries[&page].page_to_user().m,
                items,
            });
        }
        let rasterized_textures = counts.iter().any(|&(_, i)| i > 0);
        let written = planpaint_pdf_export::write_overlays(&source, &overlays)
            .map_err(|e| err(ErrorKind::Pdf, e))?;
        drop(overlays);

        // Reopen: PDFium and lopdf must agree on the pages, and the pages
        // must keep their geometry; then compare each painted page.
        let checks = self.with_doc(source.clone(), |src| {
            self.with_doc(written.bytes.clone(), |doc| {
                let count = self.worker.page_count(doc).map_err(pdf_err)?;
                if count != self.worker.page_count(src).map_err(pdf_err)? {
                    return Err(err(ErrorKind::Engine, "the export changed the page count"));
                }
                let mut out = Vec::new();
                for (&page, &(fills, images)) in painted.iter().zip(&counts) {
                    let g = self.worker.inspect(doc, page).map_err(pdf_err)?.geometry;
                    if g != geometries[&page] {
                        return Err(err(
                            ErrorKind::Engine,
                            format!("the export changed the geometry of page {}", page + 1),
                        ));
                    }
                    let p = self.prepare(dir, &history, page, dpi, layers, extra, budget_bytes)?;
                    let window = Window {
                        x0: 0,
                        y0: 0,
                        width: p.base.width(),
                        height: p.base.height(),
                    };
                    let original = self
                        .worker
                        .render_window_rgb(src, page, p.dpi, window)
                        .map_err(pdf_err)?;
                    let rendered = self
                        .worker
                        .render_window_rgb(doc, page, p.dpi, window)
                        .map_err(pdf_err)?;
                    out.push(check(page, &p, &original, &rendered, fills, images)?);
                }
                Ok(out)
            })
        })?;
        let path = planpaint_store_fs::export_bytes(dir, stem, "pdf", &written.bytes)
            .map_err(store_err)?;
        Ok(PdfExport {
            path: path.display().to_string(),
            revision,
            source_bytes: source.len() as u64,
            output_bytes: written.bytes.len() as u64,
            signed_source: written.signed_source,
            rasterized_textures,
            aligned: checks.iter().all(|c| c.aligned),
            pages: checks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_pixels_need_a_uniform_neighbourhood() {
        // 7 x 5, index 1 in columns 1..6 of rows 0..5, radius 1.
        let mut top = vec![0u32; 35];
        for y in 0..5 {
            for x in 1..6 {
                top[y * 7 + x] = 1;
            }
        }
        let core = core_mask(&top, 7, 5, 1);
        let at = |x: usize, y: usize| core[y * 7 + x];
        assert!(at(3, 2) && at(2, 1) && at(4, 3));
        assert!(!at(1, 2), "next to index 0");
        assert!(!at(3, 0) && !at(3, 4), "on the image edge");
        assert!(!at(0, 2), "index 0 next to index 1 and the edge");
        assert_eq!(core.iter().filter(|&&c| c).count(), 9);
        assert_eq!(core_radius(150.0), 2);
        assert_eq!(core_radius(72.0), 1);
    }

    #[test]
    fn boxes_cover_each_index() {
        let top = [0, 1, 1, 0, 2, 0, 0, 1, 0];
        assert_eq!(
            boxes(&top, 3, 3),
            [Some([1, 0, 3, 3]), Some([1, 1, 2, 2]), None]
        );
    }
}
