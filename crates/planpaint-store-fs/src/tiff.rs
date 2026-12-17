//! Baseline TIFF encoder for exports (task 3.8).
//!
//! One little-endian image file directory, 8-bit grey or RGB, chunky
//! samples, Deflate (zlib) compression with horizontal differencing
//! (Predictor 2), strips of about 64 KiB, resolution in pixels per inch.
//! No colour profile: values are sRGB-encoded as given, like the PNG export.
//! Classic TIFF only: a file whose offsets would pass 4 GiB is refused.

use crate::{Error, Result};
use std::io::Write;

/// Uncompressed bytes per strip, roughly (whole rows).
const STRIP_BYTES: usize = 64 * 1024;

const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;

/// One IFD entry: tag, type, count and either an inline value or the
/// offset of its out-of-line data.
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    value: u32,
}

fn too_large() -> Error {
    Error::InvalidExport("image too large for a classic TIFF (4 GiB)".into())
}

fn offset(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| too_large())
}

/// TIFF bytes for an image of `width × height` pixels with `channels`
/// (1 or 3) interleaved 8-bit samples per pixel in `data`, at `dpi`.
pub(crate) fn encode(
    width: u32,
    height: u32,
    channels: u8,
    data: &[u8],
    dpi: f64,
) -> Result<Vec<u8>> {
    if !(dpi.is_finite() && dpi > 0.0) {
        return Err(Error::InvalidExport(format!("dpi {dpi}")));
    }
    if !matches!(channels, 1 | 3) || width == 0 || height == 0 {
        return Err(Error::InvalidExport(
            "empty image or bad channel count".into(),
        ));
    }
    let row = width as usize * usize::from(channels);
    if data.len() != row * height as usize {
        return Err(Error::InvalidExport(
            "pixel data does not match the size".into(),
        ));
    }
    // Resolution as a rational with three decimals.
    let num = (dpi * 1000.0).round();
    if !(1.0..=f64::from(u32::MAX)).contains(&num) {
        return Err(Error::InvalidExport(format!("dpi {dpi}")));
    }
    let res = [num as u32, 1000u32];

    let rows_per_strip = (STRIP_BYTES / row).clamp(1, height as usize);
    let mut out: Vec<u8> = b"II*\0\0\0\0\0".to_vec(); // IFD offset patched below
    let mut strip_offsets = Vec::new();
    let mut strip_counts = Vec::new();
    let mut diff = vec![0u8; row];
    let ch = usize::from(channels);
    for strip in data.chunks(row * rows_per_strip) {
        let start = out.len();
        strip_offsets.push(offset(start)?);
        let mut z = flate2::write::ZlibEncoder::new(&mut out, flate2::Compression::new(6));
        for r in strip.chunks_exact(row) {
            // Predictor 2: each sample minus the same sample one pixel left.
            diff[..ch].copy_from_slice(&r[..ch]);
            for i in ch..row {
                diff[i] = r[i].wrapping_sub(r[i - ch]);
            }
            z.write_all(&diff)
                .map_err(|e| Error::InvalidExport(e.to_string()))?;
        }
        z.finish()
            .map_err(|e| Error::InvalidExport(e.to_string()))?;
        strip_counts.push(offset(out.len() - start)?);
        if out.len() % 2 == 1 {
            out.push(0); // keep offsets word aligned
        }
    }

    // Out-of-line values.
    let longs = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let strips = offset(strip_offsets.len())?;
    let (offsets_value, counts_value) = if strips == 1 {
        (strip_offsets[0], strip_counts[0])
    } else {
        (
            external(&mut out, &longs(&strip_offsets))?,
            external(&mut out, &longs(&strip_counts))?,
        )
    };
    let bits_value = if channels == 1 {
        8
    } else {
        external(&mut out, &[8, 0, 8, 0, 8, 0])?
    };
    let res_value = external(&mut out, &longs(&res))?;

    let entry = |tag, kind, count, value| Entry {
        tag,
        kind,
        count,
        value,
    };
    let entries = [
        entry(256, LONG, 1, width),
        entry(257, LONG, 1, height),
        entry(258, SHORT, u32::from(channels), bits_value),
        entry(259, SHORT, 1, 8), // Adobe Deflate
        entry(262, SHORT, 1, if channels == 1 { 1 } else { 2 }),
        entry(273, LONG, strips, offsets_value),
        entry(277, SHORT, 1, u32::from(channels)),
        entry(278, LONG, 1, rows_per_strip as u32),
        entry(279, LONG, strips, counts_value),
        entry(282, RATIONAL, 1, res_value),
        entry(283, RATIONAL, 1, res_value),
        entry(284, SHORT, 1, 1), // chunky
        entry(296, SHORT, 1, 2), // inch
        entry(317, SHORT, 1, 2), // horizontal differencing
    ];
    let ifd = offset(out.len())?;
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for e in &entries {
        out.extend_from_slice(&e.tag.to_le_bytes());
        out.extend_from_slice(&e.kind.to_le_bytes());
        out.extend_from_slice(&e.count.to_le_bytes());
        if e.kind == SHORT && e.count == 1 {
            // A single SHORT sits left-justified in the value field.
            out.extend_from_slice(&(e.value as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
        } else {
            out.extend_from_slice(&e.value.to_le_bytes());
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    offset(out.len())?;
    out[4..8].copy_from_slice(&ifd.to_le_bytes());
    Ok(out)
}

/// Appends an out-of-line value, word aligned, and returns its offset.
fn external(out: &mut Vec<u8>, bytes: &[u8]) -> Result<u32> {
    let at = offset(out.len())?;
    out.extend_from_slice(bytes);
    if out.len() % 2 == 1 {
        out.push(0);
    }
    Ok(at)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Read;

    /// A minimal reader for what [`encode`] writes: returns
    /// `(width, height, channels, pixels, dpi)`.
    pub(crate) fn decode(b: &[u8]) -> (u32, u32, u8, Vec<u8>, f64) {
        assert_eq!(&b[..4], b"II*\0");
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let ifd = u32_at(4) as usize;
        let n = usize::from(u16_at(ifd));
        let mut tags = std::collections::BTreeMap::new();
        let mut last = 0;
        for i in 0..n {
            let e = ifd + 2 + 12 * i;
            let (tag, kind, count) = (u16_at(e), u16_at(e + 2), u32_at(e + 4));
            assert!(tag > last, "tags ascending");
            last = tag;
            tags.insert(tag, (kind, count, e + 8));
        }
        assert_eq!(u32_at(ifd + 2 + 12 * n), 0, "one IFD");
        let value = |tag: u16| {
            let (kind, _, at) = tags[&tag];
            if kind == SHORT {
                u32::from(u16_at(at))
            } else {
                u32_at(at)
            }
        };
        let array = |tag: u16| -> Vec<u32> {
            let (kind, count, at) = tags[&tag];
            assert_eq!(kind, LONG);
            if count == 1 {
                vec![u32_at(at)]
            } else {
                let base = u32_at(at) as usize;
                (0..count as usize).map(|i| u32_at(base + 4 * i)).collect()
            }
        };
        let (w, h, ch) = (value(256), value(257), value(277) as u8);
        assert_eq!(value(259), 8);
        assert_eq!(value(317), 2);
        assert_eq!(value(284), 1);
        assert_eq!(value(296), 2);
        let res_at = u32_at(tags[&282].2) as usize;
        let dpi = f64::from(u32_at(res_at)) / f64::from(u32_at(res_at + 4));
        let row = w as usize * usize::from(ch);
        let mut pixels = Vec::new();
        for (o, c) in array(273).into_iter().zip(array(279)) {
            let mut raw = Vec::new();
            flate2::read::ZlibDecoder::new(&b[o as usize..(o + c) as usize])
                .read_to_end(&mut raw)
                .unwrap();
            for r in raw.chunks_exact_mut(row) {
                for i in usize::from(ch)..row {
                    r[i] = r[i].wrapping_add(r[i - usize::from(ch)]);
                }
            }
            pixels.extend(raw);
        }
        (w, h, ch, pixels, dpi)
    }

    #[test]
    fn round_trips_grey_and_rgb_over_several_strips() {
        // 300 x 700 RGB: 900-byte rows, 72 rows per strip, 10 strips.
        let (w, h) = (300u32, 700u32);
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 7 % 251) as u8).collect();
        let b = encode(w, h, 3, &rgb, 150.0).unwrap();
        assert_eq!(decode(&b), (w, h, 3, rgb.clone(), 150.0));
        assert_eq!(b, encode(w, h, 3, &rgb, 150.0).unwrap(), "deterministic");
        // One strip, grey, fractional dpi.
        let grey = vec![0, 128, 255, 7, 9, 200];
        let b = encode(3, 2, 1, &grey, 72.5).unwrap();
        assert_eq!(decode(&b), (3, 2, 1, grey, 72.5));
    }

    #[test]
    fn refuses_bad_inputs() {
        assert!(encode(2, 1, 3, &[0; 6], 0.0).is_err());
        assert!(encode(2, 1, 3, &[0; 6], f64::NAN).is_err());
        assert!(encode(2, 1, 3, &[0; 5], 72.0).is_err());
        assert!(encode(2, 1, 2, &[0; 4], 72.0).is_err());
        assert!(encode(0, 1, 1, &[], 72.0).is_err());
    }
}
