# Technical Review — PlanPaint Engine Documentation (Pre-Phase 0)

- **Status:** Review / proposal. Nothing in this document changes an existing decision. Every recommendation that would change or add a decision is marked **ADR required** and needs maintainer approval.
- **Date:** 2026-12-16
- **Scope:** `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `.gitignore`, and all files under `docs/`.
- **Reviewer role:** architecture and Rust engineering lead (AI-assisted review).
- **Outcome (2026-12-16):** the maintainer approved the recommendations. They are recorded in `DECISIONS.md`: accepted now are D-007, D-014 (amended), D-016, D-022, D-023, D-025; direction-approved and awaiting Phase 0 evidence are D-013, D-017 to D-021, D-024, D-026. The low-priority document conflicts (TR-10d/f/g/h/i/j/k/l) and TR-30/TR-31 are fixed.

---

## 0. Summary

The documentation is unusually disciplined for a pre-code project. Its core shape is sound: ports-and-adapters, headless-first, detection kept separate from classification and approval, quality metrics before optimization, and a written AI-workflow contract. None of that needs to be redone.

The biggest weaknesses are not in the layering. They are in **domain assumptions that the layering hides**:

1. **Raster-only region detection** (Spec §5.2) ignores the vector and text content that most architectural PDFs contain. That content is the most accurate source of walls and room labels the engine will ever have.
2. **PDF export is never scheduled**, although it is an MVP acceptance criterion. The export strategy (overlay, underlay, or raster) decides how well lines are preserved, so it is an architecture decision, not just an implementation detail.
3. **The mask/region storage model** (one full-page PNG per region) and **region identity across re-analysis** are not designed. They will drive memory use, GUI interactivity, undo/redo, and history replay.
4. **Drawing scale (1:50, 1:100…)** is missing from the domain, so material texture scale has no physical meaning.
5. **The crate layout is larger than Phase 0/1 needs**, has a `core` vs `application` overlap, and uses a crate name (`core`) that clashes with Rust's built-in `core` crate.

Findings are numbered `TR-NN`. Section 11 lists everything that needs your approval. Section 12 proposes a Phase 0 plan.

### Priority legend

| Priority | Meaning |
|---|---|
| **Critical** | If ignored, likely forces an expensive rewrite or blocks the MVP acceptance criteria. |
| **High** | Hurts quality, safety, or maintainability a lot. Resolve before the affected phase starts. |
| **Medium** | Should be resolved, but can be handled within the phase where it comes up. |
| **Low** | Hygiene or clarity. |

---

## 1. Architectural weaknesses and missing components

### TR-01 — No vector/text extraction path; detection is raster-only
- **Problem:** Spec §5.2 says "Detect candidate enclosed regions from rendered page imagery." Ports list only `PageRenderer` and `RegionDetector`. Most architectural PDFs are CAD exports containing exact vector paths (walls, hatches, door arcs) and real text objects (room names, areas, dimensions). The current design rasterizes that away and then tries to recover it with image processing.
- **Why it matters:** Vector geometry gives exact boundaries with no anti-aliasing ambiguity. Text objects let the engine (or an agent) classify rooms at almost zero token cost ("KITCHEN" sits inside region 12). They also give exact protection masks for text and dimensions. Adding a vector path later means changing the analysis port, the region model, and the confidence model, which is an expensive retrofit.
- **Recommendation:** Make analysis **hybrid by input**. Add a `PageContentInspector` (name TBD) port that returns, where available, vector path segments, text runs with bounding boxes, image objects, and optional-content (layer) membership, all in canonical page space. Raster detection stays as the fallback for scanned or flattened PDFs, and as a cross-check. Raster-only is still fine for the MVP, but the **port and region model must allow vector-derived evidence from day one** (for example, `RegionEvidence { source: Raster | Vector | Text | Manual, ... }`).
- **Priority:** Critical. **ADR required:** Yes (amends Spec §5.2 and the port list).

### TR-02 — Drawing scale and real-world units are missing from the domain
- **Problem:** Materials have `"scale": 1.0` with no unit. Nothing records that the sheet is 1:100 or how page millimetres map to real millimetres.
- **Why it matters:** Texture realism (plank width, tile size) depends on physical scale. Without it, every plan needs manual scale tuning, and batch material profiles can't be reused across plans. Area reports in m² (useful for agents and validation) are also impossible.
- **Recommendation:** Add a per-page (or per-viewport) `DrawingScale`: a ratio plus a source (`declared`, `detected_from_title_block`, `calibrated_from_dimension`, `manual`). Define material scale in real-world units (for example, a texture tile represents 1.2 m × 0.2 m). Allow several viewports per page with different scales (common on sheets with details).
- **Priority:** High. **ADR required:** Yes (domain model plus material schema).

### TR-03 — "Region = connected component" will fragment rooms; no region hierarchy
- **Problem:** Furniture outlines, text, and symbols inside a room form closed sub-regions. A connected-component detector produces a room with holes plus many small islands. The spec correctly says not to assume components are rooms, but the data model has no way to say "this floor region includes these enclosed sub-regions."
- **Why it matters:** Users almost always want the floor texture to continue under furniture outlines, with the outlines drawn on top. Without containment, agents must reason about and paint dozens of fragments per room, which costs tokens and causes errors.
- **Recommendation:** Store a **containment tree** of regions (parent/child, with holes), plus a `fill_policy` on paint operations (`include_enclosed_children`, `exclude_children`, or an explicit list). Combine with TR-22 (multiply compositing) so lines and text stay visible without per-pixel protection masks in the common case.
- **Priority:** High. **ADR required:** Yes (region model).

### TR-04 — Gap closing / door openings have no user or agent primitive
- **Problem:** Doors are deliberate gaps in walls. Flood-fill and connected components leak between rooms through door openings. Phase 2 mentions "conservative gap analysis" but there is no correction primitive besides split/merge.
- **Why it matters:** Leakage between rooms is the main failure mode of plan coloring. Split operations that work on masks are hard to express for an agent.
- **Recommendation:** Add a first-class **barrier** edit: a line segment or polyline in page space that acts as a virtual wall before segmentation. It is cheap for an agent (two points), exact for a human, deterministic, and replayable. Auto-detected gap candidates (door-arc detection, endpoint pairs within wall-thickness distance) should be emitted as *proposed barriers* that need approval, matching the D-005 philosophy.
- **Priority:** High. **ADR required:** Yes (adds an edit operation type to the history model).

### TR-05 — "Approval" is a named concept with no mechanism
- **Problem:** Spec §5.3 separates detection, classification, approval, and rendering, but nothing says who approves, how, or what happens with low-confidence regions in an agent-only session.
- **Why it matters:** This is the safety boundary of the whole product. If it isn't explicit in the application API, each adapter will invent its own version, and the MCP adapter will most likely auto-approve.
- **Recommendation:** Define an `ApprovalPolicy` in the application layer, for example `require_explicit`, `auto_if_confidence_at_least(x)`, or `auto_for_classes([...])`, set per project and per session. Paint operations on unapproved regions fail with a typed error unless the policy allows them. Record approvals in history with the actor (`human`, `agent:<client-name>`, `rule:<profile>`).
- **Priority:** High. **ADR required:** Yes.

### TR-06 — No concurrency / single-writer model for projects
- **Problem:** CLI, MCP server, and a future GUI may open the same project directory at the same time. No locking or conflict model is defined.
- **Why it matters:** Two writers corrupt history and break the atomic-write guarantee. This is very likely in practice: an agent runs through MCP while a human inspects through the CLI.
- **Recommendation:** Single-writer lock file (`.planpaint/lock` with PID, host, and timestamp, plus stale-lock handling). Readers are always allowed. Writes go through a monotonically increasing project revision with optimistic concurrency checks (`expected_revision`) on mutating use cases.
- **Priority:** High. **ADR required:** Yes (small).

### TR-07 — No shared raster/mask type layer
- **Problem:** `vision`, `rendering`, `pdf`, and `storage` all handle pixel buffers, masks, and label maps, but there is no crate for these types, and the domain must stay free of `image` and OpenCV types.
- **Why it matters:** Without a shared type crate, each crate converts buffers (extra full-resolution copies, see TR-15), and the OpenCV-free boundary is hard to enforce.
- **Recommendation:** A small, dependency-light `planpaint-raster` crate: `Gray8`, `Rgba8`, `Mask` (bit or byte), `LabelMap` (u32), tiles/views, and typed coordinates. Adapters convert at their edges only. The domain may depend on it, or it can sit next to the domain; decide in the crate ADR (TR-11).
- **Priority:** High. **ADR required:** Yes (part of crate structure).

### TR-08 — Missing evaluation harness and fixture generator as components
- **Problem:** QUALITY_AND_TESTING defines good metrics (IoU, boundary F-score, spill pixels), but no component owns them, and fixtures are described as files.
- **Why it matters:** Quality-first (D-006) only works if metrics are a first-class, versioned tool. Binary fixtures also run into `.gitignore` (TR-30) and licensing.
- **Recommendation:** A `planpaint-testkit` crate (dev-only) with (a) a **deterministic synthetic plan generator** that writes PDFs plus ground-truth masks from code (rooms, door gaps, furniture, text, hatches, rotation, CropBox, UserUnit, OCGs, white background rectangles), and (b) metric functions plus a report format. Synthetic fixtures are then generated, not committed, and are licence-free by construction.
- **Priority:** High. **ADR required:** No (tooling), but record it in TASKS.

### TR-09 — Missing cross-cutting concerns: observability, events, color management
- **Problem:** "Structured logging" and "progress and event reporting" are mentioned but not designed. Color management (sRGB vs CMYK sources, blending space, output ICC) is not mentioned at all.
- **Why it matters:** A GUI needs push events, not polling. Blending in gamma vs linear space visibly changes results and is part of determinism. CMYK and spot-color PDFs render differently depending on the conversion.
- **Recommendation:** Use `tracing` for logs and spans (a lightweight, de-facto standard). Define an application-level `EventSink` port (job progress, project-changed, revision-committed) that the CLI prints, MCP maps to notifications, and a GUI subscribes to. Decide the working color space in Phase 0: sRGB-encoded 8-bit, with blend math documented. Recommendation: multiply in sRGB-encoded space for solid fills (matches the PDF Multiply blend mode, so raster and PDF exports agree); revisit for textures.
- **Priority:** Medium. **ADR required:** Yes for color space; no for `tracing`.

---

## 2. Conflicts and inconsistencies between documents

| ID | Conflict | Documents | Recommendation | Priority | ADR? |
|---|---|---|---|---|---|
| **TR-10a** | **PDF export is an MVP acceptance criterion** (Spec §9.7 "aligned PDF overlay") but no roadmap phase schedules it. Phase 3 lists only PNG/TIFF; Phase 0 only "compares" strategies. | SPEC §9, ROADMAP | Add "PDF overlay export + reopen validation" to Phase 3 (after the Phase 0 spike decides the strategy). | **Critical** | Roadmap change (approval) |
| TR-10b | Your brief states "Rust is the primary language" as a principle, but **D-007 is only PROPOSED**. | DECISIONS, brief | Promote D-007 to ACCEPTED, keeping the native-dependency strategy as a separate open item. | Medium | Yes (status change) |
| TR-10c | Your brief calls MCP a **first-class** interface, but MCP is Phase 4, after painting is built. The application API will be shaped by the CLI only. | ROADMAP, brief, D-004 | Keep the full MCP server in Phase 4, but add a **thin MCP vertical slice** (open/inspect/list regions) at the end of Phase 2 so the DTOs are validated by an agent consumer early. | High | Roadmap change |
| TR-10d | Workspace creation is in **Phase 0** (TASKS) and **Phase 1** (ROADMAP). | TASKS, ROADMAP | Phase 0: throwaway `spikes/` plus a minimal workspace skeleton only. Phase 1: real crates and CI. | Low | No |
| TR-10e | ARCHITECTURE says adapters call **`application`** use cases, and also defines **`core`** as "public facade". It's unclear which one adapters depend on. The diagram draws "Render/material engines" *below the Vision adapter*, which suggests rendering depends on vision. | ARCHITECTURE §1, §3 | See TR-11: one facade crate, explicit allowed-dependency table, corrected diagram. | High | Yes |
| TR-10f | The source-of-truth reading lists differ: AI_WORKFLOW (6 files), CONTRIBUTING (4 files), README (no PROJECT_STATUS). FILE_FORMATS and QUALITY_AND_TESTING aren't required reading for agents, yet they constrain implementation. | AI_WORKFLOW, CONTRIBUTING, README | Define one canonical reading list in AI_WORKFLOW and have the others link to it. | Low | No |
| TR-10g | **Status is tracked in two places** (TASKS "Current status" and PROJECT_STATUS). They will drift. | TASKS, PROJECT_STATUS | PROJECT_STATUS = phase and handoff; TASKS = task list only. Remove the status header from TASKS. | Low | No |
| TR-10h | FILE_FORMATS region example gives `bounds` a `coordinate_space`, but `centroid` is a **bare `[x, y]`**, which violates ARCHITECTURE §5 ("never pass ambiguous bare [x, y]"). | FILE_FORMATS, ARCHITECTURE | Every geometric value carries its space, or the containing object declares one space for all its fields. | Medium | Part of the format ADR |
| TR-10i | TASKS Phase 0 says "Resolve D-009 through D-013"; D-009 (GUI) must **not** be resolved before the Phase 6 prototype, per ROADMAP and D-009 itself. | TASKS, D-009 | Change to "Resolve D-010, D-012, D-013; D-009 stays deferred." | Low | No |
| TR-10j | Spec §5.7 requires a **timestamp** in operation records and also **reproducible** replay. Timestamps make files differ byte-for-byte. | SPEC §5.7 | Keep timestamps as metadata excluded from content hashes and replay comparisons. Document this. | Low | No |
| TR-10k | ARCHITECTURE §6: "Immutable source document (**or a managed copy**)". FILE_FORMATS: copy at `source/original.pdf`, and the project "should be relocatable". Only a copy is relocatable. | ARCHITECTURE, FILE_FORMATS | Managed copy by default, with a SHA-256 recorded. A "reference only" mode is optional and explicitly non-relocatable. | Medium | Format ADR |
| TR-10l | ROADMAP Phase 5 adds a "contribution guide", which already exists. | ROADMAP | Reword to "contribution guide update + issue templates." | Low | No |
| TR-10m | Spec §5.7 puts undo/redo in the core model, but Spec §9 MVP criteria don't require it, while ROADMAP Phase 3 includes it. | SPEC, ROADMAP | Fine as-is (Phase 3 ⊂ MVP), but the *history model* must be designed in Phase 1 because the project format depends on it (TR-25). | Medium | Covered by TR-25 |

---

## 3. Proposed Rust crate structure

### TR-11 — Too many crates too early; overlapping and misleading names
- **Problem:**
  1. Ten library crates plus two apps before any code exists. `automation` and `plugin-api` have no Phase 0–3 content. Empty crates create false API promises and maintenance overhead.
  2. `core` overlaps with `application` ("re-exports use cases") and risks becoming the dumping ground the doc warns about.
  3. **Naming a crate `core` conflicts with Rust's built-in `core` crate** in the extern prelude. It forces renames in every dependent `Cargo.toml` and confuses tooling. The other generic names (`domain`, `storage`, `pdf`) are unpublishable on crates.io and ambiguous in diagnostics.
  4. Adapters are named by role, not technology (`pdf`, `storage`), which makes a second backend (for example a pure-Rust PDF renderer) awkward.
  5. Where ports are defined is unspecified (domain? application?).
- **Why it matters:** Crate boundaries are the hardest structure to change once external users or GUI code depend on them.
- **Recommendation (proposal):**

  ```text
  crates/
    planpaint-domain        # entities, invariants, typed coordinates, edit/operation types. No I/O.
    planpaint-raster        # buffers, masks, label maps, tiles (TR-07). Minimal deps.
    planpaint-application   # use cases + PORT TRAITS + job/event/approval models.
    planpaint-vision        # Rust-native analysis (depends on raster, domain).
    planpaint-render        # deterministic compositing, materials application.
    planpaint-pdf-pdfium    # adapter: PDFium import/render/inspect.
    planpaint-pdf-export    # adapter: overlay writer (technology decided in Phase 0).
    planpaint-store-fs      # adapter: directory project format, DTOs, migrations.
    planpaint               # facade: wires adapters, the ONE crate apps/GUI depend on.
    planpaint-testkit       # dev-only: synthetic fixtures + metrics (TR-08).
  apps/
    planpaint-cli
    planpaint-mcp           # added at the Phase 2 thin slice (TR-10c)
  xtask/                    # dev automation (fixture generation, schema checks)
  ```
  - Drop `core` (replaced by the `planpaint` facade), and defer `automation`, `plugin-api`, and a separate `materials` crate until real content exists. Material *schema* goes in domain; material *application* goes in render; the material *catalog* is data under `assets/`.
  - Add an **allowed-dependency table** to ARCHITECTURE and enforce it in CI (a short `cargo metadata` check in `xtask`, or `cargo-deny` bans) so boundaries can't erode silently. This matters especially with several AI agents contributing.
  - Domain/application are **synchronous** (TR-19).
- **Priority:** High. **ADR required:** Yes (amends ARCHITECTURE §2–3; D-008 itself is unchanged).

---

## 4. PDFium, OpenCV, and alternatives

### TR-12 — PDFium: right default for rendering, with operational caveats
- **Assessment:** PDFium is the strongest permissively licensed renderer available to Rust (BSD-style licence plus bundled third-party components with their own notices). It has high fidelity on CAD-exported PDFs, a page-object API that exposes paths and text (useful for TR-01), and the `pdfium-render` binding. Alternatives:
  | Option | Licence | Verdict |
  |---|---|---|
  | **PDFium** (`pdfium-render`) | BSD-style + notices | **Recommended default** for render/inspect. |
  | MuPDF | **AGPL** / commercial | Excellent fidelity but incompatible with a permissive licence for distribution. Use only as an *external* validation tool in CI, never linked. |
  | Poppler | **GPL** | Same issue. |
  | Pure-Rust renderers (for example `hayro`, emerging) | Permissive | Worth tracking as a future second backend (no native binaries). Not mature enough to bet the MVP on; verify current status in Phase 0. |
  | `lopdf` / `pdf-writer` (pure Rust) | MIT/Apache | No rendering, but good for **export writing** (TR-22). |
- **Risks to validate in the spike:**
  1. **Thread safety:** PDFium is not thread-safe. All calls must be serialized on one thread or behind a global lock. Design the adapter as a dedicated render worker from the start. Rayon cannot parallelize PDFium calls.
  2. **Binary distribution:** prebuilt binaries usually come from a third-party build project. Supply-chain trust, per-platform packaging, and static vs dynamic linking all need a decision (D-013).
  3. **Version pinning:** rendering output changes between PDFium versions, which breaks visual-regression baselines and reproducibility. Record the PDFium version in analysis/render metadata and pin it in CI.
  4. **Bitmap size limits:** a single bitmap for A0 at 600 DPI (≈19,900 × 28,100 px, ≈2.2 GB RGBA) likely exceeds 32-bit size limits. **Tiled rendering via the render-with-matrix API is needed for high DPI.** Make the `PageRenderer` port tile-capable from the start.
  5. **Attack surface:** PDFium parses untrusted input. Keep it updated, and consider rendering in a child process later (SECURITY.md already treats PDFs as untrusted).
- **Priority:** High. **ADR required:** Yes (resolves D-013 after the spike).

### TR-13 — OpenCV: high cost, uncertain benefit; make it opt-in
- **Problem:** D-014 (PROPOSED) adopts OpenCV "where it materially improves" results. The Rust `opencv` crate needs a system OpenCV install plus libclang at build time, has slow builds, is fragile on Windows (the primary dev OS), and its bindings change between versions. That cost is paid by every contributor and every agent working in a fresh environment.
- **Why it matters:** "Minimize unnecessary dependencies" is a stated principle. The operations needed for plan analysis (thresholding, morphology, connected-component labelling, distance transform, contour tracing, polygon simplification, flood fill) are well within Rust-native reach: `image` + `imageproc` + `geo` + about a few hundred lines of custom code (union-find labelling is simple and easy to make deterministic).
- **Recommendation:** Amend D-014 to **"Rust-native by default; OpenCV only behind an optional Cargo feature in a separate adapter crate, adopted only if a Phase 0/2 benchmark shows a measurable quality or performance gap."** Nothing in the planned pipeline currently requires OpenCV.
- **Priority:** High. **ADR required:** Yes (changes a PROPOSED decision).

### TR-14 — Other dependency notes (no decision needed now)
- **Rasterizing paint polygons / vector overlays:** `tiny-skia` (pure Rust, deterministic CPU rasterizer) if needed; avoid GPU in the core.
- **Polygon booleans / simplification:** `geo` + `i_overlay`, pure Rust.
- **CLI:** `clap` (the conventional choice; it's fine).
- **Errors:** `thiserror` in libraries, `anyhow` only in apps.
- **Schemas:** decide whether JSON Schema files in `schemas/` are generated from Rust DTOs (`schemars`) or hand-written and tested against them. Generated from DTOs is recommended, with a CI check that the committed schema is up to date.
- Run `cargo-deny` from Phase 1 for licence and advisory checks (matches D-010 needs).
- **Priority:** Low. **ADR required:** No (list each dependency in the Phase 1 PR rationale, per TASKS rules).

---

## 5. Memory and performance bottlenecks

### TR-15 — Full-resolution buffers multiply quickly
Architectural sheets are large. At 8-bit RGBA:

| Sheet | 300 DPI pixels | RGBA8 | 600 DPI RGBA8 |
|---|---|---|---|
| A3 | 3,508 × 4,961 (17 MP) | 70 MB | 280 MB |
| A1 | 7,016 × 9,933 (70 MP) | 279 MB | 1.1 GB |
| A0 | 9,933 × 14,043 (139 MP) | 558 MB | 2.2 GB |

A naive pipeline holds render (RGBA) + grayscale + binary + closed binary + **u32 label map** (same size as RGBA) + distance transform (f32) + composite. That is roughly 4–6× the RGBA size, or **2.5–3.5 GB for one A0 page at 300 DPI**, before any per-region masks.
- **Recommendation:**
  1. Analyse in **grayscale/bit-packed** form. Never keep RGBA during analysis.
  2. Pick an **analysis DPI separately from the output DPI** (for example, analyse at 150–200 DPI and composite at output DPI using page-space geometry). This depends on the TR-24 coordinates being exact.
  3. Make compositing **tile-based / streaming** for export, so peak memory is bounded by tile size.
  4. Set a **documented memory budget** per operation and test it (Spec §7 already asks for bounded memory; make it measurable).
- **Priority:** High. **ADR required:** Yes (analysis/output resolution separation is a pipeline decision).

### TR-16 — One full-page PNG mask per region is the wrong storage unit
- **Problem:** FILE_FORMATS stores `regions/region-NNNN.mask.png` per region. A plan can have 100–500 candidate regions. Each full-page mask must be decoded at full page size to use or edit, so painting one room costs a full-page decode, and loading a project costs hundreds.
- **Recommendation:** Per analysis revision, store **one label map** (u16/u32, lossless, tiled if large), plus **per-region crop masks** (bounding-box-cropped bitmap or RLE) for edited or derived regions, plus a **vector outline** (polygon with holes, page space) for agents, export, and hit-testing. Answer "region at point" queries (GUI clicks, agent seed points) from the label map in O(1).
- **Priority:** Critical (format and GUI interactivity). **ADR required:** Yes.

### TR-17 — PNG encode/decode of the render cache; parallelism and determinism
- **Problem:** Persisting `render.png` at 300 DPI means multi-second encode/decode for each large page. Rayon parallel reductions over floats and parallel labelling can produce non-deterministic ordering.
- **Recommendation:** Treat the render as a **derivable cache** (re-render on demand, keyed by source hash + PDFium version + render params), not as authoritative project data. Store it with fast compression or tiles. For determinism, canonicalize labels after parallel labelling (for example, relabel by raster-scan order of each component's first pixel), avoid float reductions whose results depend on order, and include determinism tests (run twice, compare hashes) in CI.
- **Priority:** Medium. **ADR required:** No (implementation rules), but document them in ARCHITECTURE §9.

---

## 6. Hybrid region detection and classification workflow

### TR-18 — The separation in D-005 is the strongest idea in the spec; give agents the right inputs
- **Assessment:** Detection → classification → approval → rendering is correct, testable, and prevents an LLM from writing pixels. Keep it.
- **Risks:**
  1. **Agents need visual context but images are expensive.** Region metadata alone (area, bounds) is often not enough to classify, and per-region previews multiply cost.
  2. **Agents hallucinate classifications.** Confidence reported by an agent is not calibrated.
  3. **Leakage and fragmentation** (TR-03, TR-04) dominate errors more than classification does.
- **Recommendations:**
  - Add an **annotated overview** artifact: one low-resolution image of the page with region IDs drawn at centroids. One image plus a compact region table is usually the cheapest effective context for an agent.
  - Attach **text-derived hints** to each region (text runs inside it, from TR-01), plus area in m² (needs TR-02). Many rooms are classified correctly from text alone, with no image.
  - Support **rule-based local classification profiles** (for example, `text matches /BATH|WC|BANYO/ → tile`) so batch mode needs no AI, consistent with local-first (D-002).
  - Store agent classifications as **proposals with provenance**, never as truth, and gate them with the approval policy (TR-05).
- **Priority:** High. **ADR required:** No for the overview/hints (feature design). Yes for classification provenance in the region model (fold into the TR-16 / TR-25 format ADR).

---

## 7. MCP and GUI integration strategy

### TR-19 — Decide sync core vs async before Phase 1
- **Problem:** The MCP SDK (`rmcp`) is tokio-based. GUI frameworks have their own event loops. The application layer's execution model is undefined.
- **Why it matters:** Making domain/application `async` later (or undoing it) touches every use case and every port.
- **Recommendation:** **Synchronous, CPU-bound domain and application**, with explicit `CancellationToken` and `EventSink` parameters. Run long jobs through a `JobRunner` that owns worker threads (Rayon pool for pure computation plus a dedicated PDFium thread). Async adapters (MCP, a future Tauri backend) call in through `spawn_blocking` or a channel. This keeps tokio out of the engine.
- **Priority:** Critical. **ADR required:** Yes.

### TR-20 — MCP adapter design points
- **Recommendations:**
  - **Filesystem scope:** the MCP server only operates inside configured project roots. Tool arguments refer to project IDs and project-relative paths, not arbitrary absolute paths. This makes SECURITY.md's path-traversal rule enforceable by construction.
  - **Long jobs:** map the application job model to MCP progress notifications plus `get_job_status` tools. Don't depend on newer or experimental MCP task features in the core model.
  - **Response budgets:** paginate region lists, set a hard cap on preview pixel sizes, and let images be fetched as resources by ID rather than inlined by default.
  - **Stable DTOs:** MCP request/response types live in the adapter and map from application DTOs. Version the tool contract (for example, `planpaint.v1.*`) so agents can rely on it.
  - **Transport:** stdio first. Any HTTP transport later needs an authentication ADR, because it changes the security model.
- **Priority:** High (scope/paths), Medium (rest). **ADR required:** Yes for the filesystem-scope policy; no for the rest.

### TR-21 — GUI readiness: what the engine must provide (without choosing a framework)
- **Problem:** ARCHITECTURE §10 lists the right capabilities but not the technical properties that determine whether a GUI is feasible later.
- **Recommendation:** Require these engine capabilities, which are framework-neutral and also useful to CLI and MCP:
  1. **Tiled, multi-resolution previews** (an image pyramid). Shipping full pages over IPC (Tauri) or uploading them as textures (egui) at full size doesn't scale.
  2. **Dirty-region recomposition** (re-composite only tiles touched by an operation).
  3. **Push events** (`EventSink`, TR-09) rather than polling.
  4. **Hit-testing** via the label map (TR-16).
  5. **Localized mask edits** (brush/lasso) that touch only crop masks, recorded as history operations.

  These cover both Tauri and egui, so D-009 can stay open.
- **Priority:** Medium (Critical only for the representation choices already raised in TR-16/TR-25). **ADR required:** No beyond those.

---

## 8. PDF fidelity and line preservation

### TR-22 — Export strategy decides line preservation; decide it before building compositing
Phase 0 must compare at least these options:

| Strategy | How | Lines/text | Risks |
|---|---|---|---|
| **A. Multiply overlay (vector or image)** | Append paint to the page *above* the original, using ExtGState `/BM /Multiply` | Black lines stay black and text stays selectable. **Preserved by construction** for dark linework. | Coloured original content (red markups, coloured hatches) gets tinted; needs protection masks only for those. Textures darken slightly (often wanted). |
| **B. Underlay** | Insert paint *before* the original content stream | Original drawn on top, untouched | CAD exports often contain **opaque white fills** (full-page background rectangles, wipeouts, white-filled blocks) that hide the underlay. Must be detected or removed. Fragile. |
| **C. Raster overlay image with soft mask** | Paint rendered as an image with SMask, normal blend | Depends on mask accuracy at anti-aliased edges (halo/fringe risk) | File size, resolution-dependent, halos. |
| **D. Full rasterization** | Replace the page with an image | Lines rasterized, text lost | Last resort only; must be reported (Spec §5.8 already requires this). |

- **Recommendation:** Expect **A** as the default (vector polygons for solid fills, image patterns or tiled images for textures), with **C** as the fallback, and use the same multiply semantics in raster output so PNG and PDF agree. Write the PDF via **incremental update** (append-only) so the original bytes are untouched and fidelity is provable. Validate by re-rendering with PDFium and diffing against the original render: line pixels must match within tolerance where no paint exists, and must be at least as dark where paint exists.
- **Priority:** Critical. **ADR required:** Yes.

### TR-23 — PDF features that will break naive pipelines
Test each with a synthetic fixture (TR-08) before claiming support:
- `/Rotate` 90/180/270; **CropBox ≠ MediaBox**; TrimBox/BleedBox; **`/UserUnit`** (used for large-format sheets and silently changes physical size).
- **Optional content groups (CAD layers):** the rendered visibility state must be recorded, and paint must align with it.
- **Annotations** (stamps, markups, signatures): render or not, recorded in the render profile.
- **Opaque white fills and background rectangles** (breaks underlay and confuses "ink" detection).
- **Hatch-heavy pages** (10⁵–10⁶ path segments): render time and vector-extraction memory.
- **Non-embedded fonts** (fallback rendering differs by platform, which affects determinism).
- **CMYK / spot colours / overprint** (colour of the original render).
- **Encrypted / permission-restricted PDFs:** define the policy. **Digitally signed PDFs:** any modification, even an incremental one, shows as altering the signed document, so warn.
- **PDF/A sources:** adding transparency can break conformance, so report it.
- **Anti-aliasing:** rendered lines are grey ramps. Thresholds and protection masks must be AA-aware, or halos appear at fill edges (another reason for multiply compositing).
- **Priority:** High. **ADR required:** No (test matrix). Policies for encrypted/signed files need a short decision.

### TR-24 (coordinates) — Canonical coordinate system must be fixed first
- **Problem:** ARCHITECTURE §5 correctly asks for one canonical system but doesn't choose it.
- **Recommendation (proposal):** **Canonical page space = displayed page (after `/Rotate`), CropBox-relative, origin top-left, y-down, units = PDF points × UserUnit, `f64`.** Raster space is derived by an affine transform (`scale = dpi / 72`), with **pixel centres at +0.5** and the convention documented. Keep an explicit stored matrix from canonical page space to PDF user space for export. In Rust, use **typed coordinates** (`Point<PageSpace>`, `Point<RasterSpace>` via phantom types) so mixing spaces is a compile error. This costs almost nothing and prevents an entire class of bugs.
- **Priority:** Critical. **ADR required:** Yes.

---

## 9. Project file format and extensibility

### TR-25 — History, region identity, and immutability need one coherent model
- **Problem:** Operations target `region_id`s that are "stable within a project revision". Re-analysis (new parameters, DPI, barrier edits, a PDFium upgrade) produces new IDs, so earlier operations dangle. Undo/redo, mask edits, and replay are described separately.
- **Why it matters:** This is the deepest rewrite risk. CLI undo, GUI undo, agent replay, batch profiles, and the file format all depend on it.
- **Recommendation:**
  1. **Analysis revisions are immutable.** A region reference is always `(analysis_revision, region_id)`.
  2. **History is an append-only operation log** (event-sourced): barrier edits, mask edits, classifications, approvals, and paints are all operations. Project state is derived from the log (with snapshots for speed). Undo/redo moves a head pointer; it doesn't delete records.
  3. **Assets are content-addressed** (`assets/<sha256>.<ext>`) and immutable, so undo never needs to restore overwritten files, and atomicity reduces to "write assets, then atomically swap one manifest/head file".
  4. **Re-analysis migration:** when a new revision is created, map old regions to new ones by overlap (IoU). Carry over high-overlap matches and flag the rest `needs_review`, never silently.
- **Priority:** Critical. **ADR required:** Yes.

### TR-26 — Separate authoritative data from derived cache
- **Recommendation:** Project directory = `project.json` (manifest, head pointer), `history.jsonl` (append-only log), `assets/` (content-addressed, authoritative), `source/` (managed copy plus hash), `cache/` (render tiles, previews, label maps that can be recomputed; safe to delete and excluded from archives), `exports/`. A single-file archive (`.planpaint` zip) can come later for sharing without changing the model.
- **Priority:** High. **ADR required:** Yes (part of the format ADR).

### TR-27 — Material reproducibility and pack safety
- **Problem:** Projects reference materials by ID. If the built-in catalog changes, replay changes. Third-party material packs are untrusted (SECURITY.md).
- **Recommendation:** Copy (or content-address) every used material definition and texture into the project's `assets/`, pinned by hash. Validate textures on import: maximum dimensions, decode inside size limits, allowed formats only (PNG/JPEG), and no paths that escape the pack.
- **Priority:** Medium. **ADR required:** Folded into the format ADR.

### TR-28 — Forward compatibility and extension fields
- **Recommendation:** Every top-level object gets an optional namespaced `extensions` map (`{"vendor.feature": {...}}`) that is round-tripped but not interpreted. Unknown *core* fields in a known schema version → reject. Unknown future `schema_version` → reject safely (already specified). Operation types get string identifiers with a registry, so plugins (Phase 7) can add operation kinds without changing the schema.
- **Priority:** Medium. **ADR required:** Yes (format ADR).

### TR-29 — Confidence values are undefined
- **Problem:** `"confidence": 0.91` has no definition (probability? heuristic score?) and no calibration.
- **Recommendation:** Store named **features** (closure ratio, gap count, area, rectangularity, text-inside, …) and a **profile-versioned score**. Don't call it a probability until it's calibrated against labelled fixtures. Base review thresholds on the score's profile version.
- **Priority:** Medium. **ADR required:** No (document it in the format spec).

---

## 10. Repository hygiene and process

### TR-30 — `.gitignore` blocks committing any PDF/TIFF fixture
- `*.pdf`, `*.tif`, `*.tiff` are ignored globally. Synthetic fixtures and expected outputs under `tests/fixtures/` can't be committed without negation rules. Preferred: generate fixtures at test time (TR-08) and add `!tests/fixtures/**` exceptions only for small, licence-clear files.
- The directory is **not yet a git repository**, although AI_WORKFLOW requires checking git status before work.
- **Priority:** Medium. **ADR required:** No.

### TR-31 — Agent entry points and handoff
- Add the short `AGENTS.md` / `CLAUDE.md` pointer files that AI_WORKFLOW §7 already allows, both pointing to AI_WORKFLOW. Without them, each agent improvises its own reading order.
- Add an `docs/adr/` index and backfill D-001…D-015 references when ADRs are created, so DECISIONS.md stays the single index.
- **Priority:** Low. **ADR required:** No.

### TR-32 — Licence choice constrains dependency choices now
- D-010 is open, but dependency choices made in Phase 0 (MuPDF, Poppler, GPL vision libraries) can lock the licence. Recommendation: adopt **"no copyleft linked dependencies"** as an interim rule now. The Rust-ecosystem norm of **MIT OR Apache-2.0** fits PDFium, `pdfium-render`, `image`, `imageproc`, `geo`, `lopdf`, `rmcp`, and `clap`. Final selection stays with you.
- **Priority:** High. **ADR required:** Yes (D-010, or an interim policy).

---

## 11. Rewrite-risk register (summary for item 10 of the brief)

Ordered by how expensive each one is to change later:

| # | Decision | Rewrite blast radius if wrong | Finding |
|---|---|---|---|
| 1 | Canonical coordinate system | Every geometry type, every stored file, export alignment | TR-24 |
| 2 | History / region identity / immutable assets | File format, undo, GUI, MCP, replay | TR-25 |
| 3 | Region + mask representation (label map, crops, polygons, hierarchy) | Vision, render, storage, GUI hit-testing | TR-16, TR-03 |
| 4 | Sync core vs async | Every use case and port signature | TR-19 |
| 5 | PDF export strategy | Compositing semantics, raster/PDF parity | TR-22 |
| 6 | Vector/text evidence in analysis ports | Analysis port, region model, classification | TR-01 |
| 7 | Crate boundaries and the facade | All downstream consumers, including the GUI | TR-11 |
| 8 | Drawing scale in the domain | Materials schema, profiles | TR-02 |
| 9 | Licence vs linked dependencies | Possible dependency replacement | TR-32 |

### Decisions requiring maintainer approval

| Ref | Proposal | Type |
|---|---|---|
| **A-01** | Promote **D-007 (Rust)** to ACCEPTED. | Status change |
| **A-02** | Amend **D-014**: Rust-native vision by default; OpenCV only as an optional, feature-gated adapter after measured need. | Amend PROPOSED |
| **A-03** | **D-013**: PDFium for render/inspect (tile-capable, single-threaded worker, pinned version); export writer technology decided by the Phase 0 spike. | Resolve OPEN after spike |
| **A-04** | New ADR: **canonical coordinate system** (TR-24). | New |
| **A-05** | New ADR: **PDF export strategy**, multiply overlay via incremental update as the expected default (TR-22). | New |
| **A-06** | New ADR: **project model**: immutable analysis revisions, append-only history, content-addressed assets, label-map storage, region hierarchy, barriers, cache separation, extensions (TR-03/04/16/25/26/28). | New |
| **A-07** | New ADR: **sync core + job runner + EventSink + cancellation** (TR-19, TR-09). | New |
| **A-08** | New ADR: **revised crate structure** and allowed-dependency table (TR-11, TR-07). | Amends ARCHITECTURE |
| **A-09** | Amend **Spec §5.2** for vector/text-assisted analysis (raster remains the MVP fallback) (TR-01). | Spec change |
| **A-10** | Add **DrawingScale** to the domain and real-world units to materials (TR-02). | Spec change |
| **A-11** | New ADR: **approval policy** and **single-writer project lock** (TR-05, TR-06). | New |
| **A-12** | Roadmap: add **PDF export to Phase 3**; add a **thin MCP slice at the end of Phase 2** (TR-10a, TR-10c). | Roadmap change |
| **A-13** | Interim licence rule: **no copyleft linked dependencies**; D-010 stays open (TR-32). | Interim policy |
| **A-14** | Separate **analysis DPI from output DPI** (TR-15). | Pipeline ADR |

---

## 12. Recommended Phase 0 plan

Phase 0 produces **evidence and ADRs, not engine code**. Spike code lives in `spikes/` and is expected to be thrown away. Only the coordinate types and the fixture generator may graduate into Phase 1.

| Step | Work | Output / exit evidence |
|---|---|---|
| 0.1 | `git init`, fix `.gitignore` for fixtures, add `AGENTS.md`/`CLAUDE.md` pointers, fix the low-priority doc conflicts (TR-10d/f/g/i/l). | Clean repo; one doc-hygiene commit. |
| 0.2 | Approve or reject A-01, A-02, A-13 (cheap decisions that unblock spikes). | DECISIONS.md updated. |
| 0.3 | **Synthetic fixture generator** (pure Rust PDF writer): rooms, door gaps, furniture, text, hatches, rotation, CropBox, UserUnit, OCG, white background rect, plus ground-truth masks. | Generator + ~10 fixtures generated at test time. |
| 0.4 | **PDFium spike:** load, inspect boxes/rotation/UserUnit, render whole-page and **tiled**, extract paths and text runs; measure time and peak RSS for A3/A1/A0 at 150/300/600 DPI on Windows (and Linux in CI if possible). | Benchmark table; thread-safety and distribution notes → **A-03**. |
| 0.5 | **Coordinate spike:** typed coordinate prototype; round-trip page↔raster↔PDF-user-space tests across all rotation/box fixtures. | Tests passing → **A-04 ADR**. |
| 0.6 | **Export spike:** strategies A–D from TR-22 on fixtures; re-render and diff; text extractability; file size; check opaque-white-fill behaviour. | Comparison report → **A-05 ADR**. |
| 0.7 | **Vision spike (Rust-native):** threshold → close → label → holes/containment on fixtures plus 1–2 *private, local-only* real plans; measure IoU, spill, and leakage through door gaps. | Metrics baseline → confirms A-02; informs A-06/A-14. |
| 0.8 | Write the **project model** and **execution model** ADRs (A-06, A-07) and the **crate ADR** (A-08) using the spike results. | ADRs proposed for approval. |
| 0.9 | Short **architecture report** (Phase 0 exit criteria per ROADMAP) and updated TASKS/ROADMAP after approval. | Report; Phase 1 task list. |

**Phase 0 exit:** all Critical findings have an accepted ADR or an explicit deferral, and spikes 0.4–0.7 have produced numbers rather than assumptions.

Suggested order: 0.1 → 0.2 → 0.3 → (0.4 ∥ 0.5) → 0.6 → 0.7 → 0.8 → 0.9. The fixture generator comes first because every spike measures against it.

---

## 13. What not to change

These parts are correct as written and should be protected from drift:

- D-001…D-006, D-008, D-015 as stated.
- Detection / classification / approval / rendering separation (Spec §5.3).
- "Agent receives compact metadata, not full-resolution pixels" (Spec §4.1).
- Error model with context and safe adapter mapping (ARCHITECTURE §8).
- Versioned schemas, not Rust struct layout, as the format contract (ARCHITECTURE §6, FILE_FORMATS §1).
- Quality metrics list and "no arbitrary targets before a labelled set" (QUALITY §2).
- Approval gates in AI_WORKFLOW §3 and the agent-agnostic handoff model.
- Deferring the GUI framework choice (D-009) until a viewport prototype.
