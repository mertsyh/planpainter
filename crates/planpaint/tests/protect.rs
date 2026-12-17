//! Task 4.4: protected regions are never painted, by earlier or later
//! paints, until a user lifts the protection. Needs PDFium; prints SKIP and
//! passes without it.

use planpaint::{
    Actor, BarrierSource, ChildPolicy, Engine, ErrorKind, Layers, Opacity, Protection, Rgb,
    SolidPaint,
};

const BUDGET: u64 = planpaint::DEFAULT_BUDGET_BYTES;

fn solid(region: u32) -> SolidPaint {
    SolidPaint {
        analysis_revision: None,
        regions: vec![region],
        children: ChildPolicy::Include,
        color: Rgb([220, 160, 110]),
        opacity: Opacity::FULL,
    }
}

fn protection(region: u32, on: bool) -> Protection {
    Protection {
        analysis_revision: None,
        regions: vec![region],
        children: ChildPolicy::Include,
        on,
    }
}

/// Visible pixels per legend entry with the default layers.
fn visible(engine: &Engine, dir: &std::path::Path) -> Vec<u64> {
    let c = engine
        .compose_layers(dir, 0, None, Layers::default(), BUDGET)
        .unwrap();
    assert!(c.quality.safe, "{:?}", c.quality.warnings);
    c.legend.iter().map(|e| e.visible_pixels).collect()
}

#[test]
fn protection_blocks_paint_until_lifted() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-protect-{}", std::process::id()));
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
    let a = engine
        .analyze(&dir, 0, 150, &[], BarrierSource::User, BUDGET)
        .unwrap()
        .report;
    let mut top: Vec<_> = a
        .regions
        .iter()
        .filter(|r| r.parent.is_none() && r.state == planpaint::RegionState::Candidate)
        .collect();
    top.sort_by(|x, y| y.area_pt2.total_cmp(&x.area_pt2));
    let (r1, r2) = (top[0].id, top[1].id);

    // A paint made before the protection is hidden by it.
    engine
        .paint_solid(&dir, Actor::User, solid(r1), None)
        .unwrap();
    let before = visible(&engine, &dir)[0];
    assert!(before > 10_000);
    // Agents may protect, even regions they could not paint.
    let p = planpaint::protect(&dir, Actor::Agent, protection(r1, true), None).unwrap();
    assert!(p.pixels > 0);
    assert_eq!(visible(&engine, &dir), [0]);

    // A later paint of the same region stays hidden; another region paints.
    engine
        .paint_batch(
            &dir,
            Actor::User,
            vec![
                planpaint::PaintRequest::Solid(solid(r1)),
                planpaint::PaintRequest::Solid(solid(r2)),
            ],
            None,
        )
        .unwrap();
    let v = visible(&engine, &dir);
    assert_eq!(&v[..2], [0, 0]);
    assert!(v[2] > 10_000);

    // The PDF overlay leaves the protected room alone too.
    let r = engine.export_pdf(&dir, None, "protected", BUDGET).unwrap();
    assert!(r.aligned);
    assert_eq!(r.pages[0].fills, 1);

    // Only the user lifts protection; undo restores it.
    let e = planpaint::protect(&dir, Actor::Agent, protection(r1, false), None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Approval);
    planpaint::protect(&dir, Actor::User, protection(r1, false), None).unwrap();
    let v = visible(&engine, &dir);
    assert!(
        v[0] == 0 && v[1] > 10_000,
        "the later paint covers the first: {v:?}"
    );
    planpaint::undo(&dir, None).unwrap();
    assert_eq!(&visible(&engine, &dir)[..2], [0, 0]);

    let h = planpaint::history(&dir).unwrap();
    let kinds: Vec<_> = h.operations.iter().map(|o| o.kind).collect();
    assert_eq!(
        kinds,
        [
            "paint_solid",
            "protect",
            "paint_solid",
            "paint_solid",
            "unprotect"
        ]
    );
    assert!(!h.operations[4].active);
    std::fs::remove_dir_all(&work).unwrap();
}
