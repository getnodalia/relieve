// SPDX-License-Identifier: MIT OR Apache-2.0
//! `cargo xtask`: the checks that are not the compiler's. `layers` keeps every dependency
//! pointing down, `assets` keeps every picture and font credited, and `ci` runs the whole gate.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Every package and how high it sits: it may only depend on packages that sit lower.
const LAYERS: [(&str, u8); 8] = [
    ("relieve-mesh", 0),
    ("relieve-scene", 1),
    ("relieve-io", 2),
    ("relieve-render", 2),
    ("relieve-engine", 3),
    ("relieve-viewport", 4),
    ("relieve-cli", 5),
    ("relieve", 5),
];

/// What only the window may use.
const WINDOW_ONLY: [&str; 4] = ["egui", "eframe", "winit", "rfd"];

/// The kinds of file that are somebody's work and need a line in `ATTRIBUTION.md`.
const ASSETS: [&str; 12] = [
    "png", "jpg", "jpeg", "svg", "ico", "icns", "ttf", "otf", "exr", "hdr", "webp", "tiff",
];

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    let done = match task.as_deref() {
        Some("layers") => layers(),
        Some("assets") => assets(),
        Some("ci") => ci(),
        _ => Err("usage: cargo xtask layers | assets | ci".to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.parent().unwrap_or(here).to_path_buf()
}

fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(root())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn layer(name: &str) -> Option<u8> {
    LAYERS.iter().find(|l| l.0 == name).map(|l| l.1)
}

/// Why `package` may not depend on `on`, if it may not.
fn objection(package: &str, on: &str) -> Option<String> {
    let at = layer(package)?;
    if let Some(below) = layer(on) {
        if below >= at {
            return Some(format!(
                "{package} may not depend on {on}: it is not below it"
            ));
        }
    }
    if at < 5 && WINDOW_ONLY.contains(&on) {
        return Some(format!(
            "{package} may not depend on {on}: only the window may"
        ));
    }
    None
}

fn layers() -> Result<(), String> {
    let text = output("cargo", &["metadata", "--no-deps", "--format-version", "1"])?;
    let all: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let packages = all["packages"].as_array().ok_or("no packages")?;
    let mut wrong = Vec::new();
    for p in packages {
        let name = p["name"].as_str().unwrap_or_default();
        if name == "xtask" {
            continue;
        }
        if layer(name).is_none() {
            wrong.push(format!("{name} has no layer: add it to xtask/src/main.rs"));
        }
        for d in p["dependencies"].as_array().into_iter().flatten() {
            if d["kind"].as_str() == Some("dev") {
                continue;
            }
            wrong.extend(objection(name, d["name"].as_str().unwrap_or_default()));
        }
    }
    report(wrong)
}

/// Whether `file` is what `pattern` names; a `*` stands for any stretch of it.
fn matches(pattern: &str, file: &str) -> bool {
    let mut parts = pattern.split('*');
    let start = parts.next().unwrap_or_default();
    let Some(mut left) = file.strip_prefix(start) else {
        return false;
    };
    let rest: Vec<&str> = parts.collect();
    let Some((end, middle)) = rest.split_last() else {
        return left.is_empty();
    };
    for m in middle {
        let Some(at) = left.find(m) else {
            return false;
        };
        left = left.get(at + m.len()..).unwrap_or_default();
    }
    left.ends_with(end)
}

/// Whether `ledger` credits `file`, naming it between backquotes.
fn credited(ledger: &str, file: &str) -> bool {
    let mut named = ledger.split('`').skip(1).step_by(2);
    named.any(|pattern| matches(pattern, file))
}

fn assets() -> Result<(), String> {
    let ledger = std::fs::read_to_string(root().join("ATTRIBUTION.md"))
        .map_err(|e| format!("ATTRIBUTION.md: {e}"))?;
    let tracked = output(
        "git",
        &["ls-files", "--cached", "--others", "--exclude-standard"],
    )?;
    let wrong = tracked
        .lines()
        .filter(|f| {
            Path::new(f)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ASSETS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .filter(|f| root().join(f).exists() && !credited(&ledger, f))
        .map(|f| format!("{f} has no row in ATTRIBUTION.md"))
        .collect();
    report(wrong)
}

fn report(wrong: Vec<String>) -> Result<(), String> {
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\nxtask: "))
    }
}

fn ci() -> Result<(), String> {
    let cargo = |args: &[&str]| -> Result<(), String> {
        let ok = Command::new("cargo")
            .args(args)
            .current_dir(root())
            .status()
            .map_err(|e| e.to_string())?
            .success();
        ok.then_some(())
            .ok_or_else(|| format!("cargo {} failed", args.join(" ")))
    };
    cargo(&["fmt", "--all", "--", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ])?;
    cargo(&["test", "--workspace", "--locked"])?;
    layers()?;
    assets()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependencies_point_down() {
        assert!(objection("relieve-engine", "relieve-mesh").is_none());
        assert!(objection("relieve-mesh", "relieve-engine").is_some());
        assert!(objection("relieve-io", "relieve-render").is_some());
        assert!(objection("relieve-viewport", "egui").is_some());
        assert!(objection("relieve", "egui").is_none());
    }

    #[test]
    fn a_file_is_credited_by_name_or_by_folder() {
        let ledger = "| `assets/a.png` | `assets/icons/*.svg` |";
        assert!(credited(ledger, "assets/a.png"));
        assert!(credited(ledger, "assets/icons/x.svg"));
        assert!(!credited(ledger, "assets/icons/x.png"));
        assert!(!credited(ledger, "assets/b.png"));
        assert!(matches("a/*/b.*", "a/16x16/b.svg"));
        assert!(!matches("a/*/b.*", "a/b.svg"));
    }
}
