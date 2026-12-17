# Codex review — stage 2E (2.9, 2.10, 2.12)

Read-only review by Codex CLI; Critical/High only. Fixes: see TASKS.md, "2E review fixes".

**8 High findings. No Critical findings.**

1. **High — MCP filesystem escape** — `apps/planpaint-mcp/src/main.rs:165–173`. Only the project directory is canonicalized. An `exports/` junction pointing outside the root lets `analyze_page` overwrite external PNGs. Nested source, cache and asset links also bypass confinement. **Fix:** Enforce root-confined, no-follow filesystem operations throughout the store, including writes and renames.

2. **High — Segmentation memory exhaustion** — `crates/planpaint/src/lib.rs:373`, `crates/planpaint-vision/src/lib.rs:432–490`. A 10,000×10,000 checkerboard PDF fits the render budget but produces roughly 50 million components, consuming multiple GiB before storage limits apply. **Fix:** Enforce analysis memory and component-count budgets during segmentation, before allocating region tables.

3. **High — Quadratic CPU exhaustion** — `crates/planpaint-vision/src/lib.rs:559–569`, `crates/planpaint-vision/src/preview.rs:161–180`. At 9 dpi, an 1,800×1,800 grid of isolated white pixels can retain roughly 800,000 regions. Containment performs hundreds of billions of comparisons, and overview label placement adds another quadratic scan. The synchronous MCP server stalls. **Fix:** Budget both stages and spatially index containment candidates and occupied label rectangles.

4. **High — Unbounded project listing** — `apps/planpaint-mcp/src/main.rs:203`, `crates/planpaint/src/lib.rs:548–549`. The supposedly manifest-only listing calls `store::open`, which reads and hashes entire PDFs. A single oversized source can exhaust memory before PDFium’s 512 MiB admission check. **Fix:** Add a bounded manifest-only reader and enforce source limits before allocation.

5. **High — Failed analysis publishes an unusable revision** — `crates/planpaint/src/lib.rs:380–391`. A page containing an enclosed 5,000×5,000-pixel room saves its revision before assessment rejects the 16-million-pixel window. Subsequent default `regions` calls select that failing revision. **Fix:** Complete assessment and preview generation before publishing the revision.

6. **High — MCP overwrites existing exports** — `crates/planpaint/src/lib.rs:509–515,571–575`. A pre-existing user export named `analysis-1-overview.png` is silently replaced by `analyze_page` or `get_overview`, contradicting ADR 0006’s no-overwrite guarantee. **Fix:** Return previews from memory or publish through exclusive, collision-safe creation.

7. **High — Inconsistent and lossy barrier reports** — `crates/planpaint/src/lib.rs:398,424,621,676`. Reversing or duplicating barriers reuses a revision, yet `analyze` reports submitted geometry while `regions` reports stored geometry. Rounding also moves a barrier at x=9.999 from pixel 9 to 10 when replayed at 72 dpi. **Fix:** Report identical canonical geometry from both paths and preserve full precision for replayable barriers.

8. **High — Advertised MCP version rejects mandatory batches** — `apps/planpaint-mcp/src/main.rs:21,488–493`. A client negotiating `2025-03-26` can send a valid batch of tool calls and receive one `-32600` instead of correlated responses. That version [requires receiving batches](https://modelcontextprotocol.io/specification/2025-03-26/basic#batching). **Fix:** Implement version-aware batch dispatch or remove that version from negotiation.

Read-only review of `3075b46`, `a6ad8eb` and `f793e8a`. Tests were not executed. No private PDFs accessed.

## Fix check (read-only, Codex CLI)

**Read-only review of `git diff HEAD` — 6 FIXED, 2 PARTIAL.** Static inspection only. No files modified or tests run.

| # | Verdict | Evidence |
|---|---|---|
| 1 | **PARTIAL** | `crates/planpaint-store-fs/src/lib.rs:193–224,116–129` — Nested links are checked upfront, but concurrent directory replacement can redirect subsequent writes and renames outside the root. |
| 2 | **PARTIAL** | `crates/planpaint-vision/src/lib.rs:406,437,448` — Component count is capped, but the two full-canvas `u32` buffers alone consume 1.6 GB at the permitted 200-million-pixel limit, before the component check. |
| 3 | **FIXED** | `crates/planpaint-vision/src/lib.rs:577–614`, `preview.rs:168–195` — Indexed containment with work accounting and bounded, bitmap-based label placement. |
| 4 | **FIXED** | `crates/planpaint/src/lib.rs:596–598`, `crates/planpaint-store-fs/src/lib.rs:178–187,267–275` — Manifest-only listing, 1 MiB manifest cap and source-size checks before allocation. |
| 5 | **FIXED** | `crates/planpaint/src/lib.rs:427–436` — Assessment and overview generation precede revision publication. |
| 6 | **FIXED** | `apps/planpaint-mcp/src/main.rs:283–285,350–383` — MCP previews remain in memory and no longer overwrite exports. |
| 7 | **FIXED** | `crates/planpaint/src/lib.rs:723–746`, `crates/planpaint-domain/src/analysis.rs:372–383` — Canonical, deduplicated barriers and full-precision proposal coordinates. |
| 8 | **FIXED** | `apps/planpaint-mcp/src/main.rs:23,495–498` — Batch-mandatory protocol version removed from negotiation. |

### NEW High — Unbounded aggregate filesystem traversal

`apps/planpaint-mcp/src/main.rs:167–175,204–210`, `crates/planpaint-store-fs/src/lib.rs:197–224`

Every listing candidate now triggers a recursive tree scan before manifest validation. Multiple root-level junctions resolving to the same in-root directory repeatedly scan that directory. With 1,000 aliases and 99,000 entries, one `list_projects` request performs approximately 99 million metadata checks, blocking the synchronous server. Missing manifests also prevent the project-count limit from terminating the scan.

**Fix:** Open manifests through root-confined, no-follow operations without recursively scanning unrelated contents. Deduplicate canonical directories and enforce a request-wide traversal budget.

No other new Critical or High findings identified.

The new finding is fixed (TASKS.md, "2E review fixes", item 9). The two PARTIAL items are recorded there as known limitations.
