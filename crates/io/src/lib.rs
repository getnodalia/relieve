// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reads and writes the files other 3D programs use: glTF and GLB, OBJ with its materials, STL
//! and PLY. What a file holds and Relieve cannot keep is said in the warnings, never dropped in
//! silence.

mod gltf_read;
mod gltf_write;
mod obj;
mod ply;
mod stl;
mod util;

use relieve_scene::Scene;
use std::path::{Component, Path, PathBuf};

pub use util::base64;

/// Why a file could not be read or written.
#[derive(Debug)]
pub enum IoError {
    /// The system said no.
    Io(PathBuf, std::io::Error),
    /// No reader or writer for that ending.
    Unknown(String),
    /// Broken, or it needs something Relieve does not read. The text says what.
    Bad(String),
}

impl std::fmt::Display for IoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IoError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            IoError::Unknown(e) => write!(
                f,
                "“{e}” files are not supported; use glb, gltf, obj, stl or ply"
            ),
            IoError::Bad(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for IoError {}

pub(crate) fn bad<T>(what: impl Into<String>) -> Result<T, IoError> {
    Err(IoError::Bad(what.into()))
}

/// The files Relieve reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// glTF in one binary file.
    Glb,
    /// glTF as JSON with its data beside it.
    Gltf,
    /// Wavefront OBJ, with its MTL.
    Obj,
    /// Triangles only.
    Stl,
    /// Stanford's polygon file.
    Ply,
}

impl Format {
    /// Every format.
    pub const ALL: [Format; 5] = [
        Format::Glb,
        Format::Gltf,
        Format::Obj,
        Format::Stl,
        Format::Ply,
    ];

    /// What its files end in.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Glb => "glb",
            Format::Gltf => "gltf",
            Format::Obj => "obj",
            Format::Stl => "stl",
            Format::Ply => "ply",
        }
    }

    /// The format of a file by its ending.
    pub fn of(path: &Path) -> Result<Format, IoError> {
        let ending = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        Format::ALL
            .into_iter()
            .find(|f| f.extension() == ending)
            .ok_or(IoError::Unknown(ending))
    }

    /// Whether files of this kind usually have Y up.
    pub fn y_up(self) -> bool {
        !matches!(self, Format::Stl | Format::Ply)
    }
}

/// How to read a file.
#[derive(Clone, Copy, Debug, Default)]
pub struct ImportOptions {
    /// Which way is up in the file: `Some(true)` for Y, `Some(false)` for Z, `None` for what is
    /// usual in that kind. glTF is always Y.
    pub y_up: Option<bool>,
    /// Metres per unit of the file; zero means one.
    pub scale: f32,
}

impl ImportOptions {
    fn scale(&self) -> f32 {
        or_one(self.scale)
    }
}

fn or_one(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// How to write a file.
#[derive(Clone, Debug, Default)]
pub struct ExportOptions {
    /// Which way is up in the file; as in [`ImportOptions`].
    pub y_up: Option<bool>,
    /// Metres per unit of the file; zero means one. glTF is always in metres.
    pub scale: f32,
    /// Writes STL and PLY as text.
    pub text: bool,
    /// Only these objects; empty for all that are shown.
    pub only: Vec<relieve_scene::ObjectId>,
}

impl ExportOptions {
    pub(crate) fn scale(&self) -> f32 {
        or_one(self.scale)
    }
}

/// What came out of a file.
#[derive(Debug)]
pub struct Import {
    /// What it holds.
    pub scene: Scene,
    /// What it holds that could not be kept.
    pub warnings: Vec<String>,
}

/// Finds the files another one names, such as pictures.
pub(crate) type Beside<'a> = dyn Fn(&str) -> Result<Vec<u8>, String> + 'a;

const MAX_FILE: u64 = 4 << 30;

fn read(path: &Path) -> Result<Vec<u8>, IoError> {
    let fail = |e| IoError::Io(path.to_owned(), e);
    if std::fs::metadata(path).map_err(fail)?.len() > MAX_FILE {
        return bad("the file is larger than 4 GB");
    }
    std::fs::read(path).map_err(fail)
}

/// Reads a file into a new scene.
pub fn import(path: &Path, options: &ImportOptions) -> Result<Import, IoError> {
    let format = Format::of(path)?;
    let bytes = read(path)?;
    let name = path
        .file_stem()
        .map_or("Mesh".into(), |s| s.to_string_lossy().into_owned());
    let folder = path.parent().unwrap_or(Path::new("")).to_owned();
    let beside = move |name: &str| {
        // Only files in the same folder or under it: a model must not reach for others.
        let rel = Path::new(name);
        let inside = rel
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return Err(format!("“{name}” is outside the folder of the file"));
        }
        read(&folder.join(rel)).map_err(|e| e.to_string())
    };
    import_bytes(&bytes, format, &name, options, &beside)
}

/// Reads a file already in memory. `beside` gives the files it names.
pub fn import_bytes(
    bytes: &[u8],
    format: Format,
    name: &str,
    options: &ImportOptions,
    beside: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Import, IoError> {
    let y_up = options.y_up.unwrap_or(format.y_up());
    let mut import = match format {
        Format::Glb | Format::Gltf => gltf_read::read(bytes, options.scale(), beside)?,
        Format::Obj => obj::read(bytes, name, y_up, options.scale(), beside)?,
        Format::Stl => stl::read(bytes, name, y_up, options.scale())?,
        Format::Ply => ply::read(bytes, name, y_up, options.scale())?,
    };
    import
        .scene
        .check()
        .map_err(|e| IoError::Bad(e.to_string()))?;
    Ok(import)
}

/// One file to write: its name and what goes in it.
pub type Output = (String, Vec<u8>);

/// The files a scene becomes; the first is the main one, called `name`.
pub fn export_bytes(
    scene: &Scene,
    format: Format,
    name: &str,
    options: &ExportOptions,
) -> Result<Vec<Output>, IoError> {
    let y_up = options.y_up.unwrap_or(format.y_up());
    match format {
        Format::Glb => gltf_write::write(scene, name, true, options),
        Format::Gltf => gltf_write::write(scene, name, false, options),
        Format::Obj => obj::write(scene, name, y_up, options),
        Format::Stl => stl::write(scene, name, y_up, options),
        Format::Ply => ply::write(scene, name, y_up, options),
    }
}

/// Writes the scene to a file, and what it needs beside it. Returns the files written.
pub fn export(
    scene: &Scene,
    path: &Path,
    options: &ExportOptions,
) -> Result<Vec<PathBuf>, IoError> {
    let format = Format::of(path)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = path.parent().unwrap_or(Path::new(""));
    let files = export_bytes(scene, format, &name, options)?;
    let mut out = Vec::new();
    // The main file last: if one of the others fails, the old main file still stands.
    for (i, (name, bytes)) in files.iter().enumerate().rev() {
        let to = if i == 0 {
            path.to_owned()
        } else {
            folder.join(name)
        };
        relieve_scene::write_atomic(&to, bytes).map_err(|e| IoError::Io(to.clone(), e))?;
        out.insert(0, to);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
