//! Task 2.1: baseline score of the engine segmenter on testkit fixtures, rendered
//! by PDFium through the facade and scored with the 1.8 metrics.
//!
//! The goldens record today's behaviour, including its known failures (spike
//! 0.7): rooms joined by a plain gap merge, and hatching shatters BATH. Any
//! change in a metric fails; an intended improvement is re-blessed with
//! `PLANPAINT_BLESS=1`. Needs PDFium; prints SKIP and passes without
//! `PLANPAINT_PDFIUM_DLL`.

use planpaint::{Engine, Layout, RenderProfile};
use planpaint_testkit::metrics::{self, GoldenReport, compare_baseline};
use planpaint_testkit::raster::{LABEL_FIRST_ROOM, rasterize};
use planpaint_vision::{ALGORITHM_VERSION, Profile, segment};
use std::collections::BTreeMap;
use std::path::PathBuf;

const DPI: u32 = 150;

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/visual-regression/goldens/v1")
        .join(format!("vision-{name}-{DPI}.json"))
}

#[test]
fn segmenter_matches_its_baseline_on_fixtures() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-vision-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let bless = std::env::var_os("PLANPAINT_BLESS").is_some();
    // Spike 0.7 settings for the black fixtures; the default profile for the
    // light-ink fixtures of task 2.2.
    let spike = Profile {
        ink_threshold: 128,
        close_radius_cpt: 0,
        min_area_pt2: 100,
    };
    let cases = [
        ("basic-two-rooms", spike),
        ("apartment", spike),
        ("apartment-combined", spike),
        ("apartment-grey-hairlines", Profile::DEFAULT),
        ("apartment-coloured-pens", Profile::DEFAULT),
    ];

    let mut reports = BTreeMap::new();
    let mut images = BTreeMap::new();
    for (name, profile_v) in cases {
        let params = profile_v.params(f64::from(DPI)).unwrap();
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

        let truth = rasterize(&spec.scene, DPI).unwrap();
        assert_eq!(
            (image.width(), image.height()),
            (truth.width, truth.height),
            "{name}"
        );
        let seg = segment(&image, params).unwrap();
        let detected = seg.room_labels();
        let (w, h) = (truth.width, truth.height);
        let report = GoldenReport {
            version: metrics::METRIC_VERSION,
            profile: format!(
                "{name}/truth-v1/{DPI}dpi/pdfium-8179/{ALGORITHM_VERSION}/{}",
                profile_v.canonical()
            ),
            width: w,
            height: h,
            regions: metrics::regions(&truth.data, &detected, w, h).unwrap(),
            boundary: metrics::boundary(&truth.data, &detected, w, h, 1.0).unwrap(),
            export: None,
        };

        let path = golden_path(name);
        let json = report.golden_json().unwrap();
        if bless {
            std::fs::write(&path, format!("{}\n", json.trim_end())).unwrap();
        } else {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e} (run with PLANPAINT_BLESS=1)", path.display()));
            let expected = GoldenReport::from_json(&text).unwrap();
            let result = compare_baseline(&expected, &report, &BTreeMap::new()).unwrap();
            assert!(result.passed(), "{name}: {:#?}", result.differences);
        }
        eprintln!(
            "{name}: rooms {} mean IoU {:?} merged {} fragments {} boundary F {:?}",
            report.regions.detected_rooms,
            report.regions.mean_iou,
            report.regions.merged_rooms,
            report.regions.fragments,
            report.boundary.f_score
        );
        reports.insert(name, report);
        images.insert(name, (image, truth));
    }

    // Known failures, asserted so the baseline cannot silently mean something else.
    let basic = &reports["basic-two-rooms"].regions;
    assert_eq!(basic.merged_rooms, 2, "plain wall gap merges both rooms");
    let apt = &reports["apartment"].regions;
    let worst = apt
        .rooms
        .iter()
        .max_by_key(|r| r.fragments)
        .expect("apartment has rooms");
    assert!(
        worst.fragments >= 10,
        "hatching shatters one room: {}",
        worst.fragments
    );
    let clean = apt.rooms.iter().filter(|r| r.iou >= 0.95).count();
    assert!(clean >= 3, "solid-wall rooms are found cleanly: {clean}");
    assert!(apt.rooms.iter().all(|r| r.label >= LABEL_FIRST_ROOM));

    // Light ink (task 1.10 failure). Negative control: the spike threshold loses
    // the rooms; the default profile recovers them to the black-ink level.
    for name in ["apartment-grey-hairlines", "apartment-coloured-pens"] {
        let (image, truth) = &images[name];
        let seg = segment(image, spike.params(f64::from(DPI)).unwrap()).unwrap();
        let (w, h) = (truth.width, truth.height);
        let bad = metrics::regions(&truth.data, &seg.room_labels(), w, h).unwrap();
        assert!(
            bad.mean_iou.unwrap_or(0.0) < 0.2,
            "{name}: threshold 128 should fail on light ink: {:?}",
            bad.mean_iou
        );
        let good = &reports[name].regions;
        let black = apt.mean_iou.unwrap();
        assert!(
            (good.mean_iou.unwrap() - black).abs() < 0.02,
            "{name}: default profile {:?} vs black {black}",
            good.mean_iou
        );
        // Known failure: outlined walls are hollow, so their interiors are found
        // as extra enclosed regions and spill onto wall pixels.
        assert!(good.detected_rooms > apt.detected_rooms && good.spill_px > 0);
    }
    std::fs::remove_dir_all(&work).unwrap();
}
