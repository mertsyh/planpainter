//! Task 3.9: PDF overlay export, reopened and compared with the reference
//! composition. Needs PDFium; prints SKIP and passes without it.

use planpaint::{
    Actor, BarrierSource, BlendMode, ChildPolicy, Engine, ErrorKind, Opacity, Rgb, SolidPaint,
};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DPI: u32 = 150;
const BUDGET: u64 = planpaint::DEFAULT_BUDGET_BYTES;

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::start(None).unwrap())
}

fn setup(fixture: &str) -> Option<(&'static Engine, PathBuf, PathBuf, Vec<u8>)> {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is not set");
        return None;
    }
    let engine = engine();
    let work =
        std::env::temp_dir().join(format!("planpaint-pdfx-{fixture}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == fixture)
        .unwrap();
    let bytes = planpaint_testkit::pdf::write_pdf(&spec.scene);
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, &bytes).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    Some((engine, work, dir, bytes))
}

/// The two largest top-level regions of page 1.
fn rooms(engine: &Engine, dir: &Path) -> Vec<u32> {
    let a = engine
        .analyze(dir, 0, DPI, &[], BarrierSource::User, BUDGET)
        .unwrap()
        .report;
    let mut top: Vec<_> = a.regions.iter().filter(|r| r.parent.is_none()).collect();
    top.sort_by(|x, y| y.area_pt2.total_cmp(&x.area_pt2));
    top.iter().take(2).map(|r| r.id).collect()
}

fn solid(region: u32, color: [u8; 3]) -> SolidPaint {
    SolidPaint {
        analysis_revision: None,
        regions: vec![region],
        children: ChildPolicy::Include,
        color: Rgb(color),
        opacity: Opacity::FULL,
    }
}

/// 16 x 16 diagonal two-colour texture.
fn texture(work: &Path) -> PathBuf {
    let data = (0..16 * 16)
        .map(|i| {
            if (i % 16 + i / 16) % 16 < 8 {
                [200, 150, 90]
            } else {
                [120, 160, 200]
            }
        })
        .collect();
    let img = planpaint::Rgb8::new(16, 16, data).unwrap();
    let png =
        planpaint_store_fs::encode_png(planpaint_store_fs::ExportImage::Rgb(&img), 72.0).unwrap();
    let path = work.join("tex.png");
    std::fs::write(&path, png).unwrap();
    path
}

fn show(r: &planpaint::PdfExport) {
    eprintln!("{}", serde_json::to_string_pretty(r).unwrap());
}

#[test]
fn solid_and_texture_paint_export_aligned() {
    let Some((engine, work, dir, source)) = setup("apartment") else {
        return;
    };
    let e = engine.export_pdf(&dir, None, "plan", BUDGET).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");

    let rooms = rooms(engine, &dir);
    engine
        .paint_solid(&dir, Actor::User, solid(rooms[0], [220, 170, 120]), None)
        .unwrap();
    planpaint::define_material(
        &dir,
        Actor::User,
        &texture(&work),
        planpaint::MaterialRequest {
            id: "tiles".into(),
            category: "floor".into(),
            tile_size_m: [0.6, 0.6],
            origin_url: None,
            license: None,
            defaults: planpaint::PatternSettings::default(),
        },
        None,
    )
    .unwrap();
    engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            planpaint::ratio(50.0, planpaint::RatioSource::Declared).unwrap(),
            None,
        )
        .unwrap();
    // `normal` blend at 70 %: exported with /Darken.
    let settings = planpaint::PatternSettings {
        blend: BlendMode::Normal,
        opacity: Opacity::new(0.7).unwrap(),
        rotation_degrees: 30.0,
        ..planpaint::PatternSettings::default()
    };
    engine
        .paint_material(
            &dir,
            Actor::User,
            planpaint::MaterialPaint {
                analysis_revision: None,
                regions: vec![rooms[1]],
                children: ChildPolicy::Include,
                material: "tiles".into(),
                settings: Some(settings),
            },
            None,
        )
        .unwrap();

    let r = engine.export_pdf(&dir, None, "plan", BUDGET).unwrap();
    show(&r);
    assert!(r.aligned);
    assert!(r.rasterized_textures && !r.signed_source);
    let [page] = &r.pages[..] else {
        panic!("one page")
    };
    assert_eq!(
        (page.page, page.dpi, page.fills, page.images),
        (1, 300.0, 1, 1),
        "print resolution by default (task Q1)"
    );
    assert!(page.area_core > 10_000);
    assert_eq!(
        page.outside_core_changed, 0,
        "nothing outside the paint changes"
    );
    let path = dir.join("exports").join("plan.pdf");
    assert_eq!(r.path, path.display().to_string());
    let out = std::fs::read(&path).unwrap();
    assert!(out.starts_with(&source), "original bytes are a prefix");
    assert_eq!(r.output_bytes, out.len() as u64);

    // At twice the resolution the exact outlines still align.
    let hi = engine
        .export_pdf(&dir, Some(2 * DPI), "plan-300", BUDGET)
        .unwrap();
    show(&hi);
    assert!(hi.aligned);
    assert_eq!(hi.pages[0].outside_core_changed, 0);

    // The export is deterministic.
    engine.export_pdf(&dir, None, "again", BUDGET).unwrap();
    assert_eq!(
        out,
        std::fs::read(dir.join("exports").join("again.pdf")).unwrap()
    );
    if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
        std::fs::copy(&path, PathBuf::from(keep).join("apartment-painted.pdf")).unwrap();
    }

    // Task Q5.4: in the smallest budget whose default is still 300 dpi the
    // texture image does not fit beside the composition; the default steps
    // down instead of failing, and an explicit 300 dpi still fails. The
    // other rooms take the texture too, so the images are large.
    let others: Vec<u32> = engine
        .regions(&dir, None)
        .unwrap()
        .regions
        .iter()
        .filter(|r| r.parent.is_none() && !rooms.contains(&r.id))
        .map(|r| r.id)
        .collect();
    let e = engine
        .paint_material(
            &dir,
            Actor::User,
            planpaint::MaterialPaint {
                analysis_revision: None,
                regions: vec![],
                children: ChildPolicy::Include,
                material: "tiles".into(),
                settings: None,
            },
            None,
        )
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    engine
        .paint_material(
            &dir,
            Actor::User,
            planpaint::MaterialPaint {
                analysis_revision: None,
                regions: others.clone(),
                children: ChildPolicy::Include,
                material: "tiles".into(),
                settings: None,
            },
            None,
        )
        .unwrap();
    let tight = (1..=200u64)
        .map(|i| BUDGET * i / 200)
        .find(|&b| engine.export_dpi(&dir, 0, b).unwrap() == 300)
        .unwrap();
    let e = engine
        .export_pdf(&dir, Some(300), "tight-300", tight)
        .unwrap_err();
    assert!(e.message.contains("texture images"), "{e}");
    let stepped = engine.export_pdf(&dir, None, "tight", tight).unwrap();
    show(&stepped);
    assert!(stepped.aligned);
    assert!(stepped.pages[0].dpi < 300.0 && stepped.pages[0].dpi >= f64::from(DPI));

    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn rotated_cropped_user_unit_page_aligns() {
    // Rotate 270, CropBox, UserUnit 2, opaque white background, OCG.
    let Some((engine, work, dir, source)) = setup("apartment-combined") else {
        return;
    };
    let rooms = rooms(engine, &dir);
    for (room, color) in rooms.iter().zip([[240, 160, 160], [150, 190, 240]]) {
        engine
            .paint_solid(&dir, Actor::User, solid(*room, color), None)
            .unwrap();
    }
    // Too small a budget is an input error and writes nothing.
    let e = engine
        .export_pdf(&dir, None, "small", 20_000_000)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    assert!(!dir.join("exports").join("small.pdf").exists());
    let r = engine.export_pdf(&dir, None, "rotated", BUDGET).unwrap();
    show(&r);
    assert!(r.aligned);
    assert_eq!((r.pages[0].fills, r.pages[0].images), (2, 0));
    assert!(!r.rasterized_textures);
    assert_eq!(r.pages[0].outside_core_changed, 0);
    assert!(
        std::fs::read(dir.join("exports").join("rotated.pdf"))
            .unwrap()
            .starts_with(&source)
    );
    if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
        std::fs::copy(
            dir.join("exports").join("rotated.pdf"),
            PathBuf::from(keep).join("combined-painted.pdf"),
        )
        .unwrap();
    }
    std::fs::remove_dir_all(&work).unwrap();
}

/// The private real plan (`testpdfs/`, git-ignored): an AutoCAD plot.
#[test]
fn real_plan_exports_aligned() {
    let pdf = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testpdfs/ezgi-cati.pdf");
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() || !pdf.is_file() {
        eprintln!("SKIP: PDFium or the private plan is missing");
        return;
    }
    let engine = engine();
    let work = std::env::temp_dir().join(format!("planpaint-pdfx-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    let source = std::fs::read(&pdf).unwrap();
    let a = engine
        .analyze(&dir, 0, DPI, &[], BarrierSource::User, BUDGET)
        .unwrap()
        .report;
    let mut top: Vec<_> = a.regions.iter().filter(|r| r.parent.is_none()).collect();
    top.sort_by(|x, y| y.area_pt2.total_cmp(&x.area_pt2));
    // Skip the largest top-level region (the area around the building).
    let rooms: Vec<u32> = top.iter().skip(1).take(4).map(|r| r.id).collect();
    for (room, color) in rooms[..3]
        .iter()
        .zip([[240, 200, 160], [170, 210, 240], [200, 230, 170]])
    {
        engine
            .paint_solid(&dir, Actor::User, solid(*room, color), None)
            .unwrap();
    }
    planpaint::define_material(
        &dir,
        Actor::User,
        &texture(&work),
        planpaint::MaterialRequest {
            id: "tiles".into(),
            category: "floor".into(),
            tile_size_m: [0.6, 0.6],
            origin_url: None,
            license: None,
            defaults: planpaint::PatternSettings::default(),
        },
        None,
    )
    .unwrap();
    engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            planpaint::ratio(50.0, planpaint::RatioSource::Manual).unwrap(),
            None,
        )
        .unwrap();
    engine
        .paint_material(
            &dir,
            Actor::User,
            planpaint::MaterialPaint {
                analysis_revision: None,
                regions: vec![rooms[3]],
                children: ChildPolicy::Include,
                material: "tiles".into(),
                settings: None,
            },
            None,
        )
        .unwrap();
    // Task 3.10: the truth-free quality report on a real plot.
    let q = engine.quality(&dir, 0, None, BUDGET).unwrap();
    eprintln!("{}", serde_json::to_string_pretty(&q).unwrap());
    assert_eq!((q.changed_outside_paint, q.dark_lightened), (0, 0));
    // The light solids keep the grey CAD lines visible. The test texture is
    // about as dark as those lines: since paint grows into the lines around
    // it, they are multiplied with it and keep part of their contrast, less
    // than under the light solids.
    let contrast: Vec<f64> = q.paints.iter().map(|p| p.line_contrast.unwrap()).collect();
    assert!(
        contrast[..3].iter().all(|&c| c > planpaint::CONTRAST_WARN),
        "{contrast:?}"
    );
    assert!(
        contrast[..3].iter().all(|&c| c > contrast[3]),
        "{contrast:?}"
    );
    let r = engine.export_pdf(&dir, None, "real", BUDGET).unwrap();
    show(&r);
    assert!(r.aligned);
    assert_eq!((r.pages[0].fills, r.pages[0].images), (3, 1));
    let out = std::fs::read(dir.join("exports").join("real.pdf")).unwrap();
    assert!(out.starts_with(&source));
    if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
        std::fs::write(PathBuf::from(keep).join("real-painted.pdf"), &out).unwrap();
    }
    std::fs::remove_dir_all(&work).unwrap();
}
