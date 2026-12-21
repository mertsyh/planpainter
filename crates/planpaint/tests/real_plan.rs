//! Task 2.11: the engine segmenter on one real plan with maintainer-labelled
//! room truth.
//!
//! The plan is private: the PDF, the room spec, the frozen truth map and the
//! golden all live in the git-ignored `testpdfs/` folder, so this test prints
//! SKIP and passes wherever they (or PDFium) are missing.
//!
//! - `<plan>.rooms.json` names each room as region ids of the analysis the
//!   maintainer labelled (plus, optionally, every region whose box lies inside
//!   a page-point rectangle). The anchors check that the ids still mean the
//!   same regions.
//! - With `PLANPAINT_TRUTH=1` the spec is turned into a frozen 16-bit truth map
//!   (`<plan>.truth-150dpi.png`, preview alongside). After that the truth no
//!   longer depends on region ids, so later algorithms are measured against it.
//! - Ink pixels, unassigned regions and `ignore_regions` are `LABEL_IGNORE`:
//!   this truth measures merges, fragments and missing rooms, not spill or
//!   boundary accuracy (see QUALITY_METRICS.md).
//! - The metrics are compared with `<plan>.golden-150dpi.json`; an intended
//!   change is re-blessed with `PLANPAINT_BLESS=1`.

use planpaint::BarrierSource;
use planpaint::{Engine, Layout, RenderProfile};
use planpaint_domain::{Barrier, Point, RasterGrid};
use planpaint_testkit::metrics::{self, GoldenReport, compare_baseline};
use planpaint_testkit::raster::{LABEL_FIRST_ROOM, LABEL_IGNORE, LabelMap};
use planpaint_vision::{ALGORITHM_VERSION, Profile, Segmentation, segment_with_barriers};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const PLAN: &str = "ezgi-cati";
const DPI: u32 = 150;

fn testpdfs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testpdfs")
}

fn px_to_pt(v: u32) -> f64 {
    f64::from(v) * 72.0 / f64::from(DPI)
}

/// Region bbox in page points (exclusive pixel bounds).
fn bbox_pt(seg: &Segmentation, id: u32) -> [f64; 4] {
    seg.region(id).bbox.map(px_to_pt)
}

/// Builds the truth map from the room spec.
fn build_truth(spec: &Value, seg: &Segmentation) -> LabelMap {
    for a in spec["anchors"].as_array().unwrap() {
        let id = a["id"].as_u64().unwrap() as u32;
        let want: Vec<f64> = a["bbox_pt"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        let got = bbox_pt(seg, id);
        assert!(
            got.iter().zip(&want).all(|(g, w)| (g - w).abs() < 0.01),
            "anchor {id}: {got:?} vs {want:?}; region ids changed since labelling"
        );
    }
    // Region id -> truth label.
    let mut owner = BTreeMap::<u32, u16>::new();
    let mut claim = |id: u32, label: u16| {
        if let Some(old) = owner.insert(id, label) {
            assert_eq!(old, label, "region {id} is in two rooms");
        }
    };
    let rooms = spec["rooms"].as_array().unwrap();
    let count = seg.regions.len() as u32;
    for (i, room) in rooms.iter().enumerate() {
        let label = LABEL_FIRST_ROOM + i as u16;
        for id in room["regions"].as_array().unwrap() {
            claim(id.as_u64().unwrap() as u32, label);
        }
        if let Some(r) = room.get("include_bbox_pt") {
            let r: Vec<f64> = r
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            for id in 1..=count {
                let b = bbox_pt(seg, id);
                if seg.region(id).area > 0
                    && b[0] >= r[0]
                    && b[1] >= r[1]
                    && b[2] <= r[2]
                    && b[3] <= r[3]
                {
                    claim(id, label);
                }
            }
        }
    }
    let ignored: Vec<u32> = spec["ignore_regions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    // A region without its own entry belongs to its nearest listed ancestor
    // (furniture inside a room); an ignored region stops the walk.
    let label_of = |mut id: u32| -> u16 {
        loop {
            if ignored.contains(&id) {
                return LABEL_IGNORE;
            }
            if let Some(&l) = owner.get(&id) {
                return l;
            }
            match seg.region(id).parent {
                Some(p) => id = p,
                None => return LABEL_IGNORE,
            }
        }
    };
    let cache: Vec<u16> = (0..=count)
        .map(|id| if id == 0 { LABEL_IGNORE } else { label_of(id) })
        .collect();
    let data = seg
        .labels
        .data()
        .iter()
        .map(|&l| cache[l as usize])
        .collect();
    LabelMap {
        dpi: DPI,
        width: seg.labels.width(),
        height: seg.labels.height(),
        data,
    }
}

fn room_names(spec: &Value) -> Vec<String> {
    spec["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect()
}

fn read(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

#[test]
fn real_plan_matches_its_labelled_truth() {
    let dir = testpdfs();
    let pdf = dir.join(format!("{PLAN}.pdf"));
    let spec_path = dir.join(format!("{PLAN}.rooms.json"));
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() || !pdf.is_file() || !spec_path.is_file()
    {
        eprintln!("SKIP: needs PLANPAINT_PDFIUM_DLL and testpdfs/{PLAN}.{{pdf,rooms.json}}");
        return;
    }
    let spec: Value = serde_json::from_slice(&std::fs::read(&spec_path).unwrap()).unwrap();
    assert_eq!(spec["dpi"].as_u64(), Some(u64::from(DPI)));

    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    engine.create_project(&work, &pdf, None).unwrap();
    let profile = RenderProfile::new(f64::from(DPI), Layout::Whole).unwrap();
    let mut image = engine
        .render(&work, 0, profile, planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    // Task Q5.2: drawn door swings close their doorways, as in `analyze`.
    let doors: Vec<Barrier> = planpaint_vision::door_barriers(&engine.evidence(&work, 0).unwrap())
        .iter()
        .map(|b| {
            Barrier::new(
                Point::new(b[0], b[1]),
                Point::new(b[2], b[3]),
                BarrierSource::Agent,
            )
            .unwrap()
        })
        .collect();
    eprintln!("{PLAN}: {} doorways closed", doors.len());
    let grid = RasterGrid {
        dpi: f64::from(DPI),
        width: image.width(),
        height: image.height(),
    };
    let seg = segment_with_barriers(
        &mut image,
        &grid,
        &doors,
        Profile::DEFAULT.params(f64::from(DPI)).unwrap(),
    )
    .unwrap();

    let truth_path = dir.join(format!("{PLAN}.truth-{DPI}dpi.png"));
    if std::env::var_os("PLANPAINT_TRUTH").is_some() {
        let truth = build_truth(&spec, &seg);
        std::fs::write(&truth_path, truth.to_png16().unwrap()).unwrap();
        std::fs::write(
            dir.join(format!("{PLAN}.truth-{DPI}dpi.preview.png")),
            truth.to_preview_png().unwrap(),
        )
        .unwrap();
    }
    let Some(bytes) = read(&truth_path) else {
        eprintln!("SKIP: no frozen truth; run once with PLANPAINT_TRUTH=1");
        std::fs::remove_dir_all(&work).unwrap();
        return;
    };
    let truth = LabelMap::from_png16(&bytes, DPI).unwrap();
    assert_eq!((truth.width, truth.height), (image.width(), image.height()));

    let (w, h) = (truth.width, truth.height);
    let detected = seg.room_labels();
    let report = GoldenReport {
        version: metrics::METRIC_VERSION,
        profile: format!(
            "{PLAN}/real-truth-v1/{DPI}dpi/pdfium-8179/{ALGORITHM_VERSION}/{}",
            Profile::DEFAULT.canonical()
        ),
        width: w,
        height: h,
        regions: metrics::regions(&truth.data, &detected, w, h).unwrap(),
        boundary: metrics::boundary(&truth.data, &detected, w, h, 1.0).unwrap(),
        export: None,
    };
    let names = room_names(&spec);
    for r in &report.regions.rooms {
        eprintln!(
            "{:<16} IoU {:.3} fragments {:>3} largest share {:.3}",
            names[usize::from(r.label - LABEL_FIRST_ROOM)],
            r.iou,
            r.fragments,
            r.largest_share
        );
    }
    eprintln!(
        "{PLAN}: rooms {} mean IoU {:?} min IoU {:?} missing {} merged {} fragments {} candidates {}",
        report.regions.rooms.len(),
        report.regions.mean_iou,
        report.regions.min_iou,
        report.regions.missing_rooms,
        report.regions.merged_rooms,
        report.regions.fragments,
        report.regions.detected_rooms
    );

    let golden = dir.join(format!("{PLAN}.golden-{DPI}dpi.json"));
    let json = report.golden_json().unwrap();
    if std::env::var_os("PLANPAINT_BLESS").is_some() {
        std::fs::write(&golden, format!("{}\n", json.trim_end())).unwrap();
    } else {
        let text = std::fs::read_to_string(&golden)
            .unwrap_or_else(|e| panic!("{}: {e} (run with PLANPAINT_BLESS=1)", golden.display()));
        let expected = GoldenReport::from_json(&text).unwrap();
        let result = compare_baseline(&expected, &report, &BTreeMap::new()).unwrap();
        assert!(result.passed(), "{PLAN}: {:#?}", result.differences);
    }

    // The maintainer's labels, asserted so the baseline cannot silently mean
    // something else. Task V.1: door swings and stair treads no longer split
    // rooms; 398 (a fixture against the wall of 397) is still its own region.
    let room = |name: &str| {
        let i = names.iter().position(|n| n == name).unwrap();
        report
            .regions
            .rooms
            .iter()
            .find(|r| usize::from(r.label - LABEL_FIRST_ROOM) == i)
            .unwrap()
    };
    for name in ["banyo", "merdiven", "oda-171", "ic-alan-17"] {
        assert_eq!(room(name).fragments, 0, "{name} is whole");
        assert!(room(name).iou > 0.99, "{name} is whole");
    }
    assert_eq!(report.regions.merged_rooms, 0, "no rooms merged together");
    assert!(
        room("teras").iou > 0.9,
        "furniture stays inside the terrace"
    );
    std::fs::remove_dir_all(&work).unwrap();
}
