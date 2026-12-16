//! Task 2.7: D-013 path-coordinate verification. One native test owns the
//! process-wide PDFium worker; it prints SKIP and passes without the DLL.
//!
//! 1. Every catalog fixture (rotations, CropBox offset, UserUnit 2, pens,
//!    optional content): each wall and furniture polygon of the scene, known
//!    in canonical page space, is found vertex for vertex among the extracted
//!    subpaths; pens come back with their colour and width; hatch lines are
//!    flagged as clipped; every text item is found at its baseline origin.
//! 2. Alignment with the render: points sampled along extracted strokes land
//!    on ink, while the same points shifted by (17.3, 23.9) pt mostly do not
//!    (negative control).
//! 3. Nested form XObjects with their own /Matrix and `cm`: coordinates and
//!    stroke widths match values worked out by hand.

use lopdf::{Dictionary, Document, Object, Stream};
use planpaint_domain::{Page, PageEvidence, Point, RasterGrid, VectorPath, Window};
use planpaint_pdf_pdfium::Worker;
use planpaint_testkit::catalog;
use planpaint_testkit::geometry::Polygon;
use planpaint_testkit::pdf::write_pdf;

const TOL: f64 = 0.01;

fn close(a: Point<Page>, x: f64, y: f64) -> bool {
    (a.x - x).abs() <= TOL && (a.y - y).abs() <= TOL
}

/// The extracted path whose closed subpath has exactly the polygon's
/// vertices in order (the writer emits `m l .. l h`).
fn find_polygon<'a>(ev: &'a PageEvidence, poly: &Polygon) -> Option<&'a VectorPath> {
    ev.paths.iter().find(|p| {
        p.subpaths.iter().any(|s| {
            s.len() == poly.points.len() + 1
                && s.iter()
                    .zip(poly.points.iter().chain(poly.points.first()))
                    .all(|(a, q)| close(*a, q.x, q.y))
        })
    })
}

/// Fraction of sample points (every 0.5 pt along unclipped stroked paths and
/// the outlines of dark filled ones)
/// whose 3×3 pixel neighbourhood holds ink, after shifting by `(dx, dy)` pt.
fn ink_rate(
    ev: &PageEvidence,
    image: &planpaint_raster::Gray8,
    grid: &RasterGrid,
    dx: f64,
    dy: f64,
) -> f64 {
    let to_raster = grid.page_to_raster();
    let (mut hit, mut total) = (0u64, 0u64);
    let dark_fill = |p: &&VectorPath| {
        p.fill
            .is_some_and(|c| c[3] == 255 && c[..3].iter().all(|&v| v < 128))
    };
    for p in ev
        .paths
        .iter()
        .filter(|p| !p.clipped && (p.stroke.is_some() || dark_fill(p)))
    {
        for s in &p.subpaths {
            for w in s.windows(2) {
                let n = (w[0].distance(w[1]) / 0.5).ceil().max(1.0) as usize;
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let q = Point::<Page>::new(
                        w[0].x + t * (w[1].x - w[0].x) + dx,
                        w[0].y + t * (w[1].y - w[0].y) + dy,
                    );
                    let r = to_raster.apply(q);
                    let (cx, cy) = (r.x.floor() as i64, r.y.floor() as i64);
                    if cx < 1
                        || cy < 1
                        || cx + 1 >= i64::from(grid.width)
                        || cy + 1 >= i64::from(grid.height)
                    {
                        continue;
                    }
                    total += 1;
                    let ink = (-1..=1).any(|oy| {
                        (-1..=1).any(|ox| {
                            image
                                .get((cx + ox) as u32, (cy + oy) as u32)
                                .is_some_and(|v| v < 250)
                        })
                    });
                    hit += u64::from(ink);
                }
            }
        }
    }
    assert!(total > 100, "{total} samples");
    hit as f64 / total as f64
}

/// Page 300 × 300 pt drawing a line inside form Fm1 (/Matrix translate 5,5,
/// placed with `2 0 0 2 10 10 cm`), and inside it form Fm2 (/Matrix: a
/// quarter turn) drawing another line.
fn nested_forms() -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let form = |doc: &mut Document, matrix: [f64; 6], content: &str, resources: Dictionary| {
        let mut d = Dictionary::new();
        d.set("Type", "XObject");
        d.set("Subtype", "Form");
        d.set(
            "BBox",
            vec![(-500).into(), (-500).into(), 500.into(), 500.into()],
        );
        d.set(
            "Matrix",
            matrix.iter().map(|&v| Object::Real(v)).collect::<Vec<_>>(),
        );
        d.set("Resources", resources);
        doc.add_object(Stream::new(d, content.as_bytes().to_vec()))
    };
    let fm2 = form(
        &mut doc,
        [0.0, 1.0, -1.0, 0.0, 0.0, 0.0],
        "0 0 m 50 0 l S\n",
        Dictionary::new(),
    );
    let mut res1 = Dictionary::new();
    let mut xo = Dictionary::new();
    xo.set("Fm2", fm2);
    res1.set("XObject", xo);
    let fm1 = form(
        &mut doc,
        [1.0, 0.0, 0.0, 1.0, 5.0, 5.0],
        "q 1 0 0 1 0 20 cm 0 0 m 100 0 l S Q\n/Fm2 Do\n",
        res1,
    );
    let mut res = Dictionary::new();
    let mut xo = Dictionary::new();
    xo.set("Fm1", fm1);
    res.set("XObject", xo);
    let content = doc.add_object(Stream::new(
        Dictionary::new(),
        b"q 2 0 0 2 10 10 cm /Fm1 Do Q\n".to_vec(),
    ));
    let pages_id = doc.new_object_id();
    let mut page = Dictionary::new();
    page.set("Type", "Page");
    page.set("Parent", pages_id);
    page.set("MediaBox", vec![0.into(), 0.into(), 300.into(), 300.into()]);
    page.set("Contents", content);
    page.set("Resources", res);
    let page_id = doc.add_object(page);
    let mut pages = Dictionary::new();
    pages.set("Type", "Pages");
    pages.set("Kids", vec![page_id.into()]);
    pages.set("Count", 1);
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let mut catalog = Dictionary::new();
    catalog.set("Type", "Catalog");
    catalog.set("Pages", pages_id);
    let cat = doc.add_object(catalog);
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

/// A one-page 300 × 300 pt PDF with the given content and resources.
fn one_page(content: &str, resources: Dictionary) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let content = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
    let pages_id = doc.new_object_id();
    let mut page = Dictionary::new();
    page.set("Type", "Page");
    page.set("Parent", pages_id);
    page.set("MediaBox", vec![0.into(), 0.into(), 300.into(), 300.into()]);
    page.set("Contents", content);
    page.set("Resources", resources);
    let page_id = doc.add_object(page);
    let mut pages = Dictionary::new();
    pages.set("Type", "Pages");
    pages.set("Kids", vec![page_id.into()]);
    pages.set("Count", 1);
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let mut catalog = Dictionary::new();
    catalog.set("Type", "Catalog");
    catalog.set("Pages", pages_id);
    let cat = doc.add_object(catalog);
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

/// An axial shading painted with `sh`, then a stroked line.
fn shading_and_path() -> Vec<u8> {
    let mut f = Dictionary::new();
    f.set("FunctionType", 2);
    f.set("Domain", vec![0.into(), 1.into()]);
    f.set("C0", vec![0.into(), 0.into(), 0.into()]);
    f.set("C1", vec![1.into(), 1.into(), 1.into()]);
    f.set("N", 1);
    let mut sh = Dictionary::new();
    sh.set("ShadingType", 2);
    sh.set("ColorSpace", "DeviceRGB");
    sh.set("Coords", vec![0.into(), 0.into(), 100.into(), 0.into()]);
    sh.set("Function", f);
    let mut shadings = Dictionary::new();
    shadings.set("Sh0", sh);
    let mut res = Dictionary::new();
    res.set("Shading", shadings);
    one_page(
        "q 0 0 100 100 re W n /Sh0 sh Q
10 10 m 200 10 l S
",
        res,
    )
}

/// `n` separate text objects with one character each.
fn text_objects(n: usize) -> Vec<u8> {
    let mut font = Dictionary::new();
    font.set("Type", "Font");
    font.set("Subtype", "Type1");
    font.set("BaseFont", "Helvetica");
    let mut fonts = Dictionary::new();
    fonts.set("F1", font);
    let mut res = Dictionary::new();
    res.set("Font", fonts);
    let content: String = (0..n)
        .map(|i| {
            format!(
                "BT /F1 4 Tf {} {} Td (a) Tj ET
",
                i % 70 * 4,
                i / 70 % 70 * 4
            )
        })
        .collect();
    one_page(&content, res)
}

#[test]
fn evidence_coordinates_match_scenes_renders_and_forms() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let worker = Worker::start().unwrap();

    for spec in catalog() {
        let scene = &spec.scene;
        let name = spec.name;
        let doc = worker.open(write_pdf(scene)).unwrap();
        let ev = worker.evidence(doc, 0).unwrap();

        // 1a. Walls: filled black polygons, or stroked with the page's pens.
        let pens = &scene.page.wall_pens;
        for (i, wall) in scene.walls.iter().enumerate() {
            let p = find_polygon(&ev, wall).unwrap_or_else(|| panic!("{name}: wall {i} not found"));
            if pens.is_empty() {
                assert_eq!(p.fill, Some([0, 0, 0, 255]), "{name}: wall {i} fill");
                assert!(p.stroke.is_none(), "{name}: wall {i} not stroked");
            } else {
                let pen = pens[i % pens.len()];
                let s = p
                    .stroke
                    .unwrap_or_else(|| panic!("{name}: wall {i} stroke"));
                assert!(
                    (s.width - pen.width_pt).abs() < 1e-3,
                    "{name}: wall {i} width {} vs {}",
                    s.width,
                    pen.width_pt
                );
                for c in 0..3 {
                    let want = (pen.rgb[c] * 255.0).round();
                    assert!(
                        (f64::from(s.rgba[c]) - want).abs() <= 1.0,
                        "{name}: wall {i} colour {:?}",
                        s.rgba
                    );
                }
                assert!(p.fill.is_none(), "{name}: wall {i} not filled");
            }
            assert!(!p.clipped && !p.curved, "{name}: wall {i} flags");
        }
        // 1b. Furniture: stroked closed outlines (also when hidden by an OCG:
        // evidence lists objects regardless of optional-content visibility).
        for (i, f) in scene.furniture.iter().enumerate() {
            let p =
                find_polygon(&ev, f).unwrap_or_else(|| panic!("{name}: furniture {i} not found"));
            assert!(p.stroke.is_some(), "{name}: furniture {i} stroked");
        }
        // 1c. Hatches are clipped; door swings are curved.
        if !scene.hatches.is_empty() {
            assert!(ev.paths.iter().any(|p| p.clipped), "{name}: clipped hatch");
        }
        let swings = scene.openings.iter().filter(|o| o.swing.is_some()).count();
        assert_eq!(
            ev.paths.iter().filter(|p| p.curved).count(),
            swings,
            "{name}: curved paths"
        );
        // 1d. Text: the first word of each item at its baseline origin.
        let words = ev.words();
        for t in &scene.texts {
            let first = t.text.split_whitespace().next().unwrap();
            assert!(
                words
                    .iter()
                    .any(|w| w.text == first && close(w.origin, t.at.x, t.at.y)),
                "{name}: text {first:?} at {:?}; got {:?}",
                t.at,
                words
                    .iter()
                    .filter(|w| w.text == first)
                    .map(|w| w.origin)
                    .collect::<Vec<_>>()
            );
        }
        // Negative control for the matcher: a polygon moved by 1 pt is not found.
        if let Some(f) = scene.furniture.first() {
            let mut moved = f.clone();
            moved.points.iter_mut().for_each(|p| p.x += 1.0);
            assert!(
                find_polygon(&ev, &moved).is_none(),
                "{name}: moved polygon matched"
            );
        }

        // 2. Alignment with the render (not for hidden optional content).
        if !name.contains("ocg-hidden") {
            let geometry = worker.inspect(doc, 0).unwrap().geometry;
            let grid = RasterGrid::for_page(&geometry, 150.0).unwrap();
            let window = Window {
                x0: 0,
                y0: 0,
                width: grid.width,
                height: grid.height,
            };
            let image = worker.render_window(doc, 0, 150.0, window).unwrap();
            let aligned = ink_rate(&ev, &image, &grid, 0.0, 0.0);
            let shifted = ink_rate(&ev, &image, &grid, 17.3, 23.9);
            eprintln!("{name}: ink on outlines {aligned:.4}, shifted {shifted:.4}");
            assert!(aligned > 0.999, "{name}: aligned {aligned}");
            assert!(shifted < aligned - 0.3, "{name}: shifted {shifted}");
        }
        worker.close(doc).unwrap();
    }

    // 3. Nested forms. Page user space = canonical with y flipped (300 − y).
    let doc = worker.open(nested_forms()).unwrap();
    let ev = worker.evidence(doc, 0).unwrap();
    assert_eq!(ev.paths.len(), 2, "{:?}", ev.paths);
    let line = |p: &VectorPath| (p.subpaths[0][0], *p.subpaths[0].last().unwrap());
    // Fm1 line: (0,0)-(100,0) → cm (0,20) → /Matrix (5,25) → page cm (20,60)
    // and (220,60); canonical y = 240. Width 1 × scale 2.
    let (a, b) = line(&ev.paths[0]);
    assert!(
        close(a, 20.0, 240.0) && close(b, 220.0, 240.0),
        "{a:?} {b:?}"
    );
    assert!((ev.paths[0].stroke.unwrap().width - 2.0).abs() < 1e-6);
    // Fm2 line: (0,0)-(50,0) → quarter turn (0,0)-(0,50) → Fm1 (5,5)-(5,55)
    // → page (20,20)-(20,120); canonical y 280 and 180.
    let (a, b) = line(&ev.paths[1]);
    assert!(
        close(a, 20.0, 280.0) && close(b, 20.0, 180.0),
        "{a:?} {b:?}"
    );
    assert!((ev.paths[1].stroke.unwrap().width - 2.0).abs() < 1e-6);
    worker.close(doc).unwrap();

    // 4. Codex 2.7 review: a shading object does not abort the page.
    let doc = worker.open(shading_and_path()).unwrap();
    let ev = worker.evidence(doc, 0).unwrap();
    assert_eq!(ev.paths.len(), 1, "{:?}", ev.paths);
    let (a, b) = line(&ev.paths[0]);
    assert!(
        close(a, 10.0, 290.0) && close(b, 200.0, 290.0),
        "{a:?} {b:?}"
    );
    worker.close(doc).unwrap();

    // 5. Codex 2.7 review: too many text objects are refused before PDFium
    // builds its text page; at the limit they are read.
    let doc = worker.open(text_objects(10_001)).unwrap();
    assert_eq!(
        worker.evidence(doc, 0),
        Err(planpaint_pdf_pdfium::Error::EvidenceTooLarge(0))
    );
    worker.close(doc).unwrap();
    let doc = worker.open(text_objects(10_000)).unwrap();
    let ev = worker.evidence(doc, 0).unwrap();
    assert_eq!(ev.chars.iter().filter(|c| c.ch == 'a').count(), 10_000);
    worker.close(doc).unwrap();
    worker.shutdown().unwrap();
}
