//! Page inspection from the PDF itself (never from fixture truth), and the
//! PDF-user-space → canonical-page-space transform built from it (D-017 draft).

use crate::ffi::{Page, Rect};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Inspection {
    /// PDFium page size (displayed, after /Rotate), in user units.
    pub pdfium_width: f64,
    pub pdfium_height: f64,
    pub rotation_quarters: i32,
    pub media_box: Option<Rect>,
    /// Leaf /CropBox as PDFium reports it (None if absent on the page dictionary).
    pub crop_box: Option<Rect>,
    /// Effective box PDFium renders.
    pub bounding_box: Rect,
    /// /UserUnit read with lopdf (PDFium exposes no getter). 1.0 when absent.
    pub user_unit: f64,
    pub user_unit_source: &'static str,
}

impl Inspection {
    /// Displayed page size in canonical units (points × UserUnit).
    pub fn canonical_size(&self) -> (f64, f64) {
        (
            self.pdfium_width * self.user_unit,
            self.pdfium_height * self.user_unit,
        )
    }

    /// Expected canvas in pixels at `dpi`, derived only from inspected metadata.
    pub fn canvas(&self, dpi: u32) -> (usize, usize) {
        let s = f64::from(dpi) / 72.0;
        let (w, h) = self.canonical_size();
        (
            ((w * s).round() as usize).max(1),
            ((h * s).round() as usize).max(1),
        )
    }

    /// PDF user space → canonical page space (displayed, CropBox-relative, y-down,
    /// units = points × UserUnit), using the effective box.
    pub fn user_to_canonical(&self, x: f64, y: f64) -> (f64, f64) {
        let Rect {
            left: l,
            bottom: b,
            right: r,
            top: t,
        } = self.bounding_box;
        let u = self.user_unit;
        match self.rotation_quarters.rem_euclid(4) {
            0 => (u * (x - l), u * (t - y)),
            1 => (u * (y - b), u * (x - l)),
            2 => (u * (r - x), u * (y - b)),
            _ => (u * (t - y), u * (r - x)),
        }
    }
}

pub fn inspect(page: &Page<'_>, pdf_bytes: &[u8]) -> Result<Inspection, String> {
    let mut insp = inspect_without_user_unit(page)?;
    if let Some(u) = read_user_unit(pdf_bytes)? {
        insp.user_unit = u;
        insp.user_unit_source = "page /UserUnit (lopdf)";
    }
    Ok(insp)
}

/// PDFium-only inspection; UserUnit defaults to 1.0 (PDFium has no getter).
pub fn inspect_without_user_unit(page: &Page<'_>) -> Result<Inspection, String> {
    Ok(Inspection {
        pdfium_width: page.width(),
        pdfium_height: page.height(),
        rotation_quarters: page.rotation(),
        media_box: page.media_box(),
        crop_box: page.crop_box(),
        bounding_box: page
            .bounding_box()
            .ok_or("FPDF_GetPageBoundingBox failed")?,
        user_unit: 1.0,
        user_unit_source: "absent; default 1.0",
    })
}

/// Read /UserUnit of the first page. It is page-specific (not inheritable) per
/// ISO 32000-1 Table 30. Indirect references are resolved.
pub fn read_user_unit(pdf_bytes: &[u8]) -> Result<Option<f64>, String> {
    let doc = lopdf::Document::load_mem(pdf_bytes).map_err(|e| format!("lopdf: {e}"))?;
    let first = *doc
        .get_pages()
        .values()
        .next()
        .ok_or("document has no pages")?;
    let dict = doc
        .get_dictionary(first)
        .map_err(|e| format!("lopdf page: {e}"))?;
    let Ok(obj) = dict.get(b"UserUnit") else {
        return Ok(None);
    };
    let (_, obj) = doc
        .dereference(obj)
        .map_err(|e| format!("lopdf UserUnit: {e}"))?;
    let u = obj
        .as_float_f64()
        .map_err(|e| format!("/UserUnit is not a number: {e}"))?;
    if !(u.is_finite() && u > 0.0) {
        return Err(format!("/UserUnit {u} is not finite and positive"));
    }
    Ok(Some(u))
}
