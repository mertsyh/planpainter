use planpaint_application::{PageRenderer, RenderCache, RenderError, render_page};
use planpaint_domain::{
    Layout, PageGeometry, RenderIdentity, RenderProfile, Rotation, Sha256, UserRect, Window,
};
use planpaint_raster::{Gray8, RasterError};
use std::cell::RefCell;
use std::convert::Infallible;

const SOURCE: Sha256 = Sha256([7; 32]);

#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<Window>>,
}

impl PageRenderer for Fake {
    type Error = RasterError;

    fn renderer_id(&self) -> String {
        "fake/1".into()
    }

    fn page_count(&self) -> Result<usize, Self::Error> {
        Ok(1)
    }

    fn geometry(&self, _: usize) -> Result<PageGeometry, Self::Error> {
        let rect = UserRect::from_corners([0.0, 0.0, 13.0, 7.0]).unwrap();
        Ok(PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap())
    }

    fn render_window(&self, _: usize, dpi: f64, w: Window) -> Result<Gray8, Self::Error> {
        assert_eq!(dpi, 72.0);
        self.calls.borrow_mut().push(w);
        let mut image = Gray8::filled(w.width, w.height, 0)?;
        for y in 0..w.height {
            for x in 0..w.width {
                image.set(x, y, ((w.y0 + y) * 13 + w.x0 + x) as u8)?;
            }
        }
        Ok(image)
    }
}

#[derive(Default)]
struct MemoryCache {
    entry: Option<(Vec<u8>, Gray8)>,
    writes: usize,
}

impl RenderCache for MemoryCache {
    type Error = Infallible;

    fn get(&self, key: &RenderIdentity) -> Result<Option<Gray8>, Self::Error> {
        let bytes = key.canonical_bytes();
        Ok(self
            .entry
            .as_ref()
            .filter(|(k, _)| *k == bytes)
            .map(|(_, image)| image.clone()))
    }

    fn put(&mut self, key: &RenderIdentity, image: &Gray8) -> Result<(), Self::Error> {
        self.entry = Some((key.canonical_bytes(), image.clone()));
        self.writes += 1;
        Ok(())
    }
}

fn profile(layout: Layout) -> RenderProfile {
    RenderProfile::new(72.0, layout).unwrap()
}

#[test]
fn stitches_odd_canvas_and_clips_both_edges() {
    let renderer = Fake::default();
    let mut cache = MemoryCache::default();
    let p = profile(Layout::Tiled { core: 5 });

    let image = render_page(&renderer, &mut cache, SOURCE, 0, p, 25, || false).unwrap();

    let expected = Gray8::new(13, 7, (0u8..91).collect()).unwrap();
    assert_eq!(image, expected);

    let calls = renderer.calls.borrow();
    assert_eq!(calls.len(), 6);
    assert!(calls.iter().all(|w| w.width * w.height <= 25));
    assert_eq!(
        calls.last(),
        Some(&Window {
            x0: 10,
            y0: 5,
            width: 3,
            height: 2,
        })
    );
    assert_eq!(cache.writes, 1);
}

#[test]
fn cache_hit_avoids_rendering_and_layout_changes_miss() {
    let renderer = Fake::default();
    let mut cache = MemoryCache::default();
    let whole = profile(Layout::Whole);

    let first = render_page(&renderer, &mut cache, SOURCE, 0, whole, 91, || false).unwrap();
    assert_eq!(renderer.calls.borrow().len(), 1);

    let hit = render_page(&renderer, &mut cache, SOURCE, 0, whole, 0, || false).unwrap();
    assert_eq!(first, hit);
    assert_eq!(renderer.calls.borrow().len(), 1);
    assert_eq!(cache.writes, 1);

    let tiled = profile(Layout::Tiled { core: 5 });
    let image = render_page(&renderer, &mut cache, SOURCE, 0, tiled, 25, || false).unwrap();
    assert_eq!(image, first);
    assert_eq!(renderer.calls.borrow().len(), 7);
    assert_eq!(cache.writes, 2);

    let other = profile(Layout::Tiled { core: 4 });
    render_page(&renderer, &mut cache, SOURCE, 0, other, 16, || false).unwrap();
    assert_eq!(cache.writes, 3);

    render_page(&renderer, &mut cache, Sha256([8; 32]), 0, other, 16, || {
        false
    })
    .unwrap();
    assert_eq!(cache.writes, 4);
}

#[test]
fn rejects_oversized_windows_before_dispatch() {
    let renderer = Fake::default();
    let mut cache = MemoryCache::default();

    for (layout, required) in [(Layout::Whole, 91), (Layout::Tiled { core: 5 }, 25)] {
        let result = render_page(
            &renderer,
            &mut cache,
            SOURCE,
            0,
            profile(layout),
            required - 1,
            || false,
        );
        assert!(matches!(
            result,
            Err(RenderError::BudgetExceeded {
                required: n,
                budget,
                ..
            }) if n == required && budget == required - 1
        ));
    }

    assert!(renderer.calls.borrow().is_empty());
    assert_eq!(cache.writes, 0);
}

#[test]
fn cancellation_discards_in_flight_result_and_never_caches_partial_page() {
    let renderer = Fake::default();
    let mut cache = MemoryCache::default();
    let p = profile(Layout::Tiled { core: 5 });

    let result = render_page(&renderer, &mut cache, SOURCE, 0, p, 25, || {
        renderer.calls.borrow().len() >= 2
    });

    assert!(matches!(result, Err(RenderError::Cancelled)));
    assert_eq!(renderer.calls.borrow().len(), 2);
    assert_eq!(cache.writes, 0);
    assert!(cache.entry.is_none());

    let result = render_page(&renderer, &mut cache, SOURCE, 0, p, 25, || true);
    assert!(matches!(result, Err(RenderError::Cancelled)));
    assert_eq!(renderer.calls.borrow().len(), 2);
}

#[test]
fn rejects_invalid_page_before_rendering() {
    let renderer = Fake::default();
    let mut cache = MemoryCache::default();

    let result = render_page(
        &renderer,
        &mut cache,
        SOURCE,
        1,
        profile(Layout::Whole),
        91,
        || false,
    );
    assert!(matches!(
        result,
        Err(RenderError::PageOutOfRange { page: 1, count: 1 })
    ));
    assert!(renderer.calls.borrow().is_empty());
}
