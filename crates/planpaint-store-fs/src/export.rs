//! PNG (task 1.6) and TIFF (task 3.8) export into `<project>/exports/`.
//!
//! Pixels are written exactly as given: 8-bit grey or RGB, no colour profile,
//! no gamma chunk (sRGB-encoded values, TR-09). Physical DPI is recorded (PNG
//! `pHYs`, TIFF resolution tags) so viewers and print paths know the
//! intended scale.

use crate::{Error, Result, io, write_atomic};
use planpaint_raster::{Gray8, Rgb8};
use std::path::{Path, PathBuf};

/// An image the store can export.
pub enum ExportImage<'a> {
    Gray(&'a Gray8),
    Rgb(&'a Rgb8),
}

/// The file format of an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    /// Baseline TIFF, Deflate compressed (see the `tiff` module).
    Tiff,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Tiff => "tiff",
        }
    }
}

/// A plain file stem: ASCII letters, digits, `-`, `_` and `.`, not starting with
/// a dot, at most 100 characters, not a Windows device name (`nul`, `com1`,
/// ...). Keeps exports inside `exports/`.
fn valid_stem(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or("").to_ascii_lowercase();
    let device = matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
        || ((base.starts_with("com") || base.starts_with("lpt"))
            && base.len() == 4
            && base.as_bytes()[3].is_ascii_digit());
    !device
        && !stem.is_empty()
        && stem.len() <= 100
        && !stem.starts_with('.')
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// PNG bytes for `image`, with `dpi` recorded as pixels per metre.
pub fn encode_png(image: ExportImage<'_>, dpi: f64) -> Result<Vec<u8>> {
    if !(dpi.is_finite() && dpi > 0.0) {
        return Err(Error::InvalidExport(format!("dpi {dpi}")));
    }
    let (w, h, color, bytes): (u32, u32, png::ColorType, &[u8]) = match image {
        ExportImage::Gray(g) => (g.width(), g.height(), png::ColorType::Grayscale, g.data()),
        ExportImage::Rgb(c) => (c.width(), c.height(), png::ColorType::Rgb, c.as_bytes()),
    };
    let ppm = (dpi / 0.0254).round();
    if ppm > f64::from(u32::MAX) {
        return Err(Error::InvalidExport(format!("dpi {dpi}")));
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_pixel_dims(Some(png::PixelDimensions {
        xppu: ppm as u32,
        yppu: ppm as u32,
        unit: png::Unit::Meter,
    }));
    let bad = |e: png::EncodingError| Error::InvalidExport(e.to_string());
    let mut writer = enc.write_header().map_err(bad)?;
    writer.write_image_data(bytes).map_err(bad)?;
    writer.finish().map_err(bad)?;
    Ok(out)
}

/// TIFF bytes for `image`, with `dpi` recorded in pixels per inch.
pub fn encode_tiff(image: ExportImage<'_>, dpi: f64) -> Result<Vec<u8>> {
    match image {
        ExportImage::Gray(g) => crate::tiff::encode(g.width(), g.height(), 1, g.data(), dpi),
        ExportImage::Rgb(c) => crate::tiff::encode(c.width(), c.height(), 3, c.as_bytes(), dpi),
    }
}

/// Bytes of `image` in `format`.
pub fn encode_image(image: ExportImage<'_>, dpi: f64, format: ExportFormat) -> Result<Vec<u8>> {
    match format {
        ExportFormat::Png => encode_png(image, dpi),
        ExportFormat::Tiff => encode_tiff(image, dpi),
    }
}

/// Writes `exports/<stem>.png` atomically and returns its path. An existing
/// export with the same name is replaced.
pub fn export_png(dir: &Path, stem: &str, image: ExportImage<'_>, dpi: f64) -> Result<PathBuf> {
    export_image(dir, stem, image, dpi, ExportFormat::Png)
}

/// Writes `exports/<stem>.<png|tiff>` atomically and returns its path. An
/// existing export with the same name is replaced.
pub fn export_image(
    dir: &Path,
    stem: &str,
    image: ExportImage<'_>,
    dpi: f64,
    format: ExportFormat,
) -> Result<PathBuf> {
    if !valid_stem(stem) {
        return Err(Error::InvalidExport(format!("file name {stem:?}")));
    }
    let bytes = encode_image(image, dpi, format)?;
    export_bytes(dir, stem, format.extension(), &bytes)
}

/// Writes finished export bytes to `exports/<stem>.<extension>` atomically
/// and returns the path (an existing export of that name is replaced).
/// `extension` is `png`, `tiff` or `pdf`.
pub fn export_bytes(dir: &Path, stem: &str, extension: &str, bytes: &[u8]) -> Result<PathBuf> {
    if !valid_stem(stem) {
        return Err(Error::InvalidExport(format!("file name {stem:?}")));
    }
    if !matches!(extension, "png" | "tiff" | "pdf") {
        return Err(Error::InvalidExport(format!("extension {extension:?}")));
    }
    let exports = dir.join("exports");
    // A linked `exports/` could send the write anywhere, including over the
    // managed source (Codex 3C review).
    if !exports.is_dir() {
        return Err(Error::NotAProject(dir.to_path_buf()));
    }
    if crate::is_link(&exports) {
        return Err(Error::InvalidExport("exports/ is a link".into()));
    }
    let path = exports.join(format!("{stem}.{extension}"));
    if path.exists() && crate::is_link(&path) {
        return Err(Error::InvalidExport(format!(
            "{} is a link",
            path.display()
        )));
    }
    write_atomic(&path, bytes)?;
    // Fail loudly if the rename did not land where expected.
    std::fs::metadata(&path).map_err(io(&path))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::valid_stem;

    #[test]
    fn stems_cannot_escape_exports() {
        for ok in ["page-0001", "plan_v2.final", "A"] {
            assert!(valid_stem(ok), "{ok}");
        }
        for bad in [
            "",
            "nul",
            "CON",
            "com1",
            "Lpt9.x",
            "aux.tar",
            ".hidden",
            "../x",
            "a/b",
            "a\\b",
            "c:x",
            "x y",
            "ü",
            &"a".repeat(101),
        ] {
            assert!(!valid_stem(bad), "{bad}");
        }
    }
}
