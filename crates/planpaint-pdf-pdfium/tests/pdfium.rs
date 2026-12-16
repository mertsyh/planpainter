//! One native test owns the process-wide PDFium lifetime.
//! Pure metadata, cross-check and layout tests require no DLL.

use lopdf::{Document, Object};
use planpaint_domain::{GeometryError, Window};
use planpaint_pdf_pdfium::{Error, Worker};
use planpaint_testkit::{catalog, fixtures, pdf};

fn mixed_document() -> Vec<u8> {
    let bytes = pdf::write_pdf(&fixtures::basic_two_rooms());
    let mut doc = Document::load_mem(&bytes).unwrap();

    let first = doc.page_iter().next().unwrap();
    let original = doc.get_dictionary(first).unwrap().clone();
    let parent = original.get(b"Parent").unwrap().as_reference().unwrap();

    let mut kids = vec![Object::Reference(first)];

    for (key, value) in [
        ("Rotate", Object::Integer(45)),
        ("UserUnit", Object::Integer(0)),
        (
            "CropBox",
            Object::Array(
                [2000, 2000, 2100, 2100]
                    .into_iter()
                    .map(Object::Integer)
                    .collect(),
            ),
        ),
        (
            "MediaBox",
            Object::Array([0, 0, 0, 100].into_iter().map(Object::Integer).collect()),
        ),
    ] {
        let mut page = original.clone();
        page.set(key, value);
        kids.push(Object::Reference(doc.add_object(page)));
    }

    // A valid page following rejected pages must retain its index.
    kids.push(Object::Reference(doc.add_object(original)));

    let pages = doc.get_dictionary_mut(parent).unwrap();
    pages.set("Count", kids.len() as i64);
    pages.set("Kids", Object::Array(kids));

    let mut output = Vec::new();
    doc.save_to(&mut output).unwrap();
    output
}

/// Probe both edges of the upper wall and its interior. Thin strokes can
/// cover adjacent pixels differently depending on rasterization and DPI.
fn check_wall(image: &planpaint_raster::Gray8, scale: u32, outlined: bool, name: &str) {
    let x = 30 * scale;
    let centre = image.get(x, 10 * scale);

    if outlined {
        assert_eq!(centre, Some(255), "{name}: unfilled wall interior");
        for edge in [5 * scale, 15 * scale] {
            let visible = (edge - 1..=edge + 1).any(|y| image.get(x, y).is_some_and(|v| v < 255));
            assert!(visible, "{name}: missing outline near row {edge}");
        }
    } else {
        assert_eq!(centre, Some(0), "{name}: black wall interior");
    }
}

#[test]
fn native_worker_lifecycle_geometry_and_rendering() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }

    let worker = Worker::start().expect("initialize PDFium chromium/8179");

    assert!(matches!(Worker::start(), Err(Error::AlreadyStarted)));
    assert!(worker.open(b"invalid PDF".to_vec()).is_err());

    // At 72 dpi the fixture's upper wall spans y=100..110.
    // This odd-width window exercises both translation and packed rows.
    let win = Window {
        x0: 90,
        y0: 95,
        width: 41,
        height: 27,
    };

    for fixture in catalog() {
        let setup = &fixture.scene.page;
        let outlined = !setup.wall_pens.is_empty();
        let id = worker.open(pdf::write_pdf(&fixture.scene)).unwrap();

        assert_eq!(worker.page_count(id).unwrap(), 1);

        let inspection = worker.inspect(id, 0).unwrap();
        let g = inspection.geometry;
        let (width, height) = g.page_size();

        assert!((width - setup.width_pt).abs() < 1e-3, "{}", fixture.name);
        assert!((height - setup.height_pt).abs() < 1e-3, "{}", fixture.name);
        assert_eq!(g.user_unit, setup.user_unit);
        assert_eq!(
            inspection.rotation_quarters * 90,
            setup.rotation.degrees() as i32
        );

        assert!(inspection.media_box.is_some());
        assert!(inspection.crop_box.is_some());

        let image: planpaint_raster::Gray8 = worker.render_window(id, 0, 72.0, win).unwrap();

        assert_eq!((image.width(), image.height()), (41, 27));
        assert_eq!(image.data().len(), 41 * 27);
        assert_eq!(image.row(0).unwrap().len(), 41);

        // Global (95,97) is paper, (120,105) is a wall,
        // and (120,117) is inside a room.
        assert_eq!(image.get(5, 2), Some(255), "{}", fixture.name);
        check_wall(&image, 1, outlined, fixture.name);
        assert_eq!(image.get(30, 22), Some(255), "{}", fixture.name);

        assert_eq!(worker.render_window(id, 0, 72.0, win).unwrap(), image);

        let doubled = Window {
            x0: 180,
            y0: 190,
            width: 82,
            height: 54,
        };

        let image_144 = worker.render_window(id, 0, 144.0, doubled).unwrap();

        check_wall(&image_144, 2, outlined, fixture.name);
        assert_eq!(image_144.get(60, 44), Some(255));

        assert_eq!(worker.inspect(id, 1), Err(Error::PageOutOfRange(1)));

        assert_eq!(
            worker.render_window(id, 0, 72.0, Window { width: 0, ..win }),
            Err(Error::InvalidWindow)
        );

        assert_eq!(
            worker.render_window(
                id,
                0,
                72.0,
                Window {
                    x0: u32::MAX,
                    ..win
                }
            ),
            Err(Error::InvalidWindow)
        );

        assert!(matches!(
            worker.render_window(id, 0, 0.0, win),
            Err(Error::InvalidGrid(GeometryError::InvalidDpi(_)))
        ));

        worker.close(id).unwrap();

        assert_eq!(worker.page_count(id), Err(Error::UnknownDocument(id)));
        assert_eq!(worker.close(id), Err(Error::UnknownDocument(id)));
    }

    let mixed = worker.open(mixed_document()).unwrap();
    assert_eq!(worker.page_count(mixed).unwrap(), 6);

    worker.inspect(mixed, 0).unwrap();
    worker.inspect(mixed, 5).unwrap();

    for index in 1..=4 {
        let Err(Error::InvalidPage(error)) = worker.inspect(mixed, index) else {
            panic!("page {index} must be rejected");
        };

        assert_eq!(error.page, index);

        assert_eq!(
            worker.render_window(mixed, index, 72.0, win),
            Err(Error::InvalidPage(error))
        );
    }

    let other = worker
        .open(pdf::write_pdf(&fixtures::basic_two_rooms()))
        .unwrap();

    assert_ne!(mixed, other);

    // More concurrent callers than queue slots. All PDFium work remains
    // serialized on the single native worker.
    std::thread::scope(|scope| {
        let shared = &worker;

        for n in 0..16 {
            scope.spawn(move || {
                let (id, page) = if n % 2 == 0 { (mixed, 5) } else { (other, 0) };

                let image = shared.render_window(id, page, 72.0, win).unwrap();
                assert_eq!(image.get(30, 10), Some(0));
                assert_eq!(image.data().len(), 41 * 27);
            });
        }
    });

    worker.close(mixed).unwrap();
    assert_eq!(worker.page_count(other).unwrap(), 1);

    // Leave `other` open to exercise shutdown cleanup.
    worker.shutdown().unwrap();
    assert!(matches!(Worker::start(), Err(Error::AlreadyStarted)));
}

#[test]
fn gray8_is_the_shared_raster_type() {
    let image: planpaint_pdf_pdfium::Gray8 =
        planpaint_raster::Gray8::new(2, 1, vec![0, 255]).unwrap();

    assert_eq!(image.get(0, 0), Some(0));
    assert_eq!(image.get(1, 0), Some(255));
    assert_eq!(image.data(), &[0, 255]);
}
