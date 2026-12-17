//! Task 3.5: texture import, normalization, limits and verification.
//! The JPEG fixtures in `tests/data/` were generated for this test (Pillow,
//! quality 95): 16 x 8 with two colour halves, and 8 x 8 grey.

use planpaint_store_fs::{
    Error, MAX_TEXTURE_PIXELS, create, decode_texture, import_texture, load_texture,
};
use std::fs;
use std::path::PathBuf;

const PDF: &[u8] = b"%PDF-1.7\n% not parsed\n%%EOF\n";

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("planpaint-texture-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn png(w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(color);
    enc.set_depth(depth);
    if color == png::ColorType::Indexed {
        enc.set_palette(vec![255, 0, 0, 0, 0, 255]);
    }
    let mut wr = enc.write_header().unwrap();
    wr.write_image_data(data).unwrap();
    wr.finish().unwrap();
    out
}

/// PNG chunk CRC (IEEE 802.3), to forge a valid header.
fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn data(name: &str) -> Vec<u8> {
    fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name),
    )
    .unwrap()
}

#[test]
fn every_png_layout_becomes_rgb() {
    use png::{BitDepth as D, ColorType as C};
    let grey = decode_texture(&png(4, 4, C::Grayscale, D::Eight, &[90; 16])).unwrap();
    assert_eq!(grey.data()[0], [90; 3]);
    // Transparent red over white is white; opaque stays red.
    let mut rgba = Vec::new();
    for i in 0..16 {
        rgba.extend_from_slice(&[255, 0, 0, if i == 0 { 0 } else { 255 }]);
    }
    let img = decode_texture(&png(4, 4, C::Rgba, D::Eight, &rgba)).unwrap();
    assert_eq!((img.data()[0], img.data()[1]), ([255; 3], [255, 0, 0]));
    // 16-bit is reduced to 8 bits.
    let deep: Vec<u8> = (0..16)
        .flat_map(|_| [0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC])
        .collect();
    let img = decode_texture(&png(4, 4, C::Rgb, D::Sixteen, &deep)).unwrap();
    assert_eq!(img.data()[0], [0x12, 0x56, 0x9A]);
    // Palette images are expanded (2 bits per pixel... here 8-bit indices).
    let idx: Vec<u8> = (0..16).map(|i| (i % 2) as u8).collect();
    let img = decode_texture(&png(4, 4, C::Indexed, D::Eight, &idx)).unwrap();
    assert_eq!((img.data()[0], img.data()[1]), ([255, 0, 0], [0, 0, 255]));
    let ga: Vec<u8> = (0..16).flat_map(|_| [0, 128]).collect();
    let img = decode_texture(&png(4, 4, C::GrayscaleAlpha, D::Eight, &ga)).unwrap();
    assert_eq!(img.data()[0], [127; 3]);
}

#[test]
fn jpegs_decode() {
    let img = decode_texture(&data("two-colours-16x8.jpg")).unwrap();
    assert_eq!((img.width(), img.height()), (16, 8));
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 12);
    assert!(
        near(img.data()[2 * 16 + 1], [200, 120, 40]),
        "{:?}",
        img.data()[17]
    );
    assert!(
        near(img.data()[2 * 16 + 14], [40, 120, 200]),
        "{:?}",
        img.data()[30]
    );
    let grey = decode_texture(&data("grey-8x8.jpg")).unwrap();
    assert!(near(grey.data()[0], [128; 3]));
}

#[test]
fn bad_inputs_are_refused() {
    use png::{BitDepth as D, ColorType as C};
    let cases = [
        b"GIF89a....".to_vec(),
        b"".to_vec(),
        png(3, 8, C::Grayscale, D::Eight, &[0; 24]),
        {
            let mut p = png(4, 4, C::Grayscale, D::Eight, &[0; 16]);
            p.truncate(p.len() - 20);
            p
        },
        {
            let mut j = data("two-colours-16x8.jpg");
            j.truncate(40);
            j
        },
    ];
    for (i, c) in cases.iter().enumerate() {
        assert!(
            matches!(decode_texture(c), Err(Error::InvalidTexture(_))),
            "case {i}"
        );
    }
    // Over the pixel limit, refused from the header (no 100 MB allocation):
    // a PNG header claiming 10 000 x 10 000 with a tiny body.
    let side = 10_000u32;
    assert!(u64::from(side) * u64::from(side) > MAX_TEXTURE_PIXELS);
    let mut big = png(4, 4, C::Grayscale, D::Eight, &[0; 16]);
    big[16..20].copy_from_slice(&side.to_be_bytes());
    big[20..24].copy_from_slice(&side.to_be_bytes());
    let crc = crc32(&big[12..29]);
    big[29..33].copy_from_slice(&crc.to_be_bytes());
    let e = decode_texture(&big).unwrap_err();
    assert!(
        e.to_string().contains("pixels"),
        "refused by the limit: {e}"
    );
}

#[test]
fn import_is_content_addressed_and_verified() {
    let dir = scratch("import");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let jpg = data("two-colours-16x8.jpg");
    let a = import_texture(&dir, &jpg).unwrap();
    assert_eq!((a.width, a.height), (16, 8));
    let path = dir
        .join("assets")
        .join(format!("{}.png", a.sha256.to_hex()));
    assert!(path.is_file());
    assert_eq!(
        import_texture(&dir, &jpg).unwrap(),
        a,
        "same image, same asset"
    );
    let back = load_texture(&dir, &a.sha256).unwrap();
    assert_eq!(back, decode_texture(&jpg).unwrap());
    // A damaged asset is detected on load and replaced on the next import.
    fs::write(&path, b"damaged").unwrap();
    assert!(matches!(
        load_texture(&dir, &a.sha256),
        Err(Error::InvalidTexture(_))
    ));
    import_texture(&dir, &jpg).unwrap();
    load_texture(&dir, &a.sha256).unwrap();
    // An asset name taken by a directory is refused, not followed.
    let jpg2 = data("grey-8x8.jpg");
    let grey = import_texture(&dir, &jpg2).unwrap();
    let grey_path = dir
        .join("assets")
        .join(format!("{}.png", grey.sha256.to_hex()));
    fs::remove_file(&grey_path).unwrap();
    fs::create_dir(&grey_path).unwrap();
    assert!(matches!(
        import_texture(&dir, &jpg2),
        Err(Error::InvalidTexture(_))
    ));
    fs::remove_dir(&grey_path).unwrap();
    // A linked assets directory is refused (junctions need no privilege).
    let outside = scratch("outside");
    fs::create_dir_all(&outside).unwrap();
    let assets = dir.join("assets");
    fs::rename(&assets, dir.join("assets-real")).unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&assets)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(status.status.success(), "{status:?}");
    assert!(matches!(
        import_texture(&dir, &jpg2),
        Err(Error::InvalidTexture(_))
    ));
    assert_eq!(
        fs::read_dir(&outside).unwrap().count(),
        0,
        "nothing written outside"
    );
    fs::remove_dir(&assets).unwrap();
    fs::remove_dir_all(&outside).unwrap();
    // Not a project.
    let other = scratch("nowhere");
    fs::create_dir_all(&other).unwrap();
    assert!(matches!(
        import_texture(&other, &jpg),
        Err(Error::NotAProject(_))
    ));
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&other).unwrap();
}
