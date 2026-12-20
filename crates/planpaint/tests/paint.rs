//! Task 3.2: solid paints, the effective paint area and the paint policy
//! (D-024, amended 2026-12-18: agents paint any region) through the facade, on the `basic-two-rooms` fixture at 150 dpi.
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
fn agent_paints_any_region_and_replay() {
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

    // Unknown regions are input errors for everyone...
    let e = engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[9999]), None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    // ...a stale revision is a conflict...
    let e = engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[merged]), Some(r0 + 5))
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Conflict, "{e}");
    assert_eq!(revision(&dir), r0, "nothing recorded");

    // ...and an agent paints the merged region without approval (D-024
    // amendment): the agent decides what each region is.
    let p = engine
        .paint_solid(&dir, Actor::Agent, solid(None, &[merged]), None)
        .unwrap();
    assert_eq!(p.op, "op-000001");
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
    assert!(matches!(
        paints[0].fill,
        planpaint::PaintFill::Solid { color, .. } if color.to_hex() == "#D8C2A3"
    ));

    // A user's approval is still recorded, and a user paint works as before.
    undo(&dir, None).unwrap();
    assert!(effective_paints(&dir).unwrap().is_empty());
    approve_regions(&dir, None, &[merged], None).unwrap();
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
fn agent_paints_rooms_its_barrier_closed() {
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
    // The agent accepts its own proposal by passing it back and may paint
    // the rooms it closes (D-024 amendment).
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
    engine
        .paint_solid(&dir, Actor::Agent, solid(Some(a.revision), &rooms), None)
        .unwrap();
    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn painted_page_keeps_ink_and_colours_the_area() {
    let Some((engine, work, dir)) = setup("compose") else {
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
    let room = a.regions.iter().find(|r| r.parent.is_none()).unwrap().id;
    let color = Rgb([200, 120, 40]);
    let mut paint = solid(None, &[room]);
    paint.color = color;
    let p = engine.paint_solid(&dir, Actor::User, paint, None).unwrap();

    let profile = planpaint::RenderProfile::new(f64::from(DPI), planpaint::Layout::Whole).unwrap();
    let base = engine
        .render(&dir, 0, profile, planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    let out = engine
        .painted(&dir, 0, None, planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    assert_eq!(out.dpi, f64::from(DPI));
    let mask = &effective_paints(&dir).unwrap()[0].mask;
    let labels = planpaint_store_fs::load_analysis(&dir, 1).unwrap().labels;
    let (mut painted, mut ink_kept) = (0u64, 0u64);
    for (i, (&g, &c)) in base.data().iter().zip(out.image.data()).enumerate() {
        let (x, y) = (i as u32 % base.width(), i as u32 / base.width());
        if mask.contains(x, y) {
            painted += 1;
            let want = color
                .0
                .map(|k| planpaint_raster::compose::multiply(g, k, 1.0));
            assert_eq!(c, want, "({x}, {y})");
        } else if c != [g; 3] {
            // Paint grows into the ink next to it, and into paper pockets
            // that belong to no region (task Q1); never onto a region.
            assert!(
                g < 250 || labels.get(x, y) == Some(0),
                "paper of another region stays unpainted ({x}, {y})"
            );
            let want = color
                .0
                .map(|k| planpaint_raster::compose::multiply(g, k, 1.0));
            assert_eq!(c, want, "ink next to the area takes the paint ({x}, {y})");
        }
        if g == 0 {
            assert_eq!(c, [0; 3], "ink stays black");
            ink_kept += 1;
        }
    }
    assert_eq!(painted, p.pixels);
    assert!(ink_kept > 0);

    // At twice the resolution the same area covers about four times the pixels.
    let hi = engine
        .painted(&dir, 0, Some(2 * DPI), planpaint::DEFAULT_BUDGET_BYTES)
        .unwrap();
    let coloured = hi.image.data().iter().filter(|c| c[0] != c[2]).count() as f64;
    let ratio = coloured / (4.0 * p.pixels as f64);
    assert!((0.97..1.03).contains(&ratio), "ratio {ratio}");

    // PNG export lands in exports/.
    let path = out.export(&dir, "painted-page-1").unwrap();
    assert_eq!(path, dir.join("exports").join("painted-page-1.png"));
    std::fs::remove_dir_all(&work).unwrap();
}

/// Vertical stripes: 8 columns red, 8 columns blue (16 x 16 texture).
fn stripes(work: &Path) -> PathBuf {
    let data = (0..16 * 16)
        .map(|i| {
            if i % 16 < 8 {
                [220, 40, 40]
            } else {
                [40, 40, 220]
            }
        })
        .collect();
    let img = planpaint::Rgb8::new(16, 16, data).unwrap();
    let png =
        planpaint_store_fs::encode_png(planpaint_store_fs::ExportImage::Rgb(&img), 72.0).unwrap();
    let path = work.join("stripes.png");
    std::fs::write(&path, png).unwrap();
    path
}

/// Red/blue changes along a row (`horizontal`) or a column of painted pixels.
fn transitions(img: &planpaint::Rgb8, x0: u32, y0: u32, n: u32, horizontal: bool) -> u32 {
    let mut last = None;
    let mut count = 0;
    for i in 0..n {
        let (x, y) = if horizontal {
            (x0 + i, y0)
        } else {
            (x0, y0 + i)
        };
        let c = img.get(x, y).unwrap();
        let (r, b) = (u16::from(c[0]), u16::from(c[2]));
        let red = r > b + 40;
        let blue = b > r + 40;
        let side = if red {
            Some(true)
        } else if blue {
            Some(false)
        } else {
            None
        };
        if let Some(s) = side {
            if last.is_some_and(|l| l != s) {
                count += 1;
            }
            last = Some(s);
        }
    }
    count
}

#[test]
fn material_paint_follows_scale_and_settings() {
    let Some((engine, work, dir)) = setup("material") else {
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
    let room = a
        .regions
        .iter()
        .filter(|r| r.parent.is_none())
        .max_by(|x, y| x.area_pt2.total_cmp(&y.area_pt2))
        .unwrap();
    let request = planpaint::MaterialRequest {
        id: "stripes".into(),
        category: "test".into(),
        tile_size_m: [0.5, 0.5],
        origin_url: None,
        license: None,
        defaults: planpaint::PatternSettings::default(),
    };
    planpaint::define_material(&dir, Actor::User, &stripes(&work), request, None).unwrap();
    let paint = |settings: Option<planpaint::PatternSettings>| planpaint::MaterialPaint {
        analysis_revision: None,
        regions: vec![room.id],
        children: ChildPolicy::Include,
        material: "stripes".into(),
        settings,
    };
    // Tiles have a real size, so the page needs a scale first.
    let e = engine
        .paint_material(&dir, Actor::User, paint(None), None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    assert!(e.message.contains("drawing scale"), "{e}");
    let mut unknown = paint(None);
    unknown.material = "nothing".into();
    let e = engine
        .paint_material(&dir, Actor::User, unknown, None)
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            planpaint::ratio(50.0, planpaint::RatioSource::Declared).unwrap(),
            None,
        )
        .unwrap();
    engine
        .paint_material(&dir, Actor::User, paint(None), None)
        .unwrap();

    // Sample a row and a column through the centre of the room's largest
    // inscribed disc, so both stay inside the room (the merged region is
    // two rooms; its box centre lies on the wall between them).
    let k = f64::from(DPI) / 72.0;
    let (cx, cy) = (
        (room.anchor_pt[0] * k) as u32,
        (room.anchor_pt[1] * k) as u32,
    );
    let span = (room.inscribed_pt * k * 1.4) as u32;
    let (rx, ry) = (cx - span / 2, cy - span / 2);
    eprintln!("sampling {span} px around ({cx}, {cy})");
    let budget = planpaint::DEFAULT_BUDGET_BYTES;
    let out = engine.painted(&dir, 0, None, budget).unwrap();
    // A 0.5 m tile at 1:50 is 28.35 pt = 59.1 px at 150 dpi, with two
    // colour changes per tile: about span / 29.5 changes along a row.
    let expected = f64::from(span) / (0.5 / (50.0 * 0.0254 / 72.0) * k / 2.0);
    let along = transitions(&out.image, rx, cy, span, true);
    assert!(
        (f64::from(along) - expected).abs() <= 2.0,
        "{along} changes, expected about {expected:.1}"
    );
    assert_eq!(
        transitions(&out.image, cx, ry, span, false),
        0,
        "vertical stripes"
    );
    // Deterministic.
    assert_eq!(
        engine.painted(&dir, 0, None, budget).unwrap().image,
        out.image
    );
    // Ink stays black under the texture.
    let profile = planpaint::RenderProfile::new(f64::from(DPI), planpaint::Layout::Whole).unwrap();
    let base = engine.render(&dir, 0, profile, budget).unwrap();
    for (g, c) in base.data().iter().zip(out.image.data()) {
        if *g == 0 {
            assert_eq!(*c, [0; 3]);
        }
    }

    // 200 % halves the changes; 90 degrees turns the stripes horizontal.
    let big = planpaint::PatternSettings {
        scale_percent: 200.0,
        ..Default::default()
    };
    engine
        .paint_material(&dir, Actor::User, paint(Some(big)), None)
        .unwrap();
    let out = engine.painted(&dir, 0, None, budget).unwrap();
    let half = transitions(&out.image, rx, cy, span, true);
    assert!(
        (f64::from(half) - expected / 2.0).abs() <= 2.0,
        "{half} changes at 200 %"
    );
    let turned = planpaint::PatternSettings {
        rotation_degrees: 90.0,
        ..Default::default()
    };
    engine
        .paint_material(&dir, Actor::User, paint(Some(turned)), None)
        .unwrap();
    let out = engine.painted(&dir, 0, None, budget).unwrap();
    assert_eq!(transitions(&out.image, rx, cy, span, true), 0);
    let col = transitions(&out.image, cx, ry, span, false);
    assert!(
        (f64::from(col) - expected).abs() <= 2.0,
        "{col} vs {expected}"
    );

    // Changing the scale re-sizes every material paint: 1:100 doubles changes.
    undo(&dir, None).unwrap();
    undo(&dir, None).unwrap();
    engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            planpaint::ratio(100.0, planpaint::RatioSource::Manual).unwrap(),
            None,
        )
        .unwrap();
    let out = engine.painted(&dir, 0, None, budget).unwrap();
    let doubled = transitions(&out.image, rx, cy, span, true);
    assert!(
        (f64::from(doubled) - 2.0 * expected).abs() <= 3.0,
        "{doubled} changes at 1:100"
    );
    out.export(&dir, "material").unwrap();

    // A record whose texture size disagrees with the stored asset is refused.
    let log = dir.join("history.jsonl");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains(r#""texture_px":[16,16]"#));
    std::fs::write(
        &log,
        text.replace(r#""texture_px":[16,16]"#, r#""texture_px":[4,4]"#),
    )
    .unwrap();
    let e = engine.painted(&dir, 0, None, budget).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Project, "{e}");
    std::fs::remove_dir_all(&work).unwrap();
}

/// Task 3.8: layer visibility, the legend and its numbers, TIFF export.
#[test]
fn layers_legend_and_tiff() {
    use planpaint::{ExportFormat, Layers, PaintLayer};
    let Some((engine, work, dir)) = setup("layers") else {
        return;
    };
    let budget = planpaint::DEFAULT_BUDGET_BYTES;
    let a = engine
        .analyze(&dir, 0, DPI, &[], BarrierSource::User, budget)
        .unwrap()
        .report;
    let room = a
        .regions
        .iter()
        .filter(|r| r.parent.is_none())
        .max_by(|x, y| x.area_pt2.total_cmp(&y.area_pt2))
        .unwrap()
        .id;
    let request = planpaint::MaterialRequest {
        id: "stripes".into(),
        category: "test".into(),
        tile_size_m: [0.5, 0.5],
        origin_url: None,
        license: None,
        defaults: planpaint::PatternSettings::default(),
    };
    planpaint::define_material(&dir, Actor::User, &stripes(&work), request, None).unwrap();
    engine
        .set_scale(
            &dir,
            Actor::User,
            0,
            planpaint::ratio(50.0, planpaint::RatioSource::Declared).unwrap(),
            None,
        )
        .unwrap();
    let color = Rgb([200, 120, 40]);
    let mut first = solid(None, &[room]);
    first.color = color;
    let s = engine.paint_solid(&dir, Actor::User, first, None).unwrap();
    let m = engine
        .paint_material(
            &dir,
            Actor::User,
            planpaint::MaterialPaint {
                analysis_revision: None,
                regions: vec![room],
                children: ChildPolicy::Include,
                material: "stripes".into(),
                settings: None,
            },
            None,
        )
        .unwrap();
    assert_eq!(s.pixels, m.pixels, "same area");

    let profile = planpaint::RenderProfile::new(f64::from(DPI), planpaint::Layout::Whole).unwrap();
    let base = engine.render(&dir, 0, profile, budget).unwrap();
    let mask = effective_paints(&dir).unwrap()[0].mask.clone();
    let compose = |layers: Layers| {
        engine
            .compose_layers(&dir, 0, None, layers, budget)
            .unwrap()
    };

    // Default: the material replaced the solid paint everywhere.
    let all = compose(Layers::default());
    assert_eq!(all.preview, engine.painted(&dir, 0, None, budget).unwrap());
    assert_eq!(all.legend.len(), 2);
    assert_eq!(
        (
            all.legend[0].number,
            all.legend[0].layer,
            all.legend[0].visible_pixels
        ),
        (1, PaintLayer::Solid, 0)
    );
    assert_eq!(all.legend[0].color.as_deref(), Some("#c87828"));
    // Visible pixels include the ink the paint grows into.
    assert_eq!(all.legend[1].layer, PaintLayer::Material);
    assert!(all.legend[1].visible_pixels >= m.pixels);
    assert_eq!(all.legend[1].material.as_deref(), Some("stripes"));
    assert!(all.legend.iter().all(|e| e.label_box.is_none()));

    // Materials hidden: the solid paint shows again, numbered 1.
    let solid_only = compose(Layers {
        material: false,
        ..Layers::default()
    });
    assert_eq!(solid_only.legend.len(), 1);
    assert!(solid_only.legend[0].visible_pixels >= s.pixels);
    let w = base.width();
    let stored = planpaint_store_fs::list_analyses(&dir).unwrap();
    let labels = planpaint_store_fs::load_analysis(&dir, stored.last().unwrap().revision)
        .unwrap()
        .labels;
    let pocket = |x: u32, y: u32| labels.get(x, y) == Some(0);
    for (i, (&g, &c)) in base
        .data()
        .iter()
        .zip(solid_only.preview.image.data())
        .enumerate()
    {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let painted = color
            .0
            .map(|k| planpaint_raster::compose::multiply(g, k, 1.0));
        if mask.contains(x, y) {
            assert_eq!(c, painted, "({x}, {y})");
        } else {
            // Ink next to the area may take the paint, and so may paper
            // pockets of no region (task Q1).
            assert!(
                c == [g; 3] || ((g < 250 || pocket(x, y)) && c == painted),
                "({x}, {y})"
            );
        }
    }

    // No paint layers: the page itself.
    let none = compose(Layers {
        solid: false,
        material: false,
        ..Layers::default()
    });
    assert!(none.legend.is_empty());
    assert!(
        base.data()
            .iter()
            .zip(none.preview.image.data())
            .all(|(&g, &c)| c == [g; 3])
    );

    // Drawing hidden: the solid colour on white paper, ink not drawn.
    let paper = compose(Layers {
        drawing: false,
        material: false,
        ..Layers::default()
    });
    for (i, &c) in paper.preview.image.data().iter().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let want = if mask.contains(x, y) {
            color.0
        } else {
            [255; 3]
        };
        assert_eq!(c, want, "({x}, {y})");
    }

    // Annotations: the material paint's number, inside its area; the solid
    // paint it covers gets none. Only the label box changes.
    let noted = compose(Layers {
        annotations: true,
        ..Layers::default()
    });
    assert_eq!(noted.legend[0].label_box, None);
    let [x0, y0, x1, y1] = noted.legend[1].label_box.expect("label drawn");
    // The whole label lies on the paint, never on ink (Codex 3C review).
    for y in y0..y1 {
        for x in x0..x1 {
            assert!(mask.contains(x, y), "label pixel ({x}, {y}) in the area");
        }
    }
    let mut changed = 0;
    for (i, (a, b)) in all
        .preview
        .image
        .data()
        .iter()
        .zip(noted.preview.image.data())
        .enumerate()
    {
        let (x, y) = (i as u32 % w, i as u32 / w);
        if a != b {
            assert!((x0..x1).contains(&x) && (y0..y1).contains(&y), "({x}, {y})");
            changed += 1;
        }
    }
    assert!(changed > 0);
    assert_eq!(
        noted,
        compose(Layers {
            annotations: true,
            ..Layers::default()
        }),
        "deterministic"
    );

    // TIFF export next to the PNG.
    let path = noted
        .preview
        .export_as(&dir, "layers-page-1", ExportFormat::Tiff)
        .unwrap();
    assert_eq!(path, dir.join("exports").join("layers-page-1.tiff"));
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes, noted.preview.encode(ExportFormat::Tiff).unwrap());
    assert_eq!(&bytes[..4], b"II*\0");
    // For opening in another reader by hand.
    if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
        let keep = PathBuf::from(keep);
        std::fs::copy(&path, keep.join("layers-page-1.tiff")).unwrap();
        let png = noted.preview.export(&dir, "layers-page-1").unwrap();
        std::fs::copy(png, keep.join("layers-page-1.png")).unwrap();
    }
    std::fs::remove_dir_all(&work).unwrap();
}
