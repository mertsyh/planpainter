## Stage 4A review — 0 Critical, 8 High

1. **High — Agents can lift protection and restore withdrawn approvals.**  
   `apps/planpaint-mcp/src/paint.rs:327–337`, `crates/planpaint-store-fs/src/history.rs:641–657`  
   MCP undo can remove a user's `protect`. Redo can restore an undone `unprotect`, approval or user paint, enabling previously refused agent paints. **Fix:** Pass the actor into history navigation and reject unauthorized transitions under the writer lock, including undoing agent-created protection.

2. **High — Failed batches remain partially recoverable.**  
   `crates/planpaint-store-fs/src/history.rs:508–520,631–636`, `crates/planpaint-domain/src/history.rs:347–352`  
   Disk exhaustion after writing two complete lines of a three-paint batch leaves both operations reachable through redo despite the failed commit. Manifest publication failure has the same problem. **Fix:** Persist a committed log length in the manifest. Ignore and truncate everything beyond it during recovery.

3. **High — Hard links bypass filesystem confinement.**  
   `crates/planpaint-store-fs/src/lib.rs:289–290`, `crates/planpaint-store-fs/src/history.rs:624–633`, `apps/planpaint-mcp/src/inbox.rs:33–39`  
   A hard-linked inbox image passes validation and imports external content. A hard-linked history file can cause tail recovery to truncate an external file. **Fix:** Reject multiply linked sensitive files using opened-handle metadata and use handle-relative, no-follow filesystem operations to prevent path swaps.

4. **High — Concurrent exports overwrite files.**  
   `apps/planpaint-mcp/src/paint.rs:501–529`, `crates/planpaint-store-fs/src/lib.rs:170`  
   Two MCP servers can both observe an unused stem, render independently and replace each other's output through `rename`. **Fix:** Provide an atomic no-replace publication operation for MCP exports, returning `conflict` when the destination already exists.

5. **High — Analysis changes evade optimistic revision checks.**  
   `crates/planpaint/src/paint.rs:243–260,336`, `crates/planpaint/src/lib.rs:701–715`, `crates/planpaint-store-fs/src/analysis.rs:588–626`  
   A concurrent analysis changes the default latest analysis without advancing the project revision. Two batch items can consequently resolve identical region IDs against different pages while passing `expected_revision`. **Fix:** Resolve the default analysis once per batch and bind analysis publication to project revision checks.

6. **High — Refused material imports still write assets.**  
   `crates/planpaint/src/material.rs:147–157`, `crates/planpaint-store-fs/src/texture.rs:183–188`  
   A stale `define_material` request writes its normalized texture before discovering the revision conflict. Repeated rejected requests can accumulate large orphan assets or replace damaged assets. **Fix:** Stage imports and check the revision under the writer lock before publishing assets and history.

7. **High — Analysis replay bypasses the memory budget.**  
   `crates/planpaint/src/paint.rs:886–893,1007–1012`, `crates/planpaint-store-fs/src/analysis.rs:295–328`  
   A small painted preview referencing a permitted 200-million-pixel analysis can allocate 1.6 GB for simultaneous decoded RGBA and label buffers alone, exceeding the default 1 GiB budget. **Fix:** Budget peak analysis decoding, masks and protection storage before allocation, and decode labels incrementally.

8. **High — Downsampling can erase protection.**  
   `crates/planpaint-raster/src/compose.rs:75–92`, `crates/planpaint/src/paint.rs:1002–1019`  
   A narrow protected strip from a high-DPI analysis can fall between every output pixel centre while a broader paint from another analysis survives. PNG, TIFF and PDF then cover that strip, and quality accepts the same incorrect grid. **Fix:** Conservatively rasterize protection using pixel-footprint overlap and retain protection when an unprotect operation covers only part of an output pixel.

Static, read-only review. No Git commands, tests or file modifications were performed.
## Resolution (2026-12-17)

- **1 fixed:** `undo_as` / `redo_as` (store and facade) check under the lock that an agent moves the head only across operations an agent recorded; MCP `undo`/`redo` use them. An agent can no longer lift a user's protection, withdraw a user's paint or approval, or restore an undone one (`approval` error). Store test added.
- **2 fixed in part:** when writing or publishing a batch fails, the lines are cut again, so redo cannot reach part of a failed batch. A crash between the write and the publish still leaves inactive records (the task 3.1 limitation); a committed log length in the manifest is the full fix, left for the format review before public beta.
- **3 backlog:** hard links are not detected (no stable Windows link-count API in Rust std); before public beta, together with handle-relative file access.
- **4 fixed:** MCP `export` reserves `exports/<stem>.<ext>` with `create_new` before writing, so a concurrent export of the same stem gets `conflict`; a failed export removes its empty reservation.
- **5 fixed:** `paint_batch` resolves "the latest analysis" once for all items. Binding analysis publication to the project revision is left for the analysis-lock item (3.1 limitation).
- **6 fixed:** `define_material` checks the expected revision before writing the texture asset.
- **7 backlog:** analysis decoding is not counted in the composition budget; before public beta with the Codex 2E segmentation-buffer item.
- **8 fixed:** protection is marked conservatively (`mark_bits` sets a pixel when the protected area touches any part of it and clears it only when an unprotect covers all of it); unit test with a one-pixel strip at a third of the resolution.
