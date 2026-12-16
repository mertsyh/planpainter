//! The only unsafe module in the adapter.
//!
//! Invariants:
//! - The dedicated worker exclusively owns the initialized library.
//! - Document bytes remain immutable and address-stable through CloseDocument.
//! - Pages borrow documents. Bitmap storage outlives its native bitmap.
//! - No native handle or foreign-memory reference crosses the worker boundary.

use crate::{Error, Gray8, Inspection, Result};
use pdfium_render::prelude::{
    FPDF_BITMAP, FPDF_DOCUMENT, FPDF_FILEACCESS, FPDF_PAGE, FS_MATRIX, FS_RECTF, PdfBitmapFormat,
    Pdfium, PdfiumLibraryBindings,
};
use planpaint_domain::{PageGeometry, UserRect, Window};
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

        let mut data = Vec::new();
        data.try_reserve_exact(layout.pixels)
            .map_err(|_| Error::BitmapAllocation)?;

        data.extend(words.into_iter().map(|word| {
            let [blue, green, red, _] = word.to_ne_bytes();
            let sum = u16::from(blue) + u16::from(green) + u16::from(red);
            ((sum + 1) / 3) as u8
        }));

        Ok(Gray8 {
            width: layout.width as u32,
            height: layout.height as u32,
            data,
        })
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
