## Task 0.5 review — `d94e3af`

### High — Accepted page geometry can panic during inversion
`spikes/coordinates/src/geometry.rs:126,175` · `spikes/coordinates/src/space.rs:140`

`PageGeometry::new` accepts any finite positive `UserUnit`, but `Affine::inverse` rejects determinants below `1e-12`. A `UserUnit` of `0.0000001` produces an invertible transform with determinant magnitude `1e-14`, causing `page_to_user()` to panic.

**Fix:** Remove the absolute determinant cutoff for this transform or reject unsupported scales during construction. Add a regression test covering small positive `UserUnit` values.

### High — Tile tests can pass with completely wrong tile placement
`spikes/coordinates/tests/coordinates.rs:128–133,162–176`

The round-trip test inverts the same transform under test, and the composition test uses that transform on both sides. Replacing `raster_to_tile()` with identity or reversing its translation signs would pass both tests. `Window::pdfium_matrix()` is never tested.

**Fix:** Assert independently that raster `(x0, y0)` maps to tile `(0, 0)` and that interior points preserve their offsets. Verify the PDFium matrix against independently calculated tile positions using a nonzero origin and `UserUnit != 1`.

### High — Non-finite errors can silently pass validation
`spikes/coordinates/tests/coordinates.rs:126–133` · `spikes/pdfium-render/src/geometry_check.rs:49–51`

Rust’s `f64::max` discards a `NaN` when the other operand is finite. A broken transform returning `NaN` at one tested DPI can therefore leave the reported worst round-trip error unchanged. The PDFium comparison has the same false-pass mechanism.

**Fix:** Assert that every measured distance and geometry difference is finite before accumulating maxima. Treat any non-finite PDFium difference as a mismatch.