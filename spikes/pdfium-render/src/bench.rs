//! Time and peak-memory measurement. Every measurement runs in a fresh child process
//! (`bench-one`) so the OS peak counters belong to exactly one page/DPI/mode.

use crate::render::{self, Mode, Window};
use crate::{dll_path, ffi, inspect, mem, out_dir, write};
use planpaint_testkit::fixtures::apartment;
use planpaint_testkit::geometry::{PagePoint, Polygon};
use planpaint_testkit::page::{PageSetup, mm_to_pt};
use planpaint_testkit::pdf;
use planpaint_testkit::scene::{Hatch, Scene};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const BLOCK: usize = 2048;
const SHEETS: [(&str, f64, f64); 3] = [
    ("A3", 420.0, 297.0),
    ("A1", 841.0, 594.0),
    ("A0", 1189.0, 841.0),
];
const DPIS: [u32; 3] = [150, 300, 600];

fn shift(p: &Polygon, dx: f64, dy: f64) -> Polygon {
    Polygon::new(
        p.points
            .iter()
            .map(|q| PagePoint::new(q.x + dx, q.y + dy))
            .collect(),
    )
}

/// The apartment drawing repeated on a grid across the sheet. `dense` adds
/// 0.5 pt hatching in every room (a hatch-heavy CAD sheet).
pub fn sheet_scene(w_mm: f64, h_mm: f64, dense: bool) -> Scene {
    let base = apartment(PageSetup::a3_landscape());
    let page = PageSetup {
        width_pt: mm_to_pt(w_mm),
        height_pt: mm_to_pt(h_mm),
        ..PageSetup::a3_landscape()
    };
    let mut s = Scene {
        page: page.clone(),
        walls: vec![],
        rooms: vec![],
        openings: vec![],
        furniture: vec![],
        hatches: vec![],
        texts: vec![],
    };
    let (step_x, step_y) = (950.0, 700.0);
    let mut j = 0.0;
    while j * step_y + 710.0 <= page.height_pt {
        let mut i = 0.0;
        while i * step_x + 1010.0 <= page.width_pt {
            let (dx, dy) = (i * step_x, j * step_y);
            s.walls.extend(base.walls.iter().map(|p| shift(p, dx, dy)));
            s.furniture
                .extend(base.furniture.iter().map(|p| shift(p, dx, dy)));
            for h in &base.hatches {
                s.hatches.push(Hatch {
                    area: shift(&h.area, dx, dy),
                    spacing: h.spacing,
                });
            }
            for o in &base.openings {
                let mut o = o.clone();
                o.polygon = shift(&o.polygon, dx, dy);
                if let Some(sw) = &mut o.swing {
                    sw.hinge = PagePoint::new(sw.hinge.x + dx, sw.hinge.y + dy);
                }
                s.openings.push(o);
            }
            for t in &base.texts {
                let mut t = t.clone();
                t.at = PagePoint::new(t.at.x + dx, t.at.y + dy);
                s.texts.push(t);
            }
            if dense {
                for r in &base.rooms {
                    s.hatches.push(Hatch {
                        area: shift(&r.polygon, dx, dy),
                        spacing: 0.5,
                    });
                }
            }
            i += 1.0;
        }
        j += 1.0;
    }
    s
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for px in bytes.as_chunks::<4>().0 {
        for &b in &px[..3] {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Sample {
    pub case: String,
    pub dpi: u32,
    pub mode: String,
    pub render_mode: Mode,
    pub width: usize,
    pub height: usize,
    pub full_bitmap_bytes: u64,
    pub tiles: usize,
    pub t_lib_ms: f64,
    pub t_inspect_ms: f64,
    pub t_open_ms: f64,
    pub t_page_ms: f64,
    pub t_render_ms: f64,
    pub t_total_ms: f64,
    pub mem_start: mem::Mem,
    pub mem_end: mem::Mem,
    pub block_hash: String,
    pub path_segments: u64,
}

fn arg<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Child: render one PDF page at one DPI in one mode, print one JSON line.
pub fn child(args: &[String]) -> Result<(), String> {
    let pdf_path = PathBuf::from(arg(args, "--pdf").ok_or("--pdf missing")?);
    let dpi: u32 = arg(args, "--dpi")
        .ok_or("--dpi missing")?
        .parse()
        .map_err(|e| format!("{e}"))?;
    let mode = arg(args, "--mode").ok_or("--mode missing")?.to_string();
    let render_mode = Mode::parse(arg(args, "--render").unwrap_or("matrix"))?;
    let case = arg(args, "--case").unwrap_or("?").to_string();

    let mem_start = mem::read().unwrap_or_default();
    let t0 = Instant::now();
    let lib = ffi::Lib::load(&dll_path())?;
    let t_lib = t0.elapsed();

    let t = Instant::now();
    let bytes =
        std::fs::read(&pdf_path).map_err(|e| format!("read {}: {e}", pdf_path.display()))?;
    let user_unit = inspect::read_user_unit(&bytes)?;
    let t_inspect = t.elapsed();

    let t = Instant::now();
    let doc = lib.open(bytes)?;
    let t_open = t.elapsed();
    let t = Instant::now();
    let page = doc.page(0)?;
    let mut insp = inspect::inspect_without_user_unit(&page)?;
    insp.user_unit = user_unit.unwrap_or(1.0);
    let t_page = t.elapsed();

    let (w, h) = insp.canvas(dpi);
    let nbx = w.div_ceil(BLOCK);
    let mut hashes: Vec<u64> = Vec::new();
    let t = Instant::now();
    let tiles = match mode.as_str() {
        "whole" => {
            let mut row_hashes = vec![FNV_START; nbx];
            let win = Window {
                x0: 0,
                y0: 0,
                width: w,
                height: h,
            };
            render::render_window(&page, &insp, dpi, render_mode, win, &mut |y, row| {
                for (bx, rh) in row_hashes.iter_mut().enumerate() {
                    let a = bx * BLOCK * 4;
                    let b = ((bx + 1) * BLOCK).min(w) * 4;
                    fnv(rh, &row[a..b]);
                }
                if (y + 1) % BLOCK == 0 || y + 1 == h {
                    hashes.append(&mut row_hashes);
                    row_hashes = vec![FNV_START; nbx];
                }
            })?;
            1
        }
        "tiled" => {
            let mut n = 0;
            for ty in (0..h).step_by(BLOCK) {
                for tx in (0..w).step_by(BLOCK) {
                    let win = Window {
                        x0: tx,
                        y0: ty,
                        width: BLOCK.min(w - tx),
                        height: BLOCK.min(h - ty),
                    };
                    let mut th = FNV_START;
                    render::render_window(&page, &insp, dpi, render_mode, win, &mut |_, row| {
                        fnv(&mut th, row);
                    })?;
                    hashes.push(th);
                    n += 1;
                }
            }
            n
        }
        other => return Err(format!("unknown mode {other}")),
    };
    let t_render = t.elapsed();
    let mut combined = FNV_START;
    for hsh in &hashes {
        for b in hsh.to_le_bytes() {
            combined ^= u64::from(b);
            combined = combined.wrapping_mul(0x100_0000_01b3);
        }
    }
    let path_segments = page.object_stats().path_segments;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let sample = Sample {
        case,
        dpi,
        mode,
        render_mode,
        width: w,
        height: h,
        full_bitmap_bytes: (w * h * 4) as u64,
        tiles,
        t_lib_ms: ms(t_lib),
        t_inspect_ms: ms(t_inspect),
        t_open_ms: ms(t_open),
        t_page_ms: ms(t_page),
        t_render_ms: ms(t_render),
        t_total_ms: ms(t0.elapsed()),
        mem_start,
        mem_end: mem::read().unwrap_or_default(),
        block_hash: format!("{combined:016x}"),
        path_segments,
    };
    println!(
        "{}",
        serde_json::to_string(&sample).map_err(|e| e.to_string())?
    );
    Ok(())
}

#[derive(Serialize)]
struct Failure {
    case: String,
    dpi: u32,
    mode: String,
    rep: u32,
    error: String,
}

fn run_child(exe: &Path, pdf: &Path, case: &str, dpi: u32, mode: &str) -> Result<Sample, String> {
    let out = Command::new(exe)
        .args(["bench-one", "--pdf"])
        .arg(pdf)
        .args([
            "--dpi",
            &dpi.to_string(),
            "--mode",
            mode,
            "--case",
            case,
            "--render",
            "matrix",
        ])
        .output()
        .map_err(|e| format!("spawn: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "exit {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("bad child output: {e}"))
}

/// Driver: generate sheet PDFs, then run every case × DPI × mode × repetition.
pub fn driver(args: &[String]) -> Result<(), String> {
    let reps: u32 = arg(args, "--reps")
        .unwrap_or("3")
        .parse()
        .map_err(|e| format!("{e}"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = out_dir()?.join("bench");
    let mut cases: Vec<(String, PathBuf)> = Vec::new();
    for (name, w, h) in SHEETS {
        let p = dir.join(format!("{name}-plan.pdf"));
        write(p.clone(), &pdf::write_pdf(&sheet_scene(w, h, false)))?;
        cases.push((format!("{name}-plan"), p));
    }
    let p = dir.join("A1-dense.pdf");
    write(p.clone(), &pdf::write_pdf(&sheet_scene(841.0, 594.0, true)))?;
    cases.push(("A1-dense".into(), p));

    let mut samples = Vec::new();
    let mut failures = Vec::new();
    for rep in 0..reps {
        for (case, pdf_path) in &cases {
            let dpis: &[u32] = if case == "A1-dense" { &[300] } else { &DPIS };
            for &dpi in dpis {
                for mode in ["whole", "tiled"] {
                    match run_child(&exe, pdf_path, case, dpi, mode) {
                        Ok(s) => {
                            eprintln!(
                                "rep {rep} {case:<9} {dpi:>3} {mode:<5} {:>6}x{:<6} render {:>8.1} ms  peak WS {:>7.1} MiB  peak commit {:>7.1} MiB",
                                s.width,
                                s.height,
                                s.t_render_ms,
                                mib(s.mem_end.peak_working_set),
                                mib(s.mem_end.peak_commit)
                            );
                            samples.push(s);
                        }
                        Err(error) => {
                            eprintln!("rep {rep} {case} {dpi} {mode}: FAILED {error}");
                            failures.push(Failure {
                                case: case.clone(),
                                dpi,
                                mode: mode.into(),
                                rep,
                                error,
                            });
                        }
                    }
                }
            }
        }
    }
    let json = serde_json::to_vec_pretty(&serde_json::json!({
        "reps": reps, "samples": samples, "failures": failures
    }))
    .map_err(|e| e.to_string())?;
    write(out_dir()?.join("bench.json"), &json)?;
    summarize(&samples);
    Ok(())
}

fn mib(b: u64) -> f64 {
    b as f64 / (1024.0 * 1024.0)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn summarize(samples: &[Sample]) {
    println!(
        "\n{:<9} {:>3} {:<5} {:>13} {:>5} {:>10} {:>10} {:>11} {:>11} {:>9} {:>6}",
        "case",
        "dpi",
        "mode",
        "pixels",
        "n",
        "render ms",
        "total ms",
        "peakWS MiB",
        "commit MiB",
        "segments",
        "hash="
    );
    let mut keys: Vec<(String, u32, String)> = samples
        .iter()
        .map(|s| (s.case.clone(), s.dpi, s.mode.clone()))
        .collect();
    keys.dedup();
    keys.sort();
    keys.dedup();
    for (case, dpi, mode) in keys {
        let g: Vec<&Sample> = samples
            .iter()
            .filter(|s| s.case == case && s.dpi == dpi && s.mode == mode)
            .collect();
        let other = if mode == "whole" { "tiled" } else { "whole" };
        let same_hash = g.windows(2).all(|w| w[0].block_hash == w[1].block_hash);
        let cross = samples
            .iter()
            .find(|s| s.case == case && s.dpi == dpi && s.mode == other)
            .map(|o| o.block_hash == g[0].block_hash);
        println!(
            "{:<9} {:>3} {:<5} {:>13} {:>5} {:>10.1} {:>10.1} {:>11.1} {:>11.1} {:>9} {:>6}",
            case,
            dpi,
            mode,
            format!("{}x{}", g[0].width, g[0].height),
            g.len(),
            median(g.iter().map(|s| s.t_render_ms).collect()),
            median(g.iter().map(|s| s.t_total_ms).collect()),
            g.iter()
                .map(|s| mib(s.mem_end.peak_working_set))
                .fold(0.0, f64::max),
            g.iter()
                .map(|s| mib(s.mem_end.peak_commit))
                .fold(0.0, f64::max),
            g[0].path_segments,
            match (same_hash, cross) {
                (true, Some(true)) => "yes",
                (true, Some(false)) => "MODE",
                (true, None) => "rep",
                (false, _) => "REP",
            }
        );
    }
    println!(
        "(hash=: yes = identical across reps and whole/tiled; MODE = whole≠tiled; REP = reps differ)"
    );
}
