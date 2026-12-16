### High — PDFium global ownership can be invalidated

`src/worker.rs:18,49–51` · `src/worker/ffi.rs:89–95,132–138`

**Failure:** `CLAIMED` protects only this adapter. Direct initialization bypasses `pdfium-render` 0.9.7’s global reference counting. Another consumer of the same DLL can use the binding’s safe `Pdfium::new()` API and subsequently destroy PDFium while worker-owned documents remain live. Subsequent native calls violate the SDK lifetime contract and can crash the process.

**Fix:** Retain a `Pdfium` instance as the worker’s lifecycle owner, access raw bindings through it, and enforce exclusive PDFium access through the adapter.

### High — Unbounded aggregate memory during document opening

`src/metadata.rs:130–136` · `src/worker.rs:163–168`

**Failure:** `Document::load_mem()` eagerly parses object streams. The pinned lopdf 0.48.0 limits individual decompressed streams to 256 MiB but imposes no aggregate document memory budget. Compressed PDFs can exhaust process memory before PDFium inspection or bitmap validation begins. Allocation failure can abort the entire application.

**Fix:** Enforce aggregate parsing and object-count budgets, or isolate document parsing in a memory-limited subprocess. Apply admission limits before eager parsing.

### High — Accepted render matrices can silently misalign tiles

`src/worker.rs:328–342`

**Failure:** Translation precision is checked, but scale precision is discarded during conversion to `f32`. With `UserUnit = 10000`, 600 DPI and an exactly representable tile origin of `666666624`, displayed coordinate `x = 8000` maps to tile position `42.67` using canonical geometry and `63.5` using the supplied matrix. The adapter accepts a **20.83-pixel displacement**.

**Fix:** Bound accumulated scale and floating-point transformation error across the requested window. Reject renders exceeding the alignment tolerance with `InvalidMatrix` and add a regression test covering large accepted grids.