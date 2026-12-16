//! Integration tests for the synthetic fixture generator.

use planpaint_testkit::raster::{LABEL_FIRST_ROOM, LABEL_IGNORE, LABEL_WALL};
use planpaint_testkit::{GeneratedFixture, catalog, generate};

const DPIS: [u32; 2] = [72, 150];

fn all() -> Vec<GeneratedFixture> {
    catalog()
        .iter()
        .map(|s| generate(s, &DPIS).expect("fixture generates"))
        .collect()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

/// Check header, trailer, cross-reference offsets, and the content stream length.
fn check_pdf_structure(name: &str, pdf: &[u8]) {
    assert!(pdf.starts_with(b"%PDF-1.7\n"), "{name}: header");
    assert!(pdf.ends_with(b"%%EOF\n"), "{name}: trailer");

    let sx = rfind(pdf, b"startxref\n").expect("startxref");
    let tail = std::str::from_utf8(&pdf[sx + 10..]).unwrap();
    let xref_at: usize = tail.lines().next().unwrap().parse().unwrap();
    assert!(
        pdf[xref_at..].starts_with(b"xref\n"),
        "{name}: startxref points at xref"
    );

    let xref = std::str::from_utf8(&pdf[xref_at..sx]).unwrap();
    let mut lines = xref.lines().skip(1);
    let count: usize = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let entries: Vec<&str> = lines.take(count).collect();
    assert_eq!(entries.len(), count);
    assert_eq!(entries[0], "0000000000 65535 f ");
    for (n, entry) in entries.iter().enumerate().skip(1) {
        let off: usize = entry[..10].parse().unwrap();
        let expect = format!("{n} 0 obj\n");
        assert!(
            pdf[off..].starts_with(expect.as_bytes()),
            "{name}: object {n} offset"
        );
    }
    assert!(
        xref.contains(&format!("/Size {count} /Root 1 0 R")),
        "{name}: trailer size"
    );

    let len_at = find(pdf, b"/Length ").expect("stream length");
    let rest = std::str::from_utf8(&pdf[len_at + 8..len_at + 30]).unwrap();
    let len: usize = rest.split(' ').next().unwrap().parse().unwrap();
    let start = find(pdf, b"stream\n").unwrap() + 7;
    assert_eq!(
        &pdf[start + len..start + len + 10],
        b"\nendstream",
        "{name}: /Length"
    );
}

#[test]
fn every_fixture_has_valid_pdf_structure() {
    for f in all() {
        check_pdf_structure(&f.name, &f.pdf);
    }
}

#[test]
fn generation_is_deterministic() {
    for spec in catalog() {
        let a = generate(&spec, &DPIS).unwrap();
        let b = generate(&spec, &DPIS).unwrap();
        assert_eq!(a.pdf, b.pdf, "{}: pdf bytes", spec.name);
        for (ma, mb) in a.label_maps.iter().zip(&b.label_maps) {
            assert_eq!(
                ma.to_png16().unwrap(),
                mb.to_png16().unwrap(),
                "{}: png",
                spec.name
            );
        }
        let ja = serde_json::to_string(&a.truth).unwrap();
        let jb = serde_json::to_string(&b.truth).unwrap();
        assert_eq!(ja, jb, "{}: truth", spec.name);
    }
}

#[test]
fn rooms_are_exact_and_do_not_overlap_walls_or_openings() {
    // All fixture geometry lies on whole points, so at 72 dpi each room's pixel count
    // equals its area exactly. Any overlap with a wall or opening would reduce it.
    for f in all() {
        let map = f.label_maps.iter().find(|m| m.dpi == 72).unwrap();
        for room in &f.truth.rooms {
            assert_eq!(
                map.count(room.label) as f64,
                room.area_pt2,
                "{}: room {}",
                f.name,
                room.name
            );
        }
        assert!(map.count(LABEL_WALL) > 0, "{}: walls present", f.name);
        assert_eq!(
            map.count(LABEL_IGNORE) > 0,
            !f.truth.openings.is_empty(),
            "{}: openings labelled ignore",
            f.name
        );
    }
}

#[test]
fn page_variants_share_identical_ground_truth() {
    let fixtures = all();
    let base = fixtures.iter().find(|f| f.name == "apartment").unwrap();
    let variants: Vec<_> = fixtures
        .iter()
        .filter(|f| f.name.starts_with("apartment-"))
        .collect();
    assert!(variants.len() >= 9);
    for v in variants {
        assert_eq!(v.label_maps, base.label_maps, "{}: label maps", v.name);
        assert_ne!(v.pdf, base.pdf, "{}: PDF must differ from the base", v.name);
    }
}

#[test]
fn room_name_labels_sit_inside_their_rooms() {
    for f in all() {
        let map = f.label_maps.iter().find(|m| m.dpi == 150).unwrap();
        let scale = f64::from(map.dpi) / 72.0;
        for room in &f.truth.rooms {
            let Some(t) = f.truth.texts.iter().find(|t| t.text == room.name) else {
                continue;
            };
            let x = (t.baseline_start.x * scale) as u32;
            let y = (t.baseline_start.y * scale) as u32;
            assert_eq!(map.get(x, y), room.label, "{}: label {}", f.name, room.name);
        }
    }
}

#[test]
fn page_variants_are_written_as_declared() {
    let text = |f: &GeneratedFixture| String::from_utf8_lossy(&f.pdf).into_owned();
    for f in all() {
        let pdf = text(&f);
        let p = &f.truth.page;
        assert!(
            pdf.contains(&format!("/Rotate {}", p.rotation_degrees)),
            "{}",
            f.name
        );
        assert_eq!(pdf.contains("/UserUnit"), p.user_unit != 1.0, "{}", f.name);
        assert_eq!(
            pdf.contains("/OCProperties"),
            p.furniture_layer.is_some(),
            "{}",
            f.name
        );
        assert_eq!(
            p.crop_box != p.media_box,
            p.outside_crop_marker,
            "{}",
            f.name
        );
        match p.furniture_layer {
            Some("hidden") => assert!(pdf.contains("/OFF [6 0 R]"), "{}", f.name),
            Some("visible") => assert!(pdf.contains("/ON [6 0 R]"), "{}", f.name),
            _ => {}
        }
    }
}

#[test]
fn truth_lists_every_room_label_once() {
    for f in all() {
        let rooms: Vec<u16> = f.truth.rooms.iter().map(|r| r.label).collect();
        let expected: Vec<u16> = (0..rooms.len() as u16)
            .map(|n| LABEL_FIRST_ROOM + n)
            .collect();
        assert_eq!(rooms, expected, "{}", f.name);
        let json = serde_json::to_value(&f.truth).unwrap();
        assert_eq!(json["format"], "planpaint-fixture-truth");
        assert_eq!(json["coordinate_space"], "page_pt");
    }
}

#[test]
fn fixtures_write_to_disk() {
    let dir = std::env::temp_dir().join(format!("planpaint-testkit-{}", std::process::id()));
    let spec = &catalog()[0];
    let f = generate(spec, &[72]).unwrap();
    let written = planpaint_testkit::write_fixture(&dir, &f).unwrap();
    assert_eq!(written.len(), 4);
    for p in &written {
        assert!(std::fs::metadata(p).unwrap().len() > 0, "{}", p.display());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
