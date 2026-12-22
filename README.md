<p align="center">
  <img src="docs/logo.png" width="120" alt="PlanPaint logo"/>
</p>

<h1 align="center">Plan Painter</h1>

<p align="center">
  <strong>Architectural plan painting engine</strong><br>
  Colorize PDF floor plans, assign material textures, export in one click.
</p>

<p align="center">
  <a href="https://github.com/mertsyh/planpainter/releases/latest"><img src="https://img.shields.io/badge/%E2%AC%87%EF%B8%8F_Download-planpaint.zip-blue?style=for-the-badge" alt="Download"/></a>
</p>

<p align="center">
  Windows · ~10 MB · No install needed — unzip and run
</p>

<p align="center">
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%2FApache--2.0-green?style=flat-square" alt="License"/></a>
  <img src="https://img.shields.io/badge/rust-1.88+-orange?style=flat-square&logo=rust" alt="Rust 1.88+"/>
  <img src="https://img.shields.io/badge/status-alpha-yellow?style=flat-square" alt="Alpha"/>
</p>

---

<p align="center">
  <img src="docs/planpaint-demo.gif" width="700" alt="PlanPaint demo — original PDF to painted plan"/>
</p>

---

## What does it do?

PlanPaint opens PDF architectural floor plans, automatically detects enclosed regions (rooms, stairs, walls, furniture), and lets you paint them with solid colors or real-scale material textures. Original lines, text, and dimensions are preserved.

```
Load PDF  →  Detect regions  →  Paint color/material  →  Export PNG/PDF
```

## AI agent integration

PlanPaint ships with a built-in **MCP server** (`planpaint-mcp`) that exposes 26 tools over stdio — analyze, paint, style, undo/redo, export, and more. Any MCP-compatible agent (Claude Code, Codex, etc.) can paint an entire floor plan autonomously.

### Claude Code

```bash
claude mcp add planpaint -- planpaint-mcp
```

### Claude Desktop

```bash
claude mcp add planpaint --client claude-desktop -- planpaint-mcp
```

### Codex

```bash
codex mcp add planpaint -- planpaint-mcp
```

Projects are stored in `~/PlanPaint` by default. To use a different folder, add `--root C:/your/folder`.

### What the agent does

1. **Analyze** — detects rooms, stairs, walls, furniture, and fixtures from the PDF
2. **Inspect** — views the overview and detail crops to identify every region
3. **Paint** — applies colors and textures region by region, or a full style in one call
4. **Check** — runs `check_delivery` to catch unpainted regions or inconsistent fills
5. **Export** — produces the final PNG, TIFF, or PDF

The server includes built-in painting instructions and style profiles. The agent decides what each region is and paints it — no manual mapping needed.

## Installation

### Download (recommended)

1. Download **planpaint.zip** from the [latest release](https://github.com/mertsyh/planpainter/releases/latest).
2. Extract the zip to a folder.
3. Run `planpaint-desktop.exe`.

The zip (~10 MB) contains everything: desktop app, CLI, MCP server, and PDFium.

| Binary | Size |
|--------|------|
| `planpaint-desktop.exe` | 8.7 MB |
| `planpaint-mcp.exe` | 2.7 MB |
| `planpaint.exe` (CLI) | 2.6 MB |
| `pdfium.dll` | 7.5 MB |

No installer, no runtime dependencies, no cloud connection. Unzip and run.

> **Windows SmartScreen:** The exe is unsigned, so Windows may show a warning on first launch. Click **More info → Run anyway**.

### Performance

Measured on a typical workstation (single-threaded, release build):

| Operation | Small plan (3 KB) | A4 plan (180 KB) | A1 plan (7.6 MB) |
|-----------|-------------------|-------------------|-------------------|
| Analyze (150 dpi) | ~1 s | ~0.9 s | ~0.9 s |
| Paint (solid, batch) | <100 ms | <100 ms | <100 ms |
| Export PNG (300 dpi) | <100 ms | <100 ms | ~120 ms |
| Export PDF | — | — | ~7 s |

Analysis is the heaviest step — it renders the PDF and runs region detection. Painting and PNG export are near-instant. PDF export re-renders at 300 dpi and embeds the overlay, so it scales with page size.

### Build from source

<details>
<summary>For developers</summary>

**Requirements:**
- **Rust 1.88+** — [rustup.rs](https://rustup.rs)
- **PDFium** — `cargo xtask setup-pdfium` downloads it automatically

```bash
git clone https://github.com/mertsyh/planpainter.git
cd planpainter

cargo xtask setup-pdfium
cargo run --release -p planpaint-desktop
```

</details>

## Architecture

```
apps/
  planpaint-desktop   Desktop GUI (egui + wgpu)
  planpaint-cli       Command-line tool
  planpaint-mcp       MCP server for AI agents (stdio, JSON-RPC 2.0)

crates/
  planpaint           Facade — single public API
  planpaint-domain    Business rules, type definitions (zero external deps)
  planpaint-vision    Image analysis, region detection
  planpaint-raster    Pixel operations, paint compositing
  planpaint-store-fs  File-system project store
  planpaint-pdf-*     PDF reading (PDFium) and writing
```

Dependencies always flow inward — the domain layer depends on nothing external.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## License

Licensed under either of:

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

---

<p align="center">
  <sub>Built with Rust</sub>
</p>
