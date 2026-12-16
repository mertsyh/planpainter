# Independent technical review of Task 0.4

**Recommendation** — Keep PDFium as the first candidate for the spike. Conditionally approve an externally provisioned, pinned Windows DLL for local evaluation after provenance and dependency review. Withhold a production or redistribution decision. The most consequential open question is whether the adapter can recover the physical page size independently of the expected image.

**Baseline** — On 2026-12-16, [PROJECT_STATUS](PROJECT_STATUS.md), [TASKS](TASKS.md) and `git log` agree on Phase 0, tasks 0.1–0.3 complete, 0.4 next. The handoff's “no commits yet” is stale. Local `main` has commit `db53c73` (Phase 0 review, decisions and fixtures). The working tree initially showed no changes. [DECISIONS](DECISIONS.md) governs. D-013 and D-017 remain proposed with direction approved. D-016 and D-022 are accepted.

**Evidence boundary** — This is a source and documentation review. No installation, binary download, fixture generation, tests, rendering or benchmarking took place. Calculated sizes below are estimates of buffer storage. Fidelity, performance, exact archive contents and compatibility of the candidate pair are **unverified**. Upstream `main`, `master` and `latest` links describe the inspected sources. Recheck against the selected revisions. Priorities use the [technical review legend](TECHNICAL_REVIEW.md#priority-legend).

## CX-01 — PDFium is a credible candidate for CAD plans

**Finding** — The public interface covers the main rendering and inspection tasks. CAD fidelity and the binding's coverage of edge cases need separate evidence.

**Evidence or technical reasoning** — PDFium [aims to preserve public APIs](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/README.md) and [reviews compatibility changes](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/README). Its [bitmap API][view], [object API][edit] and [character API][text] are complementary. Some calls, including `FPDFPageObj_GetMatrix`, are experimental. The [binding documentation and history][binding] show ongoing releases, dynamic loading, render configuration and page object support. [Safe rendering methods][rustpage] and [clip and origin controls][config] make it a reasonable starting point. Its version-specific features and changes across releases make upgrades a validation event.

The [catalog][fixtures] has solid wall fills, fine strokes, clipped hatching, ASCII labels and a few layers. It does not establish fidelity on plotted hairlines, thousands of repeated blocks, outlined lettering, substituted fonts, transparency, scans or spot colors.

**Impact** — A broken hairline or missing dimension can compromise protection and change connectivity while barely moving a page-wide average.

**Recommendation** — Start with the safe binding. Check each required function against the chosen feature set and DLL exports. Document gaps without bypassing the [workspace unsafe-code lint](../Cargo.toml). After the fixture gate, compare authorized local CAD exports with independent reference views at the same crop, scale, layer and annotation settings. Inspect magnified crossings, dash gaps, line weights, dimension strings, clipping, opaque wipeouts and color patches. Include one dense vector sheet and a flattened or mixed sheet. Record disagreements by feature and location, with private material kept local per [CONTRIBUTING](../CONTRIBUTING.md).

**Priority** — High

**Related** — TR-01, TR-12, TR-23 / D-006, D-008, D-013, D-022

## CX-02 — Alternatives under the interim license rule

**Finding** — Hayro merits a fallback comparison. Copyleft builds are limited to documented, external test or CI validation under D-016.

**Evidence or technical reasoning**

| Candidate | Evidence and trade-off |
|---|---|
| [Hayro](https://github.com/LaurenzV/hayro) | MIT/Apache-2.0 project with a Rust bitmap renderer and a substantial visual regression corpus. Avoids provisioning PDFium. Its [development notes](https://github.com/LaurenzV/hayro#development-state) flag resource exhaustion, speed, API evolution and gaps such as CMYK blending. Verify dependencies, text/path access and tile behavior on this corpus. |
| [MuPDF](https://mupdf.readthedocs.io/en/latest/license.html) | AGPL or commercial. A useful independent rendering comparison. No linking the AGPL build. Commercial procurement would require a separate maintainer and terms review. |
| [Poppler](https://poppler.freedesktop.org/) | [GPL core](https://sources.debian.org/src/poppler/20.09.0-3.1%2Bdeb11u1/debian/copyright/). Useful second opinion on boxes, text and raster results. Expect font and antialiasing differences. No linking. |
| [lopdf](https://github.com/J-F-Liu/lopdf) | MIT PDF document manipulation library. A candidate for dictionary inspection if needed. It would add another parser and agreement checks, without replacing the raster renderer. |

**Impact** — Substituting a renderer affects reproducibility and extraction. Dynamic linking still counts as linking under D-016.

**Recommendation** — Keep the spike focused on PDFium. If distribution, accuracy or resource limits prove unacceptable, run the same cases against Hayro before proposing a change. Document any external comparator, command, version and profile. Resolve disagreements against geometry and the PDF specification. Leave export writing to 0.6.

**Priority** — Medium

**Related** — TR-12, TR-32 / D-010, D-013, D-016, D-018

## CX-03 — Pin the Windows artifact and the binding together

**Finding** — A checksum-verified prebuilt outside Git is a practical spike option. Its checksum binds the bytes to a reviewed selection. Trust in the builder requires separate evidence.

**Evidence or technical reasoning** — [bblanchon/pdfium-binaries][binaries] publishes shared Windows builds, including separate x64 and V8 packages. The [workflow](https://github.com/bblanchon/pdfium-binaries/blob/master/.github/workflows/build.yml) includes patches. [Configuration](https://github.com/bblanchon/pdfium-binaries/blob/master/steps/05-configure.sh) ties XFA to the V8 switch and [staging](https://github.com/bblanchon/pdfium-binaries/blob/master/steps/07-stage.sh) places the DLL in `bin/`. A concrete pairing to investigate is `pdfium-render =0.9.7`, explicit `pdfium_8179` and `thread_safe` with defaults disabled, and `pdfium-win-x64.tgz` from `chromium/8179`. The [release notes][binding], [feature list](https://docs.rs/crate/pdfium-render/0.9.7/features) and [binary release history](https://github.com/bblanchon/pdfium-binaries/releases) support this mapping. This is an example, with no claim that it is the current security choice. Prefer a reviewed, patched matching pair at execution time.

**Impact** — A moving release link, an unexpected DLL on the search path or a mismatched symbol set invalidates results and can expose the process to untrusted code.

**Recommendation**

1. After [maintainer approval](AI_WORKFLOW.md#3-human-approval-gates), review builder revision, patches, upstream commit, build flags, CI logs and available provenance. Select non-V8 x64 for an MSVC x64 process. Verify actual V8/XFA state, backend, imports and runtime requirements. If provenance is insufficient, evaluate a controlled source build with recorded toolchain and patch set.
2. Record release tag, versioned asset URL and ID, target, archive SHA-256, DLL SHA-256, license inventory, crate version, feature set and lockfile identity in reviewed metadata. Authenticate the expected digest independently where possible. Fetching a fresh checksum from the same mutable source on every run gives weak protection. No specific digest or signature was verified here.
3. Provision manually or in an approved CI setup step. Verify before extraction, reject escaping paths and links, stage in a protected versioned directory outside the repository, and verify the DLL again before use. No runtime downloader. Use [`Pdfium::bind_to_library`][binding] with the verified absolute path. Restrict dependent DLL searches per [Microsoft guidance](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-security). No fallback to the current directory, system search or a document-supplied path.
4. Test offline on a clean Windows host. Check actual loaded module identity, missing runtime, wrong architecture, altered bytes and missing symbols. Reject failures before accepting a job. Keep DLLs, archives and generated outputs out of Git. CI caching, packaging and redistribution need their own review. This trial establishes no other platform support.

**Priority** — High

**Related** — TR-12, TR-17 / D-002, D-012, D-013

## CX-04 — Review the contents of the native build before linking

**Finding** — The packaging project's MIT label cannot establish D-016 compliance for the DLL. The full dependency inventory remains unverified.

**Evidence or technical reasoning** — The [binding manifest](https://docs.rs/crate/pdfium-render/0.9.7/source/Cargo.toml) declares MIT OR Apache-2.0. [PDFium's license](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/LICENSE) includes BSD-style conditions requiring the copyright, conditions and disclaimer in binary distribution materials and restricting endorsements. Preserve the complete applicable texts. The packager's [license collector](https://github.com/bblanchon/pdfium-binaries/blob/master/steps/08-licenses.sh) identifies components from build data, handles known names and warns on unknown ones. It can collect AGG, FreeType, HarfBuzz, ICU, Little CMS, OpenJPEG, libjpeg-turbo, PNG and zlib notices among others. This list is conditional.

**Impact** — A Rust dependency scan misses native code inside the DLL. Keeping the DLL external to Git does not settle the linking rule or bundled distribution rights.

**Recommendation** — Check the selected build graph, patches, embedded fonts/data, runtime libraries, archive `LICENSE`, `licenses/` and warnings against each source version. Record component, license choice, notices, required credits and review status. For [FreeType](https://freetype.org/license.html), verify the permissive FTL option and credit where applicable. For [libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo/blob/main/LICENSE.md), check IJG acknowledgment and BSD terms. Audit the resolved Cargo graph separately. Hold linking for unresolved or copyleft-only entries. Obtain explicit approval before redistribution and ship required notices with every approved package. Leave D-010 open.

**Priority** — High

**Related** — TR-12, TR-32 / D-010, D-013, D-016

## CX-05 — Physical page size can be wrong even when pixels match

**Finding** — The clockwise convention is supported by the specification and implementation. The bigger risk is silent loss of `/UserUnit` or inherited boxes.

**Evidence or technical reasoning** — [ISO 32000-1, §7.7.3.3 Table 30 and §7.7.3.4][iso] defines clockwise rotation in multiples of 90°, inheritable box and rotation entries, and a page-specific positive UserUnit with default 1, in multiples of 1/72 inch. [`FPDFPage_GetRotation`][edit] reports quarter turns. [`CPDF_Page`][page] resolves ancestors, falls back to MediaBox for an empty CropBox, intersects boxes and swaps dimensions for odd quarter turns. Its size calculation uses the resulting box directly. [The individual getters](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/fpdfsdk/fpdf_transformpage.cpp) read the leaf dictionary, while [`FPDF_GetPageBoundingBox`][view] reports the effective intersection. A missing direct value can coexist with an inherited crop.

I found no public UserUnit getter in the reviewed page APIs. [pypdfium2 documents the same limitation](https://pypdfium2.readthedocs.io/en/stable/_modules/pypdfium2/_helpers/page.html). In [`page.rs`][setup] the writer divides box lengths by the unit. For `apartment-userunit2`, a raw width near 595.28 user units corresponds to 1190.55 physical points. At 150 DPI the expected width is 2480 px. Ignoring the unit yields 1240 px. Forcing the expected width into a fit operation can conceal that error.

**Impact** — Incorrect physical size corrupts material scale, raster registration and export alignment.

**Recommendation**

- Inspect before consulting truth. Record raw, inherited and effective boxes, rotation, unit and source, PDFium sizes and derived physical dimensions separately. Probe a unit-1/unit-2 pair to determine whether the selected build applies the unit. If needed, evaluate an approved read-only parser resolving indirect values and page inheritance from the same immutable bytes. Default to 1 only on confirmed absence. Report unknown, invalid or conflicting metadata explicitly. Never infer general PDF metadata by scanning bytes or using fixture truth.
- For effective bounds `(L,B,R,T)`, let `u` be UserUnit. Displayed top-left maps to `(L,T), (L,B), (R,B), (R,T)` for 0°, 90°, 180°, 270° respectively. At 90°, user `(x,y)` maps to displayed `u·(y−B,x−L)`. At 270° it maps to `u·(T−y,R−x)`. These agree with the inverse of [`canonical_to_user`][setup]. Confirm with the upper-right closet and lower entrance. Apply no extra render rotation.
- Test missing and inherited CropBox, shifted or negative origins, partial intersection, invalid boxes, non-quarter turns, indirect units and unit extremes. Keep the original values when reporting normalization or rejection. Carry disagreements to 0.5.

**Priority** — Critical

**Related** — TR-23, TR-24 / D-013, D-017, D-023

## CX-06 — Compare the right features to the right ground truth

**Finding** — The label PNG is a semantic map. A black-pixel comparison against all nonzero labels would reward incorrect rendering.

**Evidence or technical reasoning** — [`truth.rs`][truth], [`raster.rs`][raster] and [`scene.rs`](../crates/planpaint-testkit/src/scene.rs) assign floor labels under furniture, text, hatches and swings. The outside label includes the exterior dimension. [`pdf.rs`][writer] draws these marks, leaves room floors unfilled and rounds PDF numbers to four decimals. The [integration tests](../crates/planpaint-testkit/tests/fixtures.rs) verify internal consistency, including identical apartment label maps. They never compare rendered pixels.

**Impact** — A wrong transform, missing layer or shifted wall can pass a coarse whole-page score. A correct image can fail on legitimate interior ink.

**Recommendation** — As the first rendering exercise, process all 11 [catalog entries][fixtures] at both [default DPIs](../crates/planpaint-testkit/src/bin/planpaint-fixtures.rs), 72 and 150. Keep a result for every one of the 22 cases, including failures.

1. Validate `planpaint-fixture-truth` v1, fixture ID, `page_pt`, page metadata and matching `label_maps[].dpi`. Use the in-memory row-major `u16` map or decode the grayscale 16-bit PNG losslessly, interpreting raw sample bytes big-endian. Never use the color preview. Record hashes and verify width, height and sample count.
2. Compute each dimension independently as `max(1, round(length_pt × dpi / 72))` in double precision, positive half ties upward. Compare to truth exactly. A3 landscape should be 1191 × 842 at 72 and 2480 × 1754 at 150. Track the writer's decimal quantization and PDFium float conversion at half-pixel boundaries. Report size discrepancies before any image comparison. Do not resize, auto-register or optimize a shift.
3. Set `s = dpi / 72`. Sample at `((i+0.5)/s, (j+0.5)/s)` with the testkit's half-open even-odd rule. The half pixel locates the sample inside the pixel. Do not translate the image by another half pixel. Rounding the canvas and then stretching content to fit it changes the scale. At 150 DPI the exact A3 width is 2480.315 px. Use the exact scale with the rounded canvas and record any fit-to-bitmap result separately.
4. Clear to opaque white, verify row order, stride, channel order and alpha, then normalize to a consistent RGB view. On these monochrome fixtures use coverage proxy `1 − mean(R,G,B)/255`. Split label 1 into solid interiors and a boundary band. Use a one-device-pixel band on both sides initially. Report dark interior misses, unexpected ink in known clear regions, signed edge displacements and boundary precision/recall at 0, 1 and 2 px. For straight isolated edges interpolate the half-coverage crossing against the analytic edge. Keep gray values and error maps. Record the sensitivity to the cutoff and band. Never excuse a systematic offset by widening the band.
5. Exclude 65535 openings from scoring. Treat 0 as outside and 2 onward as named rooms. Use known clear patches and text anchors by room. Mask legitimate non-wall ink using independent [scene geometry][fixtures] and conservative text windows, reporting excluded area. For a cleaner control, use the existing [writer][writer] with a separate in-memory walls-only scene retaining the same page setup. Score wall IoU there over valid pixels. The control supplements every original render. Leave region segmentation and room IoU to 0.7.
6. Require correct dimensions, orientation, marker exclusion, expected layer changes and stable clear/interior probes. Compare each apartment variant to the base at fixed coordinates with per-feature difference crops. Diagnose font changes separately. Validate the comparison itself with deliberate one-pixel shifts, flipped orientation and the wrong unit. Set numerical acceptance bands only after reviewing baselines per [QUALITY_AND_TESTING §2](QUALITY_AND_TESTING.md).

**Priority** — High

**Related** — TR-08, TR-23, TR-24 / D-006, D-017

## CX-07 — Visibility needs independent positive and negative controls

**Finding** — Cropping, white fills and optional content can change the visible page without changing labels.

**Evidence or technical reasoning** — The [writer][writer] places an 18 × 18 user-unit black square at `(0,0)` before the scene transform when the margin is 36. The crop starts at `(36,72)`. It also wraps only the furniture strokes in `/OC /OC1 BDC` for layered pages. PDFium [selects view or print context](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/fpdfsdk/cpdfsdk_renderpage.cpp) according to `FPDF_PRINTING` and [evaluates optional content](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/core/fpdfapi/page/cpdf_occontext.cpp) using configuration and usage rules.

**Impact** — A hidden piece of furniture could become a false boundary. A render that excludes the marker by accident can still have a shifted origin.

**Recommendation**

| Cases | Independent checks |
|---|---|
| `basic-two-rooms`, `apartment` | Check the off-center partition gap, then the five-room layout, bath hatch, door curves, closet and exterior dimension. Use these as asymmetric anchors in all variants. |
| `apartment-rot90`, `-rot180`, `-rot270` | Require the same displayed layout, upright labels, unchanged anchor coordinates and expected raw box swaps. A round trip through the generator alone cannot establish the sign. |
| `apartment-cropbox`, `-combined` | Confirm `outside_crop_marker`, verify the square exists in the content and project its four corners through the measured transform. Require zero overlap with the visible canvas and clean corner patches in the render. Check all four corners, especially bottom-left at 0° and bottom-right at 270°. Use a separate MediaBox-sized control with the crop expanded on a disposable copy to verify the marker appears. Also compare wall offsets. |
| `apartment-userunit2`, `-combined` | Require the independently derived physical size and matching wall positions. Combined adds 270°, crop, white fill and visible furniture. |
| `apartment-white-bg` | Expect base appearance over white. Repeat on a contrasting clear color to reveal the opaque fill in blank page areas and distinguish it from an unpainted background. |
| `apartment-ocg-visible`, `-ocg-hidden` | Start in default view. Compare visible to base and difference the pair within narrow bands along all five furniture outlines. For example, integrate darkness across the sofa top at x = 180–220 pt, y near 150 pt. Expect a thin stroke only when visible. Verify unchanged controls outside the bands. Check combined against visible. |

Record configuration, usage intent, annotation/form flags and observed visibility. Report unknown effective states explicitly. A default-view pass does not demonstrate arbitrary layer toggling. Later add distinct view/print states and annotation cases before making broader claims.

**Priority** — High

**Related** — TR-22, TR-23 / D-013, D-017, D-022

## CX-08 — Tiling must preserve one global transform

**Finding** — A whole-page reference is valuable where safe. A bounded tile destination must receive an exact window into the same page.

**Evidence or technical reasoning** — [`FPDF_RenderPageBitmapWithMatrix` implementation][sdk] starts with [the page display transform][page] and appends the supplied matrix. [`PdfRenderConfig`][config] distinguishes origin offsets from custom transforms. Clipping or a custom transform disables form-data rendering. [Binding configuration source](https://docs.rs/pdfium-render/latest/src/pdfium_render/pdf/document/page/render_config.rs.html) also applies scale when composing the matrix. A clip alone does not prove bounded allocation.

**Impact** — Reapplying crop or rotation, scaling the offset twice, fitting each tile independently or losing form data yields shifted objects, seams or missing content.

**Recommendation**

- Use the same matrix path for whole and tiled references. If the displayed PDFium unit is raw, set `k = UserUnit × dpi / 72`. If already physical, use `k = dpi / 72`. For a tile whose expanded global pixel origin is `(x0,y0)`, the desired additional mapping is `(k·x−x0, k·y−y0)`. Set an explicit local clip covering the destination. Keep extra rotation zero. Validate the final composed matrix on three non-collinear points. Use fixed output dimensions with no implicit rescaling when supplying the complete transform.
- Render into a preallocated tile via [`render_into_bitmap_with_config`][rustpage]. As a separate integer-fit comparison, [`FPDF_RenderPageBitmap`][view] supports negative start offsets, full-canvas size and a tile-sized bitmap. [`set_origin`][config] corresponds to this path. Do not combine that offset with a custom matrix. Test form behavior separately and report unsupported combinations.
- Try 1024 and 2048 px cores, an odd size, and zero versus 2–4 px overlap. Clip expansion at the page boundary. Clear each target identically, discard the halo, stream cores once and check for holes or duplicate pixels. Compare stitched output against the same-profile whole page for every safe case. Record exact equality, differing pixel count, maximum channel error, heat maps and seam-band versus interior errors. Stress text, curves, transparency and hatches across joins. Increase overlap experimentally. Persistent seams require investigation.
- If a full image is unsafe, compare overlapping windows and shifted grids at identical global coordinates. Report the absence of a full reference. Keep a bounded output queue and measure repeated traversal and decoding costs.

**Priority** — High

**Related** — TR-07, TR-12, TR-15, TR-21 / D-013, D-017, D-026

## CX-09 — Bitmap limits depend on the allocation path

**Finding** — A0 at 600 DPI exceeds signed 32-bit byte capacity. The reviewed native and Rust paths have different checks.

**Evidence or technical reasoning** — [PDFium bitmap creation][sdk] takes signed integer dimensions and stride. [`CFX_DIBitmap::CalculatePitchAndSize`](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/core/fxge/dib/cfx_dibitmap.cpp) checks the pitch × height product as unsigned 32-bit. In the reviewed [Rust bitmap source](https://docs.rs/pdfium-render/latest/src/pdfium_render/pdf/bitmap.rs.html), `PdfBitmap::from_bytes` checks an `i32` stride multiplied by height. A0/600 at 4 bytes per pixel needs 2,231,905,368 bytes, above 2,147,483,647 and below 4,294,967,295. The borrowed-buffer path rejects that product. Native allocation success is unverified.

Calculated landscape sizes use [paper dimensions](https://support.hp.com/us-en/document/bpq04022), nearest integer per axis from `mm × dpi / 25.4`, and tightly packed 4-byte pixels. MiB = bytes / 2²⁰.

| Sheet in mm | 150 DPI pixels · MiB | 300 DPI pixels · MiB | 600 DPI pixels · MiB |
|---|---:|---:|---:|
| A3 420 × 297 | 2480 × 1754 · 16.6 | 4961 × 3508 · 66.4 | 9921 × 7016 · 265.5 |
| A1 841 × 594 | 4967 × 3508 · 66.5 | 9933 × 7016 · 265.8 | 19866 × 14031 · 1063.3 |
| A0 1189 × 841 | 7022 × 4967 · 133.1 | 14043 × 9933 · 532.1 | 28087 × 19866 · 2128.5 |

**Impact** — A second full-size conversion doubles the pixel storage. A hypothetical 19 bytes/pixel pipeline (two color buffers, u32 labels, f32 distances and three byte planes) needs about 1.23/4.93 GiB for A1 and 2.47/9.87 GiB for A0 at 300/600. These exclude document data, caches, temporary transparency groups and allocator overhead. A 2048² color tile alone is 16 MiB. Tiling bounds the output buffer only.

**Recommendation** — Check finite positive dimensions, offsets, integer conversions, actual padded stride, products, tile count, concurrent buffers and job budget with checked wide arithmetic before allocation. Report overflow, budget skip, allocation failure and render failure separately. Never bypass checked constructors. The [testkit cap][raster] of 150,000,000 pixels excludes A1 and A0 at 600 DPI. Use PDF-only inputs and local analytic checks there. Keep truth generation out of memory measurements. Leave analysis-DPI selection to 0.7.

**Priority** — High

**Related** — TR-12, TR-15, TR-16 / D-013, D-026

## CX-10 — One worker and a complete render record

**Finding** — Serialization addresses concurrent access. Repeatable output also depends on build, fonts, rendering options and page state.

**Evidence or technical reasoning** — [PDFium's header][view] requires single-thread access or external serialization. [The binding][binding] describes mutex protection with `thread_safe`. The [writer][writer] references Helvetica without embedding a font program, so substitution is a variable even for synthetic inputs.

**Impact** — Concurrent calls, late handle destruction, font differences or an unnoticed upgrade could invalidate comparisons and derived analysis.

**Recommendation** — Follow D-013. One dedicated worker owns initialization, document bytes, handles, page loading, extraction, rendering, cleanup and shutdown. Pass owned results only. Bound queued work. Check cancellation before page load and between tiles or extraction batches. Measure worst cancellation delay. A blocked native call may outlast a cancellation request. Use process-level time and memory limits for untrusted stress trials per [SECURITY](../SECURITY.md). A thread alone provides no crash isolation.

Record source hash, page index, raw and effective geometry, transforms, DPI, dimensions, backend, DLL revision and hash, binding and features, OS/CPU, font environment, color handling, byte order, clear color, alpha, smoothing, annotation, form, OCG, print and tile settings. Repeat on the same page, after reopening, in fresh processes and in reversed tile order. Hash normalized row-major active pixels without padding or timestamps. Reassemble in canonical order or hash fixed global blocks for streaming. Investigate same-profile mismatches. Report inter-build and cross-host differences separately. Monitor upstream fixes, review upgrades promptly, rerun fixture and stress comparisons, preserve old results and invalidate affected caches.

**Priority** — High

**Related** — TR-12, TR-17, TR-19, TR-25 / D-013, D-019, D-020

## CX-11 — Extracted objects are evidence of geometry

**Finding** — PDFium offers useful paths and character positions. Visible boundaries and semantic text runs still require validation.

**Evidence or technical reasoning** — [Object and path functions][edit] expose segments, draw modes, transforms and nested forms. [Clip APIs](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdf_transformpage.h) expose additional geometry. [Text APIs][text] return character origins and boxes in PDF user space and warn about text outside the crop. The [writer][writer] emits clipped hatch strokes extending beyond the bath, Bézier door arcs, flipped text matrices, an optional opaque background and possibly hidden strokes. [Truth v1][truth] has strings, baseline starts and sizes. It lacks glyph outlines and text bounds.

**Impact** — Treating every path as a visible wall or every character box as a protection mask introduces false barriers and missed labels.

**Recommendation**

- Walk `FPDFPage_CountObjects/GetObject` and recurse through `FPDFFormObj_CountObjects/GetObject` with depth, object and segment limits. For paths, use `FPDFPath_CountSegments/GetPathSegment` and `FPDFPathSegment_GetType/GetPoint/GetClose`. Keep subpaths, cubic controls, closure, fill rule, stroke width, dash, paint and clip state where available. Compose local, enclosing form and page transforms once. Check whether the wrapper already transformed coordinates. Compare canonical filled wall outlines, a swing and the clipped hatch to the scene. Count segments separately from objects.
- Use `FPDFText_LoadPage`, `FPDFText_CountChars`, `FPDFText_GetUnicode`, `FPDFText_GetCharOrigin` and `FPDFText_GetCharBox`. Preserve raw order and mapping failures. Group by baseline, orientation and spacing, and document whitespace normalization. Transform each box corner, compare the first real glyph origin with the expected baseline and check effective size after scaling. Verify LEFT/RIGHT and all seven apartment strings, including `A=12.5 m2` and `9.00 m`. Test missing mappings, outlined characters, nested forms and a scan separately.
- Record extracted versus visible counts on the OCG pair and crop controls. Flag unresolved clipping, layer membership, overpainting, duplicate or invisible text and unsupported operations. Preserve provenance and confidence. Fall back to raster evidence for uncertain or absent data. Measure extraction time and memory apart from rendering on a hatch-heavy case.

**Priority** — High

**Related** — TR-01, TR-18, TR-23 / D-008, D-013, D-017, D-022

## CX-12 — Measure Windows process peaks in isolated trials

**Finding** — A process reused across sheet sizes cannot attribute a lifetime peak to the current page. Timing only a warm tile misses startup and per-page traversal.

**Evidence or technical reasoning** — Windows [GetProcessMemoryInfo](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo) with [PROCESS_MEMORY_COUNTERS_EX](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex) exposes `PeakWorkingSetSize` for peak resident bytes and `PeakPagefileUsage` for peak process commit. `PrivateUsage` is current private commit. Sparse samples can miss transients. [QueryPerformanceCounter](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps) provides a high-resolution interval timer.

**Impact** — Memory reuse, startup, different drawing density and full-page copies can obscure the trade-off between whole and tiled rendering.

**Recommendation**

1. Cross the nine CX-09 cells with whole and streaming modes, including both tile sizes. Use the same content family per sheet across DPI and modes. The catalog covers A4/A3 only. Prepare deterministic A1/A0 PDFs separately using the existing scene/writer facilities, spreading repeated geometry over actual sheet dimensions. Record segment, text and image counts. Include a fixed-complexity control and a dense hatch case (10⁵–10⁶ segments where feasible). Mark any synthetic enlargement. A small drawing on a mostly empty sheet measures little about CAD traversal.
2. Pin a release build, hardware, available RAM, Windows build, power profile, renderer, fonts and flags. Run one job at a time. Rotate case order across rounds. Use a fresh child per input, mode, DPI and repetition. Distinguish process-cold from disk-cache-cold. Report the actual cache conditions.
3. Record at least five independent first-page trials per feasible cell. For warm trials use five fresh children, each with one untimed full-page pass followed by three measured passes reusing the loaded page, with every tile rendered again. Disable application result caching. Keep first and warm distributions separate. Use a monotonic timer around library initialization, input/open, page load, inspection, allocation/clear, full rendering including all tiles, copy/stitch or streaming sink, and cleanup. Report end-to-end wall time too. Measure extraction, comparison, hashing and PNG encoding separately. Use the same consuming sink for both render modes.
4. Use an external observer or reviewed safe wrapper. Read baseline working set and commit, then the two OS peak counters before child exit via a completion handshake. Report absolute peaks in MiB including startup and, for warm trials, warm-up. Keep the controller, generation, reference image and diff buffers out of the measured child. Separate phase-specific trials if attribution matters. Never subtract two lifetime peaks to estimate phase consumption.
5. Publish raw observations, sample counts, median and range, worst peak resident and commit, time per page, megapixels/s, tile count, overlap, correctness result and failures. Show explicit skipped cells with predicted bytes and violated limit. Apply an agreed timeout and memory ceiling. Skip unsafe whole-page trials while still measuring tiled output. Compare speed only for fidelity-qualified rows.

**Priority** — High

**Related** — TR-12, TR-15, TR-23 / D-006, D-012, D-013, D-026

[iso]: https://udp.adobe.io/document-services/docs/assets/35e4369068f86065372c18787171a17e/PDF_ISO_32000-1.pdf#page=87
[page]: https://pdfium.googlesource.com/pdfium/+/refs/heads/main/core/fpdfapi/page/cpdf_page.cpp
[view]: https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdfview.h
[sdk]: https://pdfium.googlesource.com/pdfium/+/refs/heads/main/fpdfsdk/fpdf_view.cpp
[edit]: https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdf_edit.h
[text]: https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdf_text.h
[binding]: https://docs.rs/pdfium-render/0.9.7/pdfium_render/
[rustpage]: https://docs.rs/pdfium-render/0.9.7/pdfium_render/prelude/struct.PdfPage.html
[config]: https://docs.rs/pdfium-render/0.9.7/pdfium_render/prelude/struct.PdfRenderConfig.html
[binaries]: https://github.com/bblanchon/pdfium-binaries
[fixtures]: ../crates/planpaint-testkit/src/fixtures.rs
[setup]: ../crates/planpaint-testkit/src/page.rs
[writer]: ../crates/planpaint-testkit/src/pdf.rs
[truth]: ../crates/planpaint-testkit/src/truth.rs
[raster]: ../crates/planpaint-testkit/src/raster.rs

## Agreement and disagreement with TECHNICAL_REVIEW.md

I agree with TR-12's candidate, worker and pinning direction, TR-15's memory concern, TR-23's fidelity matrix, TR-24's coordinate convention and TR-32's license constraint. I disagree with three stronger claims.

- **TR-01** overstates the precision of text protection and visible boundaries. The clipped hatch and hidden furniture provide immediate counterexamples to treating extracted geometry as visible ink (CX-11).
- **TR-12** ranks CAD fidelity before a representative comparison. The current tests verify the generator only (CX-01, CX-06). Hayro's documented corpus warrants consideration if PDFium fails its gates.
- **TR-12** describes matrix rendering as necessary for tiling. Negative origins also support integer-fit tiles. The matrix remains preferable for preserving exact DPI. The 32-bit limit depends on the allocation path (CX-08, CX-09).

I have no disagreement with the recorded decisions. The UserUnit gap is an implementation risk for D-017. It does not justify changing the coordinate convention.

## Recommended implementation and testing plan for Task 0.4

1. **Prerequisites** — Obtain the native dependency decision, review the selected pair and notices, confirm offline loading and agree on resource limits. Follow [spike rules](../spikes/README.md). Keep future work disposable and isolated under `spikes/`.
2. **First rendering gate** — Inspect independently and render all 22 fixture/DPI cases. Produce per-case expected and observed metadata, wall and anchor diagnostics, crop and OCG controls, and difference images. Retain failures and distinguish generator, binding, renderer and comparison errors. Do not claim physical-size support from truth-supplied dimensions.
3. **Capability checks** — Compare tiled and whole results, extraction overlays, repeated hashes, cancellation and failure handling. Test inherited boxes, nested forms, fonts, dense hatches and authorized private plans. Document unsupported states and fallback behavior.
4. **Measurements** — Run the Windows matrix with safe skips. Record methodology, raw numbers, dependency rationale, license inventory, limitations and a supported/conditional/unsupported verdict per capability in the future spike's `RESULTS.md`. Feed evidence to 0.5, 0.7 and the D-013 review. Leave ADR decisions to maintainers.

## Decisions that need the maintainer

- Approve or decline the prebuilt source, exact build/binding pair, provenance evidence, licensing review and update owner. Decide separately whether any later redistribution is permitted.
- Confirm the Windows test target and memory, time and cancellation budgets. D-012 remains open for the supported platform matrix.
- If PDFium cannot expose UserUnit or inherited metadata reliably, authorize a justified secondary parser trial or define which inputs must be reported unsupported.
- Select the reference view, annotation/form expectations, permitted private comparison set and treatment of encrypted or restricted inputs. Review measured tolerances before adopting release criteria.
- After evidence is available, decide whether D-013 can advance, needs further testing or warrants an alternative comparison. D-010 remains a separate license decision.
