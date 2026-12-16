//! Phase 0 task 0.4 spike: PDFium rendering, inspection, extraction, measurement.
//!
//! Commands (run from the repository root):
//!   cargo run -p spike-pdfium-render --release -- fixtures
//!   cargo run -p spike-pdfium-render --release -- tiles
//!   cargo run -p spike-pdfium-render --release -- extract
//!   cargo run -p spike-pdfium-render --release -- bench [--reps N]
//!
//! PDFium is loaded from `PLANPAINT_PDFIUM_DLL` or, by default, from
//! `%LOCALAPPDATA%\planpaint-dev\pdfium\chromium-8179\bin\pdfium.dll`.
//! Results go to `target/spike-0.4/`.

mod bench;
mod compare;
mod export;
mod ffi;
mod geometry_check;
mod inspect;
mod layers;
mod mem;
mod render;
mod vision;

use planpaint_testkit::scene::Scene;
use planpaint_testkit::{catalog, pdf, raster};
use render::Mode;
use serde::Serialize;
use std::path::PathBuf;
use std::process::ExitCode;

const DPIS: [u32; 2] = [72, 150];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("fixtures") => cmd_fixtures(),
        Some("tiles") => cmd_tiles(),
        Some("extract") => cmd_extract(),
        Some("geometry") => geometry_check::run(),
        Some("export") => export::run(),
        Some("probe") => cmd_probe(&args[1..]),
        Some("vision") => vision::run(&args[1..]),
        Some("layers") => layers::run(&args[1..]),
        Some("bench") => bench::driver(&args[1..]),
        Some("bench-one") => bench::child(&args[1..]),
        _ => {
            Err("usage: spike-pdfium-render <fixtures|tiles|extract|geometry|export|probe|vision|layers|bench>".into())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn dll_path() -> PathBuf {
    if let Ok(p) = std::env::var("PLANPAINT_PDFIUM_DLL") {
        return PathBuf::from(p);
    }
    let base = std::env::var("LOCALAPPDATA").unwrap_or_default();
    PathBuf::from(base).join(r"planpaint-dev\pdfium\chromium-8179\bin\pdfium.dll")
}

pub fn out_dir() -> Result<PathBuf, String> {
    let d = PathBuf::from("target/spike-0.4");
    std::fs::create_dir_all(&d).map_err(|e| format!("create {}: {e}", d.display()))?;
    Ok(d)
}

fn write(path: PathBuf, bytes: &[u8]) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("create {}: {e}", p.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

/// The same scene without furniture, hatches, text, or door swings: a clean control
/// whose only ink is the walls, so ground-truth wall labels can be compared directly.
fn walls_only(s: &Scene) -> Scene {
    let mut c = s.clone();
    c.furniture.clear();
    c.hatches.clear();
    c.texts.clear();
    for o in &mut c.openings {
        o.swing = None;
    }
    c
}

#[derive(Serialize)]
struct ModeResult {
    mode: Mode,
    dims: (usize, usize),
    edges: Option<compare::Edges>,
    control: Option<compare::ControlMetrics>,
    /// Full scene vs the `apartment` base at the same DPI and mode.
    variant_diff: Option<compare::Diff>,
    /// Darkness of the sofa's top edge (furniture layer probe).
    sofa_probe: Option<f64>,
    error: Option<String>,
}

#[derive(Serialize)]
struct CaseResult {
    fixture: String,
    dpi: u32,
    expected_dims: (u32, u32),
    canvas_from_inspection: (usize, usize),
    canvas_if_user_unit_ignored: (usize, usize),
    dims_ok: bool,
    inspection: inspect::Inspection,
    modes: Vec<ModeResult>,
}

fn cmd_fixtures() -> Result<(), String> {
    let lib = ffi::Lib::load(&dll_path())?;
    let out = out_dir()?;
    let mut results = Vec::new();
    let mut bases: Vec<((u32, Mode), render::Gray)> = Vec::new();

    for spec in catalog() {
        let control = walls_only(&spec.scene);
        let control_pdf = pdf::write_pdf(&control);
        let full_pdf = pdf::write_pdf(&spec.scene);
        let cdoc = lib.open(control_pdf.clone())?;
        let cpage = cdoc.page(0)?;
        let fdoc = lib.open(full_pdf.clone())?;
        let fpage = fdoc.page(0)?;
        let insp = inspect::inspect(&cpage, &control_pdf)?;

        for dpi in DPIS {
            let truth = raster::rasterize(&spec.scene, dpi)?;
            let canvas = insp.canvas(dpi);
            let mut ignored = insp.clone();
            ignored.user_unit = 1.0;
            let mut case = CaseResult {
                fixture: spec.name.to_string(),
                dpi,
                expected_dims: (truth.width, truth.height),
                canvas_from_inspection: canvas,
                canvas_if_user_unit_ignored: ignored.canvas(dpi),
                dims_ok: canvas == (truth.width as usize, truth.height as usize),
                inspection: insp.clone(),
                modes: Vec::new(),
            };
            for mode in Mode::ALL {
                let mut r = ModeResult {
                    mode,
                    dims: canvas,
                    edges: None,
                    control: None,
                    variant_diff: None,
                    sofa_probe: None,
                    error: None,
                };
                let g = render::render_gray(&cpage, &insp, dpi, mode)?;
                r.edges = Some(compare::edges(&g, &control, dpi));
                match compare::control_metrics(&g, &truth) {
                    Ok(m) => r.control = Some(m),
                    Err(e) => r.error = Some(e),
                }
                let full = render::render_gray(&fpage, &insp, dpi, mode)?;
                if spec.name != "basic-two-rooms" {
                    r.sofa_probe = Some(compare::probe_hline(&full, dpi, 180.0, 220.0, 150.0));
                }
                if spec.name == "apartment" {
                    bases.push(((dpi, mode), full.clone()));
                } else if let Some((_, base)) = bases.iter().find(|(k, _)| *k == (dpi, mode)) {
                    r.variant_diff = compare::diff(&full, base).ok();
                }
                if dpi == 72 && mode == Mode::MatrixComp {
                    write(
                        out.join(format!("renders/{}-72dpi.png", spec.name)),
                        &full.to_png(),
                    )?;
                }
                case.modes.push(r);
            }
            results.push(case);
        }
    }

    let json = serde_json::to_vec_pretty(&results).map_err(|e| e.to_string())?;
    write(out.join("fixtures.json"), &json)?;

    println!(
        "{:<22} {:>3} {:<11} {:>4} {:>7} {:>7} {:>9} {:>9} {:>7} {:>7} {:>9} {:>6}",
        "fixture",
        "dpi",
        "mode",
        "dims",
        "edgeMax",
        "scaleX",
        "scaleY",
        "interior",
        "clear",
        "IoU",
        "varDiff",
        "sofa"
    );
    for c in &results {
        for m in &c.modes {
            let e = m.edges.as_ref();
            let f = |v: Option<f64>, p: usize| v.map_or("-".into(), |v| format!("{v:.p$}"));
            println!(
                "{:<22} {:>3} {:<11} {:>4} {:>7} {:>7} {:>9} {:>9} {:>7} {:>7} {:>9} {:>6}",
                c.fixture,
                c.dpi,
                format!("{:?}", m.mode),
                if c.dims_ok { "ok" } else { "BAD" },
                f(e.and_then(compare::Edges::max_abs), 3),
                f(e.and_then(|e| e.scale_error_x).map(|v| v * 1e4), 2),
                f(e.and_then(|e| e.scale_error_y).map(|v| v * 1e4), 2),
                f(m.control.as_ref().map(|c| c.interior_dark_ratio), 4),
                f(m.control.as_ref().map(|c| c.clear_white_ratio), 4),
                f(m.control.as_ref().map(|c| c.wall_iou), 4),
                f(m.variant_diff.as_ref().map(|d| d.mean_abs * 1e3), 3),
                f(m.sofa_probe, 2),
            );
        }
    }
    println!("(scaleX/scaleY in units of 1e-4; varDiff = mean |Δ| × 1e3 vs apartment)");
    println!("wrote {}", out.join("fixtures.json").display());
    Ok(())
}

fn cmd_tiles() -> Result<(), String> {
    let lib = ffi::Lib::load(&dll_path())?;
    let mut rows = Vec::new();
    for name in ["apartment", "apartment-combined"] {
        let spec = catalog()
            .into_iter()
            .find(|s| s.name == name)
            .ok_or("missing fixture")?;
        let bytes = pdf::write_pdf(&spec.scene);
        let doc = lib.open(bytes.clone())?;
        let page = doc.page(0)?;
        let insp = inspect::inspect(&page, &bytes)?;
        for dpi in [150, 300] {
            for mode in Mode::ALL {
                let whole = render::render_gray(&page, &insp, dpi, mode)?;
                for core in [256, 1000] {
                    for halo in [0, 16] {
                        let tiled = render::render_tiled_gray(&page, &insp, dpi, mode, core, halo)?;
                        let d = compare::diff(&whole, &tiled)?;
                        let (near, total) = render::seam_share(&whole, &tiled, core, 2);
                        println!(
                            "{name:<20} {dpi:>3} dpi {:<11} core {core:>4} halo {halo:>2}: different px {:>8}, >25% {:>4} ({near} at seams), max {:>3}",
                            format!("{mode:?}"),
                            d.px_different,
                            total,
                            d.max_abs
                        );
                        rows.push(serde_json::json!({
                            "fixture": name, "dpi": dpi, "mode": mode, "core": core, "halo": halo,
                            "diff": d, "over_quarter_near_seams": near
                        }));
                    }
                }
            }
        }
    }
    let json = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
    write(out_dir()?.join("tiles.json"), &json)
}

fn cmd_extract() -> Result<(), String> {
    let lib = ffi::Lib::load(&dll_path())?;
    let mut rows = Vec::new();
    for spec in catalog()
        .into_iter()
        .filter(|s| s.name.starts_with("apartment"))
    {
        let bytes = pdf::write_pdf(&spec.scene);
        let doc = lib.open(bytes.clone())?;
        let page = doc.page(0)?;
        let insp = inspect::inspect(&page, &bytes)?;
        let stats = page.object_stats();
        let chars = page.text()?.chars();
        let text: String = chars.iter().map(|c| c.ch).collect();

        let mut worst: f64 = 0.0;
        let mut found = 0;
        let mut details = Vec::new();
        for t in &spec.scene.texts {
            let start = text.find(&t.text).map(|byte| text[..byte].chars().count());
            let entry = match start.and_then(|i| chars.get(i).map(|c| (i, c))) {
                Some((i, c)) => {
                    found += 1;
                    let (x, y) = c
                        .origin
                        .map_or((f64::NAN, f64::NAN), |(x, y)| insp.user_to_canonical(x, y));
                    let err = ((x - t.at.x).powi(2) + (y - t.at.y).powi(2)).sqrt();
                    worst = worst.max(err);
                    serde_json::json!({
                        "text": t.text, "char_index": i,
                        "origin_canonical": [x, y], "expected": [t.at.x, t.at.y],
                        "origin_error_pt": err,
                        "font_size": c.font_size, "expected_size": t.size
                    })
                }
                None => serde_json::json!({ "text": t.text, "found": false }),
            };
            details.push(entry);
        }
        println!(
            "{:<22} paths {:>3} segments {:>5} text-objs {:>2} chars {:>3} | labels found {}/{} worst origin error {:.4} pt",
            spec.name,
            stats.path,
            stats.path_segments,
            stats.text,
            chars.len(),
            found,
            spec.scene.texts.len(),
            worst
        );
        rows.push(serde_json::json!({
            "fixture": spec.name, "objects": stats, "extracted_text": text,
            "labels": details, "worst_origin_error_pt": worst
        }));
    }
    let json = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
    write(out_dir()?.join("extract.json"), &json)
}

/// Inspect a local PDF: page geometry, object counts, text, and a 100-dpi preview.
fn cmd_probe(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("probe <file.pdf>")?;
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let geoms = spike_coordinates::pdf::read_geometries(&bytes).map_err(|e| e.to_string())?;
    let lib = ffi::Lib::load(&dll_path())?;
    let doc = lib.open(bytes.clone())?;
    let out = out_dir()?.join("probe");
    for (i, g) in geoms.iter().enumerate() {
        println!("page {}: {g:?}", i + 1);
        let page = doc.page(i as i32)?;
        let insp = inspect::inspect(&page, &bytes)?;
        let s = page.object_stats();
        let text: String = page.text()?.chars().iter().map(|c| c.ch).collect();
        println!(
            "  pdfium {:.1}x{:.1} rot {} | text objs {} paths {} segments {} images {} forms {} | chars {}",
            page.width(),
            page.height(),
            page.rotation(),
            s.text,
            s.path,
            s.path_segments,
            s.image,
            s.form,
            text.chars().count()
        );
        let sample: String = text.chars().take(300).collect();
        println!("  text sample: {}", sample.replace(['\r', '\n'], " | "));
        let g = render::render_gray(&page, &insp, 100, Mode::Matrix)?;
        write(out.join(format!("page{}-100dpi.png", i + 1)), &g.to_png())?;
    }
    Ok(())
}
