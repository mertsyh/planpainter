//! Drawing tiles for a viewport (task G0.3).
//!
//! A viewport shows the drawing at many zoom levels; rendering the whole
//! page at every level costs seconds and hundreds of megabytes on an A1
//! sheet. A [`PageSource`] keeps the project's PDF open in the PDFium worker
//! and renders any window of the page at any resolution. Paint is drawn
//! over it by the client from the analysis label map ([`crate::RegionView`])
//! and the paint list; exact exports still use the engine's composition.

use crate::{Engine, ErrorKind, Result, err, open_with_source, pdf_err};
use planpaint_domain::Window;
use planpaint_pdf_pdfium::DocId;
use planpaint_raster::Rgb8;
use std::path::Path;

/// Largest tile side in pixels.
pub const MAX_TILE_SIDE: u32 = 4096;

/// One page of a project, open for tile rendering; closed on drop. Each
/// source holds its own copy of the PDF in the worker, so a viewer keeps one
/// at a time (the page on screen) rather than one per page.
pub struct PageSource<'e> {
    engine: &'e Engine,
    doc: DocId,
    page: usize,
    size_pt: (f64, f64),
}

impl Engine {
    /// Opens page `page` of the project at `dir` for [`PageSource::tile`].
    pub fn page_source(&self, dir: &Path, page: usize) -> Result<PageSource<'_>> {
        let (_, bytes) = open_with_source(dir)?;
        let doc = self.worker.open(bytes).map_err(pdf_err)?;
        let opened = (|| {
            let count = self.worker.page_count(doc).map_err(pdf_err)?;
            if page >= count {
                return Err(crate::Error {
                    page_out_of_range: Some((page, count)),
                    ..err(ErrorKind::Input, format!("page {page} out of range"))
                });
            }
            Ok(self
                .worker
                .inspect(doc, page)
                .map_err(pdf_err)?
                .geometry
                .page_size())
        })();
        match opened {
            Ok(size_pt) => Ok(PageSource {
                engine: self,
                doc,
                page,
                size_pt,
            }),
            Err(e) => {
                let _ = self.worker.close(doc);
                Err(e)
            }
        }
    }
}

impl PageSource<'_> {
    /// 0-based page index.
    pub fn page(&self) -> usize {
        self.page
    }

    /// Page size in canonical points (after rotation and crop).
    pub fn size_pt(&self) -> (f64, f64) {
        self.size_pt
    }

    /// Canvas size in pixels at `dpi`: the grid tiles are cut from, the
    /// same grid an analysis or export at that dpi uses.
    pub fn canvas(&self, dpi: f64) -> Result<(u32, u32)> {
        if !(dpi.is_finite() && dpi > 0.0 && dpi <= f64::from(planpaint_vision::MAX_DPI)) {
            return Err(err(ErrorKind::Input, format!("invalid dpi {dpi}")));
        }
        let (w, h) = self.size_pt;
        Ok((
            (w * dpi / 72.0).round() as u32,
            (h * dpi / 72.0).round() as u32,
        ))
    }

    /// Renders the window `[x0, x0 + width) × [y0, y0 + height)` of the
    /// canvas at `dpi` in colour; `neutral` turns coloured CAD pens grey, as
    /// PDF exports do by default. The window must lie on the canvas and
    /// neither side may exceed [`MAX_TILE_SIDE`].
    pub fn tile(&self, dpi: f64, window: Window, neutral: bool) -> Result<Rgb8> {
        let (cw, ch) = self.canvas(dpi)?;
        let fits = window.width > 0
            && window.height > 0
            && window.width <= MAX_TILE_SIDE
            && window.height <= MAX_TILE_SIDE
            && u64::from(window.x0) + u64::from(window.width) <= u64::from(cw)
            && u64::from(window.y0) + u64::from(window.height) <= u64::from(ch);
        if !fits {
            return Err(err(
                ErrorKind::Input,
                format!(
                    "tile {window:?} does not fit the {cw} x {ch} canvas or exceeds {MAX_TILE_SIDE} px"
                ),
            ));
        }
        crate::job::check()?;
        let image = self
            .engine
            .worker
            .render_window_rgb(self.doc, self.page, dpi, window)
            .map_err(pdf_err)?;
        if neutral {
            crate::pdf::neutralize(image)
        } else {
            Ok(image)
        }
    }
}

impl Drop for PageSource<'_> {
    fn drop(&mut self) {
        let _ = self.engine.worker.close(self.doc);
    }
}
