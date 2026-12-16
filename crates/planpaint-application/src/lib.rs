//! Synchronous use cases and ports (ADR 0004, ADR 0005).

mod render;

pub use render::{PageRenderer, RenderCache, RenderError, render_page};
