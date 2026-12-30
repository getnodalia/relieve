// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `.rel` file.
//!
//! `RELIEVE\0`, the version (u32), the length of the JSON (u32), the length of the binary part
//! (u64) and a checksum of both (u64), all little-endian; then the JSON and the binary part. The
//! JSON is the scene plus a table saying where in the binary part each mesh and picture is.

use crate::object::ObjectId;
use crate::scene::Scene;
use glam::{Vec2, Vec3};
use relieve_mesh::Mesh;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

/// What the files end in.
pub const EXTENSION: &str = "rel";
/// What earlier versions saved them as; those still open.
pub const OLDER_EXTENSIONS: &[&str] = &["relieve"];

/// Whether `path` names a Relieve file, by its extension, current or older.
pub fn is_own_path(path: &Path) -> bool {
    path.extension().is_some_and(|x| {
        x.eq_ignore_ascii_case(EXTENSION)
            || OLDER_EXTENSIONS
                .iter()
                .any(|old| x.eq_ignore_ascii_case(old))
    })
}
const MAGIC: &[u8; 8] = b"RELIEVE\0";
/// The first that knows of nodes. Files without them still say 1, which older versions open.
const VERSION: u32 = 2;
const HEAD: usize = 32;
const MAX_FILE: u64 = 8 << 30;

/// Why a file could not be read or written.
#[derive(Debug)]
pub enum FileError {
    /// The system said no.
    Io(std::io::Error),
    /// Not a Relieve file.
    NotRelieve,
    /// Made by a newer Relieve.
    Newer(u32),
    /// Damaged; the text says where.
    Damaged(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Io(e) => write!(f, "{e}"),
            FileError::NotRelieve => f.write_str("this is not a Relieve file"),
            FileError::Newer(v) => write!(
                f,
                "this file was made by a newer Relieve (format {v}); update to open it"
            ),
            FileError::Damaged(what) => write!(f, "the file is damaged: {what}"),
        }
    }
}

impl std::error::Error for FileError {}

impl From<std::io::Error> for FileError {
    fn from(e: std::io::Error) -> Self {
        FileError::Io(e)
    }
}

/// Where something is in the binary part: first byte and number of bytes.
type Span = [u64; 2];

#[derive(Default, Serialize, Deserialize)]
struct MeshTable {
    positions: Span,
    starts: Span,
    corners: Span,
    #[serde(default)]
    uvs: Option<Span>,
    #[serde(default)]
    normals: Option<Span>,
    materials: Span,
    smooth: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seams: Option<Span>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pins: Option<Span>,
}

#[derive(Serialize, Deserialize)]
struct Document {
    scene: Scene,
    meshes: Vec<MeshTable>,
    /// Which mesh each object has.
    mesh_of: BTreeMap<ObjectId, usize>,
    pictures: Vec<Span>,
}

struct Blob(Vec<u8>);

impl Blob {
    fn put(&mut self, bytes: impl IntoIterator<Item = u8>) -> Span {
        let from = self.0.len();
        self.0.extend(bytes);
        let size = self.0.len() - from;
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        [from as u64, size as u64]
    }

    fn floats(&mut self, v: impl Iterator<Item = f32>) -> Span {
        self.put(v.flat_map(f32::to_le_bytes))
    }

    fn whole(&mut self, v: &[u32]) -> Span {
        self.put(v.iter().flat_map(|v| v.to_le_bytes()))
    }
}

pub(crate) fn checksum(parts: &[&[u8]]) -> u64 {
    // FNV-1a over eight bytes at a time: finds damage, does not resist forgery.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for part in parts {
        for c in part.chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x0000_0100_0000_01b3);
            h ^= h >> 29;
        }
    }
    h
}

/// The scene as the bytes of a file.
pub fn to_bytes(scene: &Scene) -> Result<Vec<u8>, FileError> {
    let mut blob = Blob(Vec::new());
    let mut meshes = Vec::new();
    let mut mesh_of = BTreeMap::new();
    let mut known: HashMap<*const Mesh, usize> = HashMap::new();
    for o in &scene.objects {
        let Some(d) = o.mesh() else { continue };
        let i = *known.entry(Arc::as_ptr(&d.mesh)).or_insert_with(|| {
            let m = &d.mesh;
            let faces = 0..m.face_count();
            meshes.push(MeshTable {
                positions: blob.floats(m.positions().iter().flat_map(|p| p.to_array())),
                starts: blob.whole(m.starts()),
                corners: blob.whole(m.corners()),
                uvs: m
                    .has_uvs()
                    .then(|| blob.floats(m.uvs().iter().flat_map(|u| u.to_array()))),
                normals: (!m.custom_normals().is_empty())
                    .then(|| blob.floats(m.custom_normals().iter().flat_map(|n| n.to_array()))),
                materials: blob.put(faces.clone().flat_map(|f| m.material(f).to_le_bytes())),
                smooth: blob.put(faces.map(|f| m.is_smooth(f) as u8)),
                seams: (!m.seams().is_empty()).then(|| {
                    let ends: Vec<u32> = m.seams().iter().flat_map(|e| [e.0, e.1]).collect();
                    blob.whole(&ends)
                }),
                pins: (!m.pins().is_empty())
                    .then(|| blob.whole(&m.pins().iter().copied().collect::<Vec<u32>>())),
            });
            meshes.len() - 1
        });
        mesh_of.insert(o.id, i);
    }
    let pictures = scene
        .images
        .iter()
        .map(|i| blob.put(i.bytes.iter().copied()))
        .collect();
    let json = serde_json::to_vec(&Document {
        scene: scene.clone(),
        meshes,
        mesh_of,
        pictures,
    })
    .map_err(|e| FileError::Damaged(e.to_string()))?;
    let length = u32::try_from(json.len())
        .map_err(|_| FileError::Damaged("the scene has too many parts to save".into()))?;
    let mut out = Vec::with_capacity(HEAD + json.len() + blob.0.len());
    out.extend(MAGIC);
    let plain = scene.materials.iter().all(|m| m.nodes.is_plain());
    out.extend(if plain { 1 } else { VERSION }.to_le_bytes());
    out.extend(length.to_le_bytes());
    out.extend((blob.0.len() as u64).to_le_bytes());
    out.extend(checksum(&[&json, &blob.0]).to_le_bytes());
    out.extend(json);
    out.extend(blob.0);
    Ok(out)
}

fn part<'a>(blob: &'a [u8], s: Span, what: &str) -> Result<&'a [u8], FileError> {
    let gone = || FileError::Damaged(format!("the {what} are missing"));
    let from = usize::try_from(s[0]).map_err(|_| gone())?;
    let size = usize::try_from(s[1]).map_err(|_| gone())?;
    let to = from.checked_add(size).ok_or_else(gone)?;
    blob.get(from..to).ok_or_else(gone)
}

fn four<T>(b: &[u8], read: impl Fn([u8; 4]) -> T) -> Vec<T> {
    b.as_chunks::<4>().0.iter().map(|c| read(*c)).collect()
}

/// Reads a scene from the bytes of a file.
pub fn from_bytes(bytes: &[u8]) -> Result<Scene, FileError> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let long = |at: usize| -> Option<u64> {
        Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
    };
    if bytes.get(..8) != Some(MAGIC) {
        return Err(FileError::NotRelieve);
    }
    let short = || FileError::Damaged("it is cut short".into());
    let version = word(8).ok_or_else(short)?;
    if version > VERSION {
        return Err(FileError::Newer(version));
    }
    let (Some(json_len), Some(blob_len), Some(sum)) = (word(12), long(16), long(24)) else {
        return Err(short());
    };
    let body = &bytes[HEAD..];
    let json_len = json_len as usize;
    if body.len() as u64 != json_len as u64 + blob_len.min(MAX_FILE) || body.len() < json_len {
        return Err(short());
    }
    let (json, blob) = body.split_at(json_len);
    if checksum(&[json, blob]) != sum {
        return Err(FileError::Damaged("its contents changed".into()));
    }
    let mut doc: Document =
        serde_json::from_slice(json).map_err(|e| FileError::Damaged(e.to_string()))?;
    let mut meshes = Vec::with_capacity(doc.meshes.len());
    for t in &doc.meshes {
        let three = |s: Span, what| -> Result<Vec<Vec3>, FileError> {
            let f = four(part(blob, s, what)?, f32::from_le_bytes);
            Ok(f.as_chunks::<3>()
                .0
                .iter()
                .map(|c| Vec3::from(*c))
                .collect())
        };
        let uvs = match t.uvs {
            Some(s) => four(part(blob, s, "texture coordinates")?, f32::from_le_bytes)
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| Vec2::from(*c))
                .collect(),
            None => Vec::new(),
        };
        let mut mesh = Mesh::from_parts(
            three(t.positions, "vertices")?,
            four(part(blob, t.starts, "faces")?, u32::from_le_bytes),
            four(part(blob, t.corners, "corners")?, u32::from_le_bytes),
            uvs,
            match t.normals {
                Some(s) => three(s, "normals")?,
                None => Vec::new(),
            },
            part(blob, t.materials, "material slots")?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect(),
            part(blob, t.smooth, "shading")?
                .iter()
                .map(|b| *b != 0)
                .collect(),
        )
        .map_err(|e| FileError::Damaged(e.to_string()))?;
        if let Some(s) = t.seams {
            let ends = four(part(blob, s, "seams")?, u32::from_le_bytes);
            mesh.mark_seams(ends.as_chunks::<2>().0.iter().map(|e| (e[0], e[1])), true);
        }
        if let Some(s) = t.pins {
            mesh.pin(four(part(blob, s, "pins")?, u32::from_le_bytes), true);
        }
        meshes.push(Arc::new(mesh));
    }
    for o in &mut doc.scene.objects {
        let id = o.id;
        if let Some(d) = o.mesh_mut() {
            d.mesh = doc
                .mesh_of
                .get(&id)
                .and_then(|i| meshes.get(*i))
                .cloned()
                .ok_or_else(|| FileError::Damaged(format!("object {id} lost its mesh")))?;
        }
    }
    if doc.pictures.len() != doc.scene.images.len() {
        return Err(FileError::Damaged("some pictures are missing".into()));
    }
    for (i, s) in doc.scene.images.iter_mut().zip(&doc.pictures) {
        i.bytes = Arc::new(part(blob, *s, "pictures")?.to_vec());
    }
    doc.scene
        .check()
        .map_err(|e| FileError::Damaged(e.to_string()))?;
    Ok(doc.scene)
}

/// Writes a file whole or not at all: into a new one beside it, which then takes its place.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("the file needs a name"))?;
    let mut temp = std::ffi::OsString::from(".");
    temp.push(name);
    temp.push(format!(".{}.part", std::process::id()));
    let temp = path.with_file_name(temp);
    let done = std::fs::File::create(&temp)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if done.is_err() {
        // Only tidying up: the first error is the one to report.
        let _ = std::fs::remove_file(&temp);
    }
    done
}

/// Saves a scene.
pub fn save(scene: &Scene, path: &Path) -> Result<(), FileError> {
    Ok(write_atomic(path, &to_bytes(scene)?)?)
}

/// Opens a scene.
pub fn load(path: &Path) -> Result<Scene, FileError> {
    if std::fs::metadata(path)?.len() > MAX_FILE {
        return Err(FileError::Damaged("it is larger than 8 GB".into()));
    }
    from_bytes(&std::fs::read(path)?)
}
