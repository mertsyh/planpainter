//! Rendering strategies and coverage images.

use crate::ffi::Page;
use crate::inspect::Inspection;
use serde::Serialize;

/// Coverage image: 0 = white paper, 255 = black ink (from mean of B, G, R).
#[derive(Clone, Debug)]
pub struct Gray {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Gray {
    pub fn cov(&self, x: usize, y: usize) -> f64 {
        f64::from(self.data[y * self.width + x]) / 255.0
    }

    pub fn to_png(&self) -> Vec<u8> {
        let inverted: Vec<u8> = self.data.iter().map(|v| 255 - v).collect();
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().expect("png header");
            w.write_image_data(&inverted).expect("png data");
            w.finish().expect("png finish");
        }
        out
    }
}

pub fn row_to_cov(row: &[u8], out: &mut [u8]) {
    for (o, px) in out.iter_mut().zip(row.as_chunks::<4>().0) {
        let sum = u32::from(px[0]) + u32::from(px[1]) + u32::from(px[2]);
        *o = 255 - ((sum + 1) / 3) as u8;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// FPDF_RenderPageBitmap: page fitted to the rounded canvas (integer path).
    Fit,
    /// FPDF_RenderPageBitmapWithMatrix with scale k = UserUnit · dpi / 72.
    Matrix,
    /// As `Matrix`, compensating for PDFium's base display rectangle being
    /// truncated to whole user units: k · W / floor(W) and k · H / floor(H).
    MatrixComp,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Fit, Mode::Matrix, Mode::MatrixComp];

    pub fn parse(s: &str) -> Result<Mode, String> {
        match s {
            "fit" => Ok(Mode::Fit),
            "matrix" => Ok(Mode::Matrix),
            "matrix-comp" => Ok(Mode::MatrixComp),
            _ => Err(format!("unknown render mode {s:?}")),
        }
    }

    pub fn scales(self, insp: &Inspection, dpi: u32) -> (f64, f64) {
        let k = insp.user_unit * f64::from(dpi) / 72.0;
        match self {
            Mode::Fit | Mode::Matrix => (k, k),
            Mode::MatrixComp => (
                k * insp.pdfium_width / insp.pdfium_width.floor().max(1.0),
                k * insp.pdfium_height / insp.pdfium_height.floor().max(1.0),
            ),
        }
    }
}

/// A window of the global page canvas.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub x0: usize,
    pub y0: usize,
    pub width: usize,
    pub height: usize,
}

/// Render one window of the page canvas, streaming BGRx rows to `sink`.
pub fn render_window(
    page: &Page<'_>,
    insp: &Inspection,
    dpi: u32,
    mode: Mode,
    win: Window,
    sink: &mut dyn FnMut(usize, &[u8]),
) -> Result<(), String> {
    let (cw, ch) = insp.canvas(dpi);
    match mode {
        Mode::Fit => page.render_fit(
            win.width,
            win.height,
            -(win.x0 as i32),
            -(win.y0 as i32),
            cw as i32,
            ch as i32,
            0,
            sink,
        ),
        Mode::Matrix | Mode::MatrixComp => {
            let (kx, ky) = mode.scales(insp, dpi);
            let m = [
                kx as f32,
                0.0,
                0.0,
                ky as f32,
                -(win.x0 as f32),
                -(win.y0 as f32),
            ];
            page.render_matrix(win.width, win.height, m, extra_flags(), sink)
        }
    }
}

/// Render the whole canvas into a coverage image.
pub fn render_gray(
    page: &Page<'_>,
    insp: &Inspection,
    dpi: u32,
    mode: Mode,
) -> Result<Gray, String> {
    let (w, h) = insp.canvas(dpi);
    let mut g = Gray {
        width: w,
        height: h,
        data: vec![0; w * h],
    };
    let win = Window {
        x0: 0,
        y0: 0,
        width: w,
        height: h,
    };
    render_window(page, insp, dpi, mode, win, &mut |y, row| {
        row_to_cov(row, &mut g.data[y * w..(y + 1) * w]);
    })?;
    Ok(g)
}

/// Render the canvas as tiles of `core`×`core` and stitch them into one image.
/// Each tile is rendered with `halo` extra pixels on every side (clamped to the
/// canvas); only the core is kept.
pub fn render_tiled_gray(
    page: &Page<'_>,
    insp: &Inspection,
    dpi: u32,
    mode: Mode,
    core: usize,
    halo: usize,
) -> Result<Gray, String> {
    let (w, h) = insp.canvas(dpi);
    let mut g = Gray {
        width: w,
        height: h,
        data: vec![0; w * h],
    };
    let mut cov = Vec::new();
    for ty in (0..h).step_by(core) {
        for tx in (0..w).step_by(core) {
            let (cw, ch) = (core.min(w - tx), core.min(h - ty));
            let (x0, y0) = (tx.saturating_sub(halo), ty.saturating_sub(halo));
            let (x1, y1) = ((tx + cw + halo).min(w), (ty + ch + halo).min(h));
            let win = Window {
                x0,
                y0,
                width: x1 - x0,
                height: y1 - y0,
            };
            cov.resize(win.width, 0);
            render_window(page, insp, dpi, mode, win, &mut |y, row| {
                let gy = y0 + y;
                if gy < ty || gy >= ty + ch {
                    return;
                }
                row_to_cov(row, &mut cov);
                let off = tx - x0;
                g.data[gy * w + tx..gy * w + tx + cw].copy_from_slice(&cov[off..off + cw]);
            })?;
        }
    }
    Ok(g)
}

/// Of the pixels that differ by more than 25%, how many lie within `band`
/// pixels of a tile boundary (`core` grid)?
pub fn seam_share(a: &Gray, b: &Gray, core: usize, band: usize) -> (usize, usize) {
    let mut near = 0;
    let mut total = 0;
    for y in 0..a.height {
        for x in 0..a.width {
            let i = y * a.width + x;
            if a.data[i].abs_diff(b.data[i]) > 64 {
                total += 1;
                let dx = (x % core).min(core - x % core);
                let dy = (y % core).min(core - y % core);
                near += usize::from(dx <= band || dy <= band);
            }
        }
    }
    (near, total)
}

/// Spike-only: extra PDFium render flags from `PLANPAINT_RENDER_FLAGS` (decimal or
/// 0x-hex), e.g. 0x4000 = FPDF_RENDER_NO_SMOOTHPATH. Default 0.
fn extra_flags() -> i32 {
    std::env::var("PLANPAINT_RENDER_FLAGS")
        .ok()
        .and_then(|v| match v.strip_prefix("0x") {
            Some(h) => i32::from_str_radix(h, 16).ok(),
            None => v.parse().ok(),
        })
        .unwrap_or(0)
}
