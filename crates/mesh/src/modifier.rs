// SPDX-License-Identifier: MIT OR Apache-2.0
//! Modifiers: operations kept as a list on an object and worked out again whenever the mesh
//! under them changes, so that nothing is lost by trying them.

use crate::boolean::{boolean, BooleanKind};
use crate::deform::{displace, simple_deform, smooth_vertices, Axis, DeformKind};
use crate::edit::{merge_by_distance, mirror_geometry, solidify};
use crate::mesh::{Mesh, MeshError, MAX_CORNERS, MAX_VERTICES};
use crate::subdivide::catmull_clark;
use crate::topology::Topology;
use crate::{bevel_edges, EdgeKey};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One modifier with its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Modifier {
    /// Catmull-Clark subdivision; `simple` splits without smoothing.
    Subdivision {
        /// Times to subdivide.
        levels: u32,
        /// Whether to leave the shape as it is.
        #[serde(default)]
        simple: bool,
    },
    /// A mirror image across the object's own planes.
    Mirror {
        /// Which axes to mirror along.
        axes: [bool; 3],
        /// Vertices this near the plane are joined with their image.
        weld: f32,
    },
    /// Copies in a row.
    Array {
        /// How many, the original included.
        count: u32,
        /// From one to the next, in sizes of the mesh.
        relative: Vec3,
        /// From one to the next, in units.
        constant: Vec3,
        /// Joins vertices of neighbours this near; zero leaves them apart.
        #[serde(default)]
        weld: f32,
    },
    /// Gives a surface a thickness.
    Solidify {
        /// How thick.
        thickness: f32,
        /// Where the original is: -1 outside, 0 middle, 1 inside.
        offset: f32,
    },
    /// Cuts off or rounds edges sharper than an angle.
    Bevel {
        /// How far from each edge.
        width: f32,
        /// Faces across.
        segments: u32,
        /// Edges that turn more than this many degrees.
        angle: f32,
    },
    /// Noise along the normals.
    Displace {
        /// How far.
        strength: f32,
        /// How wide the bumps are.
        size: f32,
        /// Layers of finer bumps.
        detail: u32,
        /// Another number, another pattern.
        seed: u32,
    },
    /// Twist, bend or taper.
    Deform {
        /// Which.
        kind: DeformKind,
        /// Along what.
        axis: Axis,
        /// Degrees for twist and bend, a share of the size for taper.
        amount: f32,
    },
    /// Evens the surface out.
    Smooth {
        /// How far each time.
        factor: f32,
        /// How many times.
        times: u32,
    },
    /// Joins vertices that are near each other.
    Weld {
        /// How near.
        distance: f32,
    },
    /// Splits every face into triangles.
    Triangulate,
    /// Joins another object to it, cuts it away or keeps what both share.
    Boolean {
        /// Which.
        operation: BooleanKind,
        /// The other object, by its number.
        with: Option<u32>,
        /// The slot of the material of the faces that come from the other.
        #[serde(default)]
        slot: u16,
    },
}

impl Modifier {
    /// The name of each kind, as commands and files use it.
    pub const KINDS: [&'static str; 11] = [
        "subdivision",
        "mirror",
        "array",
        "solidify",
        "bevel",
        "displace",
        "deform",
        "smooth",
        "weld",
        "triangulate",
        "boolean",
    ];

    /// A modifier with settings to start from. `size` is the length of the mesh's diagonal.
    pub fn starting(kind: &str, size: f32) -> Option<Modifier> {
        let s = if size.is_finite() && size > 0.0 {
            size
        } else {
            1.0
        };
        Some(match kind {
            "subdivision" => Modifier::Subdivision {
                levels: 2,
                simple: false,
            },
            "mirror" => Modifier::Mirror {
                axes: [true, false, false],
                weld: 0.001,
            },
            "array" => Modifier::Array {
                count: 3,
                relative: Vec3::new(1.1, 0.0, 0.0),
                constant: Vec3::ZERO,
                weld: 0.0,
            },
            "solidify" => Modifier::Solidify {
                thickness: s * 0.02,
                offset: -1.0,
            },
            "bevel" => Modifier::Bevel {
                width: s * 0.02,
                segments: 3,
                angle: 30.0,
            },
            "displace" => Modifier::Displace {
                strength: s * 0.03,
                size: s * 0.2,
                detail: 3,
                seed: 0,
            },
            "deform" => Modifier::Deform {
                kind: DeformKind::Twist,
                axis: Axis::Z,
                amount: 45.0,
            },
            "smooth" => Modifier::Smooth {
                factor: 0.5,
                times: 4,
            },
            "weld" => Modifier::Weld { distance: 0.001 },
            "triangulate" => Modifier::Triangulate,
            "boolean" => Modifier::Boolean {
                operation: BooleanKind::Difference,
                with: None,
                slot: 0,
            },
            _ => return None,
        })
    }

    /// The name of this kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Modifier::Subdivision { .. } => "subdivision",
            Modifier::Mirror { .. } => "mirror",
            Modifier::Array { .. } => "array",
            Modifier::Solidify { .. } => "solidify",
            Modifier::Bevel { .. } => "bevel",
            Modifier::Displace { .. } => "displace",
            Modifier::Deform { .. } => "deform",
            Modifier::Smooth { .. } => "smooth",
            Modifier::Weld { .. } => "weld",
            Modifier::Triangulate => "triangulate",
            Modifier::Boolean { .. } => "boolean",
        }
    }

    /// The other object it works with.
    pub fn other(&self) -> Option<u32> {
        match self {
            Modifier::Boolean { with, .. } => *with,
            _ => None,
        }
    }

    /// The mesh after this modifier. `other` gives the mesh of another object, placed as this one
    /// sees it.
    pub fn apply(&self, mesh: &Mesh, other: &mut Others<'_>) -> Result<Mesh, MeshError> {
        match self {
            Modifier::Subdivision { levels, simple } => catmull_clark(mesh, *levels, *simple),
            Modifier::Mirror { axes, weld } => {
                let mut out = mesh.clone();
                for (i, on) in axes.iter().enumerate() {
                    if *on {
                        out = mirror_geometry(&out, i, *weld)?;
                    }
                }
                Ok(out)
            }
            Modifier::Array {
                count,
                relative,
                constant,
                weld,
            } => array(mesh, *count, *relative, *constant, *weld),
            Modifier::Solidify { thickness, offset } => solidify(mesh, *thickness, *offset),
            Modifier::Bevel {
                width,
                segments,
                angle,
            } => {
                let sharp = sharp_edges(mesh, angle.to_radians());
                if sharp.is_empty() || *width <= 0.0 {
                    return Ok(mesh.clone());
                }
                bevel_edges(mesh, &sharp, *width, *segments).map(|(m, _)| m)
            }
            Modifier::Displace {
                strength,
                size,
                detail,
                seed,
            } => Ok(displace(mesh, *strength, *size, *detail, *seed)),
            Modifier::Deform { kind, axis, amount } => {
                let amount = match kind {
                    DeformKind::Taper => *amount,
                    _ => amount.to_radians(),
                };
                Ok(simple_deform(mesh, *kind, *axis, amount))
            }
            Modifier::Smooth { factor, times } => Ok(smooth_vertices(mesh, *factor, *times, None)),
            Modifier::Weld { distance } => Ok(merge_by_distance(mesh, *distance, None).0),
            Modifier::Triangulate => Ok(mesh.triangulated()),
            Modifier::Boolean {
                operation,
                with,
                slot,
            } => {
                let with = with.ok_or(MeshError::Selection("choose the other object"))?;
                let mut tool = other(with)?;
                tool.set_material(*slot, |_| true);
                boolean(mesh, &tool, *operation)
            }
        }
    }
}

/// The edges between two faces that turn more than `angle` (radians) from each other.
pub fn sharp_edges(mesh: &Mesh, angle: f32) -> BTreeSet<EdgeKey> {
    let cos = angle.cos();
    Topology::new(mesh)
        .edges
        .iter()
        .filter(|e| match e.faces[..] {
            [a, b] => {
                mesh.face_normal(a as usize)
                    .dot(mesh.face_normal(b as usize))
                    < cos
            }
            _ => false,
        })
        .map(|e| e.key)
        .collect()
}

fn array(
    mesh: &Mesh,
    count: u32,
    relative: Vec3,
    constant: Vec3,
    weld: f32,
) -> Result<Mesh, MeshError> {
    let count = count.clamp(1, 10_000) as usize;
    if mesh.vertex_count().saturating_mul(count) > MAX_VERTICES
        || mesh.corner_count().saturating_mul(count) > MAX_CORNERS
    {
        return Err(MeshError::TooBig);
    }
    let (lo, hi) = mesh.bounds().unwrap_or_default();
    let step = relative * (hi - lo) + constant;
    let mut out = mesh.clone();
    for i in 1..count {
        let mut copy = mesh.clone();
        copy.transform(Mat4::from_translation(step * i as f32));
        out.append(&copy, 0)?;
    }
    if weld > 0.0 {
        out = merge_by_distance(&out, weld, None).0;
    }
    Ok(out)
}

/// A modifier in an object's list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// What the person calls it.
    pub name: String,
    /// Whether it counts.
    pub enabled: bool,
    /// The modifier.
    #[serde(flatten)]
    pub modifier: Modifier,
}

/// Gives the mesh of another object, or says why it cannot.
pub type Others<'a> = dyn FnMut(u32) -> Result<Mesh, MeshError> + 'a;

/// Runs the list on `mesh`. A modifier that fails is left out and named in the second result.
pub fn run(mesh: &Mesh, list: &[Entry], other: &mut Others<'_>) -> (Mesh, Vec<(usize, MeshError)>) {
    let mut out = mesh.clone();
    let mut failed = Vec::new();
    for (i, e) in list.iter().enumerate().filter(|(_, e)| e.enabled) {
        match e.modifier.apply(&out, other) {
            Ok(m) => out = m,
            Err(why) => failed.push((i, why)),
        }
    }
    (out, failed)
}
