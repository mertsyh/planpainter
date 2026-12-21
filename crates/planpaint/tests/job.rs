//! Task G0.2: jobs report their stages and stop when cancelled, without
//! publishing anything. Needs PDFium; prints SKIP and passes without it.

use planpaint::{
    Actor, BarrierSource, ChildPolicy, Engine, ErrorKind, Job, Opacity, Rgb, SolidPaint, Stage,
};
use std::sync::{Arc, Mutex};

const BUDGET: u64 = planpaint::DEFAULT_BUDGET_BYTES;

fn recorder() -> (Job, Arc<Mutex<Vec<Stage>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    (Job::with_events(move |st| s.lock().unwrap().push(st)), seen)
}

/// A job that cancels itself when it enters `at`.
fn cancel_at(at: Stage) -> Job {
    let slot: Arc<Mutex<Option<Job>>> = Arc::default();
    let s = slot.clone();
    let job = Job::with_events(move |st| {
        if st == at
            && let Some(j) = s.lock().unwrap().as_ref()
        {
            j.cancel();
        }
    });
    *slot.lock().unwrap() = Some(job.clone());
    job
}

#[test]
fn cancelled_jobs_publish_nothing() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-job-{}", std::process::id()));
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
    let analyze = || engine.analyze(&dir, 0, 150, &[], BarrierSource::User, BUDGET);

    // Cancelled before it starts, and cancelled while segmenting or just
    // before saving: no analysis revision is stored.
    let job = Job::new();
    job.cancel();
    assert_eq!(job.run(analyze).unwrap_err().kind, ErrorKind::Cancelled);
    for at in [Stage::Segmenting, Stage::Saving] {
        let e = cancel_at(at).run(analyze).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Cancelled, "{at:?}");
    }
    assert!(
        planpaint::region_view(&dir, None).is_err(),
        "nothing stored"
    );

    // A normal run reports its stages in order; outside a job nothing is
    // cancelled.
    let (job, seen) = recorder();
    let a = job.run(analyze).unwrap().report;
    assert_eq!(
        *seen.lock().unwrap(),
        [
            Stage::Rendering,
            Stage::Segmenting,
            Stage::Assessing,
            Stage::Saving
        ]
    );
    let room = a.regions.iter().find(|r| r.parent.is_none()).unwrap().id;
    engine
        .paint_solid(
            &dir,
            Actor::User,
            SolidPaint {
                analysis_revision: None,
                regions: vec![room],
                children: ChildPolicy::Include,
                color: Rgb([200, 170, 120]),
                opacity: Opacity::FULL,
            },
            None,
        )
        .unwrap();

    // An export cancelled while checking writes no file; uncancelled it does.
    let export = || engine.export_pdf(&dir, Some(150), "plan", BUDGET);
    let e = cancel_at(Stage::Checking).run(export).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert!(!dir.join("exports").join("plan.pdf").exists());
    let (job, seen) = recorder();
    job.run(export).unwrap();
    use Stage::*;
    assert_eq!(
        *seen.lock().unwrap(),
        [
            Exporting, Composing, Rendering, Checking, Composing, Rendering
        ],
        "one page composed, then composed again for the check"
    );
    assert!(dir.join("exports").join("plan.pdf").exists());
    std::fs::remove_dir_all(&work).unwrap();
}
