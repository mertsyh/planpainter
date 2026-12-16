use super::*;
use planpaint_domain::RasterGrid;

#[test]
fn constructor_checks_dimensions_and_length() {
    assert_eq!(Gray8::new(0, 2, vec![]), Err(RasterError::EmptyDimensions));
    assert_eq!(Gray8::filled(2, 0, 255), Err(RasterError::EmptyDimensions));

    for actual in [5, 7] {
        assert_eq!(
            Gray8::new(3, 2, vec![0; actual]),
            Err(RasterError::LengthMismatch {
                expected: 6,
                actual,
            })
        );
    }

    assert!(Rgb8::new(2, 1, vec![[0; 3]]).is_err());
    assert!(Mask::new(2, 1, vec![0]).is_err());
    assert!(LabelMap::new(2, 1, vec![0, 1, 2]).is_err());
}

#[test]
fn pixel_and_row_bounds() {
    let mut image = Gray8::new(3, 2, vec![10, 20, 30, 40, 50, 60]).unwrap();

    assert_eq!(image.width(), 3);
    assert_eq!(image.height(), 2);
    assert_eq!(image.get(0, 0), Some(10));
    assert_eq!(image.get(2, 1), Some(60));
    assert_eq!(image.row(0).unwrap(), &[10, 20, 30]);
    assert_eq!(image.row(1).unwrap(), &[40, 50, 60]);
    assert_eq!(image.rows().len(), 2);

    for (x, y) in [(3, 0), (0, 2), (u32::MAX, 0), (0, u32::MAX)] {
        assert_eq!(image.get(x, y), None);
        assert_eq!(image.set(x, y, 255), Err(RasterError::OutOfBounds { x, y }));
    }

    assert!(image.row(2).is_none());
    assert!(image.row_mut(u32::MAX).is_none());
    assert_eq!(image.data(), &[10, 20, 30, 40, 50, 60]);

    image.set(2, 1, 255).unwrap();
    image.row_mut(0).unwrap()[1] = 0;
    assert_eq!(image.into_data(), vec![10, 0, 30, 40, 50, 255]);
}

#[test]
fn rgb_is_packed_in_channel_order() {
    let mut image = Rgb8::filled(2, 1, [1, 2, 3]).unwrap();
    image.set(1, 0, [4, 5, 6]).unwrap();

    assert_eq!(image.get(1, 0), Some([4, 5, 6]));
    assert_eq!(image.row(0).unwrap(), &[[1, 2, 3], [4, 5, 6]]);
    assert_eq!(image.as_bytes(), &[1, 2, 3, 4, 5, 6]);
    assert_eq!(image.get(2, 0), None);
}

#[test]
fn mask_rejects_non_binary_values() {
    assert_eq!(
        Mask::new(3, 1, vec![0, 2, 1]),
        Err(RasterError::InvalidMaskValue(2))
    );
    assert_eq!(
        Mask::filled(2, 2, 255),
        Err(RasterError::InvalidMaskValue(255))
    );

    let mut mask = Mask::filled(2, 1, 0).unwrap();
    mask.set(1, 0, 1).unwrap();

    assert_eq!(mask.set(1, 0, 7), Err(RasterError::InvalidMaskValue(7)));
    assert_eq!(mask.row(0).unwrap(), &[0, 1]);
}

#[test]
fn labels_preserve_full_u32_range() {
    let mut labels = LabelMap::filled(2, 1, 0).unwrap();
    labels.set(1, 0, u32::MAX).unwrap();

    assert_eq!(labels.get(0, 0), Some(0));
    assert_eq!(labels.get(1, 0), Some(u32::MAX));
    assert_eq!(labels.row(0).unwrap(), &[0, u32::MAX]);
}

#[test]
fn rejects_pixel_count_overflow_before_allocation() {
    // Exactly 2^32 pixels. Wrapping multiplication would produce zero.
    let (w, h) = (65_536, 65_536);

    assert_eq!(Gray8::new(w, h, vec![]), Err(RasterError::SizeOverflow));
    assert_eq!(Gray8::filled(w, h, 0), Err(RasterError::SizeOverflow));
    assert_eq!(Rgb8::filled(w, h, [0; 3]), Err(RasterError::SizeOverflow));
    assert_eq!(Mask::filled(w, h, 0), Err(RasterError::SizeOverflow));
    assert_eq!(LabelMap::filled(w, h, 0), Err(RasterError::SizeOverflow));

    assert_eq!(
        Gray8::new(u32::MAX, 2, vec![]),
        Err(RasterError::SizeOverflow)
    );
}

#[cfg(target_pointer_width = "32")]
#[test]
fn rejects_byte_extent_overflow_on_32_bit_hosts() {
    // Pixel count fits u32, but the label buffer exceeds isize::MAX.
    assert_eq!(
        LabelMap::new(32_768, 16_384, vec![]),
        Err(RasterError::SizeOverflow)
    );
}

#[test]
fn extraction_and_paste_use_exact_offsets() {
    let source = Gray8::new(4, 3, (0..12).collect()).unwrap();
    let win = Window {
        x0: 1,
        y0: 1,
        width: 2,
        height: 2,
    };

    let tile = Gray8::copy_window_from(&source, win).unwrap();
    assert_eq!((tile.width(), tile.height()), (2, 2));
    assert_eq!(tile.data(), &[5, 6, 9, 10]);

    let mut output = Gray8::filled(4, 3, 255).unwrap();
    output.paste_window(win, &tile).unwrap();

    assert_eq!(
        output.data(),
        &[255, 255, 255, 255, 255, 5, 6, 255, 255, 9, 10, 255]
    );
}

#[test]
fn invalid_windows_leave_destination_unchanged() {
    let mut image = Gray8::filled(4, 3, 255).unwrap();
    let original = image.clone();
    let tile = Gray8::filled(2, 2, 0).unwrap();

    let win = Window {
        x0: 1,
        y0: 1,
        width: 2,
        height: 2,
    };

    for bad in [
        Window { width: 0, ..win },
        Window { height: 0, ..win },
        Window { x0: 3, ..win },
        Window { y0: 2, ..win },
        Window {
            x0: u32::MAX,
            ..win
        },
        Window {
            y0: u32::MAX,
            ..win
        },
        Window {
            width: u32::MAX,
            ..win
        },
        Window {
            height: u32::MAX,
            ..win
        },
    ] {
        assert_eq!(
            image.copy_window_from(bad),
            Err(RasterError::InvalidWindow(bad))
        );
        assert_eq!(
            image.paste_window(bad, &tile),
            Err(RasterError::InvalidWindow(bad))
        );
        assert_eq!(image, original);
    }

    // Same pixel count, different shape.
    let wrong = Gray8::filled(4, 1, 0).unwrap();
    assert_eq!(
        image.paste_window(win, &wrong),
        Err(RasterError::TileSizeMismatch)
    );
    assert_eq!(image, original);
}

#[test]
fn stitching_tiles_reconstructs_original_for_all_formats() {
    let grid = RasterGrid {
        dpi: 144.0,
        width: 7,
        height: 5,
    };

    macro_rules! stitch {
        ($name:ident, $pixels:expr, $background:expr) => {{
            let source = $name::new(grid.width, grid.height, $pixels).unwrap();

            // Single pixels, partial edge tiles and a single full-page tile.
            for core in [1, 2, 3, 4, 7, 16] {
                let mut output = $name::filled(grid.width, grid.height, $background).unwrap();

                for win in Window::grid(&grid, core) {
                    let tile = source.copy_window_from(win).unwrap();

                    assert_eq!(tile.width(), win.width);
                    assert_eq!(tile.height(), win.height);

                    for y in 0..win.height {
                        for x in 0..win.width {
                            assert_eq!(tile.get(x, y), source.get(win.x0 + x, win.y0 + y));
                        }
                    }

                    output.paste_window(win, &tile).unwrap();
                }

                assert_eq!(output, source, "tile core {core}");
            }
        }};
    }

    stitch!(Gray8, (0u8..35).collect(), 255);
    stitch!(
        Rgb8,
        (0u8..35).map(|v| [v, 255 - v, v * 3]).collect(),
        [255; 3]
    );
    stitch!(Mask, (0u8..35).map(|v| v % 2).collect(), 0);
    stitch!(LabelMap, (0u32..35).map(|v| v * 100_000).collect(), 0);
}

#[test]
fn crop_mask_places_and_counts() {
    let m = Mask::new(3, 2, vec![1, 0, 1, 0, 1, 0]).unwrap();
    let c = CropMask::new(10, 20, m).unwrap();
    assert_eq!(c.bbox(), [10, 20, 13, 22]);
    assert_eq!(c.area(), 3);
    assert!(c.contains(10, 20) && c.contains(12, 20) && c.contains(11, 21));
    assert!(!c.contains(11, 20) && !c.contains(9, 20) && !c.contains(10, 22));
    let m = Mask::new(2, 1, vec![1, 1]).unwrap();
    assert_eq!(
        CropMask::new(u32::MAX - 1, 0, m),
        Err(RasterError::SizeOverflow)
    );
}

/// A ring of label 1 encloses label 2 and an ink pixel; a U shape (open on
/// one side) encloses nothing.
#[test]
fn exterior_finds_enclosed_pixels() {
    #[rustfmt::skip]
    let ring = vec![
        0, 0, 0, 0, 0, 0, 0,
        0, 1, 1, 1, 1, 1, 0,
        0, 1, 2, 0, 2, 1, 0,
        0, 1, 1, 1, 1, 1, 0,
        0, 0, 0, 0, 0, 0, 0,
    ];
    let labels = LabelMap::new(7, 5, ring).unwrap();
    let e = Exterior::of(&labels, 1, [1, 1, 6, 4]);
    assert!(e.encloses(2, 2) && e.encloses(3, 2) && e.encloses(4, 2));
    assert!(!e.encloses(0, 0) && !e.encloses(6, 4));
    assert!(e.encloses(1, 1), "the label itself");

    #[rustfmt::skip]
    let u = vec![
        0, 0, 0, 0, 0, 0, 0,
        0, 1, 2, 2, 2, 1, 0,
        0, 1, 2, 0, 2, 1, 0,
        0, 1, 1, 1, 1, 1, 0,
        0, 0, 0, 0, 0, 0, 0,
    ];
    let labels = LabelMap::new(7, 5, u).unwrap();
    let e = Exterior::of(&labels, 1, [1, 1, 6, 4]);
    assert!(!e.encloses(3, 2) && !e.encloses(2, 1), "open at the top");
    // Window clamped at the canvas edge.
    let e = Exterior::of(&labels, 1, [0, 0, 7, 5]);
    assert!(!e.encloses(3, 0));
}
