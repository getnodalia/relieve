// SPDX-License-Identifier: MIT OR Apache-2.0
//! STL: loose triangles, as text or binary.

use crate::util::{placed, y_to_z, Builder, Corner};
use crate::{bad, ExportOptions, Import, IoError, Output};
use glam::{Mat4, Vec3};
use relieve_scene::{MeshData, ObjectKind, Scene, Transform};
use std::fmt::Write;

pub(crate) fn read(b: &[u8], name: &str, y_up: bool, scale: f32) -> Result<Import, IoError> {
    let mut mesh = Builder::default();
    let mut add = |t: [Vec3; 3]| {
        let c = t.map(|at| Corner {
            at,
            uv: None,
            normal: None,
        });
        mesh.face(&c, 0, Some(false));
    };
    let count = b
        .get(80..84)
        .and_then(|c| c.try_into().ok())
        .map(u32::from_le_bytes);
    let mut warnings = Vec::new();
    let fits = |n: u32| b.len() as u64 >= 84 + n as u64 * 50;
    let text = b.trim_ascii_start().starts_with(b"solid");
    // Some binary files begin with “solid” too; their size gives them away.
    let binary =
        count.is_some_and(|n| b.len() as u64 == 84 + n as u64 * 50 || (!text && fits(n) && n > 0));
    if binary {
        for t in b[84..]
            .as_chunks::<50>()
            .0
            .iter()
            .take(count.unwrap_or(0) as usize)
        {
            let v = |at: usize| {
                let f = |i: usize| {
                    f32::from_le_bytes([t[at + i], t[at + i + 1], t[at + i + 2], t[at + i + 3]])
                };
                Vec3::new(f(0), f(4), f(8))
            };
            add([v(12), v(24), v(36)]);
        }
    } else if text {
        let mut tri = Vec::new();
        for (i, line) in b.split(|c| *c == b'\n').enumerate() {
            let line = String::from_utf8_lossy(line);
            let mut w = line.split_ascii_whitespace();
            match w.next() {
                Some("vertex") => {
                    let mut f = || w.next().and_then(|v| v.parse::<f32>().ok());
                    let (Some(x), Some(y), Some(z)) = (f(), f(), f()) else {
                        return bad(format!("line {}: a vertex needs three numbers", i + 1));
                    };
                    tri.push(Vec3::new(x, y, z));
                }
                Some("endloop") => {
                    if let [a, b, c] = tri[..] {
                        add([a, b, c]);
                    } else {
                        return bad(format!(
                            "line {}: a face with {} vertices",
                            i + 1,
                            tri.len()
                        ));
                    }
                    tri.clear();
                }
                _ => {}
            }
        }
    } else {
        return bad("this is not an STL file, or it is cut short");
    }
    if mesh.is_empty() {
        return bad("the STL file has no triangles");
    }
    if mesh.dropped > 0 {
        warnings.push(format!(
            "{} triangles without area were left out",
            mesh.dropped
        ));
    }
    let mut mesh = mesh.finish().map_err(|e| IoError::Bad(e.to_string()))?;
    mesh.transform(turn(y_up) * Mat4::from_scale(Vec3::splat(scale)));
    let mut scene = Scene::new();
    scene.add(
        name,
        ObjectKind::Mesh(MeshData::new(mesh)),
        Transform::default(),
        None,
    );
    Ok(Import { scene, warnings })
}

pub(crate) fn turn(y_up: bool) -> Mat4 {
    if y_up {
        y_to_z()
    } else {
        Mat4::IDENTITY
    }
}

pub(crate) fn write(
    scene: &Scene,
    name: &str,
    y_up: bool,
    options: &ExportOptions,
) -> Result<Vec<Output>, IoError> {
    let mut tris: Vec<[Vec3; 4]> = Vec::new();
    for p in placed(scene, y_up, options) {
        let at = p.mesh.positions();
        for (t, _) in p.mesh.triangles() {
            let [a, b, c] = t.map(|v| at[v as usize]);
            tris.push([(b - a).cross(c - a).normalize_or_zero(), a, b, c]);
        }
    }
    if tris.is_empty() {
        return bad("there is no mesh to write");
    }
    if options.text {
        let mut s = String::from("solid relieve\n");
        for [n, a, b, c] in &tris {
            // Writing to a string cannot fail.
            let _ = writeln!(s, "facet normal {} {} {}\n outer loop", n.x, n.y, n.z);
            for v in [a, b, c] {
                let _ = writeln!(s, "  vertex {} {} {}", v.x, v.y, v.z);
            }
            s.push_str(" endloop\nendfacet\n");
        }
        s.push_str("endsolid relieve\n");
        return Ok(vec![(name.into(), s.into_bytes())]);
    }
    let Ok(count) = u32::try_from(tris.len()) else {
        return bad("there are too many triangles for an STL file");
    };
    let mut out = Vec::with_capacity(84 + tris.len() * 50);
    let mut head = [b' '; 80];
    let title = b"Relieve binary STL";
    head[..title.len()].copy_from_slice(title);
    out.extend(head);
    out.extend(count.to_le_bytes());
    for t in &tris {
        for v in t {
            out.extend(v.to_array().iter().flat_map(|f| f.to_le_bytes()));
        }
        out.extend([0, 0]);
    }
    Ok(vec![(name.into(), out)])
}
