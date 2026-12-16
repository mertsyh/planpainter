# ADR 0004: Execution model

- Status: Proposed
- Date: 2026-12-16
- Decision owners: maintainer
- Decision: D-020. Drafted by Codex CLI (read-only), reviewed by Claude.

## Context

D-020 must establish an execution contract shared by CLI, MCP and a future GUI before Phase 1 defines application ports.

Analysis and compositing are CPU-bound. Spike 0.7 measured 178 MiB peak working set for A0 segmentation at 100 dpi. Spike 0.4 failed to allocate a 2.23 GB whole-page bitmap at 600 dpi, while tiled rendering succeeded.

PDFium requires serialized access and a single library owner. Its matrix rendering call cannot be interrupted mid-call. Parallel labelling and floating-point reductions can also compromise reproducibility.

## Options

1. Async domain and application using a shared runtime. Introduces runtime dependencies across engine interfaces while still requiring dedicated CPU execution.
2. Synchronous use cases executed directly on caller threads. Simple for CLI, but leaves scheduling, cancellation and responsiveness to each adapter.
3. Synchronous core with an explicit job runner, cooperative cancellation, application events and a dedicated PDFium worker. Provides one execution model for every client.

## Decision

Select option 3.

**Synchronous core.** Domain logic, application use cases and engine ports use synchronous Rust interfaces and typed results. Long-running use cases receive an explicit `CancellationToken` and `EventSink`. Runtime-specific types remain outside domain and application APIs.

**Job ownership.** A `JobRunner` owns a bounded CPU worker pool and schedules long-running operations. Pure computation may use a controlled Rayon pool. Bound queued work, concurrent page processing and in-flight tiles according to memory budgets.

Each job exposes an ID, stage, optional progress, result references and structured errors. Its lifecycle is `queued → running → succeeded | failed | cancelled`. Queued jobs may be cancelled before execution.

**PDFium ownership.** The PDF adapter provides exactly one dedicated worker thread per process. That thread initializes and exclusively owns the PDFium library for the process lifetime, executes every PDFium call serially, releases all native handles and destroys the library once at shutdown.

All callers communicate through a bounded request queue. Native handles remain on the worker. Only owned buffers, metadata and typed results cross the boundary. The binding's `thread_safe` feature does not relax this invariant.

**Cancellation and events.** Check cancellation before dispatch, between stages, pages, tiles and bounded computation batches, and before publishing results. Allow an in-flight PDFium call to return, then discard cancelled work. Cancellation before commit leaves the previous project head intact. A completed atomic commit remains successful.

`EventSink` emits job progress, terminal outcomes, project changes and committed revisions. Publish change events after successful commits. Adapters may coalesce progress updates. Event delivery must not determine engine results or block computation indefinitely.

**Adapter integration.** CLI may wait synchronously. MCP uses Tokio within its adapter and bridges to the runner through channels or `spawn_blocking`. A future GUI subscribes to the same events and submits the same jobs.

**Determinism.**

- Pin engine, algorithm, renderer, binding and material versions. Record parameters, seeds and the complete ADR 0003 render profile.
- Canonicalize component IDs by first raster-scan pixel. Use stable traversal, tie-breaking, layer ordering and deterministic reductions.
- Keep scheduling order, timestamps and progress events outside replay identity.
- Compare repeated same-profile decoded renders and canonical label maps by exact SHA-256. Maintain separate baselines for different tile grids, renderer builds and platforms. Evaluate reopened exports using the structural checks and class-specific tolerances in `QUALITY_METRICS.md`.

## Consequences

Clients share cancellation, progress and execution semantics without introducing Tokio into the engine. Serialized PDFium access limits rendering concurrency. Tiling bounds bitmap memory and provides cancellation checkpoints, with additional processing cost on dense vector pages.

Phase 1 must test concurrent submissions, worker lifetime, cancellation around commits, bounded memory and repeated execution under different worker counts.

D-013 remains proposed. Its binding-length mismatch, path-coordinate verification and representative CAD validation remain outstanding.

**Open risk (Codex 1.3 review).** lopdf parses eagerly without an aggregate memory budget, so a hostile compressed PDF can exhaust memory before any check. The adapter caps input at 512 MiB. Parsing untrusted PDFs in a memory-limited subprocess must be decided before public beta. Codex reviews 2.7 and 2D add native cases that no in-process budget can catch: form XObjects expand inside `FPDF_LoadPage` (rendering and evidence alike), and a few enormous text objects can exhaust memory while PDFium builds its text page. Page loading, rendering and text extraction for untrusted PDFs therefore belong in a memory- and time-limited subprocess.

**Open questions.** Determine worker and queue limits, operation-specific memory budgets, tile sizing policy, progress coalescing frequency and whether future PDF processing requires process isolation.
