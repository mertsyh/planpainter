//! Cancellation and progress for long operations (task G0.2, ADR 0004).
//!
//! A client runs an engine call inside [`Job::run`]; the engine reports the
//! stage it enters and stops at the next checkpoint once the job is
//! cancelled, failing with [`ErrorKind::Cancelled`]. Checkpoints sit before
//! anything is published: a cancelled analysis stores no revision and a
//! cancelled export writes no file, so the project head is unchanged.
//!
//! Past the last checkpoint (`saving` for an analysis, after the export's
//! check for a PDF, `exporting` for PNG and TIFF) the write runs to the end:
//! a commit that has started completes (ADR 0004), so a late cancel may
//! still see the result published.
//!
//! The job is scoped to the calling thread for the duration of `run`, so
//! the existing engine signatures stay as they are; a call outside any job
//! is never cancelled. In-flight PDFium calls return before the check
//! (ADR 0004: allow an in-flight call to return, then discard the work).

use crate::{Error, ErrorKind, Result, err};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a long operation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Rendering the page (analysis, composition, export).
    Rendering,
    /// Finding regions.
    Segmenting,
    /// Measuring regions and proposals.
    Assessing,
    /// Writing an analysis revision.
    Saving,
    /// Building a painted page.
    Composing,
    /// Writing an export (one event per PDF page).
    Exporting,
    /// Reopening an export and comparing it.
    Checking,
}

type Sink = dyn Fn(Stage) + Send + Sync;

/// A cancellable job; clones share the same flag and event sink.
#[derive(Clone, Default)]
pub struct Job {
    cancelled: Arc<AtomicBool>,
    sink: Option<Arc<Sink>>,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("cancelled", &self.is_cancelled())
            .finish_non_exhaustive()
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Job>> = const { RefCell::new(None) };
}

impl Job {
    pub fn new() -> Self {
        Self::default()
    }

    /// A job that reports every stage it enters to `events` (on the thread
    /// running the job). Events never change results.
    pub fn with_events(events: impl Fn(Stage) + Send + Sync + 'static) -> Self {
        Self {
            cancelled: Arc::default(),
            sink: Some(Arc::new(events)),
        }
    }

    /// Asks the job to stop; safe from any thread.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Runs `f` (engine calls) as this job on the current thread.
    pub fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Restore(Option<Job>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let previous = self.0.take();
                CURRENT.with(|c| *c.borrow_mut() = previous);
            }
        }
        let _restore = Restore(CURRENT.with(|c| c.borrow_mut().replace(self.clone())));
        f()
    }
}

fn cancelled_error() -> Error {
    err(ErrorKind::Cancelled, "the job was cancelled")
}

/// Whether the current job (if any) was cancelled: for PDFium render loops.
pub(crate) fn cancelled() -> bool {
    CURRENT.with(|c| c.borrow().as_ref().is_some_and(Job::is_cancelled))
}

/// A checkpoint: fails if the current job was cancelled.
pub(crate) fn check() -> Result<()> {
    if cancelled() {
        Err(cancelled_error())
    } else {
        Ok(())
    }
}

/// Reports `stage` to the current job, then checks for cancellation.
pub(crate) fn stage(stage: Stage) -> Result<()> {
    let sink = CURRENT.with(|c| c.borrow().as_ref().and_then(|j| j.sink.clone()));
    if let Some(sink) = sink {
        sink(stage);
    }
    check()
}
