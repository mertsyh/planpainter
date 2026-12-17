//! Texture assets (task 3.5, D-028): imported images are normalized to an
//! 8-bit sRGB PNG without metadata and stored as `assets/<sha256>.png`,
//! named by the SHA-256 of the normalized bytes. The engine never downloads:
//! callers pass the bytes of a file they already have.
//!
//! Accepted inputs are PNG and baseline/progressive JPEG. Transparency is
//! composited over white (a texture covers the whole painted area). Size
//! limits are checked from the header, before any pixel is decoded.

use crate::{Error, Result, digest, io, write_atomic};
use planpaint_domain::Sha256;
use planpaint_raster::Rgb8;
use std::path::{Path, PathBuf};

/// Largest texture file accepted.
pub const MAX_TEXTURE_FILE_BYTES: u64 = 32 << 20;
/// Most pixels a texture may have (for example 5000 × 5000).
pub const MAX_TEXTURE_PIXELS: u64 = 25_000_000;
/// Smallest texture side.
pub const MIN_TEXTURE_SIDE: u32 = 4;

/// A stored texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureAsset {
    pub sha256: Sha256,
    pub width: u32,
    pub height: u32,
}

fn bad(m: impl Into<String>) -> Error {
    Error::InvalidTexture(m.into())
}

fn check_dims(w: u32, h: u32) -> Result<()> {
    if w < MIN_TEXTURE_SIDE || h < MIN_TEXTURE_SIDE {
        return Err(bad(format!(
            "{w} x {h} is smaller than {MIN_TEXTURE_SIDE} x {MIN_TEXTURE_SIDE}"
        )));
    }
    if u64::from(w) * u64::from(h) > MAX_TEXTURE_PIXELS {
        return Err(bad(format!(
            "{w} x {h} has more than {MAX_TEXTURE_PIXELS} pixels"
        )));
    }
    Ok(())
}

/// Composites `a` (0..=255) of `c` over white.
fn over_white(c: u8, a: u8) -> u8 {
    let (c, a) = (u32::from(c), u32::from(a));
    ((c * a + 255 * (255 - a) + 127) / 255) as u8
}

fn decode_png(bytes: &[u8]) -> Result<Rgb8> {
    let err = |e: png::DecodingError| bad(format!("PNG: {e}"));
    let limits = png::Limits {
        bytes: (MAX_TEXTURE_PIXELS * 8) as usize,
    };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(err)?;
    let (w, h) = (reader.info().width, reader.info().height);
    check_dims(w, h)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| bad("PNG too large"))?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(size)
        .map_err(|_| bad("PNG: out of memory"))?;
    buf.resize(size, 0);
    let frame = reader.next_frame(&mut buf).map_err(err)?;
    let buf = &buf[..frame.buffer_size()];
    let n = w as usize * h as usize;
    let data: Vec<[u8; 3]> = match frame.color_type {
        png::ColorType::Grayscale => buf.iter().map(|&g| [g; 3]).collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[g, a]| [over_white(g, a); 3])
            .collect(),
        png::ColorType::Rgb => buf.as_chunks::<3>().0.to_vec(),
        png::ColorType::Rgba => buf
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, a]| [over_white(r, a), over_white(g, a), over_white(b, a)])
            .collect(),
        png::ColorType::Indexed => return Err(bad("PNG: palette was not expanded")),
    };
    if data.len() != n {
        return Err(bad("PNG: unexpected row layout"));
    }
    Rgb8::new(w, h, data).map_err(|e| bad(e.to_string()))
}

fn decode_jpeg(bytes: &[u8]) -> Result<Rgb8> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let err = |e: zune_jpeg::errors::DecodeErrors| bad(format!("JPEG: {e:?}"));
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(16_384)
        .set_max_height(16_384);
    let mut decoder =
        zune_jpeg::JpegDecoder::new_with_options(std::io::Cursor::new(bytes), options);
    decoder.decode_headers().map_err(err)?;
    let info = decoder.info().ok_or_else(|| bad("JPEG: no header"))?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    check_dims(w, h)?;
    let pixels = decoder.decode().map_err(err)?;
    let rgb = pixels.as_chunks::<3>().0;
    if rgb.len() != w as usize * h as usize || decoder.output_colorspace() != Some(ColorSpace::RGB)
    {
        return Err(bad("JPEG: unexpected output layout"));
    }
    Rgb8::new(w, h, rgb.to_vec()).map_err(|e| bad(e.to_string()))
}

/// Decodes a PNG or JPEG into 8-bit RGB, within the size limits.
pub fn decode_texture(bytes: &[u8]) -> Result<Rgb8> {
    if bytes.len() as u64 > MAX_TEXTURE_FILE_BYTES {
        return Err(bad(format!(
            "the file has more than {MAX_TEXTURE_FILE_BYTES} bytes"
        )));
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)
    } else {
        Err(bad("only PNG and JPEG textures are supported"))
    }
}

/// Normalized PNG bytes: RGB8, no metadata chunks (no pHYs, no gamma).
fn encode(image: &Rgb8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, image.width(), image.height());
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let e = |e: png::EncodingError| bad(e.to_string());
    let mut writer = enc.write_header().map_err(e)?;
    writer.write_image_data(image.as_bytes()).map_err(e)?;
    writer.finish().map_err(e)?;
    Ok(out)
}

fn texture_path(dir: &Path, sha: &Sha256) -> PathBuf {
    dir.join("assets").join(format!("{}.png", sha.to_hex()))
}

/// Normalizes and stores a texture. Importing the same image again finds
/// the existing asset (verified) and writes nothing.
pub fn import_texture(dir: &Path, bytes: &[u8]) -> Result<TextureAsset> {
    let image = decode_texture(bytes)?;
    let png = encode(&image)?;
    let sha = digest(&png);
    let asset = TextureAsset {
        sha256: sha,
        width: image.width(),
        height: image.height(),
    };
    let path = texture_path(dir, &sha);
    let assets = dir.join("assets");
    if !assets.is_dir() {
        return Err(Error::NotAProject(dir.to_path_buf()));
    }
    // Never read or write through a link (Codex 3B review).
    if crate::is_link(&assets) {
        return Err(bad("assets/ is a link"));
    }
    match std::fs::symlink_metadata(&path) {
        Ok(m) if crate::is_link(&path) || !m.is_file() => {
            return Err(bad(format!("{} is not a regular file", path.display())));
        }
        // Same name, same size: compare the bytes (bounded by our own size).
        Ok(m) if m.len() == png.len() as u64 => {
            if crate::read_bounded(&path, png.len() as u64).is_ok_and(|b| b == png) {
                return Ok(asset);
            }
        }
        // A damaged asset with this name is replaced.
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io(&path)(e)),
    }
    write_atomic(&path, &png)?;
    Ok(asset)
}

/// Width and height of a stored texture from its PNG header, without
/// decoding pixels.
pub fn texture_size(dir: &Path, sha: &Sha256) -> Result<(u32, u32)> {
    let path = texture_path(dir, sha);
    let file = std::fs::File::open(&path).map_err(io(&path))?;
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|e| bad(format!("{}: {e}", path.display())))?;
    let (w, h) = (reader.info().width, reader.info().height);
    check_dims(w, h)?;
    Ok((w, h))
}

/// Loads a stored texture, verifying its hash.
pub fn load_texture(dir: &Path, sha: &Sha256) -> Result<Rgb8> {
    let path = texture_path(dir, sha);
    let bytes = crate::read_bounded(&path, MAX_TEXTURE_FILE_BYTES.max(MAX_TEXTURE_PIXELS * 4))
        .map_err(|e| match e {
            Error::Io { .. } => e,
            other => bad(other.to_string()),
        })?;
    if digest(&bytes) != *sha {
        return Err(bad(format!("{} does not match its hash", path.display())));
    }
    let image = decode_png(&bytes)?;
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_over_white() {
        assert_eq!(over_white(0, 255), 0);
        assert_eq!(over_white(0, 0), 255);
        assert_eq!(over_white(100, 128), 177);
    }
}
