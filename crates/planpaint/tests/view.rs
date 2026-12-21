//! Task G0.1: hit tests, box selection and outlines on a stored analysis.
//! Needs PDFium to create the analysis; prints SKIP and passes without it.

use planpaint::{BarrierSource, BoxSelect, Engine, ErrorKind, region_view};

const BUDGET: u64 = planpaint::DEFAULT_BUDGET_BYTES;

/// Area of closed rings by the shoelace formula (holes count negative).
fn area(rings: &[Vec<[f64; 2]>]) -> f64 {
    rings
        .iter()
        .map(|r| {
            r.windows(2)
                .map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1])
                .sum::<f64>()
                / 2.0
        })
        .sum::<f64>()
        .abs()
}

#[test]
fn hit_tests_and_outlines_follow_the_label_map() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-view-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "apartment")
        .unwrap();
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    let e = region_view(&dir, None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "no analysis yet");
    let report = engine
        .analyze(&dir, 0, 150, &[], BarrierSource::User, BUDGET)
        .unwrap()
        .report;
    let view = region_view(&dir, None).unwrap();
    assert_eq!(
        (view.revision(), view.page(), view.dpi()),
        (report.revision, 0, 150.0)
    );

    // Every reported region is found at its anchor; ancestors follow the
    // reported parents.
    for r in report.regions.iter().filter(|r| r.area_pt2 > 0.0) {
        let [x, y] = r.anchor_pt;
        // The anchor is the centre of the region with what it encloses, so
        // a click there hits it or something inside it.
        let hit = view.hit_test(x, y).unwrap();
        assert!(view.ancestors(hit).contains(&r.id), "anchor of {}", r.id);
        assert_eq!(view.ancestors(r.id)[0], r.id);
        assert_eq!(view.ancestors(r.id).get(1).copied(), r.parent);
    }
    assert_eq!(view.hit_test(-5.0, 10.0), None);
    assert_eq!(view.hit_test(f64::NAN, 10.0), None);
    assert_eq!(view.hit_test(1.0e9, 10.0), None);

    let room = report
        .regions
        .iter()
        .filter(|r| r.parent.is_none())
        .max_by(|a, b| a.area_pt2.total_cmp(&b.area_pt2))
        .unwrap();
    let own = area(&view.outline(room.id, false).unwrap());
    let whole = area(&view.outline(room.id, true).unwrap());
    let child_area: f64 = report
        .regions
        .iter()
        .filter(|r| view.ancestors(r.id).contains(&room.id) && r.id != room.id)
        .map(|r| (view.outline(r.id, false).map(|o| area(&o))).unwrap_or(0.0))
        .sum();
    assert!(whole >= own);
    assert!(
        (whole - own - child_area).abs() < 1.0,
        "{whole} {own} {child_area}"
    );
    assert_eq!(view.outline(0, false).unwrap_err().kind, ErrorKind::Input);

    // A box around the room selects it and its children (inside), and also
    // the walls' neighbours it touches.
    let b = room.bbox_pt;
    let inside = view.hit_test_rect(
        [b[0] - 1.0, b[1] - 1.0, b[2] + 1.0, b[3] + 1.0],
        BoxSelect::Inside,
    );
    assert!(inside.contains(&room.id));
    assert!(inside.windows(2).all(|w| w[0] < w[1]));
    let touching = view.hit_test_rect([b[2], b[3], b[0], b[1]], BoxSelect::Touching);
    assert!(touching.contains(&room.id), "corner order does not matter");
    assert!(
        view.hit_test_rect([10.0, 10.0, 10.0, 10.0], BoxSelect::Touching)
            .is_empty()
    );

    // Labels: one per canvas pixel; every reported region owns some.
    let (w, h) = view.size_px();
    assert_eq!(view.labels().len(), (w * h) as usize);
    for r in report.regions.iter().filter(|r| r.area_pt2 > 0.0) {
        assert!(view.is_region(r.id));
    }
    assert!(!view.is_region(0));

    // The listing has the analysis, with its barriers; a second analysis
    // with a barrier is listed after it.
    let list = planpaint::analyses(&dir).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].revision, list[0].page, list[0].dpi),
        (report.revision, 0, 150.0)
    );
    assert!(list[0].region_count >= report.regions.len());
    let wall = [b[0], b[1], b[2], b[3]];
    let second = engine
        .analyze(&dir, 0, 150, &[wall], BarrierSource::User, BUDGET)
        .unwrap()
        .report;
    let list = planpaint::analyses(&dir).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].revision, second.revision);
    assert_eq!(list[1].barriers, second.barriers);
    assert_eq!(list[1].barriers.len(), 1);
    std::fs::remove_dir_all(&work).unwrap();
}
