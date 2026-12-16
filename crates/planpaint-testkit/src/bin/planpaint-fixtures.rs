//! Generate all synthetic fixtures into a directory.
//!
//! Usage: `planpaint-fixtures [OUT_DIR] [--dpi 72,150]`
//! Default OUT_DIR is `target/fixtures` (ignored by git).

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut out_dir = PathBuf::from("target/fixtures");
    let mut dpis = vec![72, 150];
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dpi" => {
                let list = args.next().ok_or("--dpi needs a value, e.g. 72,150")?;
                dpis = list
                    .split(',')
                    .map(|s| {
                        s.trim()
                            .parse::<u32>()
                            .map_err(|e| format!("bad dpi {s:?}: {e}"))
                    })
                    .collect::<Result<_, _>>()?;
            }
            "-h" | "--help" => {
                println!("usage: planpaint-fixtures [OUT_DIR] [--dpi 72,150]");
                return Ok(());
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            other => out_dir = PathBuf::from(other),
        }
    }

    for spec in planpaint_testkit::catalog() {
        let fixture = planpaint_testkit::generate(&spec, &dpis).map_err(|e| e.to_string())?;
        let written =
            planpaint_testkit::write_fixture(&out_dir, &fixture).map_err(|e| e.to_string())?;
        println!("{:<24} {} files", spec.name, written.len());
    }
    println!("fixtures written to {}", out_dir.display());
    Ok(())
}
