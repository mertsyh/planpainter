//! PNG export: decoded pixels equal the input, DPI is recorded, names are confined.

use planpaint_raster::{Gray8, Rgb8};
use planpaint_store_fs::{Error, ExportImage, create, export_png};
use std::fs;

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "planpaint-export-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&d);
    d
}

fn decode(path: &std::path::Path) -> (png::OutputInfo, Vec<u8>, Option<png::PixelDimensions>) {
    let dec = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()));
    let mut reader = dec.read_info().unwrap();
    let dims = reader.info().pixel_dims;
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    (info, buf, dims)
}

#[test]
fn gray_and_rgb_round_trip_with_dpi() {
    let dir = scratch("rt");
    create(&dir, "x", b"%PDF-1.7\n%%EOF\n", "a.pdf").unwrap();

    let data: Vec<u8> = (0..7 * 5).map(|i| (i * 7) as u8).collect();
    let gray = Gray8::new(7, 5, data.clone()).unwrap();
    let p = export_png(&dir, "page-0001", ExportImage::Gray(&gray), 150.0).unwrap();
    assert_eq!(p, dir.join("exports").join("page-0001.png"));
    let (info, px, dims) = decode(&p);
    assert_eq!(
        (info.width, info.height, info.color_type),
        (7, 5, png::ColorType::Grayscale)
    );
    assert_eq!(px, data);
    let dims = dims.unwrap();
    assert_eq!((dims.xppu, dims.unit), (5906, png::Unit::Meter)); // 150 / 0.0254

    let rgb = Rgb8::new(
        3,
        2,
        (0..6).map(|i| [i as u8, 100, 255 - i as u8]).collect(),
    )
    .unwrap();
    let p = export_png(&dir, "colour", ExportImage::Rgb(&rgb), 72.0).unwrap();
    let (info, px, _) = decode(&p);
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(px, rgb.as_bytes());

    // Re-export replaces atomically; no temp file is left behind.
    export_png(&dir, "colour", ExportImage::Rgb(&rgb), 72.0).unwrap();
    let names: Vec<_> = fs::read_dir(dir.join("exports"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rejects_bad_names_dpi_and_non_projects() {
    let dir = scratch("bad");
    create(&dir, "x", b"%PDF-1.7\n%%EOF\n", "a.pdf").unwrap();
    let g = Gray8::filled(2, 2, 255).unwrap();
    for stem in ["../escape", "a/b", ".x", ""] {
        assert!(
            matches!(
                export_png(&dir, stem, ExportImage::Gray(&g), 72.0),
                Err(Error::InvalidExport(_))
            ),
            "{stem}"
        );
    }
    for dpi in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            export_png(&dir, "ok", ExportImage::Gray(&g), dpi),
            Err(Error::InvalidExport(_))
        ));
    }
    let not_project = scratch("np");
    fs::create_dir_all(&not_project).unwrap();
    assert!(matches!(
        export_png(&not_project, "ok", ExportImage::Gray(&g), 72.0),
        Err(Error::NotAProject(_))
    ));
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&not_project).unwrap();
}

/// Codex 3C review: a linked `exports/` must not redirect a write, for
/// example over the managed source PDF.
#[test]
fn linked_exports_are_refused() {
    let dir = scratch("link");
    create(&dir, "x", b"%PDF-1.7\n%%EOF\n", "a.pdf").unwrap();
    let source = dir.join("source");
    let before: Vec<_> = fs::read_dir(&source)
        .unwrap()
        .map(|e| fs::read(e.unwrap().path()).unwrap())
        .collect();
    let exports = dir.join("exports");
    fs::remove_dir(&exports).unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&exports)
        .arg(&source)
        .output()
        .unwrap();
    assert!(status.status.success(), "{status:?}");
    for stem in ["original", "a"] {
        let e = planpaint_store_fs::export_bytes(&dir, stem, "pdf", b"%PDF-x").unwrap_err();
        assert!(matches!(e, Error::InvalidExport(_)), "{e}");
    }
    let after: Vec<_> = fs::read_dir(&source)
        .unwrap()
        .map(|e| fs::read(e.unwrap().path()).unwrap())
        .collect();
    assert_eq!(before, after, "the source is untouched");
    fs::remove_dir(&exports).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
