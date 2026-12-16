//! Light CAD ink controls for task 2.2.

use planpaint_testkit::page::Pen;
use planpaint_testkit::{FixtureSpec, catalog, generate, pdf};
use std::fmt::Write as _;

const GREY: &str = "apartment-grey-hairlines";
const COLOURED: &str = "apartment-coloured-pens";
const DPIS: [u32; 2] = [72, 150];
const BLACK: &str = "0 g 0 G 1 J 1 j\n";

fn fixture(name: &str) -> FixtureSpec {
    catalog()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("missing fixture {name}"))
}

/// The fixture writer emits one uncompressed ASCII content stream.
fn content(pdf: &[u8]) -> &str {
    let start = pdf
        .windows(b"stream\n".len())
        .position(|w| w == b"stream\n")
        .expect("content stream")
        + b"stream\n".len();
    let end = pdf[start..]
        .windows(b"\nendstream".len())
        .position(|w| w == b"\nendstream")
        .expect("end of content stream");
    std::str::from_utf8(&pdf[start..start + end]).unwrap()
}

#[test]
fn light_ink_preserves_apartment_truth() {
    let base_spec = fixture("apartment");
    let base = generate(&base_spec, &DPIS).unwrap();

    for name in [GREY, COLOURED] {
        let spec = fixture(name);
        let variant = generate(&spec, &DPIS).unwrap();

        assert_eq!(spec.scene.walls, base_spec.scene.walls, "{name}");
        assert_eq!(spec.scene.rooms, base_spec.scene.rooms, "{name}");
        assert_eq!(spec.scene.openings, base_spec.scene.openings, "{name}");
        assert_eq!(variant.label_maps, base.label_maps, "{name}");
        assert_ne!(variant.pdf, base.pdf, "{name}");

        // Fixture names, descriptions and output filenames intentionally differ.
        let actual = serde_json::to_value(&variant.truth).unwrap();
        let expected = serde_json::to_value(&base.truth).unwrap();
        for key in ["page", "labels", "rooms", "openings", "texts"] {
            assert_eq!(actual[key], expected[key], "{name}: {key}");
        }
    }
}

#[test]
fn every_wall_is_stroked_with_the_expected_pen() {
    let base = fixture("apartment");
    let base_pdf = pdf::write_pdf(&base.scene);
    let (prefix, original) = content(&base_pdf).split_once(BLACK).unwrap();

    let grey = ["0.55 0.55 0.55 RG"];
    let coloured = ["1 0.35 0.35 RG", "1 1 0 RG", "0 1 1 RG", "0.35 1 0.35 RG"];

    for (name, palette) in [(GREY, grey.as_slice()), (COLOURED, coloured.as_slice())] {
        let spec = fixture(name);
        let bytes = pdf::write_pdf(&spec.scene);
        let actual = content(&bytes);

        // Reuse the original paths verbatim and replace only wall painting.
        // The complete remaining stream must survive unchanged, including
        // hatch clipping, furniture, swings and labels.
        let mut expected = format!("{prefix}{BLACK}q\n");
        let mut remaining = original;
        for i in 0..base.scene.walls.len() {
            let (path, rest) = remaining.split_once("h\nf\n").expect("filled wall");
            let colour = palette[i % palette.len()];
            writeln!(expected, "{colour}\n0.1 w\n{path}h\nS").unwrap();
            remaining = rest;
        }
        expected.push_str("Q\n");
        expected.push_str(remaining);

        assert_eq!(actual, expected, "{name}");
        assert!(!actual.contains(" rg"), "{name}: unexpected RGB fill");
        assert_eq!(
            actual.matches("0.1 w\n").count(),
            base.scene.walls.len(),
            "{name}"
        );
    }
}

#[test]
fn original_fixtures_keep_black_fills_and_original_widths() {
    let mut checked = 0;
    for spec in catalog() {
        if matches!(spec.name, GREY | COLOURED) {
            continue;
        }
        let name = spec.name;
        assert!(spec.scene.page.wall_pens.is_empty(), "{name}");
        assert!(spec.scene.page.line_pen.is_none(), "{name}");

        let bytes = pdf::write_pdf(&spec.scene);
        let stream = content(&bytes);
        assert!(stream.contains(BLACK), "{name}");
        assert!(!stream.contains(" RG"), "{name}");
        assert!(!stream.contains(" rg"), "{name}");
        assert_eq!(
            stream.matches("h\nf\n").count(),
            spec.scene.walls.len(),
            "{name}"
        );
        assert!(stream.contains("0.35 w\n"), "{name}");
        if !spec.scene.hatches.is_empty() {
            assert!(stream.contains("W n\n0.3 w\n"), "{name}");
        }
        if !spec.scene.furniture.is_empty() {
            assert!(stream.contains("0.6 w\n"), "{name}");
        }
        checked += 1;
    }
    assert!(checked >= 11);
}

#[test]
fn line_pen_changes_non_wall_strokes_only() {
    let mut spec = fixture("apartment");
    let base = generate(&spec, &[72]).unwrap();

    spec.scene.page.line_pen = Some(Pen::new([0.2, 0.6, 0.8], 0.25));
    let variant = generate(&spec, &[72]).unwrap();
    let stream = content(&variant.pdf);

    assert_eq!(variant.label_maps, base.label_maps);
    assert_eq!(stream.matches("h\nf\n").count(), spec.scene.walls.len());
    assert_eq!(stream.matches("0.2 0.6 0.8 RG\n0.25 w\n").count(), 3);
    assert!(!stream.contains(" rg"));
    for width in ["0.3 w\n", "0.6 w\n", "0.35 w\n"] {
        assert!(!stream.contains(width));
    }
}

#[test]
fn invalid_pens_are_rejected_before_generation() {
    for pen in [
        Pen::new([-0.1, 0.5, 0.5], 0.1),
        Pen::new([1.1, 0.5, 0.5], 0.1),
        Pen::new([f64::NAN, 0.5, 0.5], 0.1),
        Pen::new([0.5; 3], 0.0),
        Pen::new([0.5; 3], -0.1),
        Pen::new([0.5; 3], 0.00001),
        Pen::new([0.5; 3], f64::INFINITY),
        Pen::new([0.5; 3], f64::NAN),
    ] {
        let mut spec = fixture("apartment");
        spec.scene.page.wall_pens = vec![pen];
        assert!(generate(&spec, &[]).is_err(), "{pen:?}");

        spec.scene.page.wall_pens.clear();
        spec.scene.page.line_pen = Some(pen);
        assert!(generate(&spec, &[]).is_err(), "{pen:?}");
    }
}
