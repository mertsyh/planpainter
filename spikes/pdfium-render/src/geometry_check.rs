//! Task 0.5 cross-check: does PDFium resolve page geometry (inheritance, CropBox
//! clipping, reversed corners, Rotate normalization) the same way as the lopdf-based
//! reader in `spike-coordinates`?

use crate::{dll_path, ffi, out_dir, write};
use planpaint_testkit::{catalog, pdf};
use spike_coordinates::edge_cases;
use spike_coordinates::pdf::read_geometries;

pub fn run() -> Result<(), String> {
    let lib = ffi::Lib::load(&dll_path())?;
    let mut inputs: Vec<(String, Vec<u8>)> = edge_cases::cases()
        .into_iter()
        .map(|c| (c.name.to_string(), c.pdf))
        .collect();
    inputs.extend(
        catalog()
            .into_iter()
            .map(|s| (s.name.to_string(), pdf::write_pdf(&s.scene))),
    );

    let mut rows = Vec::new();
    let mut mismatches = 0;
    for (name, bytes) in inputs {
        let ours = read_geometries(&bytes).map_err(|e| format!("{name}: {e}"))?;
        let doc = lib.open(bytes)?;
        for (i, g) in ours.iter().enumerate() {
            let page = doc.page(i as i32)?;
            let bb = page.bounding_box().ok_or("bounding box")?;
            let pdfium = serde_json::json!({
                "width": page.width(), "height": page.height(),
                "rotation_quarters": page.rotation(),
                "effective_box": [bb.left, bb.bottom, bb.right, bb.top],
            });
            let verdict = match g {
                Ok(g) => {
                    let (w, h) = g.page_size();
                    let (w, h) = (w / g.user_unit, h / g.user_unit);
                    let c = g.crop_box;
                    let d = [
                        page.width() - w,
                        page.height() - h,
                        bb.left - c.left,
                        bb.bottom - c.bottom,
                        bb.right - c.right,
                        bb.top - c.top,
                    ];
                    let rot_ok = i32::from(g.rotation.quarter_turns()) == page.rotation();
                    // NaN must count as a mismatch: f64::max would silently drop it.
                    let max = if d.iter().all(|v| v.is_finite()) {
                        d.iter().fold(0.0f64, |m, v| m.max(v.abs()))
                    } else {
                        f64::INFINITY
                    };
                    // PDFium stores boxes as f32.
                    if rot_ok && max < 1e-3 {
                        "agree".to_string()
                    } else {
                        format!("DIFFER (max {max:.4}, rotation ok {rot_ok})")
                    }
                }
                Err(e) => format!("ours rejects ({e}); PDFium renders it"),
            };
            if verdict.starts_with("DIFFER") {
                mismatches += 1;
            }
            println!("{name:<40} page {} {verdict}  pdfium {pdfium}", i + 1);
            rows.push(serde_json::json!({
                "input": name, "page": i + 1, "ours": format!("{g:?}"), "pdfium": pdfium, "verdict": verdict
            }));
        }
    }
    let json = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
    write(out_dir()?.join("geometry.json"), &json)?;
    println!("{mismatches} mismatching page(s)");
    Ok(())
}
