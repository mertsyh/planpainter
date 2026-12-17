//! Task 3.4: drawing scale per page through the facade. Needs PDFium;
//! prints SKIP and passes without it. On the private real plan it also
//! prints the scale notes found, if the plan is present.

use planpaint::{
    Actor, Engine, ErrorKind, RatioSource, calibration, page_scale, ratio, redo, undo,
};

#[test]
fn set_replay_undo_and_hints() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is not set");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-scale-{}", std::process::id()));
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

    assert_eq!(page_scale(&dir, 0).unwrap(), None);
    let r = engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            ratio(50.0, RatioSource::Declared).unwrap(),
            None,
        )
        .unwrap();
    assert_eq!((r.source, r.denominator), ("declared", 50.0));
    // 1:50 -> 17.64 mm per point.
    assert!((r.meters_per_point - 0.017_638_9).abs() < 1e-6);
    // A calibration replaces it: 100 pt = 2.5 m is 1:70.87.
    let c = engine
        .set_scale(
            &dir,
            Actor::Agent,
            0,
            calibration([10.0, 10.0], [110.0, 10.0], 2.5).unwrap(),
            None,
        )
        .unwrap();
    assert!((c.denominator - 2.5 / 100.0 / (0.0254 / 72.0)).abs() < 1e-9);
    assert_eq!(page_scale(&dir, 0).unwrap().unwrap().source, "calibrated");
    undo(&dir, None).unwrap();
    assert_eq!(page_scale(&dir, 0).unwrap().unwrap().denominator, 50.0);
    redo(&dir, None).unwrap();
    assert_eq!(page_scale(&dir, 0).unwrap().unwrap().op, c.op);
    assert_eq!(
        page_scale(&dir, 1).unwrap(),
        None,
        "other pages are separate"
    );

    let e = engine
        .set_scale(
            &dir,
            Actor::User,
            7,
            ratio(50.0, RatioSource::Manual).unwrap(),
            None,
        )
        .unwrap_err();
    assert_eq!(
        (e.kind, e.page_out_of_range),
        (ErrorKind::Input, Some((7, 1)))
    );
    assert_eq!(
        ratio(0.0, RatioSource::Manual).unwrap_err().kind,
        ErrorKind::Input
    );
    assert_eq!(
        calibration([0.0, 0.0], [0.1, 0.0], 1.0).unwrap_err().kind,
        ErrorKind::Input
    );
    // The fixture has no scale note.
    assert!(engine.scale_hints(&dir, 0).unwrap().is_empty());
    std::fs::remove_dir_all(&work).unwrap();

    // The private real plan, if present: print what it says.
    let real =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testpdfs/ezgi-cati.pdf");
    if real.is_file() {
        let dir = work.join("real");
        engine.create_project(&dir, &real, None).unwrap();
        for h in engine.scale_hints(&dir, 0).unwrap() {
            eprintln!(
                "scale hint {:?} -> 1:{} at {:?}",
                h.text, h.denominator, h.bbox_pt
            );
        }
        std::fs::remove_dir_all(&work).unwrap();
    }
}
