//! The only unsafe module in the adapter.
//!
//! Invariants:
//! - The dedicated worker exclusively owns the initialized library.
//! - Document bytes remain immutable and address-stable through CloseDocument.
//! - Pages borrow documents. Bitmap storage outlives its native bitmap.
//! - No native handle or foreign-memory reference crosses the worker boundary.

use crate::{Error, Gray8, Inspection, Result, Rgb8};
use pdfium_render::prelude::FPDF_BOOL;
use pdfium_render::prelude::{
    FPDF_BITMAP, FPDF_DOCUMENT, FPDF_FILEACCESS, FPDF_PAGE, FPDF_PAGEOBJ_FORM, FPDF_PAGEOBJ_PATH,
    FPDF_PAGEOBJ_TEXT, FPDF_PAGEOBJECT, FPDF_TEXTPAGE, FS_MATRIX, FS_RECTF, PdfBitmapFormat,
    Pdfium, PdfiumLibraryBindings,
};
use planpaint_domain::{
    Affine, Page as PageSpace, PageEvidence, PageGeometry, PdfUser, Point, Stroke, TextChar,
    UserRect, VectorPath, Window, flatten_cubic,
};
use std::ffi::{c_int, c_ulong, c_void};
use std::path::Path;
use std::rc::Rc;

type Bindings = dyn PdfiumLibraryBindings;

pub(super) struct Library {
    bindings: Box<Bindings>,
}

pub(super) struct Document<'a> {
    bindings: &'a Bindings,
    handle: FPDF_DOCUMENT,
    // Rc keeps the Vec header stable when this Document moves in the map.
    _source: Rc<Vec<u8>>,
}

struct Page<'a> {
    bindings: &'a Bindings,
    handle: FPDF_PAGE,
}

struct Bitmap<'a> {
    bindings: &'a Bindings,
    handle: FPDF_BITMAP,
}

pub(super) fn file_length(len: usize) -> Result<c_ulong> {
    c_ulong::try_from(len).map_err(|_| Error::InputTooLarge)
}

/// FPDF_FILEACCESS uses unsigned long for both offset and size in the
/// 8179 header. This matches the binding on Windows x64.
unsafe extern "C" fn get_block(
    param: *mut c_void,
    position: c_ulong,
    destination: *mut u8,
    size: c_ulong,
) -> c_int {
    if param.is_null() || destination.is_null() || size == 0 {
        return 0;
    }

    let (Ok(start), Ok(len)) = (usize::try_from(position), usize::try_from(size)) else {
        return 0;
    };

    let Some(end) = start.checked_add(len) else {
        return 0;
    };

    // SAFETY: param comes from Rc::as_ptr in Library::open. The Rc remains
    // alive through FPDF_CloseDocument and its Vec is never mutated.
    let bytes = unsafe { &*param.cast::<Vec<u8>>() };

    let Some(block) = bytes.get(start..end) else {
        return 0;
    };

    // SAFETY: PDFium supplies a separate writable destination of `size`
    // bytes. The checked source slice has exactly that length.
    unsafe {
        std::ptr::copy_nonoverlapping(block.as_ptr(), destination, len);
    }

    1
}

impl Library {
    pub(super) fn load(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(Error::RelativeDllPath);
        }

        let bindings = Pdfium::bind_to_library(path).map_err(|_| Error::BindFailed)?;

        // SAFETY: Worker::start acquired the process-wide initialization
        // claim before spawning this thread. This is the sole native owner.
        unsafe {
            bindings.FPDF_InitLibrary();
        }

        Ok(Self { bindings })
    }

    pub(super) fn open(&self, bytes: Vec<u8>) -> Result<Document<'_>> {
        let length = file_length(bytes.len())?;

        if length == 0 {
            return Err(Error::InvalidPdf);
        }

        let source = Rc::new(bytes);

        let mut access = FPDF_FILEACCESS {
            m_FileLen: length,
            m_GetBlock: Some(get_block),
            m_Param: Rc::as_ptr(&source).cast_mut().cast(),
        };

        // SAFETY: the SDK permits the descriptor itself to be temporary.
        // Its callback context remains valid through CloseDocument, owned
        // by source here and subsequently by Document.
        let handle = unsafe { self.bindings.FPDF_LoadCustomDocument(&mut access, None) };

        if handle.is_null() {
            return Err(Error::OpenFailed);
        }

        Ok(Document {
            bindings: self.bindings.as_ref(),
            handle,
            _source: source,
        })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: all native documents borrow the library and have dropped.
        // The process-wide initialization claim cannot be reacquired.
        unsafe {
            self.bindings.FPDF_DestroyLibrary();
        }
    }
}

impl Document<'_> {
    pub(super) fn page_count(&self) -> Result<usize> {
        // SAFETY: this document is open and exclusively worker-owned.
        let count = unsafe { self.bindings.FPDF_GetPageCount(self.handle) };
        usize::try_from(count).map_err(|_| Error::InvalidPdf)
    }

    fn page(&self, index: usize) -> Result<Page<'_>> {
        let native_index = i32::try_from(index).map_err(|_| Error::PageOutOfRange(index))?;

        // SAFETY: the owning document stays alive for the returned borrow.
        // PDFium returns null if the page cannot be loaded.
        let handle = unsafe { self.bindings.FPDF_LoadPage(self.handle, native_index) };

        if handle.is_null() {
            return Err(Error::PageLoadFailed(index));
        }

        Ok(Page {
            bindings: self.bindings,
            handle,
        })
    }

    pub(super) fn inspect(&self, index: usize, geometry: PageGeometry) -> Result<Inspection> {
        let page = self.page(index)?;
        let b = page.bindings;
        let h = page.handle;

        let mut bounds = FS_RECTF {
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
            top: 0.0,
        };

        // SAFETY: page owns a live handle. bounds is writable and all
        // scalar getters operate on this same page on the worker.
        let (width, height, rotation, ok) = unsafe {
            (
                b.FPDF_GetPageWidthF(h),
                b.FPDF_GetPageHeightF(h),
                b.FPDFPage_GetRotation(h),
                b.FPDF_GetPageBoundingBox(h, &mut bounds),
            )
        };

        if ok == 0 {
            return Err(Error::InspectionFailed(index));
        }

        let bounding_box = checked_rect(
            index,
            [bounds.left, bounds.bottom, bounds.right, bounds.top],
        )?;

        Ok(Inspection {
            geometry,
            pdfium_width: f64::from(width),
            pdfium_height: f64::from(height),
            rotation_quarters: rotation,
            media_box: page.read_box(index, false)?,
            crop_box: page.read_box(index, true)?,
            bounding_box,
        })
    }

    pub(super) fn render(&self, index: usize, win: Window, matrix: [f32; 6]) -> Result<Gray8> {
        let layout = Layout::new(win.width, win.height)?;
        let page = self.page(index)?;
        page.render(layout, matrix)
    }

    /// Colour render (task 3.9: checking exported paint).
    pub(super) fn render_rgb(&self, index: usize, win: Window, matrix: [f32; 6]) -> Result<Rgb8> {
        let layout = Layout::new(win.width, win.height)?;
        let page = self.page(index)?;
        let words = page.render_bgrx(layout, matrix)?;
        let mut data = Vec::new();
        data.try_reserve_exact(layout.pixels)
            .map_err(|_| Error::BitmapAllocation)?;
        data.extend(words.into_iter().map(|word| {
            let [blue, green, red, _] = word.to_ne_bytes();
            [red, green, blue]
        }));
        Rgb8::new(layout.width as u32, layout.height as u32, data).map_err(|_| Error::BitmapLayout)
    }

    /// Paths and characters of one page in canonical page space.
    pub(super) fn evidence(&self, index: usize, geometry: &PageGeometry) -> Result<PageEvidence> {
        let page = self.page(index)?;
        let to_page = geometry.user_to_page();
        let mut walk = Walk {
            bindings: page.bindings,
            page: index,
            evidence: PageEvidence::default(),
            points: 0,
            segments: 0,
            objects: 0,
            text_objects: 0,
        };
        // SAFETY: the page is live; object handles borrow it and are used
        // only within this call on the worker thread.
        let count = unsafe { page.bindings.FPDFPage_CountObjects(page.handle) };
        let count = usize::try_from(count).map_err(|_| Error::EvidenceFailed(index))?;
        for i in 0..count {
            // SAFETY: i < count on the live page.
            let obj = unsafe { page.bindings.FPDFPage_GetObject(page.handle, i as c_int) };
            if obj.is_null() {
                return Err(Error::EvidenceFailed(index));
            }
            walk.object(obj, &to_page, 0, false)?;
        }
        // PDFium's text-page build can be quadratic in the number of text
        // objects (Codex 2.7 review): refuse before loading it.
        if walk.text_objects > MAX_TEXT_OBJECTS {
            return Err(Error::EvidenceTooLarge(index));
        }
        let mut evidence = walk.evidence;
        evidence.chars = page.chars(index, &to_page)?;
        Ok(evidence)
    }
}

/// Points budget per page (polyline points after flattening).
pub(crate) const MAX_EVIDENCE_POINTS: usize = 10_000_000;
/// Raw path segments per page, checked before they are read.
pub(crate) const MAX_EVIDENCE_SEGMENTS: usize = 4_000_000;
/// Page objects visited per page, including those inside forms.
pub(crate) const MAX_EVIDENCE_OBJECTS: usize = 1_000_000;
/// Text objects per page, checked before PDFium builds its text page.
pub(crate) const MAX_TEXT_OBJECTS: usize = 10_000;
/// Characters budget per page.
pub(crate) const MAX_TEXT_CHARS: usize = 1_000_000;
/// Nesting limit for form XObjects.
pub(crate) const MAX_FORM_DEPTH: usize = 32;
/// Largest distance between flattened curve points, in canonical points.
const CURVE_STEP_PT: f64 = 0.5;

// Segment types from fpdf_edit.h (not re-exported by the binding).
const SEGMENT_LINETO: c_int = 0;
const SEGMENT_BEZIERTO: c_int = 1;
const SEGMENT_MOVETO: c_int = 2;

/// Local object space; PDFium matrices map it to the parent's space.
type ToPage = Affine<PdfUser, PageSpace>;

struct Walk<'a> {
    bindings: &'a Bindings,
    page: usize,
    evidence: PageEvidence,
    points: usize,
    segments: usize,
    objects: usize,
    text_objects: usize,
}

impl Walk<'_> {
    fn failed(&self) -> Error {
        Error::EvidenceFailed(self.page)
    }

    /// `parent` maps the object's parent space (page user space for
    /// top-level objects, form space inside a form) to canonical page space.
    fn object(
        &mut self,
        obj: FPDF_PAGEOBJECT,
        parent: &ToPage,
        depth: usize,
        parent_clipped: bool,
    ) -> Result<()> {
        let b = self.bindings;
        self.objects += 1;
        if self.objects > MAX_EVIDENCE_OBJECTS {
            return Err(Error::EvidenceTooLarge(self.page));
        }
        // SAFETY: obj is a live object of the current page.
        let kind = unsafe { b.FPDFPageObj_GetType(obj) } as u32;
        if kind == FPDF_PAGEOBJ_TEXT {
            self.text_objects += 1;
            return Ok(());
        }
        // Matrices are requested only for paths and forms: PDFium 8179
        // reports failure for shading objects (Codex 2.7 review).
        if kind != FPDF_PAGEOBJ_PATH && kind != FPDF_PAGEOBJ_FORM {
            // Images and shadings carry no usable line evidence.
            return Ok(());
        }
        let mut m = FS_MATRIX {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        };
        // SAFETY: obj is a live object of the current page; m is writable.
        let (ok, clip) = unsafe {
            (
                b.FPDFPageObj_GetMatrix(obj, &mut m),
                b.FPDFPageObj_GetClipPath(obj),
            )
        };
        if ok == 0 {
            return Err(self.failed());
        }
        // SAFETY: clip is null or a clip path owned by obj.
        let clipped =
            parent_clipped || (!clip.is_null() && unsafe { b.FPDFClipPath_CountPaths(clip) } > 0);
        let local: Affine<PdfUser, PdfUser> =
            Affine::new([m.a, m.b, m.c, m.d, m.e, m.f].map(f64::from));
        let total = local.then(parent);
        match kind {
            FPDF_PAGEOBJ_PATH => self.path(obj, &total, clipped),
            _ => {
                if depth >= MAX_FORM_DEPTH {
                    return Err(Error::EvidenceTooLarge(self.page));
                }
                // SAFETY: obj is a live form object.
                let n = unsafe { b.FPDFFormObj_CountObjects(obj) };
                let n = usize::try_from(n).map_err(|_| self.failed())?;
                for i in 0..n {
                    // SAFETY: i < n for this live form object.
                    let child = unsafe { b.FPDFFormObj_GetObject(obj, i as c_ulong) };
                    if child.is_null() {
                        return Err(self.failed());
                    }
                    self.object(child, &total, depth + 1, clipped)?;
                }
                Ok(())
            }
        }
    }

    fn path(&mut self, obj: FPDF_PAGEOBJECT, to_page: &ToPage, clipped: bool) -> Result<()> {
        let b = self.bindings;
        let (mut fill_mode, mut stroked): (c_int, FPDF_BOOL) = (0, 0);
        // SAFETY: obj is a live path object; outputs are writable.
        if unsafe { b.FPDFPath_GetDrawMode(obj, &mut fill_mode, &mut stroked) } == 0 {
            return Err(self.failed());
        }
        if fill_mode == 0 && stroked == 0 {
            return Ok(()); // clipping-only or `n`: nothing painted
        }
        // SAFETY: as above.
        let n = unsafe { b.FPDFPath_CountSegments(obj) };
        let n = usize::try_from(n).map_err(|_| self.failed())?;
        // Charged before allocating (Codex 2.7 review).
        self.segments = self.segments.saturating_add(n);
        if self.segments > MAX_EVIDENCE_SEGMENTS {
            return Err(Error::EvidenceTooLarge(self.page));
        }
        let mut raw = Vec::with_capacity(n);
        for i in 0..n {
            // SAFETY: i < n; the segment borrows the live path.
            let seg = unsafe { b.FPDFPath_GetPathSegment(obj, i as c_int) };
            if seg.is_null() {
                return Err(self.failed());
            }
            let (mut x, mut y) = (0_f32, 0_f32);
            // SAFETY: seg is live; outputs are writable.
            let (ok, kind, close) = unsafe {
                (
                    b.FPDFPathSegment_GetPoint(seg, &mut x, &mut y),
                    b.FPDFPathSegment_GetType(seg),
                    b.FPDFPathSegment_GetClose(seg),
                )
            };
            if ok == 0 {
                return Err(self.failed());
            }
            let p = to_page.apply(Point::new(f64::from(x), f64::from(y)));
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err(self.failed());
            }
            raw.push((kind, p, close != 0));
        }
        let budget = MAX_EVIDENCE_POINTS - self.points;
        let (subpaths, curved) = match build_subpaths(&raw, budget) {
            Ok(v) => v,
            Err(Build::Malformed) => return Err(self.failed()),
            Err(Build::TooLarge) => return Err(Error::EvidenceTooLarge(self.page)),
        };
        if subpaths.is_empty() {
            return Ok(());
        }
        self.points += subpaths.iter().map(Vec::len).sum::<usize>();
        let colour = |stroke: bool| {
            let (mut r, mut g, mut bl, mut a) = (0, 0, 0, 0);
            // SAFETY: obj is live; outputs are writable.
            let ok = unsafe {
                if stroke {
                    b.FPDFPageObj_GetStrokeColor(obj, &mut r, &mut g, &mut bl, &mut a)
                } else {
                    b.FPDFPageObj_GetFillColor(obj, &mut r, &mut g, &mut bl, &mut a)
                }
            };
            (ok != 0).then(|| [r, g, bl, a].map(|v| v.min(255) as u8))
        };
        let stroke = if stroked != 0 {
            let mut w = 0_f32;
            // SAFETY: obj is live; w is writable.
            if unsafe { b.FPDFPageObj_GetStrokeWidth(obj, &mut w) } == 0 {
                return Err(self.failed());
            }
            let scale = to_page.determinant().abs().sqrt();
            Some(Stroke {
                rgba: colour(true).ok_or_else(|| self.failed())?,
                width: f64::from(w) * scale,
            })
        } else {
            None
        };
        let fill = if fill_mode != 0 {
            Some(colour(false).ok_or_else(|| self.failed())?)
        } else {
            None
        };
        self.evidence.paths.push(VectorPath {
            subpaths,
            stroke,
            fill,
            clipped,
            curved,
        });
        Ok(())
    }
}

type Polylines = Vec<Vec<Point<PageSpace>>>;

#[derive(Debug, PartialEq, Eq)]
enum Build {
    Malformed,
    TooLarge,
}

/// Turns PDFium path segments (already in page space) into polylines,
/// using at most `budget` points in total (checked as points are added).
fn build_subpaths(
    raw: &[(c_int, Point<PageSpace>, bool)],
    budget: usize,
) -> std::result::Result<(Polylines, bool), Build> {
    let mut used = 0usize;
    let mut charge = |k: usize| {
        used += k;
        if used > budget {
            Err(Build::TooLarge)
        } else {
            Ok(())
        }
    };
    let mut out = Vec::new();
    let mut cur: Vec<Point<PageSpace>> = Vec::new();
    let mut curved = false;
    let finish = |cur: &mut Vec<Point<PageSpace>>, out: &mut Vec<Vec<Point<PageSpace>>>| {
        if cur.len() >= 2 {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    let mut i = 0;
    while i < raw.len() {
        let (kind, p, mut close) = raw[i];
        match kind {
            SEGMENT_MOVETO => {
                finish(&mut cur, &mut out);
                charge(1)?;
                cur.push(p);
                i += 1;
            }
            SEGMENT_LINETO => {
                // Without a current point the line starts a new subpath.
                charge(1)?;
                cur.push(p);
                i += 1;
            }
            SEGMENT_BEZIERTO => {
                let (k2, c2, _) = *raw.get(i + 1).ok_or(Build::Malformed)?;
                let (k3, end, close3) = *raw.get(i + 2).ok_or(Build::Malformed)?;
                if k2 != SEGMENT_BEZIERTO || k3 != SEGMENT_BEZIERTO {
                    return Err(Build::Malformed);
                }
                let start = *cur.last().ok_or(Build::Malformed)?;
                let pts = flatten_cubic(start, p, c2, end, CURVE_STEP_PT);
                charge(pts.len())?;
                cur.extend(pts);
                curved = true;
                close = close3;
                i += 3;
            }
            _ => return Err(Build::Malformed),
        }
        if close {
            let first = cur[0];
            if *cur.last().expect("non-empty") != first {
                charge(1)?;
                cur.push(first);
            }
            finish(&mut cur, &mut out);
            // Drawing may continue from the subpath's start point.
            charge(1)?;
            cur.push(first);
        }
    }
    finish(&mut cur, &mut out);
    Ok((out, curved))
}

/// Owns a text page; closed on drop.
struct TextPage<'a> {
    bindings: &'a Bindings,
    handle: FPDF_TEXTPAGE,
}

impl Drop for TextPage<'_> {
    fn drop(&mut self) {
        // SAFETY: handle came from FPDFText_LoadPage and is closed once,
        // before its page.
        unsafe { self.bindings.FPDFText_ClosePage(self.handle) }
    }
}

impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: page borrows have ended. _source remains alive until
        // this destructor returns, including callbacks during native close.
        unsafe {
            self.bindings.FPDF_CloseDocument(self.handle);
        }
    }
}

fn checked_rect(index: usize, values: [f32; 4]) -> Result<UserRect> {
    UserRect::from_corners(values.map(f64::from)).map_err(|_| Error::InspectionFailed(index))
}

impl Page<'_> {
    fn chars(&self, index: usize, to_page: &ToPage) -> Result<Vec<TextChar>> {
        let b = self.bindings;
        // SAFETY: the page is live and outlives the text page (dropped first).
        let handle = unsafe { b.FPDFText_LoadPage(self.handle) };
        if handle.is_null() {
            return Err(Error::EvidenceFailed(index));
        }
        let text = TextPage {
            bindings: b,
            handle,
        };
        // SAFETY: text page is live.
        let n = unsafe { b.FPDFText_CountChars(text.handle) };
        let n = usize::try_from(n).map_err(|_| Error::EvidenceFailed(index))?;
        if n > MAX_TEXT_CHARS {
            return Err(Error::EvidenceTooLarge(index));
        }
        let mut out = Vec::with_capacity(n);
        for i in 0..n as c_int {
            let (mut ox, mut oy) = (0.0, 0.0);
            let (mut l, mut r, mut bt, mut t) = (0.0, 0.0, 0.0, 0.0);
            // SAFETY: i < n on the live text page; outputs are writable.
            let (u, generated, has_origin, has_box) = unsafe {
                (
                    b.FPDFText_GetUnicode(text.handle, i),
                    b.FPDFText_IsGenerated(text.handle, i),
                    b.FPDFText_GetCharOrigin(text.handle, i, &mut ox, &mut oy),
                    b.FPDFText_GetCharBox(text.handle, i, &mut l, &mut r, &mut bt, &mut t),
                )
            };
            // Characters without a position cannot be placed; skip them.
            if has_origin == 0 || has_box == 0 {
                continue;
            }
            let Some(ch) = char::from_u32(u) else {
                continue;
            };
            let map = |x: f64, y: f64| to_page.apply(Point::new(x, y));
            let corners = [map(l, bt), map(r, bt), map(l, t), map(r, t)];
            let bbox = corners.iter().fold(
                [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ],
                |a, p| [a[0].min(p.x), a[1].min(p.y), a[2].max(p.x), a[3].max(p.y)],
            );
            let origin = map(ox, oy);
            if !bbox.iter().all(|v| v.is_finite()) || !origin.x.is_finite() || !origin.y.is_finite()
            {
                continue;
            }
            out.push(TextChar {
                ch,
                origin,
                bbox,
                generated: generated == 1,
            });
        }
        Ok(out)
    }

    fn read_box(&self, index: usize, crop: bool) -> Result<Option<UserRect>> {
        let (mut l, mut b, mut r, mut t) = (0_f32, 0_f32, 0_f32, 0_f32);

        // SAFETY: the page is live. Each output pointer targets a distinct,
        // initialized, writable f32 for the duration of the call.
        let ok = unsafe {
            if crop {
                self.bindings
                    .FPDFPage_GetCropBox(self.handle, &mut l, &mut b, &mut r, &mut t)
            } else {
                self.bindings
                    .FPDFPage_GetMediaBox(self.handle, &mut l, &mut b, &mut r, &mut t)
            }
        };

        if ok == 0 {
            return Ok(None);
        }

        checked_rect(index, [l, b, r, t]).map(Some)
    }

    fn render(&self, layout: Layout, m: [f32; 6]) -> Result<Gray8> {
        let words = self.render_bgrx(layout, m)?;
        let mut data = Vec::new();
        data.try_reserve_exact(layout.pixels)
            .map_err(|_| Error::BitmapAllocation)?;

        data.extend(words.into_iter().map(|word| {
            let [blue, green, red, _] = word.to_ne_bytes();
            let sum = u16::from(blue) + u16::from(green) + u16::from(red);
            ((sum + 1) / 3) as u8
        }));

        Gray8::new(layout.width as u32, layout.height as u32, data).map_err(|_| Error::BitmapLayout)
    }

    /// Renders into a white BGRx buffer, one native-endian word per pixel.
    fn render_bgrx(&self, layout: Layout, m: [f32; 6]) -> Result<Vec<u32>> {
        let b = self.bindings;
        let format = PdfBitmapFormat::BGRx as i32;

        // Every byte, including unused X, starts initialized to white.
        // u32 storage also provides four-byte alignment.
        let mut words = Vec::<u32>::new();
        words
            .try_reserve_exact(layout.pixels)
            .map_err(|_| Error::BitmapAllocation)?;
        words.resize(layout.pixels, u32::MAX);

        let base = words.as_mut_ptr().cast::<c_void>();

        // SAFETY: layout checks positive signed dimensions, packed stride
        // and total extent. words stays allocated and inaccessible to Rust
        // while the native bitmap may write through base.
        let handle = unsafe {
            b.FPDFBitmap_CreateEx(layout.width, layout.height, format, base, layout.stride)
        };

        if handle.is_null() {
            return Err(Error::BitmapAllocation);
        }

        // Install the guard before any fallible validation.
        let bitmap = Bitmap {
            bindings: b,
            handle,
        };

        // SAFETY: bitmap owns a live handle backed by words. These getters
        // return layout metadata without creating Rust references.
        let (actual_base, width, height, stride, actual_format) = unsafe {
            (
                b.FPDFBitmap_GetBuffer(handle),
                b.FPDFBitmap_GetWidth(handle),
                b.FPDFBitmap_GetHeight(handle),
                b.FPDFBitmap_GetStride(handle),
                b.FPDFBitmap_GetFormat(handle),
            )
        };

        if actual_base.is_null() || actual_base != base || actual_format != format {
            return Err(Error::BitmapLayout);
        }

        layout.validate(width, height, stride)?;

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
            right: layout.width as f32,
            bottom: layout.height as f32,
        };

        // SAFETY: the page and guarded bitmap are live. The matrix and clip
        // remain valid for this synchronous call. Flags are fixed at zero.
        unsafe {
            b.FPDF_RenderPageBitmapWithMatrix(bitmap.handle, self.handle, &matrix, &clip, 0);
        }

        // PDFium does not own the external buffer. Release its access before
        // reading words through Rust.
        drop(bitmap);
        Ok(words)
    }
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard uniquely owns the loaded page. Its document
        // remains borrowed until the guard is destroyed.
        unsafe {
            self.bindings.FPDF_ClosePage(self.handle);
        }
    }
}

impl Drop for Bitmap<'_> {
    fn drop(&mut self) {
        // SAFETY: the bitmap was successfully created and is destroyed
        // exactly once, before its external backing allocation is released.
        unsafe {
            self.bindings.FPDFBitmap_Destroy(self.handle);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Layout {
    width: i32,
    height: i32,
    stride: i32,
    pixels: usize,
}

impl Layout {
    fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidWindow);
        }

        let width = i32::try_from(width).map_err(|_| Error::BitmapTooLarge)?;
        let height = i32::try_from(height).map_err(|_| Error::BitmapTooLarge)?;

        let stride = width.checked_mul(4).ok_or(Error::BitmapTooLarge)?;

        // Maintain PDFium's signed bitmap extent limit independently
        // of Rust's potentially larger address space.
        let bytes = stride.checked_mul(height).ok_or(Error::BitmapTooLarge)?;

        let bytes = usize::try_from(bytes).map_err(|_| Error::BitmapTooLarge)?;

        if bytes > isize::MAX as usize {
            return Err(Error::BitmapTooLarge);
        }

        Ok(Self {
            width,
            height,
            stride,
            pixels: bytes / 4,
        })
    }

    fn validate(self, width: i32, height: i32, stride: i32) -> Result<()> {
        // External storage is exactly packed. A larger stride is also invalid.
        if width != self.width || height != self.height || stride <= 0 || stride != self.stride {
            return Err(Error::BitmapLayout);
        }

        let extent = stride.checked_mul(height).ok_or(Error::BitmapLayout)?;
        let extent = usize::try_from(extent).map_err(|_| Error::BitmapLayout)?;

        if self.pixels.checked_mul(4) != Some(extent) {
            return Err(Error::BitmapLayout);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    fn seg(kind: c_int, x: f64, y: f64, close: bool) -> (c_int, Point<PageSpace>, bool) {
        (kind, Point::new(x, y), close)
    }

    #[test]
    fn subpaths_follow_moves_closes_and_curves() {
        let (m, l, c) = (SEGMENT_MOVETO, SEGMENT_LINETO, SEGMENT_BEZIERTO);
        // Rectangle closed on its last lineto, then an open line, then a
        // lone moveto (dropped), then a curve.
        let raw = [
            seg(m, 0.0, 0.0, false),
            seg(l, 10.0, 0.0, false),
            seg(l, 10.0, 5.0, false),
            seg(l, 0.0, 5.0, true),
            seg(m, 20.0, 0.0, false),
            seg(l, 30.0, 0.0, false),
            seg(m, 99.0, 99.0, false),
            seg(m, 0.0, 10.0, false),
            seg(c, 10.0, 10.0, false),
            seg(c, 20.0, 10.0, false),
            seg(c, 30.0, 10.0, false),
        ];
        let (paths, curved) = build_subpaths(&raw, usize::MAX).unwrap();
        assert!(curved);
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[0].len(), 5, "closed: first point repeated");
        assert_eq!(paths[0][0], paths[0][4]);
        assert_eq!(paths[1], vec![Point::new(20.0, 0.0), Point::new(30.0, 0.0)]);
        assert_eq!(*paths[2].last().unwrap(), Point::new(30.0, 10.0));
        assert!(paths[2].iter().all(|p| (p.y - 10.0).abs() < 1e-9));

        // Drawing after a close continues from the subpath start.
        let raw = [
            seg(m, 0.0, 0.0, false),
            seg(l, 5.0, 0.0, true),
            seg(l, 0.0, 5.0, false),
        ];
        let (paths, curved) = build_subpaths(&raw, usize::MAX).unwrap();
        assert!(!curved);
        assert_eq!(paths[1], vec![Point::new(0.0, 0.0), Point::new(0.0, 5.0)]);

        // Malformed: truncated curve, curve without a start, unknown type.
        let bad =
            |raw: &[(c_int, Point<PageSpace>, bool)]| build_subpaths(raw, usize::MAX).unwrap_err();
        assert_eq!(
            bad(&[seg(m, 0.0, 0.0, false), seg(c, 1.0, 1.0, false)]),
            Build::Malformed
        );
        assert_eq!(
            bad(&[
                seg(c, 1.0, 1.0, false),
                seg(c, 1.0, 1.0, false),
                seg(c, 1.0, 1.0, false)
            ]),
            Build::Malformed
        );
        assert_eq!(bad(&[seg(7, 0.0, 0.0, false)]), Build::Malformed);
    }

    /// Codex 2.7 review: the point budget is charged while building, so a
    /// path of long curves stops at the budget instead of after allocating.
    #[test]
    fn point_budget_is_enforced_while_building() {
        let (m, l, c) = (SEGMENT_MOVETO, SEGMENT_LINETO, SEGMENT_BEZIERTO);
        let mut raw = vec![seg(m, 0.0, 0.0, false)];
        for k in 0..1000 {
            let x = f64::from(k) * 1000.0;
            raw.extend([
                seg(c, x + 300.0, 500.0, false),
                seg(c, x + 700.0, -500.0, false),
                seg(c, x + 1000.0, 0.0, false),
            ]);
        }
        // 1 + 1000 × 64 points are needed.
        assert_eq!(build_subpaths(&raw, 64_000).unwrap_err(), Build::TooLarge);
        assert_eq!(build_subpaths(&raw, 64_001).unwrap().0[0].len(), 64_001);
        let lines = [seg(m, 0.0, 0.0, false), seg(l, 1.0, 0.0, true)];
        // move + line + closing point + restart point.
        assert_eq!(build_subpaths(&lines, 3).unwrap_err(), Build::TooLarge);
        assert!(build_subpaths(&lines, 4).is_ok());
    }

    use super::*;

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn windows_file_length_boundary_without_allocation() {
        let max = u32::MAX as usize;

        assert_eq!(file_length(max), Ok(u32::MAX));
        assert_eq!(file_length(max + 1), Err(Error::InputTooLarge));
    }

    #[test]
    fn callback_checks_ranges_and_copies_exact_bytes() {
        let source = Rc::new(vec![10_u8, 20, 30, 40]);
        let param = Rc::as_ptr(&source).cast_mut().cast();
        let mut out = [0_u8; 2];

        // SAFETY: source remains live. out is separate and writable for
        // two bytes. Invalid requests must return before dereferencing.
        unsafe {
            assert_eq!(get_block(param, 1, out.as_mut_ptr(), 2), 1);
            assert_eq!(out, [20, 30]);

            assert_eq!(get_block(param, 3, out.as_mut_ptr(), 2), 0);
            assert_eq!(get_block(param, c_ulong::MAX, out.as_mut_ptr(), 2), 0);
            assert_eq!(get_block(param, 0, std::ptr::null_mut(), 1), 0);
            assert_eq!(get_block(std::ptr::null_mut(), 0, out.as_mut_ptr(), 1), 0);
        }

        assert_eq!(out, [20, 30]);
    }

    #[test]
    fn rejects_invalid_bitmap_sizes_before_allocation() {
        for (width, height) in [
            (0, 1),
            (1, 0),
            (u32::MAX, 1),
            (1, u32::MAX),
            (600_000_000, 1),
            (19_900, 28_100),
        ] {
            assert!(Layout::new(width, height).is_err());
        }

        let layout = Layout::new(513, 17).unwrap();
        assert_eq!(layout.stride, 2052);
        assert_eq!(layout.pixels, 513 * 17);
    }

    #[test]
    fn rejects_signed_short_padded_and_inconsistent_layouts() {
        let layout = Layout::new(10, 12).unwrap();

        layout.validate(10, 12, 40).unwrap();

        for stride in [-40, 0, 39, 41, i32::MAX] {
            assert_eq!(layout.validate(10, 12, stride), Err(Error::BitmapLayout));
        }

        assert!(layout.validate(11, 12, 40).is_err());
        assert!(layout.validate(10, 13, 40).is_err());
    }
}
