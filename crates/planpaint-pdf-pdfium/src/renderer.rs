//! Application port over an existing worker and open document.

use crate::{DocId, Error, Gray8, PDFIUM_BUILD, Result, Worker};
use planpaint_application::PageRenderer;
use planpaint_domain::{PageGeometry, Window};

/// Borrows the process-wide worker. The caller owns the document lifetime
/// and must close it through Worker::close after use.
pub struct PdfiumRenderer<'a> {
    worker: &'a Worker,
    doc: DocId,
}

impl<'a> PdfiumRenderer<'a> {
    pub fn new(worker: &'a Worker, doc: DocId) -> Self {
        Self { worker, doc }
    }
}

impl PageRenderer for PdfiumRenderer<'_> {
    type Error = Error;

    fn renderer_id(&self) -> String {
        // The configured DLL must match PDFIUM_BUILD. The worker currently
        // trusts the caller-supplied DLL path.
        format!(
            "pdfium {PDFIUM_BUILD} + pdfium-render 0.9.7 + {}-{} + matrix-bgrx-mean-v1",
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    }

    fn page_count(&self) -> Result<usize> {
        self.worker.page_count(self.doc)
    }

    fn geometry(&self, page: usize) -> Result<PageGeometry> {
        Ok(self.worker.inspect(self.doc, page)?.geometry)
    }

    fn render_window(&self, page: usize, dpi: f64, window: Window) -> Result<Gray8> {
        self.worker.render_window(self.doc, page, dpi, window)
    }

    fn window_bytes_per_pixel(&self) -> u32 {
        // worker/ffi.rs owns Vec<u32> plus Vec<u8> during conversion.
        5
    }
}
