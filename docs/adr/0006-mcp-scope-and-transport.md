# ADR 0006: MCP filesystem scope and transport

- Status: Proposed
- Date: 2026-12-16
- Decision owners: maintainer
- Decision: D-027. See TR-20, TR-10c and D-025.

## Context

The thin MCP slice (task 2.12) lets an agent open projects, inspect pages and list regions. An MCP client is driven by a language model, which may follow instructions planted in documents. Tool arguments must therefore not be able to reach arbitrary files. TR-20 requires an ADR for this filesystem-scope policy before the adapter ships.

The MCP Rust SDK (`rmcp`) is tokio-based. The engine is synchronous (ADR 0004).

## Options

1. **Absolute paths in tool arguments**, as the CLI accepts them. This is simple, but any file the user can read or write becomes reachable.
2. **One configured root; tools take project names.** The server is started with `--root <dir>`. A project is a plain directory name directly under the root.
3. Several roots, each with an id. This is more flexible, but nothing needs it yet.

For transport and protocol:
- **a. `rmcp` with tokio.**
- **b. A small synchronous JSON-RPC loop over stdio** that implements only the methods the slice needs.

## Decision

- **Scope (option 2):**
  - The server operates only inside one root, given at start. The root is canonicalised.
  - Tools name projects by a plain directory name: ASCII letters, digits, `-`, `_` and `.`, not starting with a dot, at most 100 characters. No path separators are allowed.
  - Before every use, the project directory is canonicalised and must lie directly under the root. This also rejects symlink and junction escapes.
  - Before every use, the project tree must contain no links (symlinks, junctions or other reparse points), so a nested path such as `exports/` cannot lead out of the root (Codex 2E review). The check runs when a tool opens the project; a link created while that tool runs is not caught.
  - Results never report absolute paths.
  - No tool takes a PDF path. Projects are created outside MCP (CLI or GUI) until a later ADR scopes imports.
- **Transport:** stdio only. Any network transport needs an authentication ADR.
- **Protocol (option b) for the slice:**
  - Newline-delimited JSON-RPC 2.0. Methods: `initialize`, `notifications/initialized`, `ping`, `tools/list` and `tools/call`.
  - Negotiated protocol versions: `2025-06-18` and `2024-11-05`. `2025-03-26` is not offered, because it requires JSON-RPC batches, which the slice refuses.
  - Each line may be at most 1 MiB, and longer lines are rejected.
  - Logs go to stderr.
  - The full Phase 4 server may adopt `rmcp` behind the same tool contract.
- **Contract:**
  - Tool results carry `"contract": "planpaint.v1"`.
  - Region lists are paginated: fragments are omitted by default, and the default page is 100 regions, at most 500.
  - Images are returned only by explicit preview tools, within the size caps of `planpaint-vision::preview`. They are encoded in memory and never written to `exports/`.
- **Writes:** `analyze_page` stores a new immutable analysis revision, and only after the whole analysis (segmentation, assessment and overview) has succeeded. Barriers given through MCP are recorded with source `agent`. Nothing is overwritten or deleted, so no extra approval is required. Painting approvals remain D-024.

## Amendment: texture inbox (task 4.3, 2026-12-17)

Approved by the maintainer: an agent finds textures with its own tools and saves them into `<project>/inbox/`; the user may put files there too. `list_inbox` lists plain `.png`/`.jpg`/`.jpeg` names there, and `define_material` imports one by plain file name (same character rules as project names), never by path. The inbox and the file must not be links, and the project tree link check covers the inbox. The engine still never downloads (D-028), and imported files are copied into `assets/`; the inbox file is left in place.

## Consequences

- Path traversal through tool arguments is impossible by construction. A test covers names with separators, dot-prefixed names and a directory outside the root.
- The engine stays free of tokio.
- The slice supports only the MCP features listed above, and capabilities advertise tools only.
- Agents cannot import PDFs yet.
