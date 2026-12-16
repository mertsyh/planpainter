//! Thin RAII wrapper over the raw PDFium C API exposed by `pdfium-render`.
//!
//! The spike uses the raw functions instead of the high-level API so that the
//! render transform, clipping, and bitmap allocation are fully under our control
//! (the high-level `PdfRenderConfig` computes scales in `f32` and fits to size).
//! All `unsafe` in the spike lives in this module and in `mem.rs`.
#![allow(unsafe_code)]

use pdfium_render::prelude::{
    FPDF_BITMAP, FPDF_DOCUMENT, FPDF_PAGE, FPDF_PAGEOBJECT, FPDF_TEXTPAGE, FS_MATRIX, FS_RECTF,
    Pdfium, PdfiumLibraryBindings,
};
use std::marker::PhantomData;
use std::path::Path;

/// PDFium object type codes (public/fpdf_edit.h).
pub const OBJ_TEXT: i32 = 1;
pub const OBJ_PATH: i32 = 2;
pub const OBJ_IMAGE: i32 = 3;
pub const OBJ_FORM: i32 = 5;

/// Maximum nesting depth when walking form XObjects.
const MAX_FORM_DEPTH: u32 = 16;

pub struct Lib {
    b: Box<dyn PdfiumLibraryBindings>,
}

impl Lib {
    /// Load PDFium from an explicit absolute path. No search-path fallback.
    pub fn load(dll: &Path) -> Result<Lib, String> {
        if !dll.is_absolute() {
            return Err(format!("PDFium path must be absolute: {}", dll.display()));
        }
        let b = Pdfium::bind_to_library(dll)
            .map_err(|e| format!("cannot load {}: {e:?}", dll.display()))?;
        // SAFETY: called once per process before any other PDFium call.
        unsafe { b.FPDF_InitLibrary() };
        Ok(Lib { b })
    }

    /// Open a document from memory. The bytes are moved into the document and
    /// kept alive for its lifetime, because PDFium does not copy them.
    pub fn open(&self, bytes: Vec<u8>) -> Result<Doc<'_>, String> {
        // SAFETY: `bytes` outlives the returned handle (owned by `Doc`).
        let h = unsafe { self.b.FPDF_LoadMemDocument64(&bytes, None) };
        if h.is_null() {
            let code = unsafe { self.b.FPDF_GetLastError() };
            return Err(format!("FPDF_LoadMemDocument64 failed (error {code})"));
        }
        Ok(Doc {
            lib: self,
            h,
            _bytes: bytes,
        })
    }
}

impl Drop for Lib {
    fn drop(&mut self) {
        // SAFETY: all documents borrow `Lib`, so they are closed before this runs.
        unsafe { self.b.FPDF_DestroyLibrary() };
    }
}

pub struct Doc<'l> {
    lib: &'l Lib,
    h: FPDF_DOCUMENT,
    _bytes: Vec<u8>,
}

impl Doc<'_> {
    pub fn page(&self, index: i32) -> Result<Page<'_>, String> {
        // SAFETY: valid document handle; index checked by PDFium (null on failure).
        let h = unsafe { self.lib.b.FPDF_LoadPage(self.h, index) };
        if h.is_null() {
            return Err(format!("FPDF_LoadPage({index}) failed"));
        }
        Ok(Page {
            b: self.lib.b.as_ref(),
            h,
            _doc: PhantomData,
        })
    }
}

impl Drop for Doc<'_> {
    fn drop(&mut self) {
        // SAFETY: pages borrow the document, so none are open here.
        unsafe { self.lib.b.FPDF_CloseDocument(self.h) };
    }
}

/// Page box as reported by PDFium, in PDF user space: (left, bottom, right, top).
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Rect {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

pub struct Page<'d> {
    b: &'d dyn PdfiumLibraryBindings,
    h: FPDF_PAGE,
    _doc: PhantomData<&'d ()>,
}

/// A rendered bitmap row callback receives (row index, BGRx bytes of that row).
pub type RowSink<'a> = dyn FnMut(usize, &[u8]) + 'a;

impl Page<'_> {
    pub fn width(&self) -> f64 {
        f64::from(unsafe { self.b.FPDF_GetPageWidthF(self.h) })
    }

    pub fn height(&self) -> f64 {
        f64::from(unsafe { self.b.FPDF_GetPageHeightF(self.h) })
    }

    /// Rotation in quarter turns clockwise (0..=3).
    pub fn rotation(&self) -> i32 {
        unsafe { self.b.FPDFPage_GetRotation(self.h) }
    }

    /// Effective page bounding box (CropBox ∩ MediaBox, with fallbacks).
    pub fn bounding_box(&self) -> Option<Rect> {
        let mut r = FS_RECTF {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        let ok = unsafe { self.b.FPDF_GetPageBoundingBox(self.h, &mut r) };
        (ok != 0).then(|| Rect {
            left: f64::from(r.left),
            bottom: f64::from(r.bottom),
            right: f64::from(r.right),
            top: f64::from(r.top),
        })
    }

    fn get_box(&self, crop: bool) -> Option<Rect> {
        let (mut l, mut b, mut r, mut t) = (0f32, 0f32, 0f32, 0f32);
        let ok = unsafe {
            if crop {
                self.b
                    .FPDFPage_GetCropBox(self.h, &mut l, &mut b, &mut r, &mut t)
            } else {
                self.b
                    .FPDFPage_GetMediaBox(self.h, &mut l, &mut b, &mut r, &mut t)
            }
        };
        (ok != 0).then(|| Rect {
            left: f64::from(l),
            bottom: f64::from(b),
            right: f64::from(r),
            top: f64::from(t),
        })
    }

    /// CropBox as written on the page dictionary (leaf only; None if absent).
    pub fn crop_box(&self) -> Option<Rect> {
        self.get_box(true)
    }

    pub fn media_box(&self) -> Option<Rect> {
        self.get_box(false)
    }

    /// Render with an explicit matrix into a `width`×`height` bitmap cleared to white,
    /// clipped to the whole bitmap. Rows are passed to `sink` while the bitmap is alive,
    /// so no second full-size copy is made.
    pub fn render_matrix(
        &self,
        width: usize,
        height: usize,
        m: [f32; 6],
        flags: i32,
        sink: &mut RowSink<'_>,
    ) -> Result<(), String> {
        let bmp = Bitmap::new(self.b, width, height)?;
        let matrix = FS_MATRIX {
            a: m[0],
            b: m[1],
            c: m[2],
            d: m[3],
            e: m[4],
            f: m[5],
        };
        let clip = FS_RECTF {
            left: 0.0,
            top: 0.0,
            right: width as f32,
            bottom: height as f32,
        };
        // SAFETY: valid bitmap and page handles; matrix and clip are stack values.
        unsafe {
            self.b
                .FPDF_RenderPageBitmapWithMatrix(bmp.h, self.h, &matrix, &clip, flags)
        };
        bmp.rows(sink);
        Ok(())
    }

    /// Render with PDFium's integer "fit" path: the page is scaled to `size_x`×`size_y`
    /// pixels and placed at (`start_x`, `start_y`) in a `width`×`height` bitmap.
    #[allow(clippy::too_many_arguments)]
    pub fn render_fit(
        &self,
        width: usize,
        height: usize,
        start_x: i32,
        start_y: i32,
        size_x: i32,
        size_y: i32,
        flags: i32,
        sink: &mut RowSink<'_>,
    ) -> Result<(), String> {
        let bmp = Bitmap::new(self.b, width, height)?;
        // SAFETY: valid handles; PDFium clips to the bitmap.
        unsafe {
            self.b
                .FPDF_RenderPageBitmap(bmp.h, self.h, start_x, start_y, size_x, size_y, 0, flags)
        };
        bmp.rows(sink);
        Ok(())
    }

    pub fn text(&self) -> Result<TextPage<'_>, String> {
        let h = unsafe { self.b.FPDFText_LoadPage(self.h) };
        if h.is_null() {
            return Err("FPDFText_LoadPage failed".into());
        }
        Ok(TextPage {
            b: self.b,
            h,
            _page: PhantomData,
        })
    }

    /// Count page objects by type, recursing into form XObjects, plus path segments.
    pub fn object_stats(&self) -> ObjectStats {
        let mut s = ObjectStats::default();
        let n = unsafe { self.b.FPDFPage_CountObjects(self.h) };
        for i in 0..n {
            let o = unsafe { self.b.FPDFPage_GetObject(self.h, i) };
            self.visit(o, 0, &mut s);
        }
        s
    }

    fn visit(&self, o: FPDF_PAGEOBJECT, depth: u32, s: &mut ObjectStats) {
        if o.is_null() {
            return;
        }
        match unsafe { self.b.FPDFPageObj_GetType(o) } {
            OBJ_TEXT => s.text += 1,
            OBJ_PATH => {
                s.path += 1;
                s.path_segments +=
                    u64::try_from(unsafe { self.b.FPDFPath_CountSegments(o) }).unwrap_or(0);
            }
            OBJ_IMAGE => s.image += 1,
            OBJ_FORM => {
                s.form += 1;
                if depth >= MAX_FORM_DEPTH {
                    s.depth_limited = true;
                    return;
                }
                let n = unsafe { self.b.FPDFFormObj_CountObjects(o) };
                for i in 0..n {
                    let c = unsafe { self.b.FPDFFormObj_GetObject(o, i as std::ffi::c_ulong) };
                    self.visit(c, depth + 1, s);
                }
            }
            _ => s.other += 1,
        }
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        unsafe { self.b.FPDF_ClosePage(self.h) };
    }
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ObjectStats {
    pub text: u64,
    pub path: u64,
    pub path_segments: u64,
    pub image: u64,
    pub form: u64,
    pub other: u64,
    pub depth_limited: bool,
}

struct Bitmap<'p> {
    b: &'p dyn PdfiumLibraryBindings,
    h: FPDF_BITMAP,
    width: usize,
    height: usize,
}

impl<'p> Bitmap<'p> {
    fn new(b: &'p dyn PdfiumLibraryBindings, width: usize, height: usize) -> Result<Self, String> {
        let (w, h) = (i32::try_from(width), i32::try_from(height));
        let (Ok(w), Ok(h)) = (w, h) else {
            return Err(format!("bitmap {width}x{height} exceeds i32 dimensions"));
        };
        if w <= 0 || h <= 0 {
            return Err(format!("bitmap {width}x{height} must be non-empty"));
        }
        // SAFETY: dimensions validated; PDFium returns null on allocation failure.
        let handle = unsafe { b.FPDFBitmap_Create(w, h, 0) };
        if handle.is_null() {
            return Err(format!(
                "FPDFBitmap_Create({width}x{height}, {} bytes) failed",
                width as u64 * height as u64 * 4
            ));
        }
        unsafe { b.FPDFBitmap_FillRect(handle, 0, 0, w, h, 0xFFFF_FFFF) };
        Ok(Self {
            b,
            h: handle,
            width,
            height,
        })
    }

    fn rows(&self, sink: &mut RowSink<'_>) {
        let stride = unsafe { self.b.FPDFBitmap_GetStride(self.h) } as usize;
        let base = unsafe { self.b.FPDFBitmap_GetBuffer(self.h) } as *const u8;
        for y in 0..self.height {
            // SAFETY: PDFium owns a buffer of `stride * height` bytes; each row has
            // `width * 4` valid bytes and stride >= width * 4.
            let row = unsafe { std::slice::from_raw_parts(base.add(y * stride), self.width * 4) };
            sink(y, row);
        }
    }
}

impl Drop for Bitmap<'_> {
    fn drop(&mut self) {
        unsafe { self.b.FPDFBitmap_Destroy(self.h) };
    }
}

pub struct TextPage<'p> {
    b: &'p dyn PdfiumLibraryBindings,
    h: FPDF_TEXTPAGE,
    _page: PhantomData<&'p ()>,
}

pub struct TextChar {
    pub ch: char,
    /// Origin in PDF user space.
    pub origin: Option<(f64, f64)>,
    pub font_size: f64,
}

impl TextPage<'_> {
    pub fn chars(&self) -> Vec<TextChar> {
        let n = unsafe { self.b.FPDFText_CountChars(self.h) };
        (0..n.max(0))
            .map(|i| {
                let code = unsafe { self.b.FPDFText_GetUnicode(self.h, i) };
                let (mut x, mut y) = (0f64, 0f64);
                let ok = unsafe { self.b.FPDFText_GetCharOrigin(self.h, i, &mut x, &mut y) };
                TextChar {
                    ch: char::from_u32(code).unwrap_or('\u{FFFD}'),
                    origin: (ok != 0).then_some((x, y)),
                    font_size: unsafe { self.b.FPDFText_GetFontSize(self.h, i) },
                }
            })
            .collect()
    }
}

impl Drop for TextPage<'_> {
    fn drop(&mut self) {
        unsafe { self.b.FPDFText_ClosePage(self.h) };
    }
}
