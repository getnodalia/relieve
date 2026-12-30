// SPDX-License-Identifier: MIT OR Apache-2.0
//! Handing a model to a project of Orbe, Nodalia's game engine.
//!
//! The model goes as a GLB into the project's `assets` folder, where Orbe's editor imports it by
//! itself, with a small file beside it that says where it came from (Foundation's standard for
//! exchange between apps). Sending again replaces both, and Orbe imports the new one.

use super::file::{pictures, write_out};
use crate::params::Params;
use crate::{Done, EngineError, Session};
use relieve_io::ExportOptions;
use relieve_scene::{ObjectId, Scene};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

/// The file that marks the top folder of a project of Orbe.
const PROJECT: &str = "project.godot";
/// Where models go inside the project.
const FOLDER: &str = "assets";
/// The longest name a model gets.
const NAME: usize = 80;
/// The longest file beside a model that is read.
const SIDECAR: u64 = 16 * 1024;
/// How many folders up the way to the document may go; beyond that it says more about the
/// computer than about the project.
const UP: usize = 3;

/// What was sent.
#[derive(Debug)]
pub struct Sent {
    pub model: PathBuf,
    pub warnings: Vec<String>,
}

/// Whether a folder is the top of a project of Orbe.
pub fn is_orbe_project(folder: &Path) -> bool {
    folder.join(PROJECT).is_file()
}

/// A name that any system takes for a file.
fn file_name(wanted: &str) -> String {
    let kept: String = wanted
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(NAME)
        .collect();
    let kept = kept.trim_matches(['.', ' ']);
    // Names Windows keeps for devices.
    let stem = kept
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    match kept {
        "" => "model".into(),
        _ if device => format!("_{kept}"),
        _ => kept.into(),
    }
}

/// The way from a folder to a file, with `/`, if it is short enough to mean something elsewhere.
fn way(from: &Path, to: &Path) -> Option<String> {
    let from = std::path::absolute(from).ok()?;
    let from: Vec<Component> = from.components().collect();
    let to = std::path::absolute(to).ok()?;
    let to: Vec<Component> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = from.len() - shared;
    // Nothing but the root in common, or too far.
    if shared < 2 || up > UP {
        return None;
    }
    let mut parts = vec!["..".to_owned(); up];
    for c in to.iter().skip(shared) {
        parts.push(c.as_os_str().to_str()?.to_owned());
    }
    Some(parts.join("/"))
}

/// A string as TOML writes it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Whether the file beside a model says that Relieve wrote it.
fn ours(sidecar: &Path) -> bool {
    let small = std::fs::metadata(sidecar).is_ok_and(|m| m.len() <= SIDECAR);
    small
        && std::fs::read_to_string(sidecar)
            .is_ok_and(|t| t.lines().any(|l| l.trim() == "source_app = \"relieve\""))
}

/// Writes the scene into a project of Orbe. `document` is where the scene is saved, `name` what
/// the model is called, `only` what to send (nothing for all that is shown), and `replace`
/// lets it write over a model of that name that Relieve did not write.
pub fn send_to_orbe(
    scene: &Scene,
    document: Option<&Path>,
    project: &Path,
    name: &str,
    only: Vec<ObjectId>,
    pixels: u32,
    replace: bool,
) -> Result<Sent, EngineError> {
    // Naming the project file is as good as naming its folder.
    let project = match project.file_name() {
        Some(n) if n == PROJECT => project.parent().unwrap_or(Path::new("")),
        _ => project,
    };
    if !is_orbe_project(project) {
        return Err(EngineError(format!(
            "“{}” is not an Orbe project: it has no {PROJECT}",
            project.display()
        )));
    }
    let folder = project.join(FOLDER);
    let fail = |p: &Path, e: std::io::Error| EngineError(format!("{}: {e}", p.display()));
    std::fs::create_dir_all(&folder).map_err(|e| fail(&folder, e))?;
    let name = file_name(name);
    let model = folder.join(format!("{name}.glb"));
    let sidecar = folder.join(format!("{name}.nodalia.toml"));
    if !replace && model.symlink_metadata().is_ok() && !ours(&sidecar) {
        return Err(EngineError(format!(
            "there is already a “{name}.glb” in the project that did not come from Relieve; \
             give another “name”, or “replace”: true"
        )));
    }
    let options = ExportOptions {
        only,
        ..ExportOptions::default()
    };
    let (_, warnings) = write_out(scene, &model, &options, pixels)?;
    let bytes = std::fs::read(&model).map_err(|e| fail(&model, e))?;
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut text = format!(
        "source_app = \"relieve\"\nsource_version = \"{}\"\n",
        env!("CARGO_PKG_VERSION")
    );
    if let Some(source) = document.and_then(|d| way(&folder, d)) {
        text.push_str(&format!("source = {}\n", quoted(&source)));
    }
    text.push_str(&format!(
        "format = \"glb\"\nsha256 = \"{hash}\"\nunits = \"m\"\nup = \"+y\"\n"
    ));
    relieve_scene::write_atomic(&sidecar, text.as_bytes()).map_err(|e| fail(&sidecar, e))?;
    Ok(Sent { model, warnings })
}

/// What a model is called if nobody says: as the document, or as the first thing selected.
pub(super) fn called(s: &Session) -> String {
    let file = s.path.as_ref().and_then(|p| p.file_stem());
    let first = || s.selected().first().and_then(|id| s.scene().object(*id));
    match file {
        Some(f) => f.to_string_lossy().into_owned(),
        None => first().map_or_else(|| "model".into(), |o| o.name.clone()),
    }
}

pub(super) fn send(s: &mut Session, p: Params<'_>) -> Done {
    let project = PathBuf::from(p.need_text("project")?);
    let selected = p.flag("selected", false)?;
    let only = if selected {
        s.selected().to_vec()
    } else {
        Vec::new()
    };
    if selected && only.is_empty() {
        return Err("nothing is selected".into());
    }
    let name = match p.text("name")?.filter(|t| !t.is_empty()) {
        Some(t) => t.to_owned(),
        None => called(s),
    };
    let sent = send_to_orbe(
        s.scene(),
        s.path.as_deref(),
        &project,
        &name,
        only,
        pictures(p, "pictures", 0)?,
        p.flag("replace", false)?,
    )?;
    s.warnings = sent.warnings;
    Ok(json!({ "model": sent.model, "warnings": s.warnings }))
}
