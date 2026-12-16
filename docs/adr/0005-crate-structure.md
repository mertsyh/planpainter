# ADR 0005: Crate structure

- Status: Proposed
- Date: 2026-12-16
- Decision owners: maintainer
- Decision: D-021 (amends ARCHITECTURE §2–3; D-008 unchanged). See TR-11 and TR-07.

## Context

Crate boundaries are the hardest structure to change once the CLI, MCP and a future GUI depend on them. The original plan had ten library crates, including one named `core`. That name collides with Rust's built-in `core`. Several of those crates would have stayed empty until later phases. Phase 0 spikes have since shown where the real seams are:
- typed geometry (0.5);
- a PDFium adapter with a separate metadata reader (0.4, 0.5);
- an export writer (0.6);
- a pure-Rust analysis library (0.7);
- a dev-only testkit.

## Options

1. **Original layout:** `core`, `domain`, `application`, `pdf`, `vision`, `render`, `storage`, `materials`, `automation`, `plugin-api`.
2. **Fewer crates with technology-named adapters and one facade:** TR-11, adjusted below.
3. **A single crate with modules:** simplest now, but it cannot enforce that the domain stays free of I/O and PDFium.

## Decision

**Option 2.**

```text
crates/
  planpaint-domain        entities, invariants, typed geometry (ADR 0001), operations. No I/O.
  planpaint-raster        Gray8/Rgb8 buffers, masks, u32 label maps, tiles/windows.
  planpaint-application   use cases, port traits, jobs, events, approval policy (sync, ADR 0004).
  planpaint-vision        Rust-native analysis (from spikes/vision). Depends on raster and domain.
  planpaint-render        deterministic compositing, Multiply semantics (ADR 0002).
  planpaint-pdf-pdfium    adapter: inspect, render, extract; owns the PDFium worker; lopdf metadata reader.
  planpaint-pdf-export    adapter: lopdf incremental-update writer (ADR 0002).
  planpaint-store-fs      adapter: directory project format, DTOs, migrations (ADR 0003).
  planpaint               facade: wires adapters; the only crate apps and the GUI depend on.
  planpaint-testkit       dev-only: fixtures, ground truth, metrics (docs/QUALITY_METRICS.md).
apps/
  planpaint-cli
  planpaint-mcp           added with the Phase 2 thin slice
```

- **Allowed dependencies:**
  - domain → (nothing internal);
  - raster → domain;
  - application → domain, raster;
  - vision and render → domain, raster;
  - adapters → application, domain, raster;
  - facade → all;
  - apps → facade only.

  This is enforced by an `xtask` check over `cargo metadata` in CI.
- **Deferred:**
  - `automation`, `plugin-api` and a separate `materials` crate wait until they have content;
  - the material schema lives in domain, its application in render, and the catalog is data under `assets/`.
- **Unsafe code:**
  - `unsafe_code = "forbid"` is the workspace rule;
  - `planpaint-pdf-pdfium` is the only crate allowed `unsafe`, confined to one FFI module with documented invariants (Codex 0.4 F01/F06).
- **Spikes:** spikes stay outside this structure and are never dependencies of engine crates.

## Consequences

- **Benefits:**
  - there is one public surface (the facade) for the GUI and agents;
  - adapters can be replaced by technology, for example a future pure-Rust renderer next to PDFium;
  - the PDFium native dependency and `unsafe` are isolated in one crate.
- **Trade-offs:**
  - ten crates is still more than one, so they are created only when their first code lands (Phase 1 starts with domain, raster, application, pdf-pdfium, testkit and cli);
  - the facade must be kept thin to avoid becoming the old `core`.
- **Follow-up:** create the workspace in Phase 1; write the allowed-dependency table into ARCHITECTURE; add the `xtask` check.
