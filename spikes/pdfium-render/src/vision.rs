//! Task 0.7 driver: render with PDFium, segment with `spike-vision`, score against
//! testkit truth (fixtures) or write a coloured preview (local private PDFs).

use crate::render::{self, Mode};
use crate::{dll_path, ffi, inspect, mem, out_dir, write};
use planpaint_testkit::{catalog, pdf, raster};
use spike_vision::{Params, Segmentation, eval, segment};
use std::time::Instant;

fn pastel(id: u32) -> [u8; 3] {
    let mut h = u64::from(id).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 29;
    [
        (150 + (h & 0x5F)) as u8,
        (150 + ((h >> 8) & 0x5F)) as u8,
        (150 + ((h >> 16) & 0x5F)) as u8,
    ]
}

/// Original render (black on white) multiplied by a colour per detected room;
/// contained regions take their room's colour.
pub fn preview(g: &render::Gray, seg: &Segmentation) -> Result<Vec<u8>, String> {
    let rooms = seg.rooms();
    let mut rgb = vec![0u8; g.data.len() * 3];
    for (i, &c) in g.data.iter().enumerate() {
        let base = 255 - c;
        let col = match seg.labels[i] {
            0 => [255, 255, 255],
            l => {
                let r = seg.root(l);
                if rooms.contains(&r) {
                    pastel(r)
                } else {
                    [255, 255, 255]
                }
            }
        };
        for k in 0..3 {
            rgb[i * 3 + k] = (u16::from(base) * u16::from(col[k]) / 255) as u8;
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, g.width as u32, g.height as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .map_err(|e| e.to_string())?
        .write_image_data(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let lib = ffi::Lib::load(&dll_path())?;
    let dir = out_dir()?.join("vision");
    let mut rows = Vec::new();
    if let Some(path) = args.first() {
        return run_file(&lib, path, &dir);
    }
    println!(
        "{:<20} {:>3} {:>4} {:>2} {:>6} {:>6} {:>7} {:>6} {:>8} {:>6} {:>7}",
        "fixture",
        "dpi",
        "thr",
        "r",
        "rooms",
        "meanIoU",
        "minIoU",
        "merged",
        "spill_px",
        "frag",
        "ms"
    );
    for name in ["basic-two-rooms", "apartment", "apartment-combined"] {
        let spec = catalog()
            .into_iter()
            .find(|s| s.name == name)
            .ok_or("fixture")?;
        let bytes = pdf::write_pdf(&spec.scene);
        let doc = lib.open(bytes.clone())?;
        let page = doc.page(0)?;
        let insp = inspect::inspect(&page, &bytes)?;
        for dpi in [100u32, 150] {
            let g = render::render_gray(&page, &insp, dpi, Mode::Matrix)?;
            let truth = raster::rasterize(&spec.scene, dpi)?;
            let min_area = (100.0 * (f64::from(dpi) / 72.0).powi(2)) as u32; // 100 pt²
            for thr in [64u8, 128] {
                for r in [0u32, 1, 2, 3, 5, 8] {
                    let t = Instant::now();
                    let seg = segment(
                        &g.data,
                        g.width as u32,
                        g.height as u32,
                        Params {
                            ink_threshold: thr,
                            close_radius: r,
                            min_area,
                        },
                    );
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    let s = eval::score(&seg, &truth.data);
                    let frag = s.rooms.iter().map(|x| x.fragments).max().unwrap_or(0);
                    println!(
                        "{name:<20} {dpi:>3} {thr:>4} {r:>2} {:>6} {:>6.4} {:>7.4} {:>6} {:>8} {:>6} {ms:>7.1}",
                        s.detected_rooms, s.mean_iou, s.min_iou, s.merged_rooms, s.spill_px, frag
                    );
                    if dpi == 150 && thr == 128 && r == 2 && name == "apartment" {
                        write(dir.join("apartment-150dpi-r2.png"), &preview(&g, &seg)?)?;
                    }
                    rows.push(serde_json::json!({"fixture": name, "dpi": dpi, "threshold": thr, "radius": r, "ms": ms, "score": s}));
                }
            }
        }
    }
    let json = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
    write(out_dir()?.join("vision.json"), &json)
}

fn run_file(lib: &ffi::Lib, path: &str, dir: &std::path::Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("input")
        .to_string();
    let doc = lib.open(bytes.clone())?;
    let page = doc.page(0)?;
    let insp = inspect::inspect(&page, &bytes)?;
    println!(
        "{:>3} {:>4} {:>2} {:>11} {:>8} {:>6} {:>9} {:>8} {:>8} {:>9}",
        "dpi", "thr", "r", "pixels", "regions", "rooms", "children", "render", "segment", "peakMiB"
    );
    for dpi in [100u32, 150] {
        let t = Instant::now();
        let g = render::render_gray(&page, &insp, dpi, Mode::Matrix)?;
        let t_render = t.elapsed().as_secs_f64() * 1e3;
        let min_area = (100.0 * (f64::from(dpi) / 72.0).powi(2)) as u32;
        for (thr, r) in [(64u8, 0u32), (64, 2), (64, 4), (128, 2)] {
            let t = Instant::now();
            let seg = segment(
                &g.data,
                g.width as u32,
                g.height as u32,
                Params {
                    ink_threshold: thr,
                    close_radius: r,
                    min_area,
                },
            );
            let t_seg = t.elapsed().as_secs_f64() * 1e3;
            let kept = seg.regions.iter().filter(|x| x.kept).count();
            let children = seg.regions.iter().filter(|x| x.parent.is_some()).count();
            let peak = mem::read().map_or(0, |m| m.peak_working_set) as f64 / 1048576.0;
            println!(
                "{dpi:>3} {thr:>4} {r:>2} {:>11} {kept:>8} {:>6} {children:>9} {t_render:>8.0} {t_seg:>8.0} {peak:>9.0}",
                format!("{}x{}", g.width, g.height),
                seg.rooms().len()
            );
            if dpi == 100 {
                write(
                    dir.join(format!("{stem}-100dpi-t{thr}-r{r}.png")),
                    &preview(&g, &seg)?,
                )?;
            }
        }
    }
    Ok(())
}
