# Independent review of Task 0.4 results

**Verdict — Keep D-013 proposed with direction approved. Continue to 0.5.** The spike supports a clockwise, CropBox-relative transform with a separately read UserUnit. It demonstrates a useful streaming memory reduction. I disagree with accepting D-013 on the conditions in `RESULTS.md:163`. The dynamic binding has a Windows x64 signature mismatch, path coordinates have not been tested, and representative CAD and packaging evidence is still missing (`docs/DECISIONS.md:62–64`). This is a review of the completed spike, with no decision changes.

## Evidence and scope

Reviewed `main` at `52fb757`, including the prior review at `2adb035`. Status and task order agree (`docs/PROJECT_STATUS.md:4–10`, `docs/TASKS.md:12–17,65–77`). Priorities follow `docs/TECHNICAL_REVIEW.md:25–32`. Findings below are ordered by decision risk.

- `RESULTS.md` and Rust filenames refer to `spikes/pdfium-render/` and its `src/`. Testkit filenames refer to `crates/planpaint-testkit/src/`.
- I checked the existing local JSON reports under `target/spike-0.4/` (`RESULTS.md:35`). These are generated, untracked artifacts. SHA-256 prefixes for the reviewed snapshots are `96a4ed18a356` (fixtures), `e50387c8de44` (tiles), `ca6ed65e276e` (extract) and `975bc55724e3` (bench). I recomputed aggregates and ran a separate matrix benchmark below. I did not overwrite the reports or regenerate the fidelity cases.
- SDK citations refer to the local `chromium-8179/include/` headers. Binding citations refer to the cached `pdfium-render-0.9.7/src/` source. I recomputed both SHA-256 values in `RESULTS.md:16–17` and they match the local archive and DLL. `VERSION:1–4` and `args.gn:1–9` match the reported build and flags. This does not independently authenticate the publisher or identify the DLL loaded in historical runs.

## Findings

### F01 · Critical · The Windows dynamic loader narrows the memory-document length

**Disagreement with the readiness claim in the proposed integration, `RESULTS.md:163,167`.** The buffer lifetime is correct, but the pinned dynamic call has a different signature from the DLL. `ffi.rs:35–46` uses the dynamic binding. SDK `fpdfview.h:461–464` takes `size_t`. The binding's own `bindgen/pdfium_8179.rs:959–963` uses `usize`. Yet `bindings/dynamic_bindings.rs:52–54,76–80,4402–4409` declares the function pointer with `c_ulong` and casts `bytes.len()` to that type.

On [64-bit Windows](https://learn.microsoft.com/en-us/windows/win32/winprog64/abstract-data-models), unsigned long is 32 bits while the native size parameter is 64 bits. A length of 2³² becomes zero. Even small-file success cannot establish [function-pointer ABI compatibility](https://doc.rust-lang.org/std/primitive.fn.html#abi-compatibility). This concerns input PDF bytes, independent of R5's output bitmap size. There is no evidence the small test PDFs were truncated.

**Before adopting this pair**, verify a corrected binding or a different loading path with a matching signature against the packaged header. Check the actual dynamic declaration and call site, including a size-boundary test without allocating a huge document. A file-size cap alone leaves the signature mismatch. Repeat representative checks with the corrected path.

### F02 · High · R6 measured the rejected profile, including R4's repeat hashes

**Disagreement with applying `RESULTS.md:104,117–141,163–165` to matrix rendering.** `bench.rs:135–143` defaults to `matrix-comp`. The parent omits `--render` (`bench.rs:259–265,277–282,296–302`), so even adding that option to the parent command does not select matrix. All 57 successful records say `matrix-comp` (`bench.json:27–1736`). That mode adds the correction rejected by R3 (`render.rs:66–74`). On the 150 DPI unit-2 fixture its control IoU is about 0.847 versus 0.988 for matrix (`fixtures.json:1797–1858`). The fidelity runs do include matrix (`main.rs:138–161,231–249`).

The original table substantially reproduces from the samples. There were **20 attempted cells × 3 = 60 attempts**, with 57 successes and three failures, clarifying `docs/TASKS.md:68`. My independent matrix run below confirms the main memory trend. All 19 successful cell hashes changed relative to the stored compensated runs. Fix mode propagation, include it in grouping and failure records, and reject a requested/actual mode mismatch before treating this driver as reproducible evidence.

### F03 · High · R7 verifies text anchors and counts, without extracting paths

**Partial agreement with `RESULTS.md:143–157`. Disagreement with “exact geometry” and `docs/TASKS.md:75`.** I checked all 70 apartment label entries. Each has a finite first-character origin error of zero in the recorded data and matching reported first-character font size. The CRLF-separated strings and path counts match the descriptions (`extract.json:2–121,970–1210`). The hidden case retains 30 paths while the sofa disappears. That is good evidence against treating enumerated objects as visible ink.

`ffi.rs:242–279` counts objects and segments, including nested forms up to a limit. It never reads segment coordinates, closure, object matrices, paint, clipping or membership. Negative counts can become zero and null objects are skipped. Equal counts alone cannot identify which paths persisted. `main.rs:262–279` skips the basic fixture and finds the first substring, unsuitable for duplicate labels. `main.rs:281–294` increments found before validating origin. A missing origin becomes NaN, which `worst.max(err)` can discard. Font sizes are logged, with no mismatch assertion. These are latent false passes, not missing values in the reviewed 70 entries.

Require finite origins and explicit matched, missing and invalid counts. Match repeated labels spatially. Verify one transformed wall, a door cubic, clipped hatch, nested form and hidden furniture against canonical coordinates and visible pixels. Report unknown visibility and keep raster fallback. This would test the D-022 use case (`docs/DECISIONS.md:98–100`).

### F04 · High · R4 establishes pixel differences, without measuring their displacement

**Agree on recording the grid. Disagree with the causal and tolerance claims in `RESULTS.md:95–111,166`.** The 48 comparisons include 16 matrix rows. Stitching uses one global scale, subtracts expanded origins, crops back to each core and covers partial tiles correctly (`render.rs:96–119,148–190`). Nothing obvious suggests an off-by-one in the copy.

| Matrix case | Core | Halo | Changed pixels | Δ > 64 | Near seam | Max Δ |
|---|---:|---:|---:|---:|---:|---:|
| Apartment 300 | 256 | 0 | 2595 | 82 | 29 | 134 |
| Apartment 300 | 256 | 16 | 3024 | 82 | 29 | 134 |
| Apartment 300 | 1000 | 0 | 20065 | 32 | 0 | 73 |
| Combined 300 | 256 | 0 | 2365 | 50 | 29 | 134 |

Source — `tiles.json:226–267,562–575`. The 82/17,403,188 observation is real. For the combined case **29/50 are near seams**. In the first two rows overlap changes total differences even though the large-error counts match. Equal counts do not establish identical locations. Six matrix rows have maximum Δ ≤ 2. No histogram identifies how many pixels have Δ ≤ 2 in mixed rows. For example, `tiles.json:58–71` implies total absolute difference 15,713 from mean × 255 × area. If all but the 45 large differences were ≤ 2, the maximum sum would be 3,292 × 2 + 45 × 72 = 9,824. Intermediate errors exist.

**Mechanism.** Different translation and clipping can change floating-point evaluation near a coverage threshold. That is plausible. The integer offsets tested are exactly representable in `f32`. Precision loss could arise in subsequent arithmetic. The test changes both origin and clip, includes fine strokes and text, and captures only coverage deltas. A delta of 134 establishes neither a binary threshold flip nor a distance, direction or object type. There is no measured 1 px upper bound. At 150 DPI the base matrix case has 45 large deltas for both core sizes, even with halo (`tiles.json:58–113`). A grid change need not remove them.

**Consequence.** Include whole/tiled mode, global origin, core dimensions, halo, clipping and edge policy in the render profile and cache key, alongside build, matrix, flags, fonts and DPI. Use one canonical grid for replay. Test identical-profile hashes separately. For cross-profile acceptance, retain difference coordinates and histograms, compare signed edge locations and connectivity on walls-only and feature-isolated controls, and vary offset independently of clip. Compare seam and interior error rates per eligible pixel. Include images and transparency before deciding halo policy. A blanket ±1 px allowance could conceal a real one-pixel registration error.

### F05 · High · R3's four crossings do not bound edge accuracy

**Agree on preferring matrix and rejecting this compensation. Disagree with universal snapping, exact scale measurement and the sole-cause claim in `RESULTS.md:79–91`.** The interpolation at `compare.rs:31–40` is correct for consecutive centers, including the +0.5. It takes the first matching polarity within ±4 **points**, on just one row and one column, with no ambiguity check. `max_abs` becomes absent if any crossing is missing (`compare.rs:22–29,59–83`). A missing crossing prints a dash (`main.rs:195–209`). The existing control profiles do cross the intended exterior walls.

- Apartment extrema are 100, 1000 and 700 pt (`fixtures.rs:96–100`). At 150 DPI all land at the same ⅓-pixel phase. Equal residuals cancel in the spread estimate. Fit and matrix both report essentially zero spread (`fixtures.json:368–460`) even though rounded fit changes nominal scale by about −0.000127 horizontally and +0.000036 vertically. The matrix is ultimately passed as `f32` (`render.rs:109–118`).
- The basic plan at 150 DPI has right error 0, left error −⅓, inferred x scale error +0.00032 and IoU 1.0 (`fixtures.json:193–214`). At 72 DPI its fit x estimate is 0.002 (`fixtures.json:46–69`). The table's uniform errors, 0.0017 fit maximum and 0.988 IoU describe the apartment subset at best.
- Recounting the apartment rectangles and ignored openings using the pixel-center rule gives 166,900 valid wall pixels at 150 DPI (`fixtures.rs:96–113,123–127`, `raster.rs:143–167`). The reported IoU 0.9881060215855875 is consistent with 166,900/168,909, or 2,009 extra thresholded wall pixels. The exterior probes cannot locate or explain them. For example x = 990 pt lands exactly at 2062.5 px. Tie handling matters.

Sweep both polarities, internal edges, fractional phases including half ties, distant positions, widths and DPIs. Require a unique bracket and retain signed profiles. Separate analytic transform error from raster coverage. Treat half a pixel as a hypothesis for these fills pending those checks.

### F06 · High · FFI ownership is sound in the observed call sequence, with two gaps

**Agreement on lifetimes.** `Lib::open` moves the vector into `Doc` without reallocating its storage. The private bytes stay alive through `FPDF_CloseDocument` (`ffi.rs:42–70,87–91`, SDK `fpdfview.h:440–464`). The return lifetimes of `page(&self)` and `text(&self)` tie the handles to their parents. The unit phantom fields alone would not express that relationship (`ffi.rs:72–85,103–107,230–240,350–354`). Normal drops close text page → page → document → library, then release bindings. In the fixture loop, the full page and document drop before the control page and document (`main.rs:108–121,169–173,267–272`, `ffi.rs:59–64,282–286,381–385`). Borrowed objects are visited without taking ownership.

1. **Bitmap initialization and row safety.** Creation validates positive signed dimensions and checks null. The local guard destroys the PDFium-owned bitmap once, including on unwind. The callback receives a temporary row using the actual stride and active width. Four-byte top-down BGRx is appropriate (`ffi.rs:109–110,182–203,306–347`, SDK `fpdfview.h:1081–1109,1247–1268`). However, the initial buffer is uninitialized and `FPDFBitmap_FillRect` returns success, which line 323 ignores (SDK `fpdfview.h:1181–1205`, binding `bindings.rs:3224–3232`). A failed clear can leave untouched bytes uninitialized. The [Rust slice contract](https://doc.rust-lang.org/std/slice/fn.from_raw_parts.html#safety) covers every byte, including unused X bytes, even if the sink later skips them. Establish initialization of all exposed bytes, preferably via initialized backing storage. Guard the handle before fallible setup. Reject failed clears, null buffer, nonpositive or undersized stride and checked row/offset/extent failures before pointer arithmetic. The stride cast at line 333 loses the sign. No such failure was observed.
2. **Global lifetime.** The current commands load once per process (`main.rs:29–37,108,220,260`, `bench.rs:147`). `Lib::load` does not enforce its once-only comment (`ffi.rs:29–39,59–64`). The binding's raw path bypasses `Pdfium::new` reference counting (`pdfium.rs:224–240,263–277`). The mutex serializes individual calls (`bindings/thread_safe.rs:129–143`). Dropping one of two independent owners could still destroy global state under the other (SDK `fpdfview.h:11–13,332–346`). Retain D-013's single worker and sole owner through shutdown. Resolve a safe production API boundary. The spike's unsafe exemptions do not carry over (`spikes/pdfium-render/Cargo.toml:10–17`, root `Cargo.toml:14–17`).

### F07 · Medium · R1 controls support orientation and default visibility, with blind spots

**Partial agreement with `RESULTS.md:39–46,61–68`.** All 22 matrix canvases match. All controls have nonempty interiors and clear regions, both ratios equal 1 and `clear_ink_px = 0`. Rotation sign is convincing on asymmetric variants. The visible sofa probe is 128/255 and 1, hidden is zero. The maximum mean difference among expected equivalents is 0.011728‰ (combined at 150 DPI, 449 changed pixels, maximum 76, `fixtures.json:2893–2922`). The deliberately hidden variant differs by 1.466‰ at 150 DPI (`fixtures.json:2619–2648`). “Every apartment variant” needs this exception. The basic plan has a wall control but no full-scene reference or label extraction.

- **Control metrics.** IoU correctly excludes ignore centers and uses a 128 cutoff. The 3×3 neighborhood logic is correct for interior pixels. “White” accepts coverage 0–127 and “dark” accepts 128–255. A uniform gray haze could score perfectly on the white ratio. The independent >25 count helps here, but both neighborhood ratios skip the outer pixel border and ignore the transition band (`compare.rs:100–154`). The marker is retained in the control (`main.rs:69–80`, `pdf.rs:92–97`). Its absence is plausible, but verify it directly at the borders and show it in a MediaBox control. The opaque white rectangle on white cannot prove the fill was painted (`pdf.rs:111–119`, `ffi.rs:323`). Use a contrasting clear. Probe more than one furniture stroke. The current probe selects the darkest row within ±2 pt and can miss displacement (`compare.rs:189–204`).
- **Difference metric.** Normalized MAE, maximum and changed counts are correct for the equal-length grayscale arrays produced here. Both `compare.rs:173–185` and `render.rs:194–208` use `d > 64`. Strictly over 25% of 255 begins at **64**. Values of exactly 64 are undercounted by an unknown amount. Validate buffer lengths before zip. Mean BGR coverage can hide color differences (`render.rs:35–39`). Seam distance counts the outer origin, uses an asymmetric five-index band around grid lines and can count an absent final seam. Use pixel-center distance to actual internal joins.
- **Gate behavior.** `main.rs:121–167,175–216` reuses control inspection for the full scene, suppresses variant size errors with `.ok()`, reports bad metrics without failing and saves only **matrix-comp** previews. These are diagnostics. Fail missing required comparisons, invalid denominators and mismatched dimensions explicitly. Save the selected profile.

### F08 · Medium · R2 is supported for the tested pages

**Agreement with `RESULTS.md:70–77`, limited to this build and path.** The PDFium raw width is 595.27557. Applying 2 gives 2480 × 1754 instead of 1240 × 877, with zero differing grayscale pixels from the base (`fixtures.json:1723–1763,1797–1823`). The unscaled canvas is calculated, not a negative-control render (`main.rs:124–135`). Extraction exercises the inverse mapping independently. Proceed with the D-017 coordinate spike.

**Disagreement with generalizing reader adequacy at `RESULTS.md:167`.** `inspect.rs:61–111` handles direct values and attempts dereferencing, but always selects the first page. Current callers use page zero. Add a multi-page case with distinct units, an indirect value, inherited boxes and malformed metadata. Tie page identity and input bytes across parsers. Validate finite sizes, rotation and products before casts, vector allocations and tile loops (`inspect.rs:25–56`, `render.rs:96–118,130–135,159–170`, `bench.rs:165–171,230`).

### F09 · Medium · R5 shows an allocation failure at one size

**Agree on tiled fallback. Disagree with the cause and 2³¹ cutoff in `RESULTS.md:113–115`.** The stored errors (`bench.json:2–24`) and my three matrix trials all fail at 2,231,905,368 bytes. The largest successful whole case is 1,114,959,384 bytes. The call is native `FPDFBitmap_Create` (`ffi.rs:307–323`), bypassing the borrowed-buffer check discussed in `docs/CODEX_PDFIUM_REVIEW.md:164–170`. SDK `fpdfview.h:1086–1107` permits null for parameter or memory failure and describes up to 4 GB subject to the OS. Free RAM alone cannot diagnose allocation or commit limits. No failed-child memory counters are retained (`bench.rs:250–273`). Use a conservative budget and fallback. If a cutoff matters, probe equal-byte shapes and sizes bracketing the suspected threshold with commit headroom recorded and the pinned allocator identified.

### F10 · Medium · R6 measures a combined operation on synthetic content

**Agree on the memory trend. Disagree with a general throughput target, dense-path cause and analysis affordability inference (`RESULTS.md:134–141,165`).** Fresh processes and Windows peak fields are appropriate (`mem.rs:17–36`). The recorded simple whole-page **working set** exceeds bitmap bytes by about 12–18 MiB. Commit is closer to the stated +8 MiB. Simple tiled peak working sets are 26–30 MiB. Dense rises to 117 MiB. The two modes hash corresponding BGR blocks in the same order (`bench.rs:94–103,165–220`).

- Stored simple-cell medians imply roughly 153–180 MP/s. The timer includes allocation, clear, rendering, row handling, FNV hashing and bitmap destruction. Inspection includes file I/O. Page time includes metadata and reaches 12.3927 ms (`bench.json:1707–1736`). Total includes object counts and excludes teardown. Memory is sampled after counting and counter failure silently becomes zeros (`bench.rs:145–165,213–241`).
- Dense tiled time was 27% higher by median. The driver tests one tile size and does not instrument traversal or allocations. Repeated traversal is plausible. Neither visiting all segments per tile nor improvement from larger tiles is established. The original dense whole trials span 4.19–5.96 s, overlapping tiled times. Three fixed-order fresh runs cannot separate cache, temperature or order effects. Add rotated order, more repeats, warmed-page trials, separate sink and extraction timings, peak-counter error reporting and timeouts.
- Streaming in `bench.rs:191–210` avoids a stitched image. `render.rs:151–165` retains a full grayscale canvas. Neither measures the vision pipeline's simultaneous masks, labels and working buffers. Keep D-026 open for 0.7.

## Independent matrix benchmark

I ran the pre-existing release executable (SHA-256 `e873466db77c6bb6d1775544046d507272c25ebc4db29dc434cbd0b0389bfd0f`) with the verified DLL selected through `PLANPAINT_PDFIUM_DLL`. No rebuild or output-file generation. Executable provenance beyond the local artifact is unverified. One A3/150 tiled smoke check preceded three fresh-process rounds of all 20 cells. The command pattern was

```text
target/release/spike-pdfium-render.exe bench-one --case <sheet> --pdf target/spike-0.4/bench/<sheet>.pdf --dpi <dpi> --mode <mode> --render matrix
```

Order follows `bench.rs:285–302`. Values below come from stdout and stderr. Render times are sorted min / median / max in ms. Memory is maximum over three trials in MiB. Each successful row had one repeated hash. These observations share the spike's FFI and timing limitations.

| Sheet | DPI | Mode | Tiles | Render ms | Peak WS | Peak commit | Block hash |
|---|---:|---|---:|---:|---:|---:|---|
| A3-plan | 150 | whole | 1 | 28.1 / 28.4 / 32.6 | 28.7 | 20.9 | `340cca97f3f5c8e7` |
| A3-plan | 150 | tiled | 2 | 27.3 / 29.6 / 30.5 | 25.9 | 18.0 | `340cca97f3f5c8e7` |
| A3-plan | 300 | whole | 1 | 103.6 / 106.2 / 113.5 | 80.1 | 72.4 | `c6a30e0dfd64eae9` |
| A3-plan | 300 | tiled | 6 | 102.7 / 104.0 / 125.1 | 27.4 | 19.6 | `a89440f995be0300` |
| A3-plan | 600 | whole | 1 | 386.2 / 409.3 / 463.3 | 282.4 | 275.2 | `a3ad561c7db29fad` |
| A3-plan | 600 | tiled | 20 | 404.3 / 407.8 / 488.3 | 29.4 | 21.8 | `a016f9b134d209dc` |
| A1-plan | 150 | whole | 1 | 112.9 / 114.3 / 128.6 | 78.8 | 71.5 | `ab7be5cb512cb681` |
| A1-plan | 150 | tiled | 6 | 112.2 / 114.0 / 122.7 | 28.4 | 20.9 | `08b4057c5cb4f47d` |
| A1-plan | 300 | whole | 1 | 425.3 / 431.5 / 479.1 | 279.9 | 272.6 | `a76cadcc32bf8f15` |
| A1-plan | 300 | tiled | 20 | 420.3 / 438.3 / 483.5 | 29.5 | 21.9 | `7e5ae3f41683c06c` |
| A1-plan | 600 | whole | 1 | 1801.8 / 1851.7 / 1941.5 | 1080.7 | 1075.1 | `8f8f4c1e70d8ab5e` |
| A1-plan | 600 | tiled | 70 | 1666.5 / 1666.7 / 1805.4 | 29.5 | 21.9 | `fe8edfdda2d86df0` |
| A0-plan | 150 | whole | 1 | 234.5 / 235.2 / 258.7 | 146.0 | 138.4 | `d276a75f2077d1f1` |
| A0-plan | 150 | tiled | 12 | 226.4 / 243.8 / 262.4 | 28.5 | 21.0 | `33ae6ae11e4ecc0a` |
| A0-plan | 300 | whole | 1 | 886.6 / 886.6 / 899.8 | 546.2 | 539.6 | `c923422237b572d5` |
| A0-plan | 300 | tiled | 35 | 863.3 / 902.8 / 919.8 | 29.6 | 21.9 | `64f34c519ac91f50` |
| A0-plan | 600 | whole | — | 3 allocation failures | — | — | — |
| A0-plan | 600 | tiled | 140 | 3584.1 / 3838.8 / 3972.4 | 29.6 | 22.0 | `41d1c0c0a4e762dd` |
| A1-dense | 300 | whole | 1 | 5058.9 / 5155.1 / 5243.6 | 376.7 | 370.9 | `b8849b99fbbc069a` |
| A1-dense | 300 | tiled | 20 | 6652.9 / 6974.4 / 7194.3 | 117.0 | 109.7 | `fc3eaae14811ec07` |

**R4 correction** — Both runs have **8 unequal pairs out of 9 comparable sheet/DPI pairs**. A3/150 spans two 2048-wide tiles and matches whole exactly by block hash (`bench.json:27–86`, `bench-summary.txt:16–17`, `bench.rs:16,379–405`). A0/600 has no whole comparison. This contradicts “every multi-tile cell” (`RESULTS.md:104`). Identical repeats support same-host repeatability for these settings only.

## Coverage of the prior review

Line numbers in the first column refer to `docs/CODEX_PDFIUM_REVIEW.md`. Severity applies to the remaining risk. “Addressed” refers to the spike question, without implying production readiness.

| Prior finding | Severity | Status | Evidence and acceptability of deferral |
|---|---|---|---|
| CX-01:9–24 | High | Partly addressed | Synthetic fidelity only (`RESULTS.md:61–68,171`). Acceptable for 0.5. Representative CAD and a corrected binding path are needed for D-013. |
| CX-02:25–45 | Low | Deferred | No second renderer in `spikes/pdfium-render/Cargo.toml:15–22`. Acceptable. Keep the comparison conditional on unresolved PDFium issues. |
| CX-03:46–64 | High | Partly addressed | Pins, hashes and absolute loading checked (`RESULTS.md:15–19,177`, `ffi.rs:29–39`). Manual verification is reasonable locally. Establish trusted provisioning and clean-host loading before accepting the packaging route. |
| CX-04:65–78 | High | Partly addressed | Inventory and FTL choice documented (`RESULTS.md:20–21`). Final notices can wait until redistribution. D-016 compliance of the actual linked graph cannot be postponed to Phase 5. The available license files and cached manifests alone are incomplete proof. |
| CX-05:79–98 | Medium | Addressed | Direct unit and rotation risk demonstrated (`inspect.rs:42–67`, F08). Inherited, indirect, multi-page and invalid cases can follow in 0.5 before generalizing. |
| CX-06:99–119 | High | Partly addressed | Good independent label controls (`compare.rs:100–154`). Missing negative controls and edge sensitivity are acceptable for exploration only. Resolve F05/F07 before freezing tolerances. |
| CX-07:120–144 | Medium | Partly addressed | Sofa and crop evidence (`main.rs:148–162`). Broader visibility cases can follow. Verify white opacity before relying on it in 0.6. |
| CX-08:145–163 | High | Partly addressed | Whole/tile comparisons and overlap exist (`main.rs:231–249`). Deferring universal seam and halo rules is appropriate. A measured registration test is needed before adopting them. |
| CX-09:164–185 | High | Partly addressed | Large allocations and streaming tested (`bench.rs:165–210`). Exact allocator cutoff can remain unknown. Checked arithmetic, initialization and resource limits must precede untrusted use. |
| CX-10:186–201 | High | Partly addressed | Serialized commands and repeated hashes (`main.rs:29–37`, `bench.rs:379–405`). Worker implementation can wait. Preserve single ownership, complete profile identity and cancellation design in D-013. Parallel PDFium calls are unnecessary. |
| CX-11:202–219 | High | Partly addressed | Text and object counts (`ffi.rs:242–279,363–379`). Deferring full semantic interpretation is fine. Deferring all coordinate-level vector checks while accepting extraction is not justified. |
| CX-12:220–239 | Medium | Partly addressed | Isolated trials and peaks, wrong driver mode (`bench.rs:142,259–265,296–333`). Independent matrix trials restore directional evidence. Warm trials and stress controls may follow before setting performance budgets. |

## What would justify D-013 acceptance

**High · Disagreement with `RESULTS.md:163` and `docs/PROJECT_STATUS.md:24`.** Keep the demonstrated renderer direction and proceed with the coordinate work. Before the maintainer accepts the full render/inspect/extract decision, I recommend the following evidence.

1. Resolve F01, demonstrate initialized and bounded bitmap reads, and document one lifecycle owner on the dedicated worker. Confirm the safe adapter path under the workspace lint policy.
2. Reproduce matrix results through the driver with required checks that fail explicitly. Record build identity and the complete tile profile. Demonstrate that tile differences do not compromise representative thin lines, connectivity or registration. No universal tolerance is needed to record a scoped result.
3. Verify transformed path coordinates, clips and text anchors on controlled and representative authorized local CAD plans. Include a dense vector sheet and mixed or flattened content. Document visibility limitations and fallback behavior.
4. Show a reproducible Windows deployment and dependency audit, including the actual native build, transitive licenses, verification and update process. Record unsupported targets and retain the redistribution approval gate. D-012, final notices and the export writer can remain separate.

These are evidence recommendations for the maintainer under `docs/DECISIONS.md:62–76` and `docs/TASKS.md:12–17`. They do not reopen the completed spike or require a production implementation in Phase 0.
