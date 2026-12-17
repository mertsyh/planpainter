//! Exactly one PDFium owner per process.
//! Requests and replies carry owned data exclusively.

#[allow(unsafe_code)]
mod ffi;

use crate::{DocId, Error, Gray8, Inspection, PageError, Result, Rgb8, metadata};
use planpaint_domain::{PageEvidence, PageGeometry, RasterGrid, UserRect, Window};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};

const QUEUE_CAPACITY: usize = 8;
const EPSILON_PT: f64 = 1e-3;

static CLAIMED: AtomicBool = AtomicBool::new(false);

type Reply<T> = Sender<Result<T>>;
type CheckedPage = std::result::Result<Inspection, PageError>;

enum Request {
    Open(Vec<u8>, Reply<DocId>),
    PageCount(DocId, Reply<usize>),
    Inspect(DocId, usize, Reply<Inspection>),
    Render(DocId, usize, f64, Window, Reply<Gray8>),
    RenderRgb(DocId, usize, f64, Window, Reply<Rgb8>),
    Evidence(DocId, usize, Reply<PageEvidence>),
    Close(DocId, Reply<()>),
    Shutdown,
}

/// Share by reference or Arc. The final owner joins the native worker.
/// Retain the owner for the application's process lifetime.
pub struct Worker {
    tx: SyncSender<Request>,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts the worker with the DLL named by `PLANPAINT_PDFIUM_DLL`.
    pub fn start() -> Result<Self> {
        let path = std::env::var_os("PLANPAINT_PDFIUM_DLL")
            .map(PathBuf::from)
            .ok_or(Error::MissingDll)?;
        Self::start_with_path(path)
    }

    /// Starts the worker with an explicit absolute DLL path.
    pub fn start_with_path(path: PathBuf) -> Result<Self> {
        if !path.is_absolute() {
            return Err(Error::RelativeDllPath);
        }

        CLAIMED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Error::AlreadyStarted)?;

        let (tx, rx) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (ready_tx, ready_rx) = mpsc::channel();

        let join = thread::Builder::new()
            .name("planpaint-pdfium".into())
            .spawn(move || {
                let library = match ffi::Library::load(&path) {
                    Ok(library) => library,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };

                if ready_tx.send(Ok(())).is_ok() {
                    serve(&library, rx);
                }
                // All documents have dropped before the library.
            })
            .map_err(|_| {
                CLAIMED.store(false, Ordering::Release);
                Error::SpawnFailed
            })?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                join: Some(join),
            }),
            Ok(Err(error)) => {
                // Binding failed before FPDF_InitLibrary.
                let _ = join.join();
                CLAIMED.store(false, Ordering::Release);
                Err(error)
            }
            Err(_) => {
                // Initialization state is uncertain after a panic.
                // Do not allow another native owner.
                let _ = join.join();
                Err(Error::WorkerStopped)
            }
        }
    }

    fn call<T>(&self, request: impl FnOnce(Reply<T>) -> Request) -> Result<T> {
        let (tx, rx) = mpsc::channel();

        self.tx
            .send(request(tx))
            .map_err(|_| Error::WorkerStopped)?;

        rx.recv().map_err(|_| Error::WorkerStopped)?
    }

    pub fn open(&self, bytes: Vec<u8>) -> Result<DocId> {
        ffi::file_length(bytes.len())?;
        self.call(|reply| Request::Open(bytes, reply))
    }

    /// Includes pages whose geometry was rejected.
    pub fn page_count(&self, doc: DocId) -> Result<usize> {
        self.call(|reply| Request::PageCount(doc, reply))
    }

    /// Returns the independently cross-checked inspection captured at open.
    pub fn inspect(&self, doc: DocId, page: usize) -> Result<Inspection> {
        self.call(|reply| Request::Inspect(doc, page, reply))
    }

    pub fn render_window(
        &self,
        doc: DocId,
        page: usize,
        dpi: f64,
        window: Window,
    ) -> Result<Gray8> {
        self.call(|reply| Request::Render(doc, page, dpi, window, reply))
    }

    /// Like [`Worker::render_window`], in colour (8-bit sRGB-encoded RGB).
    pub fn render_window_rgb(
        &self,
        doc: DocId,
        page: usize,
        dpi: f64,
        window: Window,
    ) -> Result<Rgb8> {
        self.call(|reply| Request::RenderRgb(doc, page, dpi, window, reply))
    }

    /// Vector paths and text of one page, in canonical page space.
    pub fn evidence(&self, doc: DocId, page: usize) -> Result<PageEvidence> {
        self.call(|reply| Request::Evidence(doc, page, reply))
    }

    pub fn close(&self, doc: DocId) -> Result<()> {
        self.call(|reply| Request::Close(doc, reply))
    }

    fn stop(&mut self) -> Result<()> {
        if let Some(join) = self.join.take() {
            let _ = self.tx.send(Request::Shutdown);
            join.join().map_err(|_| Error::WorkerStopped)?;
        }
        Ok(())
    }

    /// Terminal operation. PDFium cannot be restarted in this process.
    pub fn shutdown(mut self) -> Result<()> {
        self.stop()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

struct OpenDocument<'a> {
    native: ffi::Document<'a>,
    pages: Vec<CheckedPage>,
}

impl<'a> OpenDocument<'a> {
    fn open(library: &'a ffi::Library, bytes: Vec<u8>) -> Result<Self> {
        // Admission limit before eager lopdf parsing. This does NOT bound
        // decompressed size (lopdf has no aggregate budget); parsing untrusted
        // PDFs in a memory-limited subprocess is an open ADR 0004 question.
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(Error::InputTooLarge);
        }
        let geometries = metadata::read_geometries(&bytes)?;
        let native = library.open(bytes)?;

        check_count(geometries.len(), native.page_count()?)?;

        let mut pages = Vec::with_capacity(geometries.len());

        for (page, geometry) in geometries.into_iter().enumerate() {
            match geometry {
                Err(error) => pages.push(Err(error)),
                Ok(geometry) => {
                    let inspection = native.inspect(page, geometry)?;
                    cross_check(page, &inspection)?;
                    pages.push(Ok(inspection));
                }
            }
        }

        Ok(Self { native, pages })
    }

    fn inspect(&self, page: usize) -> Result<Inspection> {
        self.pages
            .get(page)
            .ok_or(Error::PageOutOfRange(page))?
            .clone()
            .map_err(Error::InvalidPage)
    }

    fn evidence(&self, page: usize) -> Result<PageEvidence> {
        let geometry = self.inspect(page)?.geometry;
        self.native.evidence(page, &geometry)
    }

    fn render(&self, page: usize, dpi: f64, window: Window) -> Result<Gray8> {
        let geometry = self.inspect(page)?.geometry;
        let matrix = render_matrix(&geometry, dpi, window)?;
        self.native.render(page, window, matrix)
    }

    fn render_rgb(&self, page: usize, dpi: f64, window: Window) -> Result<Rgb8> {
        let geometry = self.inspect(page)?.geometry;
        let matrix = render_matrix(&geometry, dpi, window)?;
        self.native.render_rgb(page, window, matrix)
    }
}

fn serve(library: &ffi::Library, rx: Receiver<Request>) {
    let mut documents = HashMap::<DocId, OpenDocument<'_>>::new();
    let mut next_id = 0_u64;

    while let Ok(request) = rx.recv() {
        match request {
            Request::Open(bytes, reply) => {
                let result = (|| {
                    let next = next_id.checked_add(1).ok_or(Error::IdExhausted)?;
                    let doc = OpenDocument::open(library, bytes)?;
                    next_id = next;
                    let id = DocId(next);
                    documents.insert(id, doc);
                    Ok(id)
                })();

                // Do not leak an unreachable document if its caller vanished.
                if let Err(mpsc::SendError(Ok(id))) = reply.send(result) {
                    documents.remove(&id);
                }
            }
            Request::PageCount(id, reply) => {
                let result = documents
                    .get(&id)
                    .map(|doc| doc.pages.len())
                    .ok_or(Error::UnknownDocument(id));
                let _ = reply.send(result);
            }
            Request::Inspect(id, page, reply) => {
                let result = documents
                    .get(&id)
                    .ok_or(Error::UnknownDocument(id))
                    .and_then(|doc| doc.inspect(page));
                let _ = reply.send(result);
            }
            Request::Render(id, page, dpi, window, reply) => {
                let result = documents
                    .get(&id)
                    .ok_or(Error::UnknownDocument(id))
                    .and_then(|doc| doc.render(page, dpi, window));
                let _ = reply.send(result);
            }
            Request::RenderRgb(id, page, dpi, window, reply) => {
                let result = documents
                    .get(&id)
                    .ok_or(Error::UnknownDocument(id))
                    .and_then(|doc| doc.render_rgb(page, dpi, window));
                let _ = reply.send(result);
            }
            Request::Evidence(id, page, reply) => {
                let result = documents
                    .get(&id)
                    .ok_or(Error::UnknownDocument(id))
                    .and_then(|doc| doc.evidence(page));
                let _ = reply.send(result);
            }
            Request::Close(id, reply) => {
                let result = documents
                    .remove(&id)
                    .map(drop)
                    .ok_or(Error::UnknownDocument(id));
                let _ = reply.send(result);
            }
            Request::Shutdown => break,
        }
    }

    // Drop every native document on this thread before returning.
    drop(documents);
}

fn check_count(lopdf: usize, pdfium: usize) -> Result<()> {
    if lopdf != pdfium {
        return Err(Error::PageCountMismatch { lopdf, pdfium });
    }
    if lopdf == 0 {
        return Err(Error::EmptyDocument);
    }
    Ok(())
}

fn cross_check(page: usize, inspection: &Inspection) -> Result<()> {
    let g = inspection.geometry;
    let (width, height) = g.page_size();
    let unit = g.user_unit;
    let mismatch = |field| Error::GeometryMismatch { page, field };

    let close = |a: f64, b: f64| a.is_finite() && b.is_finite() && (a - b).abs() <= EPSILON_PT;

    // PDFium ignores UserUnit. Compare in canonical points.
    if inspection.pdfium_width <= 0.0
        || inspection.pdfium_height <= 0.0
        || !close(inspection.pdfium_width * unit, width)
        || !close(inspection.pdfium_height * unit, height)
    {
        return Err(mismatch("displayed size"));
    }

    if inspection.rotation_quarters != i32::from(g.rotation.quarter_turns()) {
        return Err(mismatch("rotation"));
    }

    let same_box = |a: UserRect, b: UserRect| {
        close(a.left * unit, b.left * unit)
            && close(a.bottom * unit, b.bottom * unit)
            && close(a.right * unit, b.right * unit)
            && close(a.top * unit, b.top * unit)
    };

    if !same_box(inspection.bounding_box, g.crop_box) {
        return Err(mismatch("effective CropBox"));
    }

    // Leaf getters can return None for inherited attributes.
    if let Some(media) = inspection.media_box
        && !same_box(media, g.media_box)
    {
        return Err(mismatch("MediaBox"));
    }

    if let Some(crop) = inspection.crop_box {
        let effective = crop
            .intersect(&g.media_box)
            .ok_or_else(|| mismatch("CropBox"))?;

        if !same_box(effective, g.crop_box) {
            return Err(mismatch("CropBox"));
        }
    }

    Ok(())
}

/// Largest accepted PDF input. Plotted A0 sheets are tens of MiB.
const MAX_INPUT_BYTES: usize = 512 * 1024 * 1024;

/// Largest tolerated tile misalignment from f32 matrix precision, in pixels.
/// An A0 sheet at 600 dpi (28 087 px) stays below 0.01 px.
const MAX_ALIGNMENT_ERROR_PX: f64 = 1.0 / 32.0;

fn render_matrix(g: &PageGeometry, dpi: f64, win: Window) -> Result<[f32; 6]> {
    let grid = RasterGrid::for_page(g, dpi).map_err(Error::InvalidGrid)?;

    let x1 = win.x0.checked_add(win.width).ok_or(Error::InvalidWindow)?;
    let y1 = win.y0.checked_add(win.height).ok_or(Error::InvalidWindow)?;

    if win.width == 0 || win.height == 0 || x1 > grid.width || y1 > grid.height {
        return Err(Error::InvalidWindow);
    }

    let k = (g.user_unit * grid.scale()) as f32;

    if !k.is_finite() || k <= 0.0 {
        return Err(Error::InvalidMatrix);
    }

    let x = win.x0 as f32;
    let y = win.y0 as f32;

    // PDFium's matrix stores translations as f32. Never silently move a tile.
    if f64::from(x) != f64::from(win.x0) || f64::from(y) != f64::from(win.y0) {
        return Err(Error::InvalidMatrix);
    }

    // PDFium also stores the scale as f32 and evaluates in f32. Bound the worst
    // displacement over the window: scale rounding grows with the far edge, and
    // f32 evaluation adds about 2^-22 relative error. Reject instead of
    // silently misaligning tiles (Codex 1.3 review).
    let k64 = g.user_unit * grid.scale();
    let far = f64::from(x1.max(y1));
    let worst = (f64::from(k) - k64).abs() / k64 * far + far * 2f64.powi(-22);
    if worst > MAX_ALIGNMENT_ERROR_PX {
        return Err(Error::InvalidMatrix);
    }

    Ok([k, 0.0, 0.0, k, -x, -y])
}

#[cfg(test)]
mod tests {
    use super::*;
    use planpaint_domain::Rotation;

    fn inspection() -> Inspection {
        let rect = UserRect::from_corners([10.0, 20.0, 110.0, 70.0]).unwrap();
        let geometry = PageGeometry::new(rect, None, Rotation::R90, 2.0).unwrap();

        Inspection {
            geometry,
            pdfium_width: 50.0,
            pdfium_height: 100.0,
            rotation_quarters: 1,
            media_box: Some(rect),
            crop_box: None,
            bounding_box: rect,
        }
    }

    #[test]
    fn rejects_count_size_rotation_and_box_disagreements() {
        assert!(matches!(
            check_count(2, 1),
            Err(Error::PageCountMismatch { .. })
        ));
        assert_eq!(check_count(0, 0), Err(Error::EmptyDocument));

        let good = inspection();
        cross_check(0, &good).unwrap();

        let mut bad = good;
        bad.pdfium_width += 0.0004;
        cross_check(0, &bad).unwrap();

        bad.pdfium_width += 0.0002;
        assert!(cross_check(0, &bad).is_err());

        bad = good;
        bad.pdfium_height = f64::NAN;
        assert!(cross_check(0, &bad).is_err());

        bad = good;
        bad.rotation_quarters = 3;
        assert!(cross_check(0, &bad).is_err());

        bad = good;
        bad.bounding_box.left += 1.0;
        bad.bounding_box.right += 1.0;
        assert!(cross_check(0, &bad).is_err());
    }

    #[test]
    fn matrix_uses_user_unit_and_global_origin() {
        let g = inspection().geometry;
        let win = Window {
            x0: 13,
            y0: 17,
            width: 31,
            height: 29,
        };

        assert_eq!(
            render_matrix(&g, 144.0, win).unwrap(),
            [4.0, 0.0, 0.0, 4.0, -13.0, -17.0]
        );

        for dpi in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(render_matrix(&g, dpi, win).is_err());
        }

        for bad in [
            Window { width: 0, ..win },
            Window { height: 0, ..win },
            Window {
                x0: u32::MAX,
                ..win
            },
            Window {
                y0: u32::MAX,
                ..win
            },
            Window { x0: 199, ..win },
        ] {
            assert_eq!(render_matrix(&g, 144.0, bad), Err(Error::InvalidWindow));
        }
    }

    #[test]
    fn huge_grids_that_f32_cannot_align_are_rejected() {
        let media = UserRect::from_corners([0.0, 0.0, 1.0e4, 1.0e4]).unwrap();
        let g = PageGeometry::new(media, None, Rotation::R0, 1.0e4).unwrap();
        let win = Window {
            x0: 666_666_624,
            y0: 0,
            width: 64,
            height: 64,
        };
        assert_eq!(render_matrix(&g, 600.0, win), Err(Error::InvalidMatrix));

        // A0 at 600 dpi, far corner tile: accepted.
        let a0 = UserRect::from_corners([0.0, 0.0, 2384.0, 3370.0]).unwrap();
        let g = PageGeometry::new(a0, None, Rotation::R0, 1.0).unwrap();
        let win = Window {
            x0: 19_000,
            y0: 27_000,
            width: 800,
            height: 1000,
        };
        assert!(render_matrix(&g, 600.0, win).is_ok());
    }
}
