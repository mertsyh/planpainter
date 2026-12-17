//! Task 3.2: solid paints, the effective paint area and the approval policy
//! (D-024) through the facade, on the `basic-two-rooms` fixture at 150 dpi.
//! Needs PDFium; prints SKIP and passes without it.

use planpaint::{
    Actor, BarrierSource, ChildPolicy, Engine, ErrorKind, Opacity, RegionState, Rgb, SolidPaint,
    approve_regions, effective_paints, redo, undo,
};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DPI: u32 = 150;

/// PDFium starts once per process (ADR 0004): the tests share one engine.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::start(None).unwrap())
}

fn setup(tag: &str) -> Option<(&'static Engine, PathBuf, PathBuf)> {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is not set");
        return None;
    }
    let engine = engine();
    let work = std::env::temp_dir().join(format!("planpaint-paint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "basic-two-rooms")
        .unwrap();
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    Some((engine, work, dir))
}

fn solid(revision: Option<u64>, regions: &[u32]) -> SolidPaint {
    SolidPaint {
        analysis_revision: revision,
        regions: regions.to_vec(),
        children: ChildPolicy::Include,
        color: Rgb([0xD8, 0xC2, 0xA3]),
        opacity: Opacity::FULL,
    }
}

fn revision(dir: &Path) -> u64 {
    planpaint::open_project(dir).unwrap().revision
}

#[test]
fn approval_policy_and_replay() {
    let Some((engine, work, dir)) = setup("policy") else {
        return;
    };
    let a = engine
        .analyze(
            &dir,
            0,
            DPI,
            &[],
            BarrierSource::User,
            planpaint::DEFAULT_BUDGET_BYTES,
        )
        .unwrap()
        .report;
    for r in &a.regions {
        eprintln!(
            "region {} {:?} parent {:?} area {}",
            r.id, r.state, r.parent, r.area_pt2
        );
    }
    // The open doorway joins the two rooms: one merged region.
    let merged = a
        .regions
        .iter()
        .find(|r| r.state == RegionState::Merged)
        .expect("the doorway merges the rooms")
        .id;
    let r0 = revision(&dir);

    // An agent may not paint the merged region...
    let e = engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[merged]), None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Approval, "{e}");
    assert!(e.message.contains("merged"), "{e}");
    assert_eq!(revision(&dir), r0, "nothing recorded");
    // ...unknown regions are input errors for everyone...
    let e = engine
        .paint_solid(&dir, Actor::User, solid(None, &[9999]), None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    // ...a stale revision is a conflict...
    let e = engine
        .paint_solid(&dir, Actor::User, solid(None, &[merged]), Some(r0 + 5))
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Conflict, "{e}");

    // ...after the user's approval it may.
    let approval = approve_regions(&dir, None, &[merged], Some(r0)).unwrap();
    assert_eq!(approval.op, "op-000001");
    let p = engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[merged]), None)
        .unwrap();
    assert_eq!(p.op, "op-000002");
    assert!(p.pixels > 0);
    assert!(
        (p.area_pt2 - p.pixels as f64 * (72.0 / f64::from(DPI)).powi(2)).abs() < 0.01,
        "{p:?}"
    );

    // Replay: one active paint with the area just reported.
    let paints = effective_paints(&dir).unwrap();
    assert_eq!(paints.len(), 1);
    assert_eq!(paints[0].mask.area(), p.pixels);
    assert_eq!(paints[0].actor, Actor::Agent);
    assert_eq!(paints[0].color.to_hex(), "#D8C2A3");

    // Undoing the paint and the approval blocks the agent again.
    undo(&dir, None).unwrap();
    assert!(effective_paints(&dir).unwrap().is_empty());
    undo(&dir, None).unwrap();
    let e = engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[merged]), None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Approval);
    // A user paint needs no approval and approves the region.
    let u = engine
        .paint_solid(&dir, Actor::User, solid(None, &[merged]), None)
        .unwrap();
    assert_eq!(u.pixels, p.pixels);
    engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[merged]), None)
        .unwrap();
    assert_eq!(effective_paints(&dir).unwrap().len(), 2);
    undo(&dir, None).unwrap();
    assert_eq!(redo(&dir, None).unwrap().0, "op-000004");
    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn child_policy_changes_the_area() {
    let Some((engine, work, dir)) = setup("children") else {
        return;
    };
    // Close the doorway with the proposed barrier: two candidate rooms.
    let first = engine
        .analyze(
            &dir,
            0,
            DPI,
            &[],
            BarrierSource::User,
            planpaint::DEFAULT_BUDGET_BYTES,
        )
        .unwrap()
        .report;
    let barrier = first.proposals[0].barrier;
    let a = engine
        .analyze(
            &dir,
            0,
            DPI,
            &[barrier],
            BarrierSource::User,
            planpaint::DEFAULT_BUDGET_BYTES,
        )
        .unwrap()
        .report;
    let rooms: Vec<u32> = a
        .regions
        .iter()
        .filter(|r| r.state == RegionState::Candidate && r.parent.is_none())
        .map(|r| r.id)
        .collect();
    assert_eq!(rooms.len(), 2, "{:?}", a.regions);
    // An agent may paint candidates without approval.
    let both = engine
        .paint_solid(&dir, Actor::Agent, solid(Some(a.revision), &rooms), None)
        .unwrap();
    let one = engine
        .paint_solid(
            &dir,
            Actor::Agent,
            solid(Some(a.revision), &rooms[..1]),
            None,
        )
        .unwrap();
    assert!(one.pixels < both.pixels);
    // A room with children: excluding them shrinks the area.
    if let Some(parent) = a.regions.iter().find_map(|r| r.parent) {
        let mut ex = solid(Some(a.revision), &[parent]);
        ex.children = ChildPolicy::Exclude;
        let exc = engine.paint_solid(&dir, Actor::User, ex, None).unwrap();
        let inc = engine
            .paint_solid(&dir, Actor::User, solid(Some(a.revision), &[parent]), None)
            .unwrap();
        assert!(exc.pixels < inc.pixels);
    }
    // A selected child must lie inside a target.
    let mut bad = solid(Some(a.revision), &rooms[..1]);
    bad.children = ChildPolicy::Select(vec![rooms[1]]);
    let e = engine
        .paint_solid(&dir, Actor::User, bad, None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");

    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn agent_barriers_need_approval() {
    let Some((engine, work, dir)) = setup("agent") else {
        return;
    };
    let first = engine
        .analyze(
            &dir,
            0,
            DPI,
            &[],
            BarrierSource::User,
            planpaint::DEFAULT_BUDGET_BYTES,
        )
        .unwrap()
        .report;
    let barrier = first.proposals[0].barrier;
    // The agent approves its own proposal by passing it back: the rooms it
    // closes are candidates, but the agent may not paint them unasked.
    let a = engine
        .analyze(
            &dir,
            0,
            DPI,
            &[barrier],
            BarrierSource::Agent,
            planpaint::DEFAULT_BUDGET_BYTES,
        )
        .unwrap()
        .report;
    let rooms: Vec<u32> = a
        .regions
        .iter()
        .filter(|r| r.state == RegionState::Candidate && r.parent.is_none())
        .map(|r| r.id)
        .collect();
    assert_eq!(rooms.len(), 2);
    let e = engine
        .paint_solid(&dir, Actor::Agent, solid(Some(a.revision), &rooms), None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Approval, "{e}");
    assert!(e.message.contains("agent barrier"), "{e}");
    approve_regions(&dir, Some(a.revision), &rooms, None).unwrap();
    engine
        .paint_solid(&dir, Actor::Agent, solid(Some(a.revision), &rooms), None)
        .unwrap();
    std::fs::remove_dir_all(&work).unwrap();
}
