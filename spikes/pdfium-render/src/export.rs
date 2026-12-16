//! Task 0.6 export spike: four ways to put room paint into a PDF, re-rendered with
//! PDFium and compared with the intended result (original render × paint colour).
//!
//! Methods:
//! - `multiply-overlay`: vector fills with /BM /Multiply after the original content
//!   (incremental update; original bytes unchanged) — D-018 default candidate.
//! - `underlay`: vector fills before the original content (normal blend).
//! - `raster-overlay`: one paint image (+ soft mask) at the analysis DPI, Multiply.
//! - `full-raster`: the whole page rendered, painted and embedded as one image.

use crate::render::{Mode, Window, render_window};
use crate::{dll_path, ffi, inspect, out_dir, write};
use lopdf::{Dictionary, IncrementalDocument, Object, ObjectId, Stream, dictionary};
use planpaint_testkit::raster::{LABEL_FIRST_ROOM, LabelMap, rasterize};
use planpaint_testkit::scene::Scene;
use planpaint_testkit::{catalog, pdf};
use spike_coordinates::pdf::read_geometries;
use spike_coordinates::{Affine, Page, PageGeometry, PdfUser, RasterGrid};

const COLOURS: [[f64; 3]; 5] = [
    [0.98, 0.80, 0.80],
    [0.80, 0.90, 1.00],
    [0.85, 0.95, 0.80],
    [1.00, 0.95, 0.75],
    [0.90, 0.85, 1.00],
];
/// Resolution of raster-based paint (the analysis DPI in a real pipeline).
const PAINT_DPI: u32 = 150;
/// `multiply-overlay-nowrap` is an ablation: the overlay without q/Q isolation of the
/// original content (the fixture content leaves its own `cm` on the stack).
const METHODS: [&str; 6] = [
    "multiply-overlay",
    "multiply-overlay-nowrap",
    "underlay",
    "raster-overlay",
    "raster-overlay-nomask",
    "full-raster",
];

type E = String;

fn e(x: impl std::fmt::Display) -> E {
    x.to_string()
}

fn num(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn cm(m: &[f64; 6]) -> String {
    m.iter().map(|&v| num(v)).collect::<Vec<_>>().join(" ") + " cm"
}

/// Vector fills of all rooms, in page space (caller sets the CTM).
fn room_fills(scene: &Scene) -> String {
    let mut s = String::new();
    for (n, room) in scene.rooms.iter().enumerate() {
        let [r, g, b] = COLOURS[n % COLOURS.len()];
        s += &format!("{} {} {} rg\n", num(r), num(g), num(b));
        for (i, p) in room.polygon.points.iter().enumerate() {
            s += &format!(
                "{} {} {}\n",
                num(p.x),
                num(p.y),
                if i == 0 { "m" } else { "l" }
            );
        }
        s += "h f\n";
    }
    s
}

/// RGB image (and alpha) of the paint on the grid at `dpi`, from region labels.
fn paint_image(labels: &LabelMap) -> (Vec<u8>, Vec<u8>) {
    let n = (labels.width * labels.height) as usize;
    // Under transparent pixels the image is a conspicuous dark magenta, not white:
    // white is neutral under Multiply and would hide a missing or broken soft mask.
    let mut rgb: Vec<u8> = [200u8, 0, 200].repeat(n);
    let mut alpha = vec![0u8; n];
    for (i, &l) in labels.data.iter().enumerate() {
        if let Some(c) = room_colour(l) {
            for k in 0..3 {
                rgb[i * 3 + k] = (c[k] * 255.0).round() as u8;
            }
            alpha[i] = 255;
        }
    }
    (rgb, alpha)
}

fn room_colour(label: u16) -> Option<[f64; 3]> {
    (label >= LABEL_FIRST_ROOM && label != u16::MAX)
        .then(|| COLOURS[usize::from(label - LABEL_FIRST_ROOM) % COLOURS.len()])
}

fn image_xobject(
    w: u32,
    h: u32,
    cs: &str,
    data: Vec<u8>,
    smask: Option<ObjectId>,
) -> Result<Stream, E> {
    let mut d = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w), "Height" => i64::from(h),
        "ColorSpace" => cs, "BitsPerComponent" => 8, "Interpolate" => false,
    };
    if let Some(id) = smask {
        d.set("SMask", id);
    }
    let mut s = Stream::new(d, data);
    s.compress().map_err(e)?;
    Ok(s)
}

/// Unit image square → PDF user space, for an image covering the whole canvas of `grid`.
/// Uses the canvas size (not the page size) so image pixels land exactly on grid pixels.
fn image_matrix(g: &PageGeometry, grid: &RasterGrid) -> [f64; 6] {
    let (wc, hc) = (
        f64::from(grid.width) * 72.0 / grid.dpi,
        f64::from(grid.height) * 72.0 / grid.dpi,
    );
    let unit_to_page: Affine<Page, Page> = Affine::new([wc, 0.0, 0.0, -hc, 0.0, hc]);
    let m: Affine<Page, PdfUser> = unit_to_page.then(&g.page_to_user());
    m.m
}

fn contents_list(page: &Dictionary) -> Result<Vec<Object>, E> {
    match page.get(b"Contents").map_err(e)? {
        Object::Array(a) => Ok(a.clone()),
        o @ Object::Reference(_) => Ok(vec![o.clone()]),
        other => Err(format!("unexpected /Contents {other:?}")),
    }
}

/// Apply one export method to a single-page PDF, as an incremental update.
fn export(
    method: &str,
    orig: &[u8],
    scene: &Scene,
    full_render: Option<&[u8]>,
) -> Result<Vec<u8>, E> {
    let g = read_geometries(orig)
        .map_err(e)?
        .into_iter()
        .next()
        .ok_or("no page")?
        .map_err(e)?;
    let to_user = g.page_to_user().m;
    let prev = lopdf::Document::load_mem(orig).map_err(e)?;
    let mut inc = IncrementalDocument::create_from(orig.to_vec(), prev);
    let page_id = *inc
        .get_prev_documents()
        .get_pages()
        .get(&1)
        .ok_or("page 1")?;
    inc.opt_clone_object_to_new_document(page_id).map_err(e)?;
    let multiply = inc
        .new_document
        .add_object(dictionary! { "Type" => "ExtGState", "BM" => "Multiply" });
    inc.add_graphics_state(page_id, "PPmul", multiply)
        .map_err(e)?;
    let stream = |inc: &mut IncrementalDocument, s: String| -> Result<Object, E> {
        let mut st = Stream::new(Dictionary::new(), s.into_bytes());
        st.compress().map_err(e)?;
        Ok(Object::Reference(inc.new_document.add_object(st)))
    };
    let grid = RasterGrid::for_page(&g, f64::from(PAINT_DPI)).map_err(e)?;
    let original = {
        let page = inc
            .new_document
            .get_object(page_id)
            .and_then(Object::as_dict)
            .map_err(e)?;
        contents_list(page)?
    };
    let new_contents = match method {
        "multiply-overlay" => {
            let open = stream(&mut inc, "q\n".into())?;
            let paint = stream(
                &mut inc,
                format!("Q\nq /PPmul gs {}\n{}Q\n", cm(&to_user), room_fills(scene)),
            )?;
            [vec![open], original, vec![paint]].concat()
        }
        "multiply-overlay-nowrap" => {
            let paint = stream(
                &mut inc,
                format!(
                    "q /PPmul gs {}
{}Q
",
                    cm(&to_user),
                    room_fills(scene)
                ),
            )?;
            [original, vec![paint]].concat()
        }
        "underlay" => {
            let paint = stream(
                &mut inc,
                format!("q {}\n{}Q\n", cm(&to_user), room_fills(scene)),
            )?;
            [vec![paint], original].concat()
        }
        "raster-overlay" | "raster-overlay-nomask" => {
            let labels = rasterize(scene, PAINT_DPI)?;
            let (rgb, alpha) = paint_image(&labels);
            let mask = image_xobject(labels.width, labels.height, "DeviceGray", alpha, None)?;
            let mask = inc.new_document.add_object(mask);
            let smask = (method == "raster-overlay").then_some(mask);
            let img = image_xobject(labels.width, labels.height, "DeviceRGB", rgb, smask)?;
            let img = inc.new_document.add_object(img);
            inc.add_xobject(page_id, "PPimg", img).map_err(e)?;
            let open = stream(&mut inc, "q\n".into())?;
            let m = image_matrix(&g, &grid);
            let paint = stream(&mut inc, format!("Q\nq /PPmul gs {} /PPimg Do Q\n", cm(&m)))?;
            [vec![open], original, vec![paint]].concat()
        }
        "full-raster" => {
            let rgb = full_render.ok_or("full-raster needs a render")?.to_vec();
            let img = image_xobject(grid.width, grid.height, "DeviceRGB", rgb, None)?;
            let img = inc.new_document.add_object(img);
            inc.add_xobject(page_id, "PPimg", img).map_err(e)?;
            let m = image_matrix(&g, &grid);
            vec![stream(&mut inc, format!("q {} /PPimg Do Q\n", cm(&m)))?]
        }
        other => return Err(format!("unknown method {other}")),
    };
    inc.new_document
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(e)?
        .set("Contents", Object::Array(new_contents));
    let mut out = Vec::new();
    inc.save_to(&mut out).map_err(e)?;
    Ok(out)
}

/// RGB render (top-down, 3 bytes per pixel) at `dpi`, matrix mode.
fn render_rgb(
    lib: &ffi::Lib,
    bytes: &[u8],
    dpi: u32,
) -> Result<(usize, usize, Vec<u8>, String), E> {
    let doc = lib.open(bytes.to_vec())?;
    let page = doc.page(0)?;
    let insp = inspect::inspect(&page, bytes)?;
    let (w, h) = insp.canvas(dpi);
    let mut rgb = vec![0u8; w * h * 3];
    render_window(
        &page,
        &insp,
        dpi,
        Mode::Matrix,
        Window {
            x0: 0,
            y0: 0,
            width: w,
            height: h,
        },
        &mut |y, row| {
            for x in 0..w {
                let (b, g, r) = (row[x * 4], row[x * 4 + 1], row[x * 4 + 2]);
                rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&[r, g, b]);
            }
        },
    )?;
    let text: String = page.text()?.chars().iter().map(|c| c.ch).collect();
    Ok((w, h, rgb, text))
}

/// Pixels whose (2r+1)² neighbourhood all carries the same label.
fn core(labels: &LabelMap, r: u32) -> Vec<bool> {
    let (w, h) = (labels.width, labels.height);
    let mut out = vec![false; (w * h) as usize];
    for y in r..h.saturating_sub(r) {
        for x in r..w.saturating_sub(r) {
            let l = labels.get(x, y);
            out[(y * w + x) as usize] =
                (y - r..=y + r).all(|yy| (x - r..=x + r).all(|xx| labels.get(xx, yy) == l));
        }
    }
    out
}

#[derive(serde::Serialize)]
struct Metrics {
    /// Room-core pixels (away from label changes) within 6/255 of original × paint.
    paint_ok: f64,
    paint_mean_abs: f64,
    /// Largest channel error on room-core pixels, and core pixels not exactly equal.
    core_max_err: u8,
    core_inexact: usize,
    /// All room pixels, including the boundary band, within 6/255.
    room_all_ok: f64,
    /// Room pixels in the boundary band (not core) outside 6/255.
    room_edge_bad: usize,
    /// Non-room core pixels changed by more than 6/255.
    spill: f64,
    /// Non-room, non-doorway pixels in the boundary band changed by more than 6/255.
    edge_spill_px: usize,
    /// Doorway (ignore-label) pixels changed by more than 6/255.
    doorway_changed_px: usize,
    /// Mean darkness of wall-core pixels, output / original.
    wall_darkness: f64,
    /// Room-core ink pixels still at least as dark as original × paint (+12/255).
    ink_kept: f64,
    labels_found: usize,
}

fn measure(
    orig: &[u8],
    out: &[u8],
    labels: &LabelMap,
    core: &[bool],
    text: &str,
    scene: &Scene,
) -> Metrics {
    let (mut ok, mut n_room, mut abs, mut spill, mut n_out) =
        (0usize, 0usize, 0f64, 0usize, 0usize);
    let (mut dark_o, mut dark_n, mut ink, mut ink_ok) = (0f64, 0f64, 0usize, 0usize);
    let (mut max_err, mut inexact, mut all_ok, mut all_room, mut edge_bad) =
        (0u8, 0usize, 0usize, 0usize, 0usize);
    let (mut edge_spill, mut door) = (0usize, 0usize);
    for (i, &l) in labels.data.iter().enumerate() {
        let o = &orig[i * 3..i * 3 + 3];
        let n = &out[i * 3..i * 3 + 3];
        let changed = o.iter().zip(n).any(|(a, b)| a.abs_diff(*b) > 6);
        if let Some(c) = room_colour(l) {
            let exp: Vec<f64> = (0..3).map(|k| (f64::from(o[k]) * c[k]).round()).collect();
            let worst = (0..3)
                .map(|k| (f64::from(n[k]) - exp[k]).abs() as u8)
                .max()
                .unwrap_or(0);
            all_room += 1;
            all_ok += usize::from(worst <= 6);
            if !core[i] {
                edge_bad += usize::from(worst > 6);
                continue;
            }
            n_room += 1;
            abs += (0..3)
                .map(|k| (f64::from(n[k]) - exp[k]).abs())
                .sum::<f64>();
            max_err = max_err.max(worst);
            inexact += usize::from(worst > 0);
            ok += usize::from(worst <= 6);
            if o.iter().any(|&v| v < 200) {
                ink += 1;
                let got: f64 = n.iter().map(|&v| f64::from(v)).sum();
                ink_ok += usize::from(got <= exp.iter().sum::<f64>() + 36.0);
            }
        } else if l == u16::MAX {
            door += usize::from(changed);
        } else if !core[i] {
            edge_spill += usize::from(changed);
        } else {
            n_out += 1;
            spill += usize::from(changed);
            if l == planpaint_testkit::raster::LABEL_WALL {
                dark_o += o.iter().map(|&v| 255.0 - f64::from(v)).sum::<f64>();
                dark_n += n.iter().map(|&v| 255.0 - f64::from(v)).sum::<f64>();
            }
        }
    }
    Metrics {
        paint_ok: ok as f64 / n_room.max(1) as f64,
        paint_mean_abs: abs / (3 * n_room.max(1)) as f64,
        core_max_err: max_err,
        core_inexact: inexact,
        room_all_ok: all_ok as f64 / all_room.max(1) as f64,
        room_edge_bad: edge_bad,
        spill: spill as f64 / n_out.max(1) as f64,
        edge_spill_px: edge_spill,
        doorway_changed_px: door,
        wall_darkness: if dark_o > 0.0 { dark_n / dark_o } else { 0.0 },
        ink_kept: ink_ok as f64 / ink.max(1) as f64,
        labels_found: scene
            .texts
            .iter()
            .filter(|t| text.contains(t.text.as_str()))
            .count(),
    }
}

pub fn run() -> Result<(), E> {
    let lib = ffi::Lib::load(&dll_path())?;
    let dir = out_dir()?.join("export");
    let mut rows = Vec::new();
    println!(
        "{:<21} {:<21} {:>3} {:>8} {:>4} {:>7} {:>8} {:>6} {:>6} {:>5} {:>6} {:>5} {:>4} {:>6} {:>5}",
        "fixture",
        "method",
        "dpi",
        "core_ok",
        "max",
        "inexact",
        "all_ok",
        "edgeX",
        "spill",
        "eSpl",
        "door",
        "ink",
        "text",
        "bytes",
        "prefix"
    );
    for name in [
        "apartment",
        "apartment-white-bg",
        "apartment-combined",
        "apartment-dirty-state",
    ] {
        let base = if name == "apartment-dirty-state" {
            "apartment-white-bg"
        } else {
            name
        };
        let spec = catalog()
            .into_iter()
            .find(|s| s.name == base)
            .ok_or("fixture")?;
        let mut orig = pdf::write_pdf(&spec.scene);
        if name == "apartment-dirty-state" {
            orig = leave_state_dirty(&orig)?;
        }
        // Full-raster input: original rendered at the paint DPI, multiplied in Rust.
        let (_, _, mut full, _) = render_rgb(&lib, &orig, PAINT_DPI)?;
        let labels = rasterize(&spec.scene, PAINT_DPI)?;
        for (i, &l) in labels.data.iter().enumerate() {
            if let Some(c) = room_colour(l) {
                for k in 0..3 {
                    full[i * 3 + k] = (f64::from(full[i * 3 + k]) * c[k]).round() as u8;
                }
            }
        }
        for method in METHODS {
            let out = export(method, &orig, &spec.scene, Some(&full))?;
            // The output must re-parse and keep the original page geometry.
            let reparsed = read_geometries(&out).map_err(e)?;
            let same_geometry = reparsed.len() == 1
                && reparsed[0].as_ref().ok() == read_geometries(&orig).map_err(e)?[0].as_ref().ok();
            if !same_geometry {
                return Err(format!(
                    "{name} {method}: output geometry changed or unreadable"
                ));
            }
            write(dir.join(format!("{name}.{method}.pdf")), &out)?;
            for dpi in [150u32, 300] {
                let (_, _, o_rgb, _) = render_rgb(&lib, &orig, dpi)?;
                let (_, _, n_rgb, text) = render_rgb(&lib, &out, dpi)?;
                let truth = rasterize(&spec.scene, dpi)?;
                let c = core(&truth, (dpi / 75).max(1));
                let m = measure(&o_rgb, &n_rgb, &truth, &c, &text, &spec.scene);
                println!(
                    "{name:<21} {method:<21} {dpi:>3} {:>8.4} {:>4} {:>7} {:>8.4} {:>6} {:>6.4} {:>5} {:>6} {:>5.3} {:>2}/{} {:>6} {:>5}",
                    m.paint_ok,
                    m.core_max_err,
                    m.core_inexact,
                    m.room_all_ok,
                    m.room_edge_bad,
                    m.spill,
                    m.edge_spill_px,
                    m.doorway_changed_px,
                    m.ink_kept,
                    m.labels_found,
                    spec.scene.texts.len(),
                    out.len(),
                    out.starts_with(&orig)
                );
                if dpi == 150 && name == "apartment-white-bg" {
                    let png = encode_png(&n_rgb, truth.width, truth.height)?;
                    write(dir.join(format!("{name}.{method}.150dpi.png")), &png)?;
                }
                rows.push(serde_json::json!({
                    "fixture": name, "method": method, "dpi": dpi, "metrics": m,
                    "bytes": out.len(), "original_bytes": orig.len(),
                    "original_prefix_preserved": out.starts_with(&orig)
                }));
            }
        }
    }
    let json = serde_json::to_vec_pretty(&rows).map_err(e)?;
    write(out_dir()?.join("export.json"), &json)
}

fn encode_png(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>, E> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .map_err(e)?
        .write_image_data(rgb)
        .map_err(e)?;
    Ok(out)
}

/// The same page, but its content ends with an unbalanced `cm` and colour change, as
/// some CAD exporters produce. It renders identically; anything appended afterwards
/// without isolating the original content inherits the changed state.
fn leave_state_dirty(orig: &[u8]) -> Result<Vec<u8>, E> {
    let prev = lopdf::Document::load_mem(orig).map_err(e)?;
    let mut inc = IncrementalDocument::create_from(orig.to_vec(), prev);
    let page_id = *inc
        .get_prev_documents()
        .get_pages()
        .get(&1)
        .ok_or("page 1")?;
    inc.opt_clone_object_to_new_document(page_id).map_err(e)?;
    let tail = inc.new_document.add_object(Stream::new(
        Dictionary::new(),
        b"0.5 0 0 0.5 300 200 cm 0 0 1 rg 0 0 1 RG 8 w
"
        .to_vec(),
    ));
    let page = inc
        .new_document
        .get_object_mut(page_id)
        .and_then(Object::as_dict_mut)
        .map_err(e)?;
    let mut contents = contents_list(page)?;
    contents.push(Object::Reference(tail));
    page.set("Contents", Object::Array(contents));
    let mut out = Vec::new();
    inc.save_to(&mut out).map_err(e)?;
    Ok(out)
}
