// SPDX-License-Identifier: MIT OR Apache-2.0
//! Polygon meshes for modelling: faces of any number of sides over shared vertices.
//!
//! A [`Mesh`] keeps positions per vertex and texture coordinates per face corner. Its invariants
//! (every corner names a vertex, every face has at least three different ones, every number is
//! finite) are checked where data comes in, in [`Mesh::from_parts`] and [`Mesh::push_face`], so
//! the operations can rely on them.

mod bevel;
mod boolean;
mod deform;
mod edit;
mod exact;
mod fans;
mod flatten;
mod loops;
mod map;
mod mesh;
pub mod modifier;
mod primitives;
mod relax;
mod remesh;
mod sculpt;
mod select;
mod sparse;
mod subdivide;
mod topology;
mod triangulate;
mod uv;

#[cfg(test)]
mod tests;

pub use bevel::bevel_edges;
pub use boolean::{boolean, BooleanKind};
pub use deform::{displace, simple_deform, smooth_vertices, Axis, DeformKind};
pub use edit::{
    bridge, delete_edges, delete_faces, delete_vertices, dissolve_edges, extrude_faces, fill,
    inset_faces, merge_at_centre, merge_by_distance, mirror_geometry, orient_outwards, solidify,
};
pub use fans::Fans;
pub use flatten::{map_borders, unwrap_seams, Flat};
pub use loops::{edge_loop, edge_ring, loop_cut};
pub use map::{
    join_map, map_corners, map_middle, map_pieces, map_transform, pack_map, whole_pieces,
};
pub use mesh::{edge_key, EdgeKey, Mesh, MeshError, MAX_CORNERS, MAX_VERTICES};
pub use primitives::{
    circle, cone, cube, cylinder, grid, ico_sphere, monolith, plane, torus, uv_sphere,
};
pub use relax::{map_rest, relax_map};
pub use remesh::{remesh, MAX_REMESH};
pub use sculpt::{Brush, Sculptor, Stroke};
pub use select::{grow, linked, shrink, SelectMode, Selection};
pub use subdivide::{catmull_clark, subdivide_faces};
pub use topology::{Edge, Topology};
pub use uv::{unwrap_box, unwrap_charts, unwrap_planar, unwrap_sphere};
#[cfg(test)]
mod boolean_tests;
#[cfg(test)]
mod map_tests;
#[cfg(test)]
mod remesh_tests;
#[cfg(test)]
mod sculpt_tests;
