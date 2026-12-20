//! Task 3.10: boundary safety and line preservation of painting, measured
//! per pixel class against the fixtures' ground truth (QUALITY_METRICS §1.3,
//! `metrics::export`), plus the engine's own truth-free report.
//!
//! Each fixture is analysed with the default profile and every top-level
//! region the analysis offers (not fragments) is painted with one colour,
//! the way a user would paint "all rooms". The composition is then scored
//! against the truth rooms: room pixels should take the colour, walls,
//! outside and doorways should not change, ink should keep its darkness.
//! Today's numbers, including the known detection failures (hatching
//! fragments, light ink), are the golden; any change fails and an intended
//! one is re-blessed with `PLANPAINT_BLESS=1`. Needs PDFium.

use planpaint::{
    Actor, BarrierSource, ChildPolicy, Engine, Layout, Opacity, RegionState, RenderProfile, Rgb,
    SolidPaint,
};
use planpaint_testkit::metrics;
use planpaint_testkit::raster::{LABEL_FIRST_ROOM, LABEL_IGNORE, rasterize};
use std::collections::BTreeMap;
use std::path::PathBuf;

const DPI: u32 = 150;
const COLOR: [u8; 3] = [200, 160, 120];

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/visual-regression/goldens/v1")
        .join(format!("quality-{name}-{DPI}.json"))
}

#[test]
fn painting_all_rooms_is_measured_against_truth() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-quality-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let bless = std::env::var_os("PLANPAINT_BLESS").is_some();
    let budget = planpaint::DEFAULT_BUDGET_BYTES;
    let mut changed = Vec::new();
    for name in [
        "apartment",
        "apartment-combined",
        "apartment-grey-hairlines",
        "apartment-coloured-pens",
    ] {
        let spec = planpaint_testkit::catalog()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap();
        let pdf = work.join(format!("{name}.pdf"));
        std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
        let dir = work.join(name);
        engine.create_project(&dir, &pdf, None).unwrap();
        let a = engine
            .analyze(&dir, 0, DPI, &[], BarrierSource::User, budget)
            .unwrap()
            .report;
        let targets: Vec<u32> = a
            .regions
            .iter()
            .filter(|r| {
                r.parent.is_none() && !matches!(r.state, RegionState::Fragment | RegionState::Ink)
            })
            .map(|r| r.id)
            .collect();
        engine
            .paint_solid(
                &dir,
                Actor::User,
                SolidPaint {
                    analysis_revision: None,
                    regions: targets.clone(),
                    children: ChildPolicy::Include,
                    color: Rgb(COLOR),
                    opacity: Opacity::FULL,
                },
                None,
            )
            .unwrap();

        // The engine's truth-free report.
        let q = engine.quality(&dir, 0, None, budget).unwrap();
        assert!(q.safe, "{name}: {:?}", q.warnings);
        assert_eq!(q.changed_outside_paint, 0, "{name}");
        assert_eq!(q.dark_lightened, 0, "{name}");
        assert!(q.dark_darkness_ratio.unwrap() >= 1.0, "{name}");

        // Scored against the truth rooms.
        let profile = RenderProfile::new(f64::from(DPI), Layout::Whole).unwrap();
        let original = engine.render(&dir, 0, profile, budget).unwrap();
        let out = engine.painted(&dir, 0, Some(DPI), budget).unwrap().image;
        if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
            let png = planpaint_store_fs::encode_png(
                planpaint_store_fs::ExportImage::Rgb(&out),
                f64::from(DPI),
            )
            .unwrap();
            std::fs::write(PathBuf::from(keep).join(format!("quality-{name}.png")), png).unwrap();
        }
        let truth = rasterize(&spec.scene, DPI).unwrap();
        assert_eq!(
            (truth.width, truth.height),
            (original.width(), original.height())
        );
        let factor = COLOR.map(|c| f64::from(c) / 255.0);
        let paint: BTreeMap<u16, [f64; 3]> = truth
            .data
            .iter()
            .copied()
            .filter(|&l| l >= LABEL_FIRST_ROOM && l != LABEL_IGNORE)
            .map(|l| (l, factor))
            .collect();
        let grey: Vec<[u8; 3]> = original.data().iter().map(|&g| [g; 3]).collect();
        let report = metrics::export(
            &truth.data,
            &grey,
            out.data(),
            truth.width,
            truth.height,
            DPI,
            &paint,
        )
        .unwrap();
        eprintln!(
            "{name}: {} regions painted; room success {:?}, room core failures {}/{}, \
             non-room core changed {}/{}, non-room edge changed {}/{}, doorway changed {}/{}, \
             wall darkness {:?}, ink preserved {:?}; engine: {} enclosed dark painted",
            targets.len(),
            report.room_success_rate,
            report.room_core.failures,
            report.room_core.total,
            report.non_room_core.failures,
            report.non_room_core.total,
            report.non_room_edge.failures,
            report.non_room_edge.total,
            report.doorway.failures,
            report.doorway.total,
            report.wall_darkness_ratio,
            report.ink_preserved_rate,
            q.dark_enclosed_painted,
        );
        // Boundary safety holds on every fixture: nothing outside a room
        // core changes and walls keep their darkness. Line preservation is
        // the engine's `dark_lightened == 0` above: ink is never painted, so
        // it keeps its original darkness. (The metric's `ink_preserved`
        // expects ink inside rooms to be multiplied too, as a vector
        // overlay does; unpainted grey ink counts against it, so it is
        // recorded in the golden, not asserted.)
        assert_eq!(report.non_room_core.failures, 0, "{name}: spill");
        assert!(report.wall_darkness_ratio.unwrap() >= 1.0, "{name}");

        let json = serde_json::to_string_pretty(&serde_json::json!({
            "version": 1,
            "profile": format!("{name}/truth-v1/{DPI}dpi/pdfium-8179/default-profile/solid-{COLOR:?}"),
            "regions_painted": targets.len(),
            "export": report,
            "engine": {
                "painted_pixels": q.painted_pixels,
                "dark_pixels": q.dark_pixels,
                "dark_rim_painted": q.dark_rim_painted,
                "dark_enclosed_painted": q.dark_enclosed_painted,
            },
        }))
        .unwrap()
            + "\n";
        let path = golden_path(name);
        if bless {
            std::fs::write(&path, &json).unwrap();
        } else {
            match std::fs::read_to_string(&path) {
                Ok(golden) if golden.replace("\r\n", "\n") == json => {}
                Ok(_) => changed.push(name),
                Err(e) => panic!("{}: {e}; bless with PLANPAINT_BLESS=1", path.display()),
            }
        }
    }
    std::fs::remove_dir_all(&work).unwrap();
    assert!(changed.is_empty(), "quality changed for {changed:?}");
}
