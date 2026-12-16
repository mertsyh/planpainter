//! Task 0.5: round trips and cross-checks of the typed coordinate model against
//! the independently written testkit transform, testkit ground truth, and edge-case PDFs.

use planpaint_testkit::geometry::Polygon;
use planpaint_testkit::page::PageSetup;
use planpaint_testkit::raster::{LABEL_FIRST_ROOM, LABEL_IGNORE, LABEL_WALL};
use planpaint_testkit::{catalog, pdf, raster};
use spike_coordinates::pdf::read_geometries;
use spike_coordinates::{
    Page, PageGeometry, Point, RasterGrid, Rotation, UserRect, Window, edge_cases,
};

/// Deterministic pseudo-random sequence in [0, 1) (no rand dependency).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn declared(setup: &PageSetup) -> PageGeometry {
    let b = |p: planpaint_testkit::page::PdfBox| UserRect::from_corners(p.to_array()).unwrap();
    let rot = Rotation::from_degrees(i64::from(setup.rotation.degrees())).unwrap();
    PageGeometry::new(
        b(setup.media_box()),
        Some(b(setup.crop_box())),
        rot,
        setup.user_unit,
    )
    .unwrap()
}

fn geometry_from_pdf(bytes: &[u8]) -> PageGeometry {
    let pages = read_geometries(bytes).expect("parse");
    assert_eq!(pages.len(), 1);
    pages.into_iter().next().unwrap().expect("valid page")
}

#[test]
fn pdf_reader_recovers_every_fixture_page_setup() {
    for spec in catalog() {
        // The fixture writer prints numbers with 4 decimals, so the PDF boxes differ
        // from the declared ones by at most 5e-5 user units.
        let g = geometry_from_pdf(&pdf::write_pdf(&spec.scene));
        let d = declared(&spec.scene.page);
        assert_eq!(
            (g.rotation, g.user_unit),
            (d.rotation, d.user_unit),
            "{}",
            spec.name
        );
        let close = |a: UserRect, b: UserRect| {
            [
                a.left - b.left,
                a.bottom - b.bottom,
                a.right - b.right,
                a.top - b.top,
            ]
            .iter()
            .all(|v| v.abs() <= 5e-5 + 1e-12)
        };
        assert!(
            close(g.media_box, d.media_box) && close(g.crop_box, d.crop_box),
            "{}: {g:?} vs {d:?}",
            spec.name
        );
        let (w, h) = g.page_size();
        let tol = 1e-4 * g.user_unit;
        assert!(
            (w - spec.scene.page.width_pt).abs() < tol,
            "{}: width {w}",
            spec.name
        );
        assert!(
            (h - spec.scene.page.height_pt).abs() < tol,
            "{}: height {h}",
            spec.name
        );
    }
}

/// Two independent derivations (lookup table in testkit, composition here) must agree.
#[test]
fn transform_matches_testkit_derivation() {
    let mut rng = Lcg(1);
    for spec in catalog() {
        let page = &spec.scene.page;
        let g = declared(page);
        let ours = g.page_to_user();
        let theirs = page.canonical_to_user();
        for _ in 0..1000 {
            let p = Point::<Page>::new(rng.next() * page.width_pt, rng.next() * page.height_pt);
            let a = ours.apply(p);
            let (bx, by) = theirs.apply(p.x, p.y);
            assert!(
                (a.x - bx).abs() < 1e-9 && (a.y - by).abs() < 1e-9,
                "{}: {p:?}",
                spec.name
            );
        }
    }
}

/// `f64::max` drops NaN, so every measured error is checked before it is accumulated.
fn finite(v: f64) -> f64 {
    assert!(v.is_finite(), "non-finite error {v}");
    v
}

#[test]
fn round_trips_page_user_raster_tile() {
    let mut rng = Lcg(2);
    let mut worst = (0.0f64, 0.0f64, 0.0f64);
    for spec in catalog() {
        let g = geometry_from_pdf(&pdf::write_pdf(&spec.scene));
        let (w, h) = g.page_size();
        let (to_user, from_user) = (g.page_to_user(), g.user_to_page());
        for dpi in [72.0, 150.0, 300.0, 600.0, 96.5] {
            let grid = RasterGrid::for_page(&g, dpi).unwrap();
            let (to_r, from_r) = (grid.page_to_raster(), grid.raster_to_page());
            let tiles = Window::grid(&grid, 2048);
            for _ in 0..500 {
                // Include points outside the page: transforms are total, not clamped.
                let p = Point::<Page>::new(
                    rng.next() * w * 1.2 - 0.1 * w,
                    rng.next() * h * 1.2 - 0.1 * h,
                );
                worst.0 = worst
                    .0
                    .max(finite(from_user.apply(to_user.apply(p)).distance(p)));
                worst.1 = worst.1.max(finite(from_r.apply(to_r.apply(p)).distance(p)));
                for t in &tiles {
                    let back = t.raster_to_tile().inverse().unwrap();
                    let rp = to_r.apply(p);
                    worst.2 = worst.2.max(finite(
                        back.apply(t.raster_to_tile().apply(rp)).distance(rp),
                    ));
                }
            }
        }
    }
    println!(
        "worst round-trip errors: user {:e} pt, raster {:e} pt, tile {:e} px",
        worst.0, worst.1, worst.2
    );
    assert!(
        worst.0 < 1e-9 && worst.1 < 1e-9 && worst.2 < 1e-9,
        "{worst:?}"
    );
}

#[test]
fn composed_transforms_equal_stepwise() {
    let spec = catalog()
        .into_iter()
        .find(|s| s.name == "apartment-combined")
        .unwrap();
    let g = geometry_from_pdf(&pdf::write_pdf(&spec.scene));
    let grid = RasterGrid::for_page(&g, 300.0).unwrap();
    let t = Window {
        x0: 2048,
        y0: 1024,
        width: 512,
        height: 512,
    };
    let user_to_tile = g
        .user_to_page()
        .then(&grid.page_to_raster())
        .then(&t.raster_to_tile());
    let tile_to_user = user_to_tile.inverse().unwrap();
    let mut rng = Lcg(3);
    for _ in 0..1000 {
        let p = g
            .page_to_user()
            .apply(Point::new(rng.next() * 1190.0, rng.next() * 841.0));
        let step = t
            .raster_to_tile()
            .apply(grid.page_to_raster().apply(g.user_to_page().apply(p)));
        assert!(user_to_tile.apply(p).distance(step) < 1e-9);
        assert!(tile_to_user.apply(step).distance(p) < 1e-9);
    }
}

fn contains(poly: &Polygon, x: f64, y: f64) -> bool {
    let mut inside = false;
    for (a, b) in poly.edges() {
        if (a.y > y) != (b.y > y) && x < a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y) {
            inside = !inside;
        }
    }
    inside
}

fn near_edge(poly: &Polygon, x: f64, y: f64, eps: f64) -> bool {
    poly.edges().any(|(a, b)| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let t = (((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (a.x + t * dx - x).hypot(a.y + t * dy - y) < eps
    })
}

/// The grid's pixel-centre convention reproduces the testkit label maps: canvas size,
/// and for every pixel whose centre is not on a boundary, the label implied by the
/// scene polygons at `pixel_centre` equals the truth label.
#[test]
fn pixel_centres_reproduce_ground_truth() {
    for spec in catalog().into_iter().filter(|s| {
        matches!(
            s.name,
            "basic-two-rooms" | "apartment" | "apartment-combined"
        )
    }) {
        let scene = &spec.scene;
        let g = geometry_from_pdf(&pdf::write_pdf(scene));
        for dpi in [72u32, 150] {
            let truth = raster::rasterize(scene, dpi).unwrap();
            let grid = RasterGrid::for_page(&g, f64::from(dpi)).unwrap();
            assert_eq!(
                (grid.width, grid.height),
                (truth.width, truth.height),
                "{} {dpi}",
                spec.name
            );
            let all: Vec<&Polygon> = scene
                .walls
                .iter()
                .chain(scene.rooms.iter().map(|r| &r.polygon))
                .chain(scene.openings.iter().map(|o| &o.polygon))
                .collect();
            let (mut checked, mut skipped) = (0usize, 0usize);
            for j in 0..grid.height {
                for i in 0..grid.width {
                    let c = grid.pixel_centre(i, j);
                    if all.iter().any(|p| near_edge(p, c.x, c.y, 1e-6)) {
                        skipped += 1;
                        continue;
                    }
                    let expected = if scene
                        .openings
                        .iter()
                        .any(|o| contains(&o.polygon, c.x, c.y))
                    {
                        LABEL_IGNORE
                    } else if scene.walls.iter().any(|w| contains(w, c.x, c.y)) {
                        LABEL_WALL
                    } else if let Some(n) = scene
                        .rooms
                        .iter()
                        .position(|r| contains(&r.polygon, c.x, c.y))
                    {
                        LABEL_FIRST_ROOM + n as u16
                    } else {
                        0
                    };
                    assert_eq!(
                        truth.get(i, j),
                        expected,
                        "{} {dpi} dpi pixel ({i},{j}) centre {c:?}",
                        spec.name
                    );
                    checked += 1;
                }
            }
            assert!(
                skipped * 100 < checked,
                "{}: too many boundary pixels skipped ({skipped})",
                spec.name
            );
        }
    }
}

#[test]
fn edge_case_pdfs_resolve_as_specified() {
    for case in edge_cases::cases() {
        let got = read_geometries(&case.pdf).unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert_eq!(got.len(), case.expected.len(), "{}", case.name);
        for (n, (g, e)) in got.iter().zip(&case.expected).enumerate() {
            match (g, e) {
                (Ok(g), Some(e)) => assert_eq!(g, e, "{} page {}", case.name, n + 1),
                (Err(_), None) => {}
                _ => panic!("{} page {}: got {g:?}, expected {e:?}", case.name, n + 1),
            }
        }
    }
}

#[test]
fn malformed_pdf_is_an_error_not_a_panic() {
    assert!(read_geometries(b"not a pdf").is_err());
    assert!(read_geometries(b"%PDF-1.7\n1 0 obj << >> endobj\n%%EOF").is_err());
}

/// Independent of the transforms under test: tile placement and the PDFium render
/// matrix are checked against hand-computed pixel positions.
#[test]
fn tile_placement_and_pdfium_matrix_are_absolute() {
    let media = UserRect::from_corners([0.0, 0.0, 600.0, 400.0]).unwrap();
    let g = PageGeometry::new(media, None, Rotation::R90, 2.0).unwrap();
    let grid = RasterGrid::for_page(&g, 150.0).unwrap();
    // Displayed page: 400×600 user units, ×2 UserUnit = 800×1200 pt; at 150 dpi = 1666.67×2500 px.
    assert_eq!((grid.width, grid.height), (1667, 2500));
    let t = Window {
        x0: 512,
        y0: 1024,
        width: 256,
        height: 256,
    };
    let origin = t.raster_to_tile().apply(Point::new(512.0, 1024.0));
    assert_eq!((origin.x, origin.y), (0.0, 0.0));
    let inner = t.raster_to_tile().apply(Point::new(515.5, 1026.25));
    assert_eq!((inner.x, inner.y), (3.5, 2.25));
    // A page point at (300, 600) pt lies at raster (625, 1250) px, i.e. tile (113, 226).
    let p = Point::<Page>::new(300.0, 600.0);
    let r = grid.page_to_raster().apply(p);
    assert!(
        (r.x - 625.0).abs() < 1e-9 && (r.y - 1250.0).abs() < 1e-9,
        "{r:?}"
    );
    // PDFium's displayed space ignores UserUnit: the same point is (150, 300) there.
    let [a, b, c, d, e, f] = t.pdfium_matrix(&g, &grid);
    let (px, py) = (150.0, 300.0);
    let (tx, ty) = (a * px + c * py + e, b * px + d * py + f);
    assert!(
        (tx - 113.0).abs() < 1e-9 && (ty - 226.0).abs() < 1e-9,
        "({tx}, {ty})"
    );
}

#[test]
fn tiny_user_unit_does_not_panic() {
    let media = UserRect::from_corners([0.0, 0.0, 1e6, 1e6]).unwrap();
    let g = PageGeometry::new(media, None, Rotation::R270, 1e-7).unwrap();
    let p = Point::<Page>::new(0.03, 0.07);
    let back = g.user_to_page().apply(g.page_to_user().apply(p));
    assert!(finite(back.distance(p)) < 1e-9);
}
