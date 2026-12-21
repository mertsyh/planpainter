//! Task G0.3: drawing tiles cut from one canvas match the whole render.
//! Needs PDFium; prints SKIP and passes without it.

use planpaint::{Engine, ErrorKind, Window};

#[test]
fn tiles_match_the_whole_page() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-tiles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "apartment-coloured-pens")
        .unwrap();
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = work.join("p");
    engine.create_project(&dir, &pdf, None).unwrap();
    assert_eq!(
        engine.page_source(&dir, 3).err().unwrap().page_out_of_range,
        Some((3, 1))
    );
    let src = engine.page_source(&dir, 0).unwrap();
    let dpi = 100.0;
    let (w, h) = src.canvas(dpi).unwrap();
    let whole = src
        .tile(
            dpi,
            Window {
                x0: 0,
                y0: 0,
                width: w,
                height: h,
            },
            false,
        )
        .unwrap();
    // Four tiles with an odd split; at most a few edge pixels may differ
    // (PDFium anti-aliasing at tile seams, spike 0.4).
    let (sx, sy) = (w / 2 + 7, h / 3 + 5);
    let mut differ = 0u64;
    for (x0, x1) in [(0, sx), (sx, w)] {
        for (y0, y1) in [(0, sy), (sy, h)] {
            let t = src
                .tile(
                    dpi,
                    Window {
                        x0,
                        y0,
                        width: x1 - x0,
                        height: y1 - y0,
                    },
                    false,
                )
                .unwrap();
            for y in 0..t.height() {
                for x in 0..t.width() {
                    if t.get(x, y) != whole.get(x0 + x, y0 + y) {
                        differ += 1;
                    }
                }
            }
        }
    }
    assert!(
        differ * 1000 < u64::from(w) * u64::from(h),
        "{differ} pixels differ"
    );
    // Neutral ink has no coloured pixels.
    let grey = src
        .tile(
            dpi,
            Window {
                x0: 0,
                y0: 0,
                width: w,
                height: h,
            },
            true,
        )
        .unwrap();
    assert!(grey.data().iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    assert!(
        whole.data().iter().any(|p| p[0] != p[2]),
        "the fixture has coloured pens"
    );
    // Windows off the canvas or too large are refused.
    let e = src
        .tile(
            dpi,
            Window {
                x0: w - 1,
                y0: 0,
                width: 2,
                height: 1,
            },
            false,
        )
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input);
    assert_eq!(
        src.tile(
            f64::NAN,
            Window {
                x0: 0,
                y0: 0,
                width: 1,
                height: 1
            },
            false
        )
        .unwrap_err()
        .kind,
        ErrorKind::Input
    );
    drop(src);
    std::fs::remove_dir_all(&work).unwrap();
}
