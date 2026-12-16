//! Task 2.6: merging the fragments of a hatched room (spike 0.7 failure:
//! BATH shatters into strips). The cells are chosen the way a user or agent
//! would: every room cell lying mostly inside the room. Rendered by PDFium
//! through the facade; needs PDFium (prints SKIP and passes without it).

use planpaint::{Engine, Layout, RenderProfile};
use planpaint_testkit::metrics;
use planpaint_testkit::raster::rasterize;
use planpaint_vision::edit::merge_cells;
use planpaint_vision::{Profile, segment};
use std::collections::BTreeMap;

const DPI: u32 = 150;

#[test]
fn merging_hatch_fragments_restores_the_room() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-edits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "apartment")
        .unwrap();
    let pdf = work.join("apartment.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    let profile = RenderProfile::new(f64::from(DPI), Layout::Whole).unwrap();
    let image = engine
        .render(&dir, 0, profile, planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    let truth = rasterize(&spec.scene, DPI).unwrap();
    let (w, h) = (truth.width, truth.height);
    let seg = segment(&image, Profile::DEFAULT.params(f64::from(DPI)).unwrap()).unwrap();
    let rooms = seg.room_labels();

    // The most fragmented truth room (BATH in spike 0.7).
    let report = metrics::regions(&truth.data, &rooms, w, h).unwrap();
    let worst = report.rooms.iter().max_by_key(|r| r.fragments).unwrap();
    let label = worst.label;
    assert!(
        worst.fragments >= 10,
        "fixture still fragments: {}",
        worst.fragments
    );

    // Room cells with more than half of their pixels inside that truth room.
    let mut inside: BTreeMap<u32, (u64, u64)> = BTreeMap::new();
    for (i, &c) in rooms.iter().enumerate() {
        if c != 0 {
            let e = inside.entry(c).or_default();
            e.1 += 1;
            if truth.data[i] == label {
                e.0 += 1;
            }
        }
    }
    let cells: Vec<u32> = inside
        .iter()
        .filter(|(_, (a, t))| 2 * a > *t)
        .map(|(&c, _)| c)
        .collect();
    assert!(cells.len() >= 10, "{} cells", cells.len());

    let merged = merge_cells(&seg.labels, &seg.regions, &cells).unwrap();
    let iou = |member: &dyn Fn(u32, u32) -> bool| {
        let (mut inter, mut union) = (0u64, 0u64);
        for y in 0..h {
            for x in 0..w {
                let t = truth.data[(y * w + x) as usize];
                if t == planpaint_testkit::raster::LABEL_IGNORE {
                    continue;
                }
                let (a, b) = (member(x, y), t == label);
                inter += u64::from(a && b);
                union += u64::from(a || b);
            }
        }
        inter as f64 / union as f64
    };
    let after = iou(&|x, y| merged.mask.contains(x, y));
    eprintln!(
        "room {label}: {} fragments, IoU {:.3} before (best single cell), {:.3} after merging {} cells",
        worst.fragments,
        worst.iou,
        after,
        cells.len()
    );
    assert!(
        after > worst.iou + 0.4,
        "merge should restore most of the room"
    );
    // The merge contains only pixels of the chosen cells (no ink, no other room).
    let chosen: std::collections::BTreeSet<u32> = cells.iter().copied().collect();
    for y in 0..h {
        for x in 0..w {
            if merged.mask.contains(x, y) {
                assert!(chosen.contains(&rooms[(y * w + x) as usize]));
            }
        }
    }
    std::fs::remove_dir_all(&work).unwrap();
}
