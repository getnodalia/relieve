// SPDX-License-Identifier: MIT OR Apache-2.0
//! PLY: polygons as text or binary, in either byte order.

use crate::stl::turn;
use crate::util::{placed, turn_normals, Builder, Corner};
use crate::{bad, ExportOptions, Import, IoError, Output};
use glam::{Mat4, Vec2, Vec3};
use relieve_scene::{MeshData, ObjectKind, Scene, Transform};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Little,
    Big,
}

#[derive(Clone, Copy)]
enum Num {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Num {
    fn parse(s: &str) -> Option<Num> {
        Some(match s {
            "char" | "int8" => Num::I8,
            "uchar" | "uint8" => Num::U8,
            "short" | "int16" => Num::I16,
            "ushort" | "uint16" => Num::U16,
            "int" | "int32" => Num::I32,
            "uint" | "uint32" => Num::U32,
            "float" | "float32" => Num::F32,
            "double" | "float64" => Num::F64,
            _ => return None,
        })
    }
}

struct Property {
    name: String,
    /// The type of the length, for a list.
    list: Option<Num>,
    num: Num,
}

struct Element {
    name: String,
    count: usize,
    properties: Vec<Property>,
}

struct Body<'a> {
    rest: &'a [u8],
    kind: Kind,
}

impl Body<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (b, rest) = self.rest.split_first_chunk::<N>()?;
        self.rest = rest;
        let mut b = *b;
        if self.kind == Kind::Big {
            b.reverse();
        }
        Some(b)
    }

    fn next(&mut self, n: Num) -> Option<f64> {
        if self.kind == Kind::Text {
            let s = self.rest.trim_ascii_start();
            let end = s
                .iter()
                .position(|b| b.is_ascii_whitespace())
                .unwrap_or(s.len());
            let (word, rest) = s.split_at(end);
            self.rest = rest;
            return std::str::from_utf8(word).ok()?.parse().ok();
        }
        Some(match n {
            Num::I8 => i8::from_le_bytes(self.bytes()?).into(),
            Num::U8 => u8::from_le_bytes(self.bytes()?).into(),
            Num::I16 => i16::from_le_bytes(self.bytes()?).into(),
            Num::U16 => u16::from_le_bytes(self.bytes()?).into(),
            Num::I32 => i32::from_le_bytes(self.bytes()?).into(),
            Num::U32 => u32::from_le_bytes(self.bytes()?).into(),
            Num::F32 => f32::from_le_bytes(self.bytes()?).into(),
            Num::F64 => f64::from_le_bytes(self.bytes()?),
        })
    }
}

pub(crate) fn read(b: &[u8], name: &str, y_up: bool, scale: f32) -> Result<Import, IoError> {
    let mut rest = b;
    let mut line = || -> Option<String> {
        let end = rest.iter().position(|c| *c == b'\n')?;
        let l = String::from_utf8_lossy(&rest[..end]).trim().to_owned();
        rest = &rest[end + 1..];
        Some(l)
    };
    if line().as_deref() != Some("ply") {
        return bad("this is not a PLY file");
    }
    let mut kind = None;
    let mut elements: Vec<Element> = Vec::new();
    loop {
        let Some(l) = line() else {
            return bad("the PLY header does not end");
        };
        let w: Vec<&str> = l.split_ascii_whitespace().collect();
        match w[..] {
            ["format", f, _] => {
                kind = match f {
                    "ascii" => Some(Kind::Text),
                    "binary_little_endian" => Some(Kind::Little),
                    "binary_big_endian" => Some(Kind::Big),
                    _ => return bad(format!("unknown PLY format “{f}”")),
                }
            }
            ["element", name, n] => {
                let Ok(count) = n.parse() else {
                    return bad(format!("“{n}” is not a number of {name}"));
                };
                elements.push(Element {
                    name: name.into(),
                    count,
                    properties: Vec::new(),
                });
            }
            ["property", ref t @ .., name] => {
                let list = match t {
                    ["list", n, _] => Some(Num::parse(n)),
                    _ => None,
                };
                let num = t.last().and_then(|t| Num::parse(t));
                let (Some(num), Some(e)) = (num, elements.last_mut()) else {
                    return bad(format!("cannot read the PLY property “{l}”"));
                };
                e.properties.push(Property {
                    name: name.into(),
                    list: match list {
                        Some(None) => return bad(format!("cannot read the PLY property “{l}”")),
                        Some(n) => n,
                        None => None,
                    },
                    num,
                });
            }
            ["end_header"] => break,
            _ => {}
        }
    }
    let Some(kind) = kind else {
        return bad("the PLY header does not say its format");
    };
    let mut body = Body { rest, kind };
    let mut mesh = Builder::default();
    let mut warnings = Vec::new();
    let (mut at, mut normals, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
    let mut wild = 0;
    let short = || IoError::Bad("the PLY file is cut short".into());
    for e in &elements {
        // Every item takes at least a byte, so a count past that is a lie.
        if !e.properties.is_empty() && e.count > body.rest.len() {
            return Err(short());
        }
        let find = |names: &[&str]| {
            e.properties
                .iter()
                .position(|p| p.list.is_none() && names.contains(&p.name.as_str()))
        };
        if e.properties.is_empty() {
            continue;
        }
        let vertex = e.name == "vertex";
        let face = e.name == "face";
        let xyz = [find(&["x"]), find(&["y"]), find(&["z"])];
        let nxyz = [find(&["nx"]), find(&["ny"]), find(&["nz"])];
        let st = [
            find(&["s", "u", "texture_u"]),
            find(&["t", "v", "texture_v"]),
        ];
        if vertex && find(&["red", "r", "diffuse_red"]).is_some() {
            warnings.push("vertex colours are not supported and were left out".to_owned());
        }
        let ring = e.properties.iter().position(|p| {
            p.list.is_some() && matches!(p.name.as_str(), "vertex_indices" | "vertex_index")
        });
        if !vertex && !face {
            warnings.push(format!("the “{}” part was left out", e.name));
        }
        let mut row = vec![0f64; e.properties.len()];
        let mut list: Vec<f64> = Vec::new();
        for _ in 0..e.count {
            for (i, p) in e.properties.iter().enumerate() {
                if let Some(len) = p.list {
                    let n = body.next(len).ok_or_else(short)?;
                    if !(0.0..=body.rest.len() as f64).contains(&n) {
                        return Err(short());
                    }
                    let keep = face && Some(i) == ring;
                    if keep {
                        list.clear();
                    }
                    for _ in 0..n as usize {
                        let v = body.next(p.num).ok_or_else(short)?;
                        if keep {
                            list.push(v);
                        }
                    }
                } else {
                    row[i] = body.next(p.num).ok_or_else(short)?;
                }
            }
            let v3 = |k: [Option<usize>; 3]| {
                Some(Vec3::new(
                    row[k[0]?] as f32,
                    row[k[1]?] as f32,
                    row[k[2]?] as f32,
                ))
            };
            if vertex {
                let Some(p) = v3(xyz) else {
                    return bad("the PLY vertices have no x, y and z");
                };
                at.push(p);
                normals.push(v3(nxyz));
                uvs.push(match st {
                    [Some(s), Some(t)] => Some(Vec2::new(row[s] as f32, row[t] as f32)),
                    _ => None,
                });
            } else if face && ring.is_some() {
                let corners: Option<Vec<Corner>> = list
                    .iter()
                    .map(|v| {
                        let v = *v as usize;
                        Some(Corner {
                            at: *at.get(v)?,
                            uv: uvs[v],
                            normal: normals[v],
                        })
                    })
                    .collect();
                match corners {
                    Some(c) => mesh.face(&c, 0, None),
                    None => wild += 1,
                }
            }
        }
    }
    if mesh.is_empty() {
        return bad("the PLY file has no faces; point clouds are not supported");
    }
    if wild + mesh.dropped > 0 {
        warnings.push(format!(
            "{} broken faces were left out",
            wild + mesh.dropped
        ));
    }
    let mesh = mesh.finish().map_err(|e| IoError::Bad(e.to_string()))?;
    let mesh = place_mesh(mesh, turn(y_up) * Mat4::from_scale(Vec3::splat(scale)))?;
    let mut scene = Scene::new();
    scene.add(
        name,
        ObjectKind::Mesh(MeshData::new(mesh)),
        Transform::default(),
        None,
    );
    Ok(Import { scene, warnings })
}

/// Moves a mesh by a turn and an even scale, and its own normals with it.
pub(crate) fn place_mesh(
    mut mesh: relieve_mesh::Mesh,
    m: Mat4,
) -> Result<relieve_mesh::Mesh, IoError> {
    let mut normals = mesh.custom_normals().to_vec();
    mesh.transform(m);
    if normals.is_empty() {
        return Ok(mesh);
    }
    turn_normals(&mut normals, m);
    let faces = 0..mesh.face_count();
    relieve_mesh::Mesh::from_parts(
        mesh.positions().to_vec(),
        mesh.starts().to_vec(),
        mesh.corners().to_vec(),
        mesh.uvs().to_vec(),
        normals,
        faces.clone().map(|f| mesh.material(f)).collect(),
        faces.map(|f| mesh.is_smooth(f)).collect(),
    )
    .map_err(|e| IoError::Bad(e.to_string()))
}

pub(crate) fn write(
    scene: &Scene,
    name: &str,
    y_up: bool,
    options: &ExportOptions,
) -> Result<Vec<Output>, IoError> {
    // PLY keeps coordinates and normals per vertex, so a vertex is written once for each
    // different pair it has.
    let mut verts: Vec<[f32; 8]> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    let mut with_uvs = false;
    for p in placed(scene, y_up, options) {
        let mut known: HashMap<[u32; 8], u32> = HashMap::new();
        with_uvs |= p.mesh.has_uvs();
        for f in 0..p.mesh.face_count() {
            let r = p.mesh.range(f);
            let ring = r
                .map(|c| {
                    let q = p.mesh.positions()[p.mesh.corners()[c] as usize];
                    let n = p.normals.get(c).copied().unwrap_or_default();
                    let u = p.mesh.uvs().get(c).copied().unwrap_or_default();
                    let v = [q.x, q.y, q.z, n.x, n.y, n.z, u.x, u.y];
                    *known.entry(v.map(f32::to_bits)).or_insert_with(|| {
                        verts.push(v);
                        (verts.len() - 1) as u32
                    })
                })
                .collect();
            faces.push(ring);
        }
    }
    if faces.is_empty() {
        return bad("there is no mesh to write");
    }
    let mut head = format!(
        "ply\nformat {} 1.0\ncomment made by Relieve\nelement vertex {}\n",
        if options.text {
            "ascii"
        } else {
            "binary_little_endian"
        },
        verts.len()
    );
    let names = ["x", "y", "z", "nx", "ny", "nz", "s", "t"];
    let width = if with_uvs { 8 } else { 6 };
    for n in &names[..width] {
        // Writing to a string cannot fail.
        let _ = writeln!(head, "property float {n}");
    }
    let _ = write!(
        head,
        "element face {}\nproperty list uint uint vertex_indices\nend_header\n",
        faces.len()
    );
    let mut out = head.into_bytes();
    if options.text {
        let mut s = String::new();
        for v in &verts {
            let row: Vec<String> = v[..width].iter().map(f32::to_string).collect();
            let _ = writeln!(s, "{}", row.join(" "));
        }
        for f in &faces {
            let _ = write!(s, "{}", f.len());
            for v in f {
                let _ = write!(s, " {v}");
            }
            s.push('\n');
        }
        out.extend(s.into_bytes());
    } else {
        for v in &verts {
            out.extend(v[..width].iter().flat_map(|f| f.to_le_bytes()));
        }
        for f in &faces {
            out.extend((f.len() as u32).to_le_bytes());
            out.extend(f.iter().flat_map(|v| v.to_le_bytes()));
        }
    }
    Ok(vec![(name.into(), out)])
}
