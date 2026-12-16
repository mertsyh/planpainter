//! Task 1.10 experiment: does vector evidence (here: PDF optional-content layers, as
//! written by CAD plotters) reduce over-segmentation on a real plan?
//!
//! `layers <file.pdf>` lists the OCGs. `layers <file.pdf> <group-file>` renders
//! each layer selection, segments it, and writes previews plus proxy metrics.
//! Only aggregate numbers and previews under `target/` are produced; the input is
//! private and never copied.

use crate::render::{self, Mode};
use crate::{dll_path, ffi, inspect, out_dir, write};
use lopdf::{Document, Object, ObjectId};
use spike_vision::{Params, segment};

fn decode(o: &Object) -> String {
    match o {
        Object::String(b, _) if b.starts_with(&[0xFE, 0xFF]) => {
            let u: Vec<u16> = b[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            String::from_utf16_lossy(&u)
        }
        Object::String(b, _) => b.iter().map(|&c| c as char).collect(),
        Object::Name(b) => String::from_utf8_lossy(b).into(),
        _ => String::new(),
    }
}

/// All OCGs listed in /OCProperties /OCGs: (object id, name).
fn ocgs(doc: &Document) -> Result<Vec<(ObjectId, String)>, String> {
    let e = |x: lopdf::Error| x.to_string();
    let cat = doc.catalog().map_err(e)?;
    let props = doc
        .dereference(cat.get(b"OCProperties").map_err(e)?)
        .map_err(e)?
        .1
        .as_dict()
        .map_err(e)?;
    let list = doc
        .dereference(props.get(b"OCGs").map_err(e)?)
        .map_err(e)?
        .1
        .as_array()
        .map_err(e)?;
    let mut out = Vec::new();
    for o in list {
        let id = o.as_reference().map_err(e)?;
        let d = doc.get_dictionary(id).map_err(e)?;
        out.push((id, d.get(b"Name").map(decode).unwrap_or_default()));
    }
    Ok(out)
}

/// A copy of the PDF whose default view shows only the OCGs for which `keep` is true.
fn with_visible(bytes: &[u8], keep: &dyn Fn(&str) -> bool) -> Result<(Vec<u8>, usize), String> {
    let e = |x: lopdf::Error| x.to_string();
    let mut doc = Document::load_mem(bytes).map_err(e)?;
    let all = ocgs(&doc)?;
    let (on, off): (Vec<_>, Vec<_>) = all.iter().partition(|(_, n)| keep(n));
    let refs = |v: &[&(ObjectId, String)]| -> Object {
        Object::Array(v.iter().map(|(id, _)| Object::Reference(*id)).collect())
    };
    let mut d = lopdf::Dictionary::new();
    d.set("BaseState", Object::Name(b"ON".to_vec()));
    d.set("ON", refs(&on));
    d.set("OFF", refs(&off));
    let root = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(e)?;
    let cat = doc.get_dictionary(root).map_err(e)?;
    let props_obj = cat.get(b"OCProperties").map_err(e)?.clone();
    match props_obj {
        Object::Reference(id) => {
            doc.get_dictionary_mut(id)
                .map_err(e)?
                .set("D", Object::Dictionary(d));
        }
        Object::Dictionary(mut p) => {
            p.set("D", Object::Dictionary(d));
            doc.get_dictionary_mut(root)
                .map_err(e)?
                .set("OCProperties", Object::Dictionary(p));
        }
        _ => return Err("OCProperties is not a dictionary".into()),
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|x| x.to_string())?;
    Ok((out, on.len()))
}

/// Selection file: one variant per line, `name: layer, layer, ...` (exact names,
/// case-insensitive; `*` = all layers, `-layer` removes one).
fn parse_groups(text: &str) -> Vec<(String, Vec<String>)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                return None;
            }
            let (name, pats) = l.split_once(':')?;
            let pats = pats
                .split(',')
                .map(|p| p.trim().to_lowercase())
                .filter(|p| !p.is_empty())
                .collect();
            Some((name.trim().to_string(), pats))
        })
        .collect()
}

pub fn run(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("layers <file.pdf> [groups.txt]")?;
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let doc = Document::load_mem(&bytes).map_err(|e| e.to_string())?;
    let all = ocgs(&doc)?;
    let Some(groups_path) = args.get(1) else {
        for (id, n) in &all {
            println!("{:>5} {n}", id.0);
        }
        return Ok(());
    };
    let groups = parse_groups(
        &std::fs::read_to_string(groups_path).map_err(|e| format!("read {groups_path}: {e}"))?,
    );
    let lib = ffi::Lib::load(&dll_path())?;
    let dir = out_dir()?.join("layers");
    // Text anchors (all characters, any layer) from the full document: a proxy for
    // "places that should lie inside a room".
    let full = lib.open(bytes.clone())?;
    let page = full.page(0)?;
    let insp = inspect::inspect(&page, &bytes)?;
    let anchors: Vec<(f64, f64)> = page
        .text()?
        .chars()
        .iter()
        .filter(|c| !c.ch.is_whitespace())
        .filter_map(|c| c.origin)
        .collect();
    drop(page);
    drop(full);
    println!(
        "{:<18} {:>6} {:>4} {:>4} {:>2} {:>8} {:>6} {:>10} {:>10} {:>12}",
        "variant",
        "layers",
        "dpi",
        "thr",
        "r",
        "regions",
        "rooms",
        "largest%",
        "anchorsIn",
        "anchorRooms"
    );
    let mut rows = Vec::new();
    for (name, pats) in &groups {
        // Exact (case-insensitive) layer names; `*` = all, `-name` removes one.
        let keep = |n: &str| {
            let n = n.to_lowercase();
            let base = pats.iter().any(|p| p == "*");
            let removed = pats.iter().any(|p| p.strip_prefix('-') == Some(n.as_str()));
            let named = pats.contains(&n);
            (base || named) && !removed
        };
        let (pdf, n_on) = with_visible(&bytes, &keep)?;
        let doc = lib.open(pdf.clone())?;
        let page = doc.page(0)?;
        for dpi in [100u32, 150, 200, 300] {
            let g = render::render_gray(&page, &insp, dpi, Mode::Matrix)?;
            let min_area = (100.0 * (f64::from(dpi) / 72.0).powi(2)) as u32;
            // Coverage histogram of non-white pixels (coverage = 255 − mean RGB).
            // Buckets: 1–31, 32–127, 128–254, 255. Denominator: all pixels with
            // coverage ≥ 1. Render flags are printed so aliased runs are labelled.
            let mut b = [0usize; 4];
            for &c in &g.data {
                match c {
                    0 => {}
                    1..=31 => b[0] += 1,
                    32..=127 => b[1] += 1,
                    128..=254 => b[2] += 1,
                    255 => b[3] += 1,
                }
            }
            let n = b.iter().sum::<usize>().max(1) as f64;
            println!(
                "# {name} {dpi} dpi flags={}: coverage 1-31 {:.0}%, 32-127 {:.0}%, 128-254 {:.0}%, 255 {:.0}% of {} non-white px",
                std::env::var("PLANPAINT_RENDER_FLAGS").unwrap_or_else(|_| "0".into()),
                100.0 * b[0] as f64 / n,
                100.0 * b[1] as f64 / n,
                100.0 * b[2] as f64 / n,
                100.0 * b[3] as f64 / n,
                n
            );
            for (thr, r) in [(128u8, 0u32), (32, 0), (32, 2)] {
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
                let rooms = seg.rooms();
                let kept = seg.regions.iter().filter(|x| x.kept).count();
                // Room area includes its kept descendants (contained regions).
                let mut room_area = std::collections::BTreeMap::<u32, u64>::new();
                for reg in seg.regions.iter().filter(|x| x.kept) {
                    let root = seg.root(reg.id);
                    if rooms.contains(&root) {
                        *room_area.entry(root).or_default() += reg.area;
                    }
                }
                let largest = room_area.values().copied().max().unwrap_or(0);
                let largest_pct = 100.0 * largest as f64 / (g.width * g.height) as f64;
                // Anchor → canonical page space (ADR 0001) → raster pixel.
                let s = f64::from(dpi) / 72.0;
                let mut hit = std::collections::BTreeSet::new();
                let mut inside = 0;
                for &(x, y) in &anchors {
                    let (cx, cy) = insp.user_to_canonical(x, y);
                    let (px, py) = (cx * s, cy * s);
                    if px < 0.0 || py < 0.0 || px >= g.width as f64 || py >= g.height as f64 {
                        continue;
                    }
                    let l = seg.labels[py as usize * g.width + px as usize];
                    if l != 0 {
                        let root = seg.root(l);
                        if rooms.contains(&root) {
                            inside += 1;
                            hit.insert(root);
                        }
                    }
                }
                println!(
                    "{name:<18} {n_on:>6} {dpi:>4} {thr:>4} {r:>2} {kept:>8} {:>6} {largest_pct:>10.1} {:>10} {:>12}",
                    rooms.len(),
                    format!("{inside}/{}", anchors.len()),
                    hit.len()
                );
                rows.push(serde_json::json!({"variant": name, "layers_on": n_on, "dpi": dpi, "threshold": thr, "radius": r,
                "regions": kept, "rooms": rooms.len(), "largest_room_pct": largest_pct,
                "anchors_in_rooms": inside, "anchors": anchors.len(), "rooms_with_anchor": hit.len()}));
                if r == 0 {
                    write(
                        dir.join(format!("{name}-{dpi}dpi-t{thr}.png")),
                        &crate::vision::preview(&g, &seg)?,
                    )?;
                }
            }
        }
    }
    write(
        out_dir()?.join("layers.json"),
        &serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?,
    )
}
