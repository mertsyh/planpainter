//! Read page attributes independently of PDFium.
//! MediaBox, CropBox and Rotate inherit. UserUnit is page-local.

use crate::{Error, PageError};
use lopdf::{Dictionary, Document, Object, ObjectId};
use planpaint_domain::{GeometryError, PageGeometry, Rotation, UserRect};

const MAX_DEPTH: usize = 64;

type GeoResult<T> = Result<T, GeometryError>;

fn malformed(message: &str) -> GeometryError {
    GeometryError::Pdf(message.to_owned())
}

fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> GeoResult<&'a Object> {
    doc.dereference(obj)
        .map(|(_, value)| value)
        .map_err(|_| malformed("invalid indirect reference"))
}

fn lookup<'a>(
    doc: &'a Document,
    page: &'a Dictionary,
    key: &[u8],
    inherit: bool,
) -> GeoResult<Option<&'a Object>> {
    let mut dict = page;

    for _ in 0..MAX_DEPTH {
        if let Ok(value) = dict.get(key) {
            return resolve(doc, value).map(Some);
        }

        if !inherit {
            return Ok(None);
        }

        let Ok(parent) = dict.get(b"Parent") else {
            return Ok(None);
        };

        dict = resolve(doc, parent)?
            .as_dict()
            .map_err(|_| malformed("invalid page-tree parent"))?;
    }

    Err(malformed("page-tree depth exceeded or reference cycle"))
}

fn number(doc: &Document, obj: &Object) -> GeoResult<f64> {
    resolve(doc, obj)?
        .as_float_f64()
        .map_err(|_| malformed("expected a number"))
}

fn rect(doc: &Document, obj: &Object) -> GeoResult<UserRect> {
    let values = obj
        .as_array()
        .map_err(|_| malformed("page box is not an array"))?;

    if values.len() != 4 {
        return Err(malformed("page box must contain four numbers"));
    }

    let mut corners = [0.0; 4];
    for (slot, value) in corners.iter_mut().zip(values) {
        *slot = number(doc, value)?;
    }

    UserRect::from_corners(corners)
}

fn rotation(obj: &Object) -> GeoResult<Rotation> {
    match obj {
        Object::Integer(degrees) => Rotation::from_degrees(*degrees),
        Object::Real(degrees) if degrees.is_finite() && degrees.fract() == 0.0 => {
            // Reduce before conversion to prevent saturating f64-to-i64 casts.
            Rotation::from_degrees((*degrees % 360.0) as i64)
        }
        _ => Err(malformed("/Rotate must be a finite integer")),
    }
}

fn page_geometry(doc: &Document, id: ObjectId) -> GeoResult<PageGeometry> {
    let page = doc
        .get_dictionary(id)
        .map_err(|_| malformed("invalid page dictionary"))?;

    let media = lookup(doc, page, b"MediaBox", true)?.ok_or(GeometryError::MissingMediaBox)?;

    let media = rect(doc, media)?;

    let crop = lookup(doc, page, b"CropBox", true)?
        .map(|value| rect(doc, value))
        .transpose()?;

    let rotate = lookup(doc, page, b"Rotate", true)?
        .map(rotation)
        .transpose()?
        .unwrap_or(Rotation::R0);

    let unit = lookup(doc, page, b"UserUnit", false)?
        .map(|value| number(doc, value))
        .transpose()?
        .unwrap_or(1.0);

    let geometry = PageGeometry::new(media, crop, rotate, unit)?;
    let (width, height) = geometry.page_size();

    if ![width, height].iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(malformed("unrepresentable displayed page size"));
    }

    let transform = geometry.user_to_page();
    let inverse = transform
        .inverse()
        .ok_or_else(|| malformed("non-invertible page transform"))?;

    if !transform.m.iter().chain(&inverse.m).all(|v| v.is_finite()) {
        return Err(malformed("non-finite page transform"));
    }

    Ok(geometry)
}

/// Document parsing failures are outer errors.
/// Invalid page geometry retains its original position in the result.
pub fn read_geometries(bytes: &[u8]) -> crate::Result<Vec<Result<PageGeometry, PageError>>> {
    let doc = Document::load_mem(bytes).map_err(|_| Error::InvalidPdf)?;

    // Avoid reserving from the PDF's untrusted page-tree Count values.
    let mut pages = Vec::new();

    for (page, id) in doc.page_iter().enumerate() {
        pages.push(page_geometry(&doc, id).map_err(|reason| PageError { page, reason }));
    }

    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;
    use planpaint_testkit::{catalog, pdf};

    fn array(values: [f64; 4]) -> Object {
        Object::Array(values.into_iter().map(Object::Real).collect())
    }

    fn document() -> (Document, ObjectId, ObjectId) {
        let mut doc = Document::with_version("1.7");
        let parent = doc.new_object_id();

        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => parent,
        });

        doc.objects.insert(
            parent,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Count" => 1_i64,
                "Kids" => vec![Object::Reference(page)],
                "MediaBox" => array([100.0, 80.0, 0.0, 0.0]),
                "CropBox" => array([-10.0, 10.0, 90.0, 100.0]),
                "Rotate" => -90_i64,
                "UserUnit" => 8_i64,
            }),
        );

        let root = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => parent,
        });
        doc.trailer.set("Root", root);

        (doc, page, parent)
    }

    fn encode(mut doc: Document) -> Vec<u8> {
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn recovers_fixture_geometry() {
        for fixture in catalog() {
            let setup = &fixture.scene.page;
            let pages = read_geometries(&pdf::write_pdf(&fixture.scene)).unwrap();
            assert_eq!(pages.len(), 1);

            let g = pages[0].as_ref().unwrap();
            let (w, h) = g.page_size();

            assert!((w - setup.width_pt).abs() < 1e-3, "{}", fixture.name);
            assert!((h - setup.height_pt).abs() < 1e-3, "{}", fixture.name);
            assert_eq!(g.user_unit, setup.user_unit);
            assert_eq!(
                u32::from(g.rotation.quarter_turns()) * 90,
                setup.rotation.degrees()
            );

            let expected = setup.crop_box();
            assert!((g.crop_box.left - expected.x0).abs() < 1e-3);
            assert!((g.crop_box.bottom - expected.y0).abs() < 1e-3);
        }
    }

    #[test]
    fn inherits_boxes_and_rotation_but_not_user_unit() {
        let (mut doc, page, _) = document();
        let g = page_geometry(&doc, page).unwrap();

        assert_eq!(g.rotation, Rotation::R270);
        assert_eq!(g.user_unit, 1.0);
        assert_eq!(g.page_size(), (70.0, 90.0));
        assert_eq!(
            g.crop_box,
            UserRect::from_corners([0.0, 10.0, 90.0, 80.0]).unwrap()
        );

        let unit = doc.add_object(Object::Real(2.0));
        let leaf = doc.get_dictionary_mut(page).unwrap();
        leaf.set("UserUnit", Object::Reference(unit));
        leaf.set("Rotate", 450_i64);

        let pages = read_geometries(&encode(doc)).unwrap();
        let g = pages[0].as_ref().unwrap();
        assert_eq!(g.rotation, Rotation::R90);
        assert_eq!(g.user_unit, 2.0);
        assert_eq!(g.page_size(), (140.0, 180.0));
    }

    #[test]
    fn invalid_attributes_are_explicit_errors() {
        for (key, value) in [
            ("Rotate", Object::Integer(45)),
            ("Rotate", Object::Real(90.5)),
            ("UserUnit", Object::Integer(0)),
            ("UserUnit", Object::Real(-1.0)),
            ("UserUnit", Object::Real(f64::NAN)),
            ("MediaBox", array([0.0, 0.0, 0.0, 100.0])),
            ("CropBox", array([200.0, 200.0, 300.0, 300.0])),
            ("CropBox", Object::Array(vec![])),
        ] {
            let (mut doc, page, _) = document();
            doc.get_dictionary_mut(page).unwrap().set(key, value);
            assert!(page_geometry(&doc, page).is_err(), "{key}");
        }
    }

    #[test]
    fn missing_media_and_parent_cycle_fail() {
        let (mut doc, page, parent) = document();
        doc.get_dictionary_mut(parent).unwrap().remove(b"MediaBox");

        assert_eq!(
            page_geometry(&doc, page),
            Err(GeometryError::MissingMediaBox)
        );

        doc.get_dictionary_mut(parent)
            .unwrap()
            .set("Parent", parent);

        assert!(page_geometry(&doc, page).is_err());
    }
}
