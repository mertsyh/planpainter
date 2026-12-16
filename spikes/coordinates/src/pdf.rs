//! Read page geometry from PDF bytes with lopdf (PDFium has no /UserUnit getter, 0.4 R2).
//!
//! Inheritance (ISO 32000-1 Table 30 and §7.7.3.4): MediaBox, CropBox and Rotate are
//! inherited from ancestor page-tree nodes; UserUnit is not inheritable.

use crate::geometry::{GeometryError, PageGeometry, Rotation, UserRect};
use lopdf::{Dictionary, Document, Object, ObjectId};

/// Upper bound on page-tree depth, against reference cycles in malformed files.
const MAX_DEPTH: usize = 64;

fn err(e: impl std::fmt::Display) -> GeometryError {
    GeometryError::Pdf(e.to_string())
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> Result<&'a Object, GeometryError> {
    doc.dereference(o).map(|(_, o)| o).map_err(err)
}

/// Look up `key` on the page dictionary, then on its ancestors if `inherit` is set.
fn lookup<'a>(
    doc: &'a Document,
    page: &'a Dictionary,
    key: &[u8],
    inherit: bool,
) -> Result<Option<&'a Object>, GeometryError> {
    let mut dict = page;
    for _ in 0..MAX_DEPTH {
        if let Ok(v) = dict.get(key) {
            return resolve(doc, v).map(Some);
        }
        if !inherit {
            return Ok(None);
        }
        let Ok(parent) = dict.get(b"Parent") else {
            return Ok(None);
        };
        dict = resolve(doc, parent)?.as_dict().map_err(err)?;
    }
    Err(GeometryError::Pdf(
        "page tree deeper than 64 levels (cycle?)".into(),
    ))
}

fn number(doc: &Document, o: &Object) -> Result<f64, GeometryError> {
    resolve(doc, o)?.as_float_f64().map_err(err)
}

fn rect(doc: &Document, o: &Object) -> Result<UserRect, GeometryError> {
    let a = o.as_array().map_err(err)?;
    if a.len() != 4 {
        return Err(GeometryError::Pdf(format!(
            "box has {} entries, expected 4",
            a.len()
        )));
    }
    let mut v = [0.0; 4];
    for (slot, item) in v.iter_mut().zip(a) {
        *slot = number(doc, item)?;
    }
    UserRect::from_corners(v)
}

fn page_geometry(doc: &Document, id: ObjectId) -> Result<PageGeometry, GeometryError> {
    let page = doc.get_dictionary(id).map_err(err)?;
    let media = lookup(doc, page, b"MediaBox", true)?.ok_or(GeometryError::MissingMediaBox)?;
    let media = rect(doc, media)?;
    let crop = lookup(doc, page, b"CropBox", true)?
        .map(|o| rect(doc, o))
        .transpose()?;
    let rotate = match lookup(doc, page, b"Rotate", true)? {
        Some(o) => {
            let d = o.as_float_f64().map_err(err)?;
            if d.fract() != 0.0 || d.abs() > 1e9 {
                return Err(GeometryError::Pdf(format!("/Rotate {d} is not an integer")));
            }
            Rotation::from_degrees(d as i64)?
        }
        None => Rotation::R0,
    };
    let user_unit = match lookup(doc, page, b"UserUnit", false)? {
        Some(o) => o.as_float_f64().map_err(err)?,
        None => 1.0,
    };
    PageGeometry::new(media, crop, rotate, user_unit)
}

/// Geometry of every page, in page order. A page with bad geometry yields an error
/// for that page only.
pub fn read_geometries(
    bytes: &[u8],
) -> Result<Vec<Result<PageGeometry, GeometryError>>, GeometryError> {
    let doc = Document::load_mem(bytes).map_err(err)?;
    Ok(doc
        .get_pages()
        .values()
        .map(|&id| page_geometry(&doc, id))
        .collect())
}
