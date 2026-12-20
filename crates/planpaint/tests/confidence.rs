//! Task 2.8: region states, words and gap proposals on rendered fixtures
//! (PDFium through the facade, default profile, 150 dpi), scored against
//! the scene truth. Measured (2026-12-16): basic-two-rooms proposal at
//! x 350.2, y 209.5..250.8 (opening x 345..355, y 210..250), min IoU 0.998
//! after approval; apartment variants: 58 of 59 BATH cells and all 14
//! hollow-wall interiors are fragments, no proposals (swings close doors). Needs PDFium; prints SKIP and passes without it.

use planpaint::{Engine, Layout, RenderProfile};
use planpaint_domain::{BarrierSource, RasterGrid};
use planpaint_testkit::metrics;
use planpaint_testkit::raster::{LABEL_FIRST_ROOM, LABEL_WALL, rasterize};
use planpaint_vision::confidence::{Assessment, ConfidenceProfile, RegionState, assess};
use planpaint_vision::{Profile, apply_barriers, segment};
use std::collections::BTreeMap;

const DPI: u32 = 150;

struct Run {
    truth: planpaint_testkit::LabelMap,
    seg: planpaint_vision::Segmentation,
    assessment: Assessment,
    image: planpaint::Gray8,
    grid: RasterGrid,
}

fn run(
    engine: &Engine,
    work: &std::path::Path,
    name: &str,
) -> (planpaint_testkit::FixtureSpec, Run) {
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap();
    let pdf = work.join(format!("{name}.pdf"));
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = work.join(name);
    engine.create_project(&dir, &pdf, None).unwrap();
    let profile = RenderProfile::new(f64::from(DPI), Layout::Whole).unwrap();
    let image = engine
        .render(&dir, 0, profile, planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    let words = engine.evidence(&dir, 0).unwrap().words();
    let truth = rasterize(&spec.scene, DPI).unwrap();
    let grid = RasterGrid {
        dpi: f64::from(DPI),
        width: truth.width,
        height: truth.height,
    };
    let seg = segment(&image, Profile::DEFAULT.params(f64::from(DPI)).unwrap()).unwrap();
    let assessment = assess(
        &seg.labels,
        &seg.regions,
        &grid,
        &words,
        &ConfidenceProfile::DEFAULT,
    )
    .unwrap();
    (
        spec,
        Run {
            truth,
            seg,
            assessment,
            image,
            grid,
        },
    )
}

/// For each assessed region: the truth label holding most of its own
/// pixels (ink excluded).
fn majority(run: &Run) -> BTreeMap<u32, u16> {
    let mut counts: BTreeMap<u32, BTreeMap<u16, u64>> = BTreeMap::new();
    for (i, &l) in run.seg.labels.data().iter().enumerate() {
        if l != 0 {
            *counts
                .entry(l)
                .or_default()
                .entry(run.truth.data[i])
                .or_default() += 1;
        }
    }
    counts
        .into_iter()
        .map(|(l, c)| {
            (
                l,
                c.into_iter()
                    .max_by_key(|&(t, n)| (n, std::cmp::Reverse(t)))
                    .unwrap()
                    .0,
            )
        })
        .collect()
}

/// Task 2.9: writes the annotated overview into the fixture's project and,
/// when `PLANPAINT_PREVIEW_OUT` names a directory, a copy there for review.
fn export_overview(work: &std::path::Path, name: &str, r: &Run) {
    let out = planpaint_vision::preview::overview(
        &r.image,
        &r.seg.labels,
        &r.seg.regions,
        &r.assessment,
        &r.grid,
        planpaint_vision::preview::OVERVIEW_MAX_SIDE,
    )
    .unwrap();
    assert!(out.width().max(out.height()) <= planpaint_vision::preview::OVERVIEW_MAX_SIDE);
    let path = planpaint_store_fs::export_png(
        &work.join(name),
        "overview",
        planpaint_store_fs::ExportImage::Rgb(&out),
        f64::from(DPI),
    )
    .unwrap();
    if let Some(dir) = std::env::var_os("PLANPAINT_PREVIEW_OUT") {
        std::fs::copy(
            &path,
            std::path::Path::new(&dir).join(format!("{name}-overview.png")),
        )
        .unwrap();
    }
}

fn states(a: &Assessment) -> [usize; 4] {
    let n = |s| a.regions.iter().filter(|f| f.state == s).count();
    [
        n(RegionState::Candidate),
        n(RegionState::Fragment),
        n(RegionState::Merged),
        n(RegionState::Ink),
    ]
}

#[test]
fn states_words_and_proposals_on_fixtures() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-confidence-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();

    // 1. basic-two-rooms: the two rooms merge through the plain gap; one
    //    proposal lies in the opening and, once approved, separates them.
    let (spec, r) = run(&engine, &work, "basic-two-rooms");
    export_overview(&work, "basic-two-rooms", &r);
    let a = &r.assessment;
    eprintln!(
        "basic-two-rooms: states {:?}, proposals {:?}",
        states(a),
        a.proposals
    );
    let merged: Vec<_> = a
        .regions
        .iter()
        .filter(|f| f.state == RegionState::Merged)
        .collect();
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].words, ["LEFT", "RIGHT"]);
    assert_eq!(a.proposals.len(), 1);
    let p = &a.proposals[0];
    let opening = spec.scene.openings[0].polygon.bounds();
    for q in [p.from, p.to] {
        assert!(
            q.x >= opening.min_x - 6.0
                && q.x <= opening.max_x + 6.0
                && q.y >= opening.min_y - 6.0
                && q.y <= opening.max_y + 6.0,
            "{q:?} outside the opening {opening:?}"
        );
    }
    let mut cut = r.image.clone();
    apply_barriers(
        &mut cut,
        &r.grid,
        &[p.approve(BarrierSource::Agent).unwrap()],
    )
    .unwrap();
    let after = segment(&cut, Profile::DEFAULT.params(f64::from(DPI)).unwrap()).unwrap();
    let report = metrics::regions(
        &r.truth.data,
        &after.room_labels(),
        r.truth.width,
        r.truth.height,
    )
    .unwrap();
    eprintln!(
        "basic-two-rooms after approval: min IoU {:?}, merged {}",
        report.min_iou, report.merged_rooms
    );
    assert_eq!(report.merged_rooms, 0);
    assert!(report.min_iou.unwrap() > 0.97);

    // 2. Apartment variants: every room label is found in exactly one
    //    region, and fragment rules on hatch strips and hollow walls.
    for name in [
        "apartment",
        "apartment-grey-hairlines",
        "apartment-coloured-pens",
    ] {
        let (spec, r) = run(&engine, &work, name);
        export_overview(&work, name, &r);
        let a = &r.assessment;
        let owner = majority(&r);
        let mut by_truth: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
        for f in &a.regions {
            let t = owner[&f.region];
            let key = if t == LABEL_WALL {
                "wall"
            } else if t >= LABEL_FIRST_ROOM && t != u16::MAX {
                spec.scene.rooms[usize::from(t - LABEL_FIRST_ROOM)]
                    .name
                    .as_str()
            } else {
                "other"
            };
            let k = match f.state {
                RegionState::Candidate => 0,
                RegionState::Fragment => 1,
                RegionState::Merged => 2,
                RegionState::Ink => 3,
            };
            by_truth.entry(key).or_default()[k] += 1;
        }
        eprintln!(
            "{name}: states [cand, frag, merged, ink] {:?}; by truth {:?}; proposals {}",
            states(a),
            by_truth,
            a.proposals.len()
        );
        // Hatch strips of BATH and hollow wall interiors are fragments.
        let bath = by_truth["BATH"];
        assert!(bath[1] >= 50 && bath[0] <= 1, "{name}: BATH {bath:?}");
        if let Some(wall) = by_truth.get("wall") {
            assert_eq!(wall[0] + wall[2], 0, "{name}: wall interiors {wall:?}");
        }
        assert!(
            a.proposals.is_empty(),
            "{name}: doors are closed by their swings"
        );
        for room in &spec.scene.rooms {
            let holders: Vec<_> = a
                .regions
                .iter()
                .filter(|f| f.words.contains(&room.name))
                .collect();
            assert_eq!(
                holders.len(),
                1,
                "{name}: {} in {} regions",
                room.name,
                holders.len()
            );
            assert_ne!(
                holders[0].state,
                RegionState::Fragment,
                "{name}: {}",
                room.name
            );
            assert_eq!(
                holders[0].kind,
                planpaint_vision::confidence::RegionKind::Room,
                "{name}: {} is a room (task Q2)",
                room.name
            );
        }
        let _ = &r.seg;
    }
    std::fs::remove_dir_all(&work).unwrap();
}
