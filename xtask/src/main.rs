//! Checks ADR 0005 dependency boundaries using Cargo metadata. No engine dependencies.

use sha2::{Digest, Sha256};
use std::error::Error;
use std::io::Read as _;
use std::path::PathBuf;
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

const PDFIUM_VERSION: &str = "chromium-8218";
const PDFIUM_ARCHIVE_SHA256: &str =
    "b2618ee0062c49b784d42457f8ec9a7fa600f2068f3a3da29abed81966eae6ec";
const PDFIUM_DLL_SHA256: &str = "11d98455fb929224ae006ee7ff4166acd8e251a76bd258938e8baf8a4458d710";

fn setup_pdfium() -> Result<(), Box<dyn Error>> {
    let local = std::env::var("LOCALAPPDATA").map_err(|_| "LOCALAPPDATA not set — Windows only")?;
    let dest = PathBuf::from(&local)
        .join("planpaint-dev")
        .join("pdfium")
        .join(PDFIUM_VERSION);
    let dll = dest.join("bin").join("pdfium.dll");
    if dll.is_file() {
        let hash = sha256_file(&dll)?;
        if hash == PDFIUM_DLL_SHA256 {
            println!("PDFium already installed: {}", dll.display());
            return Ok(());
        }
        println!("Existing pdfium.dll has wrong hash, re-downloading.");
    }

    let url = format!(
        "https://github.com/bblanchon/pdfium-binaries/releases/download/{}/pdfium-win-x64.tgz",
        PDFIUM_VERSION.replace('-', "/")
    );
    println!("Downloading {url}");

    let archive_path = PathBuf::from(&local)
        .join("planpaint-dev")
        .join("pdfium")
        .join(format!("{PDFIUM_VERSION}.tgz"));
    std::fs::create_dir_all(archive_path.parent().unwrap())?;

    let status = Command::new("curl")
        .args(["-L", "-o"])
        .arg(&archive_path)
        .arg(&url)
        .status()?;
    if !status.success() {
        return Err("curl failed — is curl.exe available?".into());
    }

    let hash = sha256_file(&archive_path)?;
    if hash != PDFIUM_ARCHIVE_SHA256 {
        std::fs::remove_file(&archive_path)?;
        return Err(format!(
            "Archive SHA-256 mismatch:\n  expected {PDFIUM_ARCHIVE_SHA256}\n  got      {hash}"
        )
        .into());
    }
    println!("SHA-256 verified.");

    std::fs::create_dir_all(&dest)?;
    let status = Command::new("tar")
        .args(["xzf"])
        .arg(&archive_path)
        .arg("-C")
        .arg(&dest)
        .status()?;
    if !status.success() {
        return Err("tar extraction failed".into());
    }
    std::fs::remove_file(&archive_path)?;

    if !dll.is_file() {
        return Err(format!("Expected {} after extraction", dll.display()).into());
    }
    println!("Installed: {}", dll.display());
    Ok(())
}

fn sha256_file(path: &std::path::Path) -> Result<String, Box<dyn Error>> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn package() -> Result<(), Box<dyn Error>> {
    let status = Command::new("cargo")
        .args([
            "build",
            "--release",
            "-p",
            "planpaint-desktop",
            "-p",
            "planpaint-cli",
            "-p",
            "planpaint-mcp",
        ])
        .status()?;
    if !status.success() {
        return Err("release build failed".into());
    }
    let target = PathBuf::from("target/release");
    let out = PathBuf::from("target/package");
    let _ = std::fs::create_dir_all(&out);
    let dir = out.join("planpaint");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    for name in [
        "planpaint-desktop.exe",
        "planpaint.exe",
        "planpaint-mcp.exe",
    ] {
        let src = target.join(name);
        if src.exists() {
            std::fs::copy(&src, dir.join(name))?;
        } else {
            eprintln!("warning: {name} not found");
        }
    }
    let pdfium_dir = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(format!(
            "planpaint-dev/pdfium/{PDFIUM_VERSION}/bin/pdfium.dll"
        ));
    if pdfium_dir.exists() {
        std::fs::copy(&pdfium_dir, dir.join("pdfium.dll"))?;
    } else {
        eprintln!("warning: pdfium.dll not found; run `cargo xtask setup-pdfium` first");
    }
    if PathBuf::from("THIRD_PARTY_NOTICES.txt").exists() {
        std::fs::copy(
            "THIRD_PARTY_NOTICES.txt",
            dir.join("THIRD_PARTY_NOTICES.txt"),
        )?;
    }
    let zip_path = out.join("planpaint.zip");
    let _ = std::fs::remove_file(&zip_path);
    let status = Command::new("tar")
        .args(["-a", "-cf"])
        .arg(&zip_path)
        .arg("-C")
        .arg(&out)
        .arg("planpaint")
        .status()?;
    if !status.success() {
        return Err("zip creation failed".into());
    }
    let size = std::fs::metadata(&zip_path)?.len();
    println!(
        "Package created: {} ({:.1} MB)",
        zip_path.display(),
        size as f64 / (1024.0 * 1024.0)
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["setup-pdfium"] {
        return setup_pdfium();
    }
    if args == ["package"] {
        return package();
    }
    if args != ["check-deps"] {
        return Err("usage: cargo xtask <check-deps | setup-pdfium | package>".into());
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
