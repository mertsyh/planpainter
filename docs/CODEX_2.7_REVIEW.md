# Codex review — task 2.7 (vector and text evidence)

Read-only review by Codex CLI; Critical/High only. Fixes: see TASKS.md, "2.7 review fixes".

**High — `crates/planpaint-pdf-pdfium/src/worker/ffi.rs:348–382,462`**  
The point budget is enforced after allocation and flattening. A single path containing 2 million long cubics produces 128 million points (~2 GiB before allocation overhead), potentially aborting the process before `EvidenceTooLarge`. **Fix:** Cap raw segments before allocation, stream segment decoding, and charge the remaining point budget before each append or curve expansion.

**High — `crates/planpaint-pdf-pdfium/src/worker/ffi.rs:296–304`**  
Any valid shading object aborts extraction for the entire page. Confirmed with the pinned PDFium 8179 DLL that `FPDFPageObj_GetMatrix` returns false for `FPDF_PAGEOBJ_SHADING`. **Fix:** Dispatch on object type first and request matrices only for paths and forms. Add a mixed shading/path regression test.

**High — `crates/planpaint-pdf-pdfium/src/worker/ffi.rs:515–527`**  
The character budget runs after PDFium constructs the text page. Reverse-ordered text objects on one baseline trigger [quadratic insertion work](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/core/fpdftext/cpdf_textpage.cpp#961). Confirmed on 8179 with 4,000 objects taking 0.11 seconds and 8,000 taking 0.41 seconds, well below the character limit. **Fix:** Enforce a text-object budget before loading the text page and isolate native extraction behind enforceable time and memory limits.

**High — `crates/planpaint-pdf-pdfium/src/worker.rs:191`, `src/worker/ffi.rs:159,315–327`**  
Form expansion occurs during native page loading, before the depth check. Nine nested form definitions with two references per level produced 511 distinct form handles in the pinned DLL. Larger branching trees can exhaust memory while remaining below depth 32, even during document opening. **Fix:** Bound expanded object counts before native parsing or run page loading in a resource-limited subprocess. Add a cumulative traversal budget as defense in depth.