//! Manual shapes (ADR 0008, task G4): created, painted above region paints,
//! moved with their paint, protected, deleted and undone; exports carry
//! them. Needs PDFium; prints SKIP and passes without it.

use planpaint::{
    Actor, BarrierSource, ChildPolicy, Engine, ErrorKind, Layers, Opacity, PaintRequest, Rgb,
    ShapeFill, ShapeGeometry, ShapePaint, SolidPaint,
};

const BUDGET: u64 = planpaint::DEFAULT_BUDGET_BYTES;
const RED: Rgb = Rgb([200, 40, 40]);
const BLUE: Rgb = Rgb([40, 60, 200]);

fn rect(c: [f64; 2], half: f64) -> ShapeGeometry {
    ShapeGeometry::Rect {
        x0: c[0] - half,
        y0: c[1] - half,
        x1: c[0] + half,
        y1: c[1] + half,
    }
}

/// The composed colour at page point `p`.
fn colour_at(engine: &Engine, dir: &std::path::Path, p: [f64; 2]) -> [u8; 3] {
    let c = engine
        .compose_layers(dir, 0, None, Layers::default(), BUDGET)
        .unwrap();
    let k = c.preview.dpi / 72.0;
    c.preview
        .image
        .get((p[0] * k) as u32, (p[1] * k) as u32)
        .unwrap()
}

fn close(a: [u8; 3], b: Rgb) -> bool {
    a.iter().zip(b.0).all(|(x, y)| x.abs_diff(y) <= 12)
}

#[test]
fn shapes_paint_move_protect_delete_and_export() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-shapes-{}", std::process::id()));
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
    let room = a
        .regions
        .iter()
        .filter(|r| r.parent.is_none() && r.state == planpaint::RegionState::Candidate)
        .max_by(|x, y| x.area_pt2.total_cmp(&y.area_pt2))
        .unwrap();
    let b = room.bbox_pt;
    // Two points inside the room, a quarter of its width apart.
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let p1 = [b[0] + w * 0.3, b[1] + h * 0.5];
    let p2 = [b[0] + w * 0.6, b[1] + h * 0.5];
    let half = (w.min(h) * 0.08).max(3.0);

    engine
        .paint_solid(
            &dir,
            Actor::User,
            SolidPaint {
                analysis_revision: None,
                regions: vec![room.id],
                children: ChildPolicy::Include,
                color: RED,
                opacity: Opacity::FULL,
            },
            None,
        )
        .unwrap();
    let (shape, _) =
        planpaint::create_shape(&dir, Actor::User, 0, "ada", 0, rect(p1, half), None).unwrap();
    assert_eq!(shape.id, 1);
    assert_eq!(planpaint::shapes(&dir, Some(0)).unwrap().len(), 1);
    let paint = |fill| {
        PaintRequest::Shape(ShapePaint {
            shapes: vec![shape.id],
            fill,
        })
    };
    // A shape paint made before a newer region paint still shows above it.
    engine
        .paint_batch(
            &dir,
            Actor::User,
            vec![paint(ShapeFill::Solid {
                color: BLUE,
                opacity: Opacity::FULL,
            })],
            None,
        )
        .unwrap();
    engine
        .paint_solid(
            &dir,
            Actor::User,
            SolidPaint {
                analysis_revision: None,
                regions: vec![room.id],
                children: ChildPolicy::Include,
                color: RED,
                opacity: Opacity::FULL,
            },
            None,
        )
        .unwrap();
    assert!(close(colour_at(&engine, &dir, p1), BLUE));
    assert!(close(colour_at(&engine, &dir, p2), RED));

    // Moving the shape moves its paint.
    planpaint::transform_shape(&dir, Actor::User, 1, rect(p2, half), None, None, None).unwrap();
    assert!(close(colour_at(&engine, &dir, p1), RED));
    assert!(close(colour_at(&engine, &dir, p2), BLUE));

    // Agents may not move or delete the user's shape.
    let e = planpaint::delete_shape(&dir, Actor::Agent, 1, None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Approval);

    // Protection on the shape clears every paint there.
    planpaint::protect_shapes(&dir, Actor::User, &[1], true, None).unwrap();
    assert_eq!(colour_at(&engine, &dir, p2), [255, 255, 255]);
    planpaint::undo(&dir, None).unwrap();
    assert!(close(colour_at(&engine, &dir, p2), BLUE));

    // The PDF carries the shape paint and passes the alignment check.
    let r = engine.export_pdf(&dir, None, "shapes", BUDGET).unwrap();
    assert!(r.aligned, "{:?}", r.pages);

    // Deleting hides its paint; undo brings it back. Ids are never reused.
    planpaint::delete_shape(&dir, Actor::User, 1, None).unwrap();
    assert!(close(colour_at(&engine, &dir, p2), RED));
    assert!(planpaint::shapes(&dir, None).unwrap().is_empty());
    planpaint::undo(&dir, None).unwrap();
    assert!(close(colour_at(&engine, &dir, p2), BLUE));
    let (second, _) =
        planpaint::create_shape(&dir, Actor::Agent, 0, "", 1, rect(p1, half), None).unwrap();
    assert_eq!(second.id, 2);
    // A crossing polygon and a shape paint naming a missing shape fail.
    let bow = ShapeGeometry::Polygon {
        // A bow tie: its diagonals cross.
        points: vec![p1, [p2[0], p2[1] + 20.0], p2, [p1[0], p1[1] + 20.0]],
    };
    let e = planpaint::create_shape(&dir, Actor::User, 0, "", 0, bow, None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input);
    let e = engine
        .paint_batch(
            &dir,
            Actor::User,
            vec![PaintRequest::Shape(ShapePaint {
                shapes: vec![9],
                fill: ShapeFill::Solid {
                    color: BLUE,
                    opacity: Opacity::FULL,
                },
            })],
            None,
        )
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input);
    // A shape far larger than the page is clipped to it, not allocated.
    let huge = ShapeGeometry::Rect {
        x0: -90_000.0,
        y0: -90_000.0,
        x1: 90_000.0,
        y1: 90_000.0,
    };
    let (big, _) = planpaint::create_shape(&dir, Actor::User, 0, "", 5, huge, None).unwrap();
    engine
        .paint_batch(
            &dir,
            Actor::User,
            vec![PaintRequest::Shape(ShapePaint {
                shapes: vec![big.id],
                fill: ShapeFill::Solid {
                    color: RED,
                    opacity: Opacity::FULL,
                },
            })],
            None,
        )
        .unwrap();
    let t = std::time::Instant::now();
    assert!(close(colour_at(&engine, &dir, p2), RED));
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    let h = planpaint::history(&dir).unwrap();
    assert!(h.operations.iter().any(|o| o.kind == "create_shape"));
    std::fs::remove_dir_all(&work).unwrap();
    shape_only_pages_export_and_z_groups_keep_their_place(&engine);
}

/// PDFium starts once per process, so this runs inside the test above.
fn shape_only_pages_export_and_z_groups_keep_their_place(engine: &Engine) {
    let work = std::env::temp_dir().join(format!("planpaint-shapes2-{}", std::process::id()));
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
    // A row of paper (no ink) at the three probe points.
    let page = engine
        .compose_layers(&dir, 0, Some(72), Layers::default(), BUDGET)
        .unwrap()
        .preview
        .image;
    let white = |x: f64, y: f64| page.get(x as u32, y as u32) == Some([255, 255, 255]);
    let y = (60..400)
        .map(f64::from)
        .find(|&y| [85.0, 108.0, 300.0].iter().all(|&x| white(x, y)))
        .expect("a paper row");
    // No analysis and no region paint: shapes alone.
    let (low, _) =
        planpaint::create_shape(&dir, Actor::User, 0, "", 0, rect([100.0, y], 20.0), None).unwrap();
    let (mid, _) =
        planpaint::create_shape(&dir, Actor::User, 0, "", 5, rect([110.0, y], 20.0), None).unwrap();
    let (high, _) =
        planpaint::create_shape(&dir, Actor::User, 0, "", 10, rect([300.0, y], 20.0), None)
            .unwrap();
    let solid = |shapes: Vec<u32>, color| {
        PaintRequest::Shape(ShapePaint {
            shapes,
            fill: ShapeFill::Solid {
                color,
                opacity: Opacity::FULL,
            },
        })
    };
    engine
        .paint_batch(
            &dir,
            Actor::User,
            vec![solid(vec![mid.id], BLUE), solid(vec![low.id, high.id], RED)],
            None,
        )
        .unwrap();
    // The later paint's low shape (z 0) stays under the blue one (z 5).
    let (c1, c2, c3) = (
        colour_at(engine, &dir, [108.0, y]),
        colour_at(engine, &dir, [300.0, y]),
        colour_at(engine, &dir, [85.0, y]),
    );
    assert!(
        close(c1, BLUE) && close(c2, RED) && close(c3, RED),
        "{c1:?} {c2:?} {c3:?}"
    );
    let r = engine
        .export_pdf(&dir, None, "shapes-only", BUDGET)
        .unwrap();
    assert!(r.aligned, "{:?}", r.pages);
    std::fs::remove_dir_all(&work).unwrap();
}
