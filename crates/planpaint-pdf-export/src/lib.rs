//! PDF overlay export (task 3.9, ADR 0002).
//!
//! Paint is written into a copy of the source PDF as an incremental update,
//! so the original bytes are an exact prefix of the output. On each painted
//! page the contents become `[q] + original streams + [Q] + paint stream`:
//! the isolation keeps whatever graphics state the original content leaves
//! behind away from the paint. The paint stream maps canonical page space to
//! PDF user space (`page_to_user`, ADR 0001) and draws, in order:
//!
//! - solid fills of an exact outline, with an ExtGState for the blend mode
//!   and constant alpha;
//! - texture images clipped by the same kind of outline.
//!
//! With `neutral_ink` the paint stream first covers the page with white in
//! the `/Saturation` blend mode, which makes the original content grey.
//!
//! Outlines are closed rings in canonical page points filled or clipped
//! with the even-odd rule. The caller decides what is painted; this crate
//! only writes it. Encrypted sources are refused; a signed source is
//! written and reported, since the signature stays valid only for the
//! signed revision.

use lopdf::{Dictionary, IncrementalDocument, Object, ObjectId, Stream, dictionary};
use std::fmt;
use std::fmt::Write as _;

/// How a paint combines with the page below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Blend {
    /// `/Multiply`: ink and paper texture show through.
    Multiply,
    /// `/Darken`: the darker of paint and page, so ink stays on top.
    Darken,
}

impl Blend {
    fn name(self) -> &'static str {
        match self {
            Self::Multiply => "Multiply",
            Self::Darken => "Darken",
        }
    }
}

/// Closed rings in canonical page points (y down), even-odd.
pub type Rings = Vec<Vec<[f64; 2]>>;

/// One thing drawn on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Fill {
        area: Rings,
        color: [u8; 3],
        /// In `[0, 1]`.
        opacity: f64,
        blend: Blend,
    },
    /// An 8-bit RGB image covering `rect` (`[x0, y0, x1, y1]` in page
    /// points, row 0 at `y0`), clipped by `area`.
    Image {
        area: Rings,
        rect: [f64; 4],
        width: u32,
        height: u32,
        rgb: Vec<u8>,
        opacity: f64,
        blend: Blend,
    },
}

/// The paint of one page (0-based index).
#[derive(Clone, Debug, PartialEq)]
pub struct PageOverlay {
    pub page: usize,
    /// Canonical page space → PDF user space, `[a, b, c, d, e, f]`.
    pub page_to_user: [f64; 6],
    /// Turn the original content grey before painting: a white page-wide
    /// fill with `/BM /Saturation` keeps each pixel's luminosity and drops
    /// its hue, so coloured CAD pens become greys (task 4.11) and paper
    /// stays white.
    pub neutral_ink: bool,
    pub items: Vec<Item>,
}

/// The rectangle the neutral-ink fill covers, in canonical page points:
/// far larger than any page, so the whole page is covered whatever its
/// boxes are.
const NEUTRAL_RECT: [f64; 4] = [-100_000.0, -100_000.0, 200_000.0, 200_000.0];

/// The written PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub bytes: Vec<u8>,
    /// The source carries a digital signature: it remains valid for the
    /// signed revision only.
    pub signed_source: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportError {
    /// The source could not be parsed.
    Parse(String),
    Encrypted,
    /// No such page, or a page appears twice in the request.
    Page(usize),
    /// A malformed item (non-finite numbers, wrong image size, ...).
    Invalid(String),
    /// The page structure could not be updated or written.
    Write(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(m) => write!(f, "cannot read the PDF: {m}"),
            Self::Encrypted => write!(f, "the PDF is encrypted; export needs an unencrypted copy"),
            Self::Page(p) => write!(f, "page {} is missing or listed twice", p + 1),
            Self::Invalid(m) => write!(f, "invalid paint: {m}"),
            Self::Write(m) => write!(f, "cannot write the PDF: {m}"),
        }
    }
}

impl std::error::Error for ExportError {}

pub type Result<T> = std::result::Result<T, ExportError>;

fn write_err(e: impl fmt::Display) -> ExportError {
    ExportError::Write(e.to_string())
}

/// A number for a content stream: at most six decimals, no exponent.
fn num(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// A transform coefficient: twelve decimals, because a large `/UserUnit`
/// makes the scale tiny (1/3000 at six decimals moves paint by pixels;
/// Codex 3C review).
fn coef(v: f64) -> String {
    let s = format!("{v:.12}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite())
}

fn check_rings(area: &Rings) -> Result<()> {
    for ring in area {
        if ring.len() < 3 || !ring.iter().all(|p| finite(p)) {
            return Err(ExportError::Invalid(
                "ring with fewer than 3 finite points".into(),
            ));
        }
    }
    Ok(())
}

fn check_opacity(o: f64) -> Result<()> {
    if (0.0..=1.0).contains(&o) {
        Ok(())
    } else {
        Err(ExportError::Invalid(format!("opacity {o}")))
    }
}

/// Appends the rings as a path (`m`/`l`/`h`).
fn path(out: &mut String, area: &Rings) {
    for ring in area {
        for (i, p) in ring.iter().enumerate() {
            let _ = writeln!(
                out,
                "{} {} {}",
                num(p[0]),
                num(p[1]),
                if i == 0 { "m" } else { "l" }
            );
        }
        out.push_str("h\n");
    }
}

/// Whether the document carries a signature (`/SigFlags` bit 1 or `/Perms`).
fn is_signed(doc: &lopdf::Document) -> bool {
    let Ok(catalog) = doc.catalog() else {
        return false;
    };
    if catalog.has(b"Perms") {
        return true;
    }
    let form = match catalog.get(b"AcroForm") {
        Ok(Object::Reference(id)) => doc.get_dictionary(*id).ok(),
        Ok(Object::Dictionary(d)) => Some(d),
        _ => None,
    };
    form.and_then(|f| f.get(b"SigFlags").ok())
        .and_then(|v| v.as_i64().ok())
        .is_some_and(|v| v & 1 != 0)
}

/// The page's content streams as references, resolving an indirect array.
fn contents(doc: &lopdf::Document, page: &Dictionary) -> Result<Vec<Object>> {
    match page.get(b"Contents") {
        Err(_) => Ok(Vec::new()),
        Ok(Object::Array(a)) => Ok(a.clone()),
        Ok(Object::Reference(id)) => match doc.get_object(*id) {
            Ok(Object::Array(a)) => Ok(a.clone()),
            Ok(Object::Stream(_)) => Ok(vec![Object::Reference(*id)]),
            other => Err(write_err(format!("unexpected /Contents {other:?}"))),
        },
        Ok(other) => Err(write_err(format!("unexpected /Contents {other:?}"))),
    }
}

/// A resource name not yet used in `category` of the page's resources.
fn free_name(
    inc: &mut IncrementalDocument,
    page: ObjectId,
    category: &[u8],
    stem: &str,
    taken: &mut Vec<String>,
) -> Result<String> {
    let resources = inc
        .get_or_create_resources(page)
        .and_then(|o| o.as_dict().cloned())
        .map_err(write_err)?;
    let existing: Vec<Vec<u8>> = match resources.get(category) {
        Ok(Object::Dictionary(d)) => d.iter().map(|(k, _)| k.clone()).collect(),
        Ok(Object::Reference(id)) => inc
            .new_document
            .get_dictionary(*id)
            .or_else(|_| inc.get_prev_documents().get_dictionary(*id))
            .map(|d| d.iter().map(|(k, _)| k.clone()).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    for n in 1u32.. {
        let name = format!("{stem}{n}");
        if !taken.contains(&name) && !existing.iter().any(|k| k == name.as_bytes()) {
            taken.push(name.clone());
            return Ok(name);
        }
    }
    unreachable!("u32 names exhausted")
}

/// Writes `overlays` into a copy of `source` (see the crate docs).
pub fn write_overlays(source: &[u8], overlays: &[PageOverlay]) -> Result<Written> {
    let prev = lopdf::Document::load_mem(source).map_err(|e| ExportError::Parse(e.to_string()))?;
    if prev.is_encrypted() || prev.trailer.has(b"Encrypt") {
        return Err(ExportError::Encrypted);
    }
    let signed_source = is_signed(&prev);
    let pages = prev.get_pages();
    let mut seen = Vec::new();
    for o in overlays {
        let number = u32::try_from(o.page).ok().and_then(|p| p.checked_add(1));
        if seen.contains(&o.page) || !number.is_some_and(|n| pages.contains_key(&n)) {
            return Err(ExportError::Page(o.page));
        }
        seen.push(o.page);
        if !finite(&o.page_to_user) {
            return Err(ExportError::Invalid("page transform".into()));
        }
        for item in &o.items {
            match item {
                Item::Fill { area, opacity, .. } => {
                    check_rings(area)?;
                    check_opacity(*opacity)?;
                }
                Item::Image {
                    area,
                    rect,
                    width,
                    height,
                    rgb,
                    opacity,
                    ..
                } => {
                    check_rings(area)?;
                    check_opacity(*opacity)?;
                    let expected = u64::from(*width)
                        .checked_mul(u64::from(*height))
                        .and_then(|n| n.checked_mul(3));
                    if *width == 0 || *height == 0 || expected != Some(rgb.len() as u64) {
                        return Err(ExportError::Invalid("image size".into()));
                    }
                    if !finite(rect) || rect[2] <= rect[0] || rect[3] <= rect[1] {
                        return Err(ExportError::Invalid("image rectangle".into()));
                    }
                }
            }
        }
    }

    let mut inc = IncrementalDocument::create_from(source.to_vec(), prev);
    let stream =
        |inc: &mut IncrementalDocument, dict: Dictionary, data: Vec<u8>| -> Result<ObjectId> {
            let mut st = Stream::new(dict, data);
            st.compress().map_err(write_err)?;
            Ok(inc.new_document.add_object(st))
        };
    for o in overlays {
        let page_id = pages[&(o.page as u32 + 1)]; // checked above
        inc.opt_clone_object_to_new_document(page_id)
            .map_err(write_err)?;
        let original = {
            let page = inc
                .new_document
                .get_object(page_id)
                .and_then(Object::as_dict)
                .map_err(write_err)?
                .clone();
            contents(inc.get_prev_documents(), &page)?
        };
        let mut taken = Vec::new();
        let mut states: Vec<((Blend, u64), String)> = Vec::new();
        let mut body = String::new();
        let _ = writeln!(
            body,
            "Q\nq\n{} cm",
            o.page_to_user
                .iter()
                .map(|&v| coef(v))
                .collect::<Vec<_>>()
                .join(" ")
        );
        if o.neutral_ink {
            let name = free_name(&mut inc, page_id, b"ExtGState", "PlanPaintGS", &mut taken)?;
            let id = inc.new_document.add_object(dictionary! {
                "Type" => "ExtGState",
                "BM" => "Saturation",
                "ca" => 1.0f32,
                "CA" => 1.0f32,
            });
            inc.add_graphics_state(page_id, name.as_bytes(), id)
                .map_err(write_err)?;
            let [x0, y0, x1, y1] = NEUTRAL_RECT;
            let _ = writeln!(
                body,
                "q /{name} gs 1 1 1 rg {} {} {} {} re f
Q",
                num(x0),
                num(y0),
                num(x1 - x0),
                num(y1 - y0)
            );
        }
        for item in &o.items {
            let (blend, opacity) = match item {
                Item::Fill { blend, opacity, .. } | Item::Image { blend, opacity, .. } => {
                    (*blend, *opacity)
                }
            };
            let key = (blend, opacity.to_bits());
            let gs = match states.iter().find(|(k, _)| *k == key) {
                Some((_, n)) => n.clone(),
                None => {
                    let name =
                        free_name(&mut inc, page_id, b"ExtGState", "PlanPaintGS", &mut taken)?;
                    let id = inc.new_document.add_object(dictionary! {
                        "Type" => "ExtGState",
                        "BM" => blend.name(),
                        "ca" => opacity as f32,
                        "CA" => opacity as f32,
                    });
                    inc.add_graphics_state(page_id, name.as_bytes(), id)
                        .map_err(write_err)?;
                    states.push((key, name.clone()));
                    name
                }
            };
            match item {
                Item::Fill { area, color, .. } => {
                    let _ = writeln!(
                        body,
                        "q /{gs} gs {} {} {} rg",
                        num(f64::from(color[0]) / 255.0),
                        num(f64::from(color[1]) / 255.0),
                        num(f64::from(color[2]) / 255.0)
                    );
                    path(&mut body, area);
                    body.push_str("f*\nQ\n");
                }
                Item::Image {
                    area,
                    rect,
                    width,
                    height,
                    rgb,
                    ..
                } => {
                    let name = free_name(&mut inc, page_id, b"XObject", "PlanPaintIm", &mut taken)?;
                    let id = stream(
                        &mut inc,
                        dictionary! {
                            "Type" => "XObject",
                            "Subtype" => "Image",
                            "Width" => i64::from(*width),
                            "Height" => i64::from(*height),
                            "ColorSpace" => "DeviceRGB",
                            "BitsPerComponent" => 8,
                            "Interpolate" => false,
                        },
                        rgb.clone(),
                    )?;
                    inc.add_xobject(page_id, name.as_bytes(), id)
                        .map_err(write_err)?;
                    let _ = writeln!(body, "q /{gs} gs");
                    path(&mut body, area);
                    // The unit square's top row (v = 1) lands at y0.
                    let _ = writeln!(
                        body,
                        "W* n\n{} 0 0 {} {} {} cm /{name} Do\nQ",
                        num(rect[2] - rect[0]),
                        num(-(rect[3] - rect[1])),
                        num(rect[0]),
                        num(rect[3])
                    );
                }
            }
        }
        body.push_str("Q\n");
        let open = stream(&mut inc, Dictionary::new(), b"q\n".to_vec())?;
        let paint = stream(&mut inc, Dictionary::new(), body.into_bytes())?;
        let mut list = vec![Object::Reference(open)];
        list.extend(original);
        list.push(Object::Reference(paint));
        let page = inc
            .new_document
            .get_object_mut(page_id)
            .and_then(Object::as_dict_mut)
            .map_err(write_err)?;
        page.set("Contents", Object::Array(list));
        // `add_graphics_state` and `add_xobject` ignore some failures:
        // confirm every name landed.
        let resources = inc
            .get_or_create_resources(page_id)
            .and_then(|o| o.as_dict().cloned())
            .map_err(write_err)?;
        for name in &taken {
            let found = [b"ExtGState".as_slice(), b"XObject"].iter().any(|cat| {
                let dict = match resources.get(cat) {
                    Ok(Object::Dictionary(d)) => Some(d.clone()),
                    Ok(Object::Reference(id)) => inc.new_document.get_dictionary(*id).ok().cloned(),
                    _ => None,
                };
                dict.is_some_and(|d| d.has(name.as_bytes()))
            });
            if !found {
                return Err(write_err(format!("resource {name} was not added")));
            }
        }
    }
    let mut bytes = Vec::new();
    inc.save_to(&mut bytes).map_err(write_err)?;
    if !bytes.starts_with(source) {
        return Err(write_err(
            "the original bytes are not a prefix of the output",
        ));
    }
    Ok(Written {
        bytes,
        signed_source,
    })
}

#[cfg(test)]
mod tests;
