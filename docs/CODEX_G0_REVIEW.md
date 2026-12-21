# Codex review: desktop GUI G0 (2026-12-21)

Short read-only review (`codex exec -s read-only`) of G0 (region view, jobs, drawing tiles, pattern offset, CLI usage checks, row-by-row label decoding). Critical and High only.

| # | Finding | Outcome |
|---|---|---|
| 1 | A cancel during label encoding or the PDF's final write can still publish the revision or the export. | Declined, documented in `job.rs`: past the last checkpoint a started commit completes (ADR 0004: "a completed atomic commit remains successful"). |
| 2 | PNG and TIFF exports had no checkpoint after rendering. | Fixed: `exporting` stage (a checkpoint) before encoding and writing. |
| 3 | A panicking job callback left PDF documents open in the worker. | Fixed: `with_doc` closes the document in a drop guard. |
| 4 | Several `PageSource`s of one PDF each hold a full copy of it. | Documented (a viewer keeps one, for the page on screen); sharing one document across pages is G1 work if the viewer needs it. |
| 5 | Interlaced RGBA label maps no longer loaded with row-by-row decoding. | Fixed: interlaced files (never written by PlanPaint) decode the whole frame as before. |
