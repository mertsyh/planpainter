use super::*;
use lopdf::Document;

/// A one-page PDF (200 x 100 pt) whose content stream leaves a `cm` on the
/// stack; with `extra` resources and catalog entries.
fn source(resources: Dictionary, catalog_extra: Dictionary) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let content = doc.add_object(Stream::new(
        Dictionary::new(),
        b"2 0 0 2 0 0 cm 0 0 0 RG 10 10 m 90 40 l S".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 100.into()],
        "Contents" => content,
        "Resources" => resources,
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page.into()],
            "Count" => 1,
        }),
    );
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => pages_id };
    for (k, v) in catalog_extra.iter() {
        catalog.set(k.clone(), v.clone());
    }
    let catalog_id = doc.add_object(catalog);
    doc.trailer.set("Root", catalog_id);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn square() -> Rings {
    vec![vec![[10.0, 10.0], [50.0, 10.0], [50.0, 40.0], [10.0, 40.0]]]
}

fn overlay(items: Vec<Item>) -> PageOverlay {
    // Page space (y down) to user space of a 200 x 100 page.
    PageOverlay {
        page: 0,
        page_to_user: [1.0, 0.0, 0.0, -1.0, 0.0, 100.0],
        neutral_ink: false,
        items,
    }
}

fn fill(opacity: f64, blend: Blend) -> Item {
    Item::Fill {
        area: square(),
        color: [255, 128, 0],
        opacity,
        blend,
    }
}

fn page_contents(bytes: &[u8]) -> (Document, Vec<Vec<u8>>) {
    let doc = Document::load_mem(bytes).unwrap();
    let id = doc.get_pages()[&1];
    let page = doc.get_dictionary(id).unwrap();
    let list = page.get(b"Contents").unwrap().as_array().unwrap().clone();
    let streams = list
        .iter()
        .map(|o| {
            let s = doc
                .get_object(o.as_reference().unwrap())
                .unwrap()
                .as_stream()
                .unwrap();
            s.decompressed_content()
                .unwrap_or_else(|_| s.content.clone())
        })
        .collect();
    (doc, streams)
}

#[test]
fn fills_are_appended_after_isolated_original_content() {
    let src = source(Dictionary::new(), Dictionary::new());
    let image = Item::Image {
        area: square(),
        rect: [10.0, 10.0, 50.0, 40.0],
        width: 2,
        height: 1,
        rgb: vec![255, 0, 0, 0, 0, 255],
        opacity: 0.5,
        blend: Blend::Darken,
    };
    let w = write_overlays(
        &src,
        &[overlay(vec![
            fill(1.0, Blend::Multiply),
            fill(1.0, Blend::Multiply),
            image,
        ])],
    )
    .unwrap();
    assert!(w.bytes.starts_with(&src), "original bytes are a prefix");
    assert!(!w.signed_source);
    let (doc, streams) = page_contents(&w.bytes);
    assert_eq!(streams.len(), 3);
    assert_eq!(streams[0], b"q\n");
    assert!(streams[1].starts_with(b"2 0 0 2 0 0 cm"));
    let paint = String::from_utf8(streams[2].clone()).unwrap();
    assert!(paint.starts_with("Q\nq\n1 0 0 -1 0 100 cm\n"), "{paint}");
    assert!(paint.contains(
        "q /PlanPaintGS1 gs 1 0.501961 0 rg\n10 10 m\n50 10 l\n50 40 l\n10 40 l\nh\nf*\nQ"
    ));
    // Same blend and opacity share one state; the image gets its own.
    assert_eq!(paint.matches("/PlanPaintGS1 gs").count(), 2);
    assert!(
        paint.contains("W* n\n40 0 0 -30 10 40 cm /PlanPaintIm1 Do\nQ"),
        "{paint}"
    );
    assert!(paint.ends_with("Q\nQ\n"));
    let id = doc.get_pages()[&1];
    let resources = doc
        .get_dictionary(id)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap();
    let states = resources.get(b"ExtGState").unwrap().as_dict().unwrap();
    let gs2 = doc
        .get_dictionary(states.get(b"PlanPaintGS2").unwrap().as_reference().unwrap())
        .unwrap();
    assert_eq!(gs2.get(b"BM").unwrap().as_name().unwrap(), b"Darken");
    assert_eq!(gs2.get(b"ca").unwrap().as_float().unwrap(), 0.5);
    assert!(
        resources
            .get(b"XObject")
            .unwrap()
            .as_dict()
            .unwrap()
            .has(b"PlanPaintIm1")
    );
    let again = write_overlays(&src, &[overlay(vec![fill(1.0, Blend::Multiply)])]).unwrap();
    assert_eq!(
        again,
        write_overlays(&src, &[overlay(vec![fill(1.0, Blend::Multiply)])]).unwrap()
    );
}

#[test]
fn neutral_ink_greys_the_original_before_paint() {
    let src = source(Dictionary::new(), Dictionary::new());
    let mut o = overlay(vec![fill(1.0, Blend::Multiply)]);
    o.neutral_ink = true;
    let w = write_overlays(&src, &[o]).unwrap();
    assert!(w.bytes.starts_with(&src));
    let (doc, streams) = page_contents(&w.bytes);
    let paint = String::from_utf8(streams[2].clone()).unwrap();
    assert!(
        paint.starts_with(
            "Q
q
1 0 0 -1 0 100 cm
q /PlanPaintGS1 gs 1 1 1 rg -100000 -100000 300000 300000 re f
Q
q /PlanPaintGS2 gs"
        ),
        "{paint}"
    );
    let id = doc.get_pages()[&1];
    let resources = doc
        .get_dictionary(id)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap();
    let states = resources.get(b"ExtGState").unwrap().as_dict().unwrap();
    let gs1 = doc
        .get_dictionary(states.get(b"PlanPaintGS1").unwrap().as_reference().unwrap())
        .unwrap();
    assert_eq!(gs1.get(b"BM").unwrap().as_name().unwrap(), b"Saturation");
}

#[test]
fn existing_names_are_not_reused() {
    let resources = dictionary! {
        "ExtGState" => dictionary! { "PlanPaintGS1" => dictionary! { "Type" => "ExtGState" } },
    };
    let src = source(resources, Dictionary::new());
    let w = write_overlays(&src, &[overlay(vec![fill(1.0, Blend::Multiply)])]).unwrap();
    let (_, streams) = page_contents(&w.bytes);
    let paint = String::from_utf8(streams[2].clone()).unwrap();
    assert!(paint.contains("/PlanPaintGS2 gs"), "{paint}");
}

#[test]
fn signed_sources_are_reported() {
    let signed = source(
        Dictionary::new(),
        dictionary! { "AcroForm" => dictionary! { "Fields" => Vec::<Object>::new(), "SigFlags" => 3 } },
    );
    let w = write_overlays(&signed, &[overlay(vec![fill(1.0, Blend::Multiply)])]).unwrap();
    assert!(w.signed_source);
    assert!(w.bytes.starts_with(&signed));
}

#[test]
fn bad_requests_write_nothing() {
    let src = source(Dictionary::new(), Dictionary::new());
    let one = |items| write_overlays(&src, &[overlay(items)]);
    let mut missing = overlay(vec![]);
    missing.page = 1;
    assert_eq!(write_overlays(&src, &[missing]), Err(ExportError::Page(1)));
    assert_eq!(
        write_overlays(&src, &[overlay(vec![]), overlay(vec![])]),
        Err(ExportError::Page(0))
    );
    assert!(matches!(
        one(vec![fill(1.5, Blend::Multiply)]),
        Err(ExportError::Invalid(_))
    ));
    let short = Item::Fill {
        area: vec![vec![[0.0, 0.0], [1.0, 1.0]]],
        color: [0; 3],
        opacity: 1.0,
        blend: Blend::Multiply,
    };
    assert!(matches!(one(vec![short]), Err(ExportError::Invalid(_))));
    let nan = Item::Fill {
        area: vec![vec![[0.0, 0.0], [1.0, f64::NAN], [2.0, 0.0]]],
        color: [0; 3],
        opacity: 1.0,
        blend: Blend::Multiply,
    };
    assert!(matches!(one(vec![nan]), Err(ExportError::Invalid(_))));
    let image = Item::Image {
        area: square(),
        rect: [0.0, 0.0, 1.0, 1.0],
        width: 2,
        height: 2,
        rgb: vec![0; 3],
        opacity: 1.0,
        blend: Blend::Multiply,
    };
    assert!(matches!(one(vec![image]), Err(ExportError::Invalid(_))));
    assert!(matches!(
        write_overlays(b"not a pdf", &[]),
        Err(ExportError::Parse(_))
    ));
}

#[test]
fn transform_keeps_small_scales() {
    assert_eq!(coef(1.0 / 3000.0), "0.000333333333");
    assert_eq!(coef(-0.0), "0");
    assert_eq!(coef(841.8898), "841.8898");
    let src = source(Dictionary::new(), Dictionary::new());
    let mut o = overlay(vec![fill(1.0, Blend::Multiply)]);
    o.page_to_user = [1.0 / 3000.0, 0.0, 0.0, -1.0 / 3000.0, 0.0, 100.0];
    let w = write_overlays(&src, &[o]).unwrap();
    let (_, streams) = page_contents(&w.bytes);
    let paint = String::from_utf8(streams[2].clone()).unwrap();
    assert!(
        paint.contains("0.000333333333 0 0 -0.000333333333 0 100 cm"),
        "{paint}"
    );
    let mut far = overlay(vec![]);
    far.page = usize::MAX;
    assert_eq!(
        write_overlays(&src, &[far]),
        Err(ExportError::Page(usize::MAX))
    );
}
