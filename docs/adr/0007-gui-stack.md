# ADR 0007: Desktop GUI stack

- Status: Accepted (maintainer, 2026-12-21)
- Date: 2026-12-21
- Decision owners: maintainer
- Decision: D-009. See `docs/DESKTOP_GUI_PLAN.md` (G1), ADR 0004 and ADR 0005.

## Context

D-009 left the GUI framework open until a viewport prototype existed. The plan names two candidates: native Rust with `egui` and `wgpu`, or Tauri with a web front end. The viewer has one hard job: show an A1 drawing sharply at any zoom, with regions highlighted under the cursor, while the engine (synchronous, ADR 0004) renders in the background. The engine is a Rust library (ADR 0005), so a native client calls it directly, while Tauri needs an IPC layer for tiles, outlines and jobs.

## The prototype (G1)

`apps/planpaint-desktop` uses `eframe` 0.38 with `wgpu` 30. The UI font is Windows' Segoe UI, loaded at start with Segoe UI Symbol and Arial as fallbacks. egui's bundled fonts (OFL-1.1 and the Ubuntu Font Licence) are left out because they are outside the D-016 licence list. It depends only on the `planpaint` facade, as the xtask rule requires.

How it works:
- **Drawing tiles:** 512 px tiles from `PageSource::tile` on an engine thread, at resolution levels 18·2^l dpi (18–576). The level is chosen by zoom so that tile pixels are at least as fine as screen pixels. The coarsest level stays loaded as a backdrop.
- **Tile queue:** the queue is replaced every frame, nearest the centre first. At most 192 tiles are kept, evicted least recently used first.
- **Regions:** hover and select use `RegionView::hit_test`, `ancestors` and `outline`. A repeated click selects the parent region.
- **Painted preview:** `Engine::painted` output, drawn as a layer in 2048 px chunks.
- **Search:** plan words are matched case- and Turkish-i-insensitively.
- **Diagnostics:** `--bench` scripts zoom, pan and zoom out over 720 vsynced frames. `--warp` forces the software adapter.

## Measurements

All numbers were taken on 2026-12-21 with the release build on a laptop with an RTX 4070 Laptop GPU, a 240 Hz screen and 1.5× scaling.

| | Frej plan 09 (A1) | ezgi (`ezgi-cati`) |
|---|---|---|
| First full view after launch | 1.3–1.6 s | 4.7 s |
| Frame interval while zooming and panning, p50 / p95 / max | 4.2 / 4.7 / 12.8 ms | 4.2 / 6.3 / 12.3 ms |
| UI code per frame, p95 | 0.14 ms | 0.23 ms |
| Frames in which some sharp tile was not ready yet | 462 of 720 | 177 of 720 |
| Working set after the first view, and at peak | 323 MB; peak not captured | 313 MB, 676 MB |
| Idle CPU | 0 % | — |

- **Binary size:** 15.8 MB without `pdfium.dll`.
- **Software adapter (WARP, as over remote desktop without a GPU), plan 09:**
  - At 1400 × 900 points (2100 × 1350 px), WARP needs about 60 ms of wall time per full-window layer and spreads the work across about 60 threads.
  - The first version painted 3–4 stacked layers (grey background, white page, backdrop tiles, sharp tiles). That cost about 3.9 s of CPU per frame and pegged every core while the mouse moved.
  - Painting each pixel once brought it down to about 0.9 s of CPU and a p50 of 96 ms per frame, roughly 10 frames per second.
  - An empty window costs 39 ms of CPU per frame. Dithering and present mode made no difference.
  - Idle CPU under WARP is 0 % (egui repaints only on input or new tiles).

## Findings

1. On a GPU the native viewer is far inside budget. Frame time is bound by the screen refresh, the UI code takes under 0.25 ms, and the cost of a frame does not depend on the size of the drawing.
2. Tile production is the bottleneck while zooming. One PDFium worker renders a 1024 px tile in 25–50 ms, so most frames during a fast zoom still show the coarse backdrop. G2 work: start zooming from the backdrop instantly (already done), render tiles of the level one step coarser first, and give the viewer its own PDFium worker so analysis does not queue behind tiles.
3. WARP is a CPU rasterizer, so every layer is paid for in CPU time across all cores. This holds for any GPU-accelerated toolkit on WARP, including WebView2. Keep overdraw at one layer and draw outlines and highlights as thin geometry. Revisit if remote desktop use is common.
4. Rust's `to_lowercase` is not Turkish-aware, so search uses a fold that treats I, ı, İ and i alike. Typing Turkish text into the search box still needs a manual check, because the IME path was not automated.
5. Ezgi's first view (4.7 s) is mostly PDF opening and the first tiles of a heavier vector file. It should be profiled in G2.

## Options

1. **egui + wgpu (native).** Direct calls into the engine with no IPC. Small binary (16 MB plus PDFium). The licence check passes with system fonts. Measured above.
2. **Tauri + web front end.** Richer widgets and CSS, but tiles, outlines and job events need IPC and serialisation. It adds WebView2 as a runtime dependency, and a second language and toolchain.

## Recommendation

Choose option 1, egui with wgpu. The prototype meets the viewport goals on a GPU without special effort, and stays usable under WARP once overdraw is removed. A Tauri prototype is not needed, because the plan builds one only if egui fails.

**Accepted** (maintainer, 2026-12-21) after the manual check: Turkish text typed into the search box finds the matching regions on ezgi.
