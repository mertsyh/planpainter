//! Task 2.5: a user barrier across the plain wall gap of `basic-two-rooms`
//! separates the two rooms that the baseline merges (spike 0.7 failure).
//! Rendered by PDFium through the facade; scored with the 1.8 metrics.
//! Needs PDFium; prints SKIP and passes without `PLANPAINT_PDFIUM_DLL`.

use planpaint::{Engine, Layout, RenderProfile};
use planpaint_domain::{Barrier, BarrierSource, Point, RasterGrid};
use planpaint_testkit::metrics;
use planpaint_testkit::raster::rasterize;
use planpaint_vision::{Profile, apply_barriers, segment};

const DPI: u32 = 150;

#[test]
fn barrier_across_the_gap_separates_the_rooms() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-barriers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "basic-two-rooms")
        .unwrap();
    let pdf = work.join("basic.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    let profile = RenderProfile::new(f64::from(DPI), Layout::Whole).unwrap();
    let image = engine
        .render(&dir, 0, profile, planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    let truth = rasterize(&spec.scene, DPI).unwrap();
    let (w, h) = (truth.width, truth.height);
    let grid = RasterGrid {
        dpi: f64::from(DPI),
        width: w,
        height: h,
    };
    let params = Profile::DEFAULT.params(f64::from(DPI)).unwrap();
    let score = |barriers: &[Barrier]| {
        let mut img = image.clone();
        apply_barriers(&mut img, &grid, barriers).unwrap();
        let seg = segment(&img, params).unwrap();
        metrics::regions(&truth.data, &seg.room_labels(), w, h).unwrap()
    };
    let user = |x0, y0, x1, y1| {
        Barrier::new(Point::new(x0, y0), Point::new(x1, y1), BarrierSource::User).unwrap()
    };

    // The opening is x 345..355, y 210..250 (pt) in the partition wall.
    let without = score(&[]);
    assert_eq!(without.merged_rooms, 2, "negative control: the gap merges");

    let with = score(&[user(350.0, 205.0, 350.0, 255.0)]);
    eprintln!(
        "with barrier: rooms {} merged {} mean IoU {:?} min IoU {:?}",
        with.detected_rooms, with.merged_rooms, with.mean_iou, with.min_iou
    );
    assert_eq!(with.merged_rooms, 0);
    assert_eq!(with.detected_rooms, 2);
    assert!(with.min_iou.unwrap() > 0.97, "{:?}", with.min_iou);

    // A barrier that does not reach the lower wall leaves the leak.
    let short = score(&[user(350.0, 205.0, 350.0, 240.0)]);
    assert_eq!(short.merged_rooms, 2, "short barrier does not seal");
    std::fs::remove_dir_all(&work).unwrap();
}
