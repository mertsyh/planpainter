# PlanPaint Engine

**PlanPaint Engine** is an open-source, local-first engine for coloring and materializing architectural plan documents. It is designed to be usable both by people and by AI agents through stable interfaces.

The initial focus is high-quality coloring of PDF-based architectural floor plans while preserving original linework, labels, dimensions, furniture, and other drawing details.

> Status: pre-development / specification stage. This repository is a project blueprint, not a claim that the implementation already exists.

## Project principles

- **Local-first:** core image processing works locally; cloud AI is optional.
- **Agent-agnostic:** no coding agent or AI provider owns the architecture.
- **Headless-first:** CLI and machine interfaces are first-class; a desktop GUI can be added without rewriting the core.
- **Quality-first:** masks, boundaries, line preservation, reproducibility, and export fidelity take priority over premature optimization.
- **Modular:** PDF handling, vision, rendering, storage, interfaces, and automation have explicit boundaries.
- **Open source:** public APIs, file formats, tests, and contribution practices should be documented.
- **Human-correctable:** uncertain detections must be inspectable and correctable; the system must not silently paint ambiguous regions.

## Current intended workflow

1. Import a PDF.
2. Render page(s) to a working raster representation.
3. Detect candidate regions and protected drawing elements.
4. Present compact region metadata to an AI agent or a human.
5. Assign colors/materials to selected regions.
6. Render material overlays while protecting linework and objects.
7. Validate the result.
8. Export PNG/TIFF and a PDF that preserves original content where technically possible.

## Documentation

Contributors and coding agents: start with the canonical reading list in [AI workflow](docs/AI_WORKFLOW.md) §1.

- [Command-line usage](docs/CLI.md)
- [MCP server for agents](docs/MCP.md)
- [Project status](docs/PROJECT_STATUS.md)
- [Project specification](docs/PROJECT_SPEC.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Architecture decisions](docs/DECISIONS.md)
- [Task board](docs/TASKS.md)
- [AI workflow](docs/AI_WORKFLOW.md)
- [File formats](docs/FILE_FORMATS.md)
- [Quality and testing](docs/QUALITY_AND_TESTING.md)
- [Technical review (pre-Phase 0)](docs/TECHNICAL_REVIEW.md)
- [Contributing](CONTRIBUTING.md)
- [Security policy](SECURITY.md)

## Repository status

The initial implementation should not begin until the open decisions in `docs/DECISIONS.md` have been reviewed and the Phase 0 architecture spike has validated the highest-risk technical assumptions.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option (D-010).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

Third-party components keep their own licenses. In particular, PDFium binaries are not part of this repository and carry their own notices (see `spikes/pdfium-render/RESULTS.md`).
