//! Checks ADR 0005 dependency boundaries using Cargo metadata. No engine dependencies.

use std::error::Error;
use std::process::{Command, Stdio};

use serde::Deserialize;

const CORE: &[&str] = &["planpaint-domain", "planpaint-raster"];

const ADAPTER_DEPS: &[&str] = &[
    "planpaint-application",
    "planpaint-domain",
    "planpaint-raster",
];

const ENGINE: &[&str] = &[
    "planpaint-domain",
    "planpaint-raster",
    "planpaint-application",
    "planpaint-vision",
    "planpaint-render",
    "planpaint-pdf-pdfium",
    "planpaint-pdf-export",
    "planpaint-store-fs",
];

// ADR 0005. Include planned crates so their boundaries apply when added.
const ALLOWED: &[(&str, &[&str])] = &[
    ("planpaint-domain", &[]),
    ("planpaint-raster", &["planpaint-domain"]),
    ("planpaint-application", CORE),
    ("planpaint-vision", CORE),
    ("planpaint-render", CORE),
    ("planpaint-pdf-pdfium", ADAPTER_DEPS),
    ("planpaint-pdf-export", ADAPTER_DEPS),
    ("planpaint-store-fs", ADAPTER_DEPS),
    ("planpaint", ENGINE),
    ("planpaint-cli", &["planpaint"]),
    ("planpaint-mcp", &["planpaint"]),
    // Desktop GUI (Phase 6, DESKTOP_GUI_PLAN G0): a client of the facade only.
    ("planpaint-desktop", &["planpaint"]),
    ("planpaint-testkit", &[]),
];

fn is_planpaint(name: &str) -> bool {
    name == "planpaint" || name.starts_with("planpaint-")
}

fn allowed(from: &str, to: &str, kind: &str) -> bool {
    if !is_planpaint(from) {
        return true;
    }

    if to.starts_with("spike-") {
        return false;
    }

    // ADR 0004: exactly one PDFium owner per process. No other engine crate may
    // bind PDFium itself (Codex 1.3 review).
    if to == "pdfium-render" {
        return from == "planpaint-pdf-pdfium";
    }

    if to == "planpaint-testkit" {
        return kind == "dev" && from != to;
    }

    !is_planpaint(to)
        || ALLOWED
            .iter()
            .any(|&(name, deps)| name == from && deps.contains(&to))
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    // Cargo reports the original package name even for renamed dependencies.
    name: String,
    kind: Option<String>,
}

fn main() -> Result<(), Box<dyn Error>> {
    if !std::env::args().skip(1).eq(["check-deps"]) {
        return Err("usage: cargo xtask check-deps".into());
    }

    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .stderr(Stdio::inherit())
        .output()?;

    if !output.status.success() {
        return Err(format!("cargo metadata failed ({})", output.status).into());
    }

    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    let mut failed = false;

    for package in metadata.packages {
        for dep in package.dependencies {
            let kind = dep.kind.as_deref().unwrap_or("normal");

            if !allowed(&package.name, &dep.name, kind) {
                eprintln!("{} -> {} ({kind})", package.name, dep.name);
                failed = true;
            }
        }
    }

    if failed {
        return Err("ADR 0005 dependency violations".into());
    }

    println!("ADR 0005 dependency check passed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn valid_edges() {
        for (from, to, kind) in [
            ("planpaint-domain", "serde", "normal"),
            ("planpaint-domain", "planpaint-testkit", "dev"),
            ("planpaint-raster", "planpaint-domain", "normal"),
            ("planpaint-application", "planpaint-raster", "normal"),
            ("planpaint-pdf-pdfium", "planpaint-application", "normal"),
            ("planpaint", "planpaint-store-fs", "normal"),
            ("planpaint-cli", "planpaint", "normal"),
            ("planpaint-mcp", "planpaint", "normal"),
            ("spike-pdfium-render", "spike-vision", "normal"),
            ("planpaint-pdf-pdfium", "pdfium-render", "normal"),
            ("spike-pdfium-render", "pdfium-render", "normal"),
        ] {
            assert!(allowed(from, to, kind), "{from} -> {to} ({kind})");
        }
    }

    #[test]
    fn forbidden_edges() {
        for (from, to, kind) in [
            ("planpaint-domain", "planpaint-raster", "normal"),
            ("planpaint-application", "planpaint-pdf-pdfium", "build"),
            ("planpaint-render", "planpaint-vision", "dev"),
            ("planpaint-mcp", "planpaint-domain", "normal"),
            ("planpaint-cli", "planpaint-application", "normal"),
            ("planpaint-vision", "planpaint", "normal"),
            ("planpaint-new", "planpaint-domain", "normal"),
            ("planpaint", "planpaint-testkit", "normal"),
            ("planpaint-domain", "planpaint-testkit", "build"),
            ("planpaint", "spike-vision", "normal"),
            ("planpaint-domain", "spike-coordinates", "dev"),
            ("planpaint-pdf-pdfium", "spike-pdfium-render", "build"),
            ("planpaint-render", "pdfium-render", "normal"),
            ("planpaint", "pdfium-render", "normal"),
        ] {
            assert!(!allowed(from, to, kind), "{from} -> {to} ({kind})");
        }
    }
}
