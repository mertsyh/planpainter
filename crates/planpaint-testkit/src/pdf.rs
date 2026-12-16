//! Minimal, deterministic PDF writer for synthetic fixtures.
//!
//! Output is a single-page PDF with an uncompressed content stream, so fixtures are
//! easy to inspect. No timestamps or IDs are written: identical scenes produce
//! identical bytes.

use crate::geometry::{PagePoint, Polygon};
use crate::page::{LayerVisibility, Pen};
use crate::scene::{DoorSwing, Hatch, Scene};
use std::fmt::Write as _;

/// Format a number for PDF output: at most 4 decimals, no trailing zeros, no `-0`.
pub(crate) fn num(v: f64) -> String {
    debug_assert!(v.is_finite());
    let r = (v * 10_000.0).round() / 10_000.0;
    if r == 0.0 {
        return "0".into();
    }
    let mut s = format!("{r:.4}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

fn pt(p: PagePoint) -> String {
    format!("{} {}", num(p.x), num(p.y))
}

fn polygon_path(out: &mut String, poly: &Polygon) {
    for (i, p) in poly.points.iter().enumerate() {
        let op = if i == 0 { "m" } else { "l" };
        let _ = writeln!(out, "{} {op}", pt(*p));
    }
    out.push_str("h\n");
}

/// Set the stroking colour and width. Leave the fill colour unchanged.
fn set_pen(out: &mut String, pen: Pen) {
    let [r, g, b] = pen.rgb;
    let _ = writeln!(
        out,
        "{} {} {} RG\n{} w",
        num(r),
        num(g),
        num(b),
        num(pen.width_pt)
    );
}

fn line_style(out: &mut String, pen: Option<Pen>, default_width: &str) {
    match pen {
        Some(pen) => set_pen(out, pen),
        None => out.push_str(default_width),
    }
}

fn walls(out: &mut String, scene: &Scene) {
    let pens = &scene.page.wall_pens;
    if pens.is_empty() {
        // Preserve the original PDF operators and bytes.
        for wall in &scene.walls {
            polygon_path(out, wall);
            out.push_str("f\n");
        }
        return;
    }

    // Keep wall colours and widths local to this drawing group.
    out.push_str("q\n");
    for (wall, &pen) in scene.walls.iter().zip(pens.iter().cycle()) {
        set_pen(out, pen);
        polygon_path(out, wall);
        out.push_str("S\n");
    }
    out.push_str("Q\n");
}

fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '(' | ')' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Door leaf (open position) and quarter-circle arc to the closed position.
fn door_swing(out: &mut String, s: &DoorSwing) {
    const K: f64 = 0.552_284_749_830_793_4; // 4/3 · tan(π/8)
    let t0 = s.open_angle_deg.to_radians();
    let t1 = t0 + std::f64::consts::FRAC_PI_2;
    let (c, r) = (s.hinge, s.radius);
    let at = |t: f64| PagePoint::new(c.x + r * t.cos(), c.y + r * t.sin());
    let p0 = at(t0);
    let p3 = at(t1);
    let p1 = PagePoint::new(p0.x - K * r * t0.sin(), p0.y + K * r * t0.cos());
    let p2 = PagePoint::new(p3.x + K * r * t1.sin(), p3.y - K * r * t1.cos());
    let _ = writeln!(out, "{} m\n{} {} {} c\nS", pt(p0), pt(p1), pt(p2), pt(p3));
    // Leaf: from the hinge to the open position.
    let _ = writeln!(out, "{} m\n{} l\nS", pt(c), pt(p0));
}

fn hatch(out: &mut String, h: &Hatch, pen: Option<Pen>) {
    let b = h.area.bounds();
    out.push_str("q\n");
    polygon_path(out, &h.area);
    out.push_str("W n\n");
    line_style(out, pen, "0.3 w\n");
    // Lines with x - y = k (45° on screen), spaced `spacing` apart perpendicular.
    let step = h.spacing * std::f64::consts::SQRT_2;
    let mut k = b.min_x - b.max_y;
    let end = b.max_x - b.min_y;
    while k <= end {
        let a = PagePoint::new(k + b.min_y, b.min_y);
        let z = PagePoint::new(k + b.max_y, b.max_y);
        let _ = writeln!(out, "{} m {} l", pt(a), pt(z));
        k += step;
    }
    out.push_str("S\nQ\n");
}

/// Build the page content stream. All drawing happens in canonical page space,
/// mapped to user space by a single `cm` at the start.
pub(crate) fn content_stream(scene: &Scene) -> String {
    let page = &scene.page;
    let mut c = String::new();

    // Marker in the MediaBox margin, outside the CropBox, drawn in user space.
    // A correct renderer must not show it.
    if page.crop_margin > 0.0 {
        let m = page.crop_margin * 0.5;
        let _ = writeln!(c, "0 g 0 0 {} {} re f", num(m), num(m));
    }

    let t = page.canonical_to_user();
    let _ = writeln!(
        c,
        "q\n{} {} {} {} {} {} cm",
        num(t.a),
        num(t.b),
        num(t.c),
        num(t.d),
        num(t.e),
        num(t.f)
    );

    if page.white_background {
        let _ = writeln!(
            c,
            "1 g 0 0 {} {} re f",
            num(page.width_pt),
            num(page.height_pt)
        );
    }
    c.push_str("0 g 0 G 1 J 1 j\n");

    walls(&mut c, scene);

    for h in &scene.hatches {
        hatch(&mut c, h, page.line_pen);
    }

    if !scene.furniture.is_empty() {
        let layered = page.furniture_layer.is_some();
        if layered {
            c.push_str("/OC /OC1 BDC\n");
        }
        line_style(&mut c, page.line_pen, "0.6 w\n");
        for f in &scene.furniture {
            polygon_path(&mut c, f);
            c.push_str("S\n");
        }
        if layered {
            c.push_str("EMC\n");
        }
    }

    line_style(&mut c, page.line_pen, "0.35 w\n");
    for opening in &scene.openings {
        if let Some(s) = &opening.swing {
            door_swing(&mut c, s);
        }
    }

    for t in &scene.texts {
        // Flip the text matrix so glyphs are upright in y-down canonical space.
        let _ = writeln!(
            c,
            "BT /F1 {} Tf 1 0 0 -1 {} Tm ({}) Tj ET",
            num(t.size),
            pt(t.at),
            escape_text(&t.text)
        );
    }

    c.push_str("Q\n");
    c
}

fn pdf_box(b: [f64; 4]) -> String {
    format!("[{} {} {} {}]", num(b[0]), num(b[1]), num(b[2]), num(b[3]))
}

/// Serialize a scene as a complete single-page PDF.
pub fn write_pdf(scene: &Scene) -> Vec<u8> {
    let page = &scene.page;
    let content = content_stream(scene);
    let ocg = page.furniture_layer.filter(|_| !scene.furniture.is_empty());

    let catalog = match ocg {
        Some(vis) => {
            let state = match vis {
                LayerVisibility::Visible => "/ON",
                LayerVisibility::Hidden => "/OFF",
            };
            format!(
                "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] \
                 /D << /Order [6 0 R] {state} [6 0 R] >> >> >>"
            )
        }
        None => "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
    };

    let mut page_dict = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox {} /CropBox {} /Rotate {}",
        pdf_box(page.media_box().to_array()),
        pdf_box(page.crop_box().to_array()),
        page.rotation.degrees()
    );
    if page.user_unit != 1.0 {
        let _ = write!(page_dict, " /UserUnit {}", num(page.user_unit));
    }
    page_dict.push_str(" /Resources << /Font << /F1 4 0 R >>");
    if ocg.is_some() {
        page_dict.push_str(" /Properties << /OC1 6 0 R >>");
    }
    page_dict.push_str(" >> /Contents 5 0 R >>");

    let mut objects: Vec<Vec<u8>> = vec![
        catalog.into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page_dict.into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        {
            let mut s = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            s.extend_from_slice(content.as_bytes());
            s.extend_from_slice(b"\nendstream");
            s
        },
    ];
    if ocg.is_some() {
        objects.push(b"<< /Type /OCG /Name (Furniture) >>".to_vec());
    }

    let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_at = out.len();
    let count = objects.len() + 1;
    let mut xref = format!("xref\n0 {count}\n0000000000 65535 f \n");
    for off in offsets {
        // Each xref entry is exactly 20 bytes: "nnnnnnnnnn ggggg n" + space + LF.
        let _ = writeln!(xref, "{off:010} 00000 n ");
    }
    let _ = write!(
        xref,
        "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n"
    );
    out.extend_from_slice(xref.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formatting_is_stable() {
        assert_eq!(num(0.0), "0");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(-0.00001), "0");
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.5), "1.5");
        assert_eq!(num(841.889_763_779_5), "841.8898");
        assert_eq!(num(-2.25), "-2.25");
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(escape_text(r"a(b)\c"), r"a\(b\)\\c");
    }
}
