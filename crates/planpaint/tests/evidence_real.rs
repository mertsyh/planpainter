//! Task 2.7: D-013 path-coordinate check on a real plan. Runs only when
//! `PLANPAINT_REAL_PDF` names a PDF (private plans are never committed) and
//! prints aggregate numbers only. Asserts that extracted outlines line up
//! with the render, with a shifted negative control.

use planpaint::{Engine, Layout, PageEvidence, RenderProfile, VectorPath};

fn ink_rate(
    ev: &PageEvidence,
    image: &planpaint::Gray8,
    scale: f64,
    dx: f64,
    dy: f64,
) -> (f64, u64) {
    let (w, h) = (i64::from(image.width()), i64::from(image.height()));
    let dark = |p: &&VectorPath| {
        p.fill
            .is_some_and(|c| c[3] == 255 && c[..3].iter().all(|&v| v < 128))
    };
    let (mut hit, mut total) = (0u64, 0u64);
    for p in ev
        .paths
        .iter()
        .filter(|p| !p.clipped && (p.stroke.is_some() || dark(p)))
    {
        for s in &p.subpaths {
            for seg in s.windows(2) {
                let n = (seg[0].distance(seg[1]) / 0.5).ceil().clamp(1.0, 10_000.0) as usize;
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let x = ((seg[0].x + t * (seg[1].x - seg[0].x) + dx) * scale).floor() as i64;
                    let y = ((seg[0].y + t * (seg[1].y - seg[0].y) + dy) * scale).floor() as i64;
                    if x < 1 || y < 1 || x + 1 >= w || y + 1 >= h {
                        continue;
                    }
                    total += 1;
                    let ink = (-1..=1).any(|oy| {
                        (-1..=1).any(|ox| {
                            image
                                .get((x + ox) as u32, (y + oy) as u32)
                                .is_some_and(|v| v < 250)
                        })
                    });
                    hit += u64::from(ink);
                }
            }
        }
    }
    (hit as f64 / total.max(1) as f64, total)
}

#[test]
fn real_plan_evidence_lines_up_with_the_render() {
    let Some(pdf) = std::env::var_os("PLANPAINT_REAL_PDF") else {
        eprintln!("SKIP: PLANPAINT_REAL_PDF is unset");
        return;
    };
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let engine = Engine::start(None).unwrap();
    let work = std::env::temp_dir().join(format!("planpaint-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    engine
        .create_project(&work, std::path::Path::new(&pdf), Some("real"))
        .unwrap();
    let ev = engine.evidence(&work, 0).unwrap();
    let count = |f: &dyn Fn(&VectorPath) -> bool| ev.paths.iter().filter(|p| f(p)).count();
    eprintln!(
        "paths {} (stroked {}, filled {}, clipped {}, curved {}), points {}, chars {}, words {}",
        ev.paths.len(),
        count(&|p| p.stroke.is_some()),
        count(&|p| p.fill.is_some()),
        count(&|p| p.clipped),
        count(&|p| p.curved),
        ev.point_count(),
        ev.chars.len(),
        ev.words().len()
    );
    let dpi = 150.0;
    let image = engine
        .render(
            &work,
            0,
            RenderProfile::new(dpi, Layout::Whole).unwrap(),
            planpaint::DEFAULT_BUDGET_BYTES,
        )
        .unwrap();
    let (aligned, n) = ink_rate(&ev, &image, dpi / 72.0, 0.0, 0.0);
    let (shifted, _) = ink_rate(&ev, &image, dpi / 72.0, 17.3, 23.9);
    eprintln!("ink on outlines {aligned:.4} over {n} samples; shifted {shifted:.4}");
    // Task 2.8 aggregates: region states and gap proposals.
    let grid = planpaint_domain::RasterGrid {
        dpi,
        width: image.width(),
        height: image.height(),
    };
    let seg = planpaint_vision::segment(
        &image,
        planpaint_vision::Profile::DEFAULT.params(dpi).unwrap(),
    )
    .unwrap();
    let words = ev.words();
    let a = planpaint_vision::confidence::assess(
        &seg.labels,
        &seg.regions,
        &grid,
        &words,
        &planpaint_vision::confidence::ConfidenceProfile::DEFAULT,
    )
    .unwrap();
    use planpaint_vision::confidence::RegionState as S;
    let count_state = |s| a.regions.iter().filter(|f| f.state == s).count();
    let worded = a
        .regions
        .iter()
        .filter(|f| !f.words.is_empty() && f.state != S::Fragment)
        .count();
    eprintln!(
        "regions {}: candidate {}, fragment {}, merged {}; non-fragment regions with words {}; proposals {} ({} open), placed words {}/{}",
        a.regions.len(),
        count_state(S::Candidate),
        count_state(S::Fragment),
        count_state(S::Merged),
        worded,
        a.proposals.len(),
        a.proposals.iter().filter(|p| p.open).count(),
        a.regions.iter().map(|f| f.words.len()).sum::<usize>(),
        words.len()
    );
    if let Some(dir) = std::env::var_os("PLANPAINT_PREVIEW_OUT") {
        let out = planpaint_vision::preview::overview(
            &image,
            &seg.labels,
            &seg.regions,
            &a,
            &grid,
            planpaint_vision::preview::OVERVIEW_MAX_SIDE,
        )
        .unwrap();
        let path = planpaint_store_fs::export_png(
            &work,
            "overview",
            planpaint_store_fs::ExportImage::Rgb(&out),
            dpi,
        )
        .unwrap();
        std::fs::copy(&path, std::path::Path::new(&dir).join("real-overview.png")).unwrap();
    }
    std::fs::remove_dir_all(&work).unwrap();
    assert!(n > 1000);
    assert!(aligned > 0.98, "aligned {aligned}");
    assert!(shifted < aligned - 0.3, "shifted {shifted}");
}
