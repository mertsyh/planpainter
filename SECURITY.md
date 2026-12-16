# Security Policy

## Scope

PlanPaint processes user-supplied documents and may expose operations through MCP or other automation interfaces. Treat PDFs, project files, material packs, and agent-provided arguments as untrusted input.

## Reporting

Until a public security contact is configured, do not publish exploit details in public issues. Contact the repository maintainers through the private reporting mechanism configured by the repository host.

## Security requirements

- Validate paths and prevent path traversal.
- Do not execute commands embedded in documents or project files.
- Do not load arbitrary native plugins in the MVP.
- Validate MCP arguments and enforce operation limits.
- Avoid exposing local absolute paths unnecessarily.
- Keep processing local by default.
- Do not add telemetry or network uploads without explicit opt-in.
- Treat third-party material packs as untrusted assets.
- Keep dependencies updated and review native binary distribution.
