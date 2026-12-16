//! Separate integration-test executable because Worker starts once per process.
//!
//! Spike 0.4 R4 establishes that arbitrary whole/tiled profiles may differ.
//! This equality control uses integer-aligned rectangular walls at 72 dpi,
//! without text or curves. It does not establish cross-profile equivalence.

use planpaint_application::{PageRenderer, RenderCache, RenderError, render_page};
use planpaint_domain::{Layout, RenderIdentity, RenderProfile, Sha256};
use planpaint_pdf_pdfium::{Gray8, PdfiumRenderer, Worker};
use planpaint_testkit::{fixtures, pdf};
use std::convert::Infallible;

struct NoCache;

impl RenderCache for NoCache {
    type Error = Infallible;

    fn get(&self, _: &RenderIdentity) -> Result<Option<Gray8>, Self::Error> {
        Ok(None)
    }

    fn put(&mut self, _: &RenderIdentity, _: &Gray8) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[test]
fn tiled_matches_whole_on_rectangular_walls_at_72_dpi() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }

    let mut scene = fixtures::basic_two_rooms();
    scene.texts.clear();

    let worker = Worker::start().unwrap();
    let doc = worker.open(pdf::write_pdf(&scene)).unwrap();
    let renderer = PdfiumRenderer::new(&worker, doc);

    assert_eq!(renderer.page_count().unwrap(), 1);
    assert_eq!(renderer.window_bytes_per_pixel(), 5);
    assert!(renderer.renderer_id().contains("chromium/8179"));

    let mut cache = NoCache;
    // This disabled cache neither stores nor looks up source identities.
    let source = Sha256([0; 32]);
    let whole = RenderProfile::new(72.0, Layout::Whole).unwrap();
    let tiled = RenderProfile::new(72.0, Layout::Tiled { core: 128 }).unwrap();
    let tile_budget = 128 * 128 * 5;

    let rejected = render_page(&renderer, &mut cache, source, 0, whole, tile_budget, || {
        false
    });
    assert!(matches!(rejected, Err(RenderError::BudgetExceeded { .. })));

    let reference = render_page(
        &renderer,
        &mut cache,
        source,
        0,
        whole,
        8 * 1024 * 1024,
        || false,
    )
    .unwrap();

    let actual = render_page(&renderer, &mut cache, source, 0, tiled, tile_budget, || {
        false
    })
    .unwrap();

    assert_eq!((reference.width(), reference.height()), (842, 595));
    assert_eq!((actual.width(), actual.height()), (842, 595));
    assert_eq!(reference.get(120, 105), Some(0));
    assert_eq!(reference.get(120, 117), Some(255));

    let differences = reference
        .data()
        .iter()
        .zip(actual.data())
        .filter(|(a, b)| a != b)
        .count();

    assert_eq!(
        differences, 0,
        "basic-two-rooms walls only, 72 dpi, core 128, halo 0"
    );

    worker.close(doc).unwrap();
    worker.shutdown().unwrap();
}
