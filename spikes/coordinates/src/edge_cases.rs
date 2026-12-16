//! Hand-built PDFs for page-geometry edge cases (Codex review F08), written with lopdf.
//! Each case lists the expected geometry per page; `None` means the page must be rejected.

use crate::geometry::{PageGeometry, Rotation, UserRect};
use lopdf::{Document, Object, ObjectId, dictionary};

pub struct EdgeCase {
    pub name: &'static str,
    pub pdf: Vec<u8>,
    pub expected: Vec<Option<PageGeometry>>,
}

fn arr(v: [f64; 4]) -> Object {
    Object::Array(v.iter().map(|&x| Object::Real(x)).collect())
}

fn r(v: [f64; 4]) -> UserRect {
    UserRect::from_corners(v).expect("valid test rectangle")
}

fn geo(media: [f64; 4], crop: Option<[f64; 4]>, rot: Rotation, uu: f64) -> Option<PageGeometry> {
    Some(PageGeometry::new(r(media), crop.map(r), rot, uu).expect("valid expected geometry"))
}

/// A document whose root page tree node gets `root_attrs`, with one intermediate
/// node holding `mid_attrs`, and pages with `page_attrs` each.
fn build(
    root_attrs: Vec<(&str, Object)>,
    mid_attrs: Vec<(&str, Object)>,
    pages: Vec<Vec<(&str, Object)>>,
) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let root_id: ObjectId = doc.new_object_id();
    let mid_id: ObjectId = doc.new_object_id();
    let mut kids = Vec::new();
    for attrs in &pages {
        let mut d = dictionary! { "Type" => "Page", "Parent" => mid_id };
        for (k, v) in attrs {
            d.set(*k, v.clone());
        }
        kids.push(Object::Reference(doc.add_object(d)));
    }
    let mut mid = dictionary! {
        "Type" => "Pages", "Parent" => root_id, "Count" => pages.len() as i64, "Kids" => kids
    };
    for (k, v) in mid_attrs {
        mid.set(k, v);
    }
    let mut root = dictionary! {
        "Type" => "Pages", "Count" => pages.len() as i64, "Kids" => vec![Object::Reference(mid_id)]
    };
    for (k, v) in root_attrs {
        root.set(k, v);
    }
    doc.objects.insert(mid_id, Object::Dictionary(mid));
    doc.objects.insert(root_id, Object::Dictionary(root));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => root_id });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("in-memory save");
    out
}

#[allow(clippy::vec_init_then_push)] // one case per block reads better
pub fn cases() -> Vec<EdgeCase> {
    use Rotation::*;
    const A4: [f64; 4] = [0.0, 0.0, 595.0, 842.0];
    let mut out = Vec::new();

    out.push(EdgeCase {
        name: "inherited-media-rotate",
        pdf: build(
            vec![("MediaBox", arr(A4)), ("Rotate", Object::Integer(90))],
            vec![],
            vec![vec![]],
        ),
        expected: vec![geo(A4, None, R90, 1.0)],
    });
    out.push(EdgeCase {
        name: "inherited-crop-from-middle-node",
        pdf: build(
            vec![("MediaBox", arr(A4))],
            vec![("CropBox", arr([20.0, 30.0, 500.0, 800.0]))],
            vec![vec![], vec![("CropBox", arr([0.0, 0.0, 300.0, 300.0]))]],
        ),
        expected: vec![
            geo(A4, Some([20.0, 30.0, 500.0, 800.0]), R0, 1.0),
            geo(A4, Some([0.0, 0.0, 300.0, 300.0]), R0, 1.0),
        ],
    });
    out.push(EdgeCase {
        name: "crop-exceeds-media",
        pdf: build(
            vec![],
            vec![],
            vec![vec![
                ("MediaBox", arr(A4)),
                ("CropBox", arr([-50.0, 100.0, 700.0, 900.0])),
            ]],
        ),
        expected: vec![geo(A4, Some([0.0, 100.0, 595.0, 842.0]), R0, 1.0)],
    });
    out.push(EdgeCase {
        name: "reversed-corners-offset-origin",
        pdf: build(
            vec![],
            vec![],
            vec![vec![
                ("MediaBox", arr([1000.0, 900.0, 100.0, 50.0])),
                ("CropBox", arr([900.0, 800.0, 200.0, 100.0])),
                ("Rotate", Object::Integer(270)),
            ]],
        ),
        expected: vec![geo(
            [100.0, 50.0, 1000.0, 900.0],
            Some([200.0, 100.0, 900.0, 800.0]),
            R270,
            1.0,
        )],
    });
    out.push(EdgeCase {
        name: "rotate-negative-and-over-360",
        pdf: build(
            vec![("MediaBox", arr(A4))],
            vec![],
            vec![
                vec![("Rotate", Object::Integer(-90))],
                vec![("Rotate", Object::Integer(450))],
                vec![("Rotate", Object::Integer(-540))],
            ],
        ),
        expected: vec![
            geo(A4, None, R270, 1.0),
            geo(A4, None, R90, 1.0),
            geo(A4, None, R180, 1.0),
        ],
    });
    // UserUnit: direct, indirect, on a parent (must NOT inherit), distinct per page.
    {
        let mut doc_bytes = build(
            vec![("MediaBox", arr(A4)), ("UserUnit", Object::Real(5.0))],
            vec![],
            vec![
                vec![("UserUnit", Object::Real(2.0))],
                vec![],
                vec![("UserUnit", Object::Integer(3))],
            ],
        );
        // Make the third page's UserUnit indirect.
        let mut doc = Document::load_mem(&doc_bytes).expect("reload");
        let unit = doc.add_object(Object::Real(3.0));
        let third = *doc.get_pages().get(&3).expect("page 3");
        doc.get_dictionary_mut(third)
            .expect("page dict")
            .set("UserUnit", Object::Reference(unit));
        doc_bytes.clear();
        doc.save_to(&mut doc_bytes).expect("save");
        out.push(EdgeCase {
            name: "userunit-direct-indirect-not-inherited",
            pdf: doc_bytes,
            expected: vec![
                geo(A4, None, R0, 2.0),
                geo(A4, None, R0, 1.0),
                geo(A4, None, R0, 3.0),
            ],
        });
    }
    out.push(EdgeCase {
        name: "invalid-pages",
        pdf: build(
            vec![("MediaBox", arr(A4))],
            vec![],
            vec![
                vec![("Rotate", Object::Integer(45))],
                vec![("UserUnit", Object::Real(0.0))],
                vec![("CropBox", arr([1000.0, 1000.0, 1100.0, 1100.0]))],
                vec![("MediaBox", arr([0.0, 0.0, 0.0, 100.0]))],
                vec![],
            ],
        ),
        expected: vec![None, None, None, None, geo(A4, None, R0, 1.0)],
    });
    out
}
