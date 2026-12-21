//! Task Q3: painting styles as data, applied in one call; texture tone and
//! the flat fallback for a missing texture. On the `basic-two-rooms`
//! fixture at 150 dpi. Needs PDFium; prints SKIP and passes without it.

use planpaint::{Actor, BarrierSource, Engine, ErrorKind, RegionKind, StyleRequest, undo_as};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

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
    let work = std::env::temp_dir().join(format!("planpaint-style-{tag}-{}", std::process::id()));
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

/// A grey texture with ±30 of fine variation, mean 100.
fn texture(work: &std::path::Path) -> PathBuf {
    let data = (0..64 * 64u32)
        .map(|i| {
            let v = 70 + ((i * 37) % 61) as u8;
            [v, v, v]
        })
        .collect();
    let img = planpaint::Rgb8::new(64, 64, data).unwrap();
    let png =
        planpaint_store_fs::encode_png(planpaint_store_fs::ExportImage::Rgb(&img), 72.0).unwrap();
    let path = work.join("grey.png");
    std::fs::write(&path, png).unwrap();
    path
}

#[test]
fn style_paints_by_kind_with_tone_and_flat_fallback() {
    let Some((engine, work, dir)) = setup("kinds") else {
        return;
    };
    let budget = planpaint::DEFAULT_BUDGET_BYTES;
    let a = engine
        .analyze(&dir, 0, 150, &[], BarrierSource::User, budget)
        .unwrap()
        .report;
    let rooms: Vec<u32> = a
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Room)
        .map(|r| r.id)
        .collect();
    assert!(!rooms.is_empty());

    // Unknown names are refused before anything is read or written.
    for bad in [
        StyleRequest {
            profile: Some("style-9".into()),
            ..Default::default()
        },
        StyleRequest {
            kinds: BTreeMap::from([("room".into(), Some("lava".into()))]),
            ..Default::default()
        },
        StyleRequest {
            kinds: BTreeMap::from([("attic".into(), None)]),
            ..Default::default()
        },
        StyleRequest {
            regions: BTreeMap::from([(9999, Some("table".into()))]),
            ..Default::default()
        },
    ] {
        let e = engine
            .apply_style(&dir, Actor::Agent, bad, None)
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Input, "{e}");
    }

    // Before painting, the delivery check names the unpainted rooms.
    let before_paint = engine.delivery_check(&dir, 0, budget).unwrap();
    assert!(!before_paint.ok);
    assert!(
        rooms
            .iter()
            .all(|r| before_paint.unpainted.iter().any(|u| u.id == *r))
    );

    // No materials yet: a dry run plans the rooms flat and names the
    // missing texture; nothing is recorded.
    let before = planpaint::history(&dir).unwrap().revision;
    let plan = engine
        .apply_style(
            &dir,
            Actor::Agent,
            StyleRequest {
                dry_run: true,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(plan.profile, "style-3");
    assert_eq!(planpaint::history(&dir).unwrap().revision, before);
    let floor = plan
        .paints
        .iter()
        .find(|p| p.surface == "floor-room")
        .unwrap();
    assert_eq!(floor.material, None);
    assert_eq!(floor.tone, "#DEDEDB");
    assert!(rooms.iter().all(|r| floor.regions.contains(r)));
    assert!(
        plan.missing
            .iter()
            .any(|m| m.surface == "floor-room" && m.material == "marble019")
    );

    // With the texture defined and a scale, rooms get it in the target
    // tone: the mean inside a room is the target, the variation is kept.
    let request = planpaint::MaterialRequest {
        id: "marble019".into(),
        category: "stone".into(),
        tile_size_m: [0.6, 0.6],
        origin_url: None,
        license: None,
        defaults: planpaint::PatternSettings::default(),
    };
    planpaint::define_material(&dir, Actor::Agent, &texture(&work), request, None).unwrap();
    engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            planpaint::ratio(50.0, planpaint::RatioSource::Manual).unwrap(),
            None,
        )
        .unwrap();
    let done = engine
        .apply_style(&dir, Actor::Agent, StyleRequest::default(), None)
        .unwrap();
    assert!(done.missing.iter().all(|m| m.surface != "floor-room"));
    let floor = done
        .paints
        .iter()
        .find(|p| p.surface == "floor-room")
        .unwrap();
    assert_eq!(floor.material.as_deref(), Some("marble019"));
    assert!(floor.op.is_some() && floor.pixels > 0);

    let room = a
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Room)
        .max_by(|x, y| x.area_pt2.total_cmp(&y.area_pt2))
        .unwrap();
    let out = engine.painted(&dir, 0, Some(150), budget).unwrap();
    let k = 150.0 / 72.0;
    let (cx, cy) = (
        (room.anchor_pt[0] * k) as u32,
        (room.anchor_pt[1] * k) as u32,
    );
    let span = (room.inscribed_pt * k) as u32;
    let mut sum = [0f64; 3];
    let (mut lo, mut hi, mut n) = (255u8, 0u8, 0f64);
    for y in cy - span / 2..cy + span / 2 {
        for x in cx - span / 2..cx + span / 2 {
            let c = out.image.get(x, y).unwrap();
            for (s, v) in sum.iter_mut().zip(c) {
                *s += f64::from(v);
            }
            lo = lo.min(c[0]);
            hi = hi.max(c[0]);
            n += 1.0;
        }
    }
    let mean = sum.map(|s| s / n);
    for (m, t) in mean.iter().zip([222.0, 222.0, 219.0]) {
        assert!((m - t).abs() < 3.0, "mean {mean:?}");
    }
    assert!(hi - lo >= 20, "variation kept: {lo}..{hi}");

    // Painted by the style, no room is reported and the stairs (none
    // here) are not mixed.
    let after = engine.delivery_check(&dir, 0, budget).unwrap();
    assert!(
        after.unpainted.iter().all(|u| u.kind != "room"),
        "{after:?}"
    );
    assert!(after.painted_regions >= rooms.len());

    // Assigning a room another surface replaces only that room; a surface
    // with grain is one paint per region.
    let one = engine
        .apply_style(
            &dir,
            Actor::Agent,
            StyleRequest {
                kinds: BTreeMap::from([("room".into(), None), ("wall".into(), None)]),
                regions: BTreeMap::from([(room.id, Some("table".into()))]),
                materials: BTreeMap::from([("Wood068".into(), "marble019".into())]),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let tables: Vec<_> = one.paints.iter().filter(|p| p.surface == "table").collect();
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].regions, vec![room.id]);
    // Undone paint by paint.
    for _ in 0..one.paints.len() {
        undo_as(&dir, Actor::Agent, None).unwrap();
    }
    assert_eq!(
        planpaint::history(&dir).unwrap().revision,
        one.project_revision + one.paints.len() as u64
    );
    std::fs::remove_dir_all(&work).unwrap();
}
