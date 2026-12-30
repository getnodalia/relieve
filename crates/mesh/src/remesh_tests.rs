// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of remeshing.

use crate::{cube, delete_faces, ico_sphere, remesh, torus, Mesh, Topology};
use glam::Vec3;
use std::collections::BTreeSet;

/// Every edge between two faces that agree on which way is out.
fn closed(m: &Mesh) {
    m.check().unwrap();
    let t = Topology::new(m);
    let odd = t.edges.iter().filter(|e| e.faces.len() != 2).count();
    assert_eq!(odd, 0, "{odd} of {} edges", t.edges.len());
}

#[test]
fn keeps_the_shape_and_faces_out() {
    for (m, name) in [
        (ico_sphere(1.0, 4), "ball"),
        (torus(1.0, 0.3, 64, 32), "ring"),
        (cube(1.5), "cube"),
    ] {
        let out = remesh(&m, 64).unwrap();
        closed(&out);
        let (a, b) = (m.volume(), out.volume());
        assert!((a / b - 1.0).abs() < 0.01, "{name}: {a} {b}");
        let faces = out.face_count() as i64;
        let holes = out.vertex_count() as i64 - 2 * faces + faces;
        assert_eq!(holes, if name == "ring" { 0 } else { 2 }, "{name}");
    }
    let ball = remesh(&ico_sphere(1.0, 5), 64).unwrap();
    for p in ball.positions() {
        assert!((p.length() - 1.0).abs() < 0.006, "{p}");
    }
}

#[test]
fn overlapping_skins_become_one() {
    let mut m = ico_sphere(1.0, 4);
    let mut other = ico_sphere(1.0, 4);
    other.map_positions(|_, p| p + Vec3::X * 0.8);
    other.set_material(1, |_| true);
    let one = m.volume();
    m.append(&other, 0).unwrap();
    let out = remesh(&m, 80).unwrap();
    closed(&out);
    assert!(out.volume() > one * 1.3 && out.volume() < one * 1.95);
    // The inside is gone: no point is well within either ball.
    for p in out.positions() {
        assert!(p.length() > 0.98 && p.distance(Vec3::X * 0.8) > 0.98, "{p}");
    }
    let used: BTreeSet<u16> = (0..out.face_count()).map(|f| out.material(f)).collect();
    assert_eq!(used.len(), 2);
}

#[test]
fn a_small_hole_is_closed() {
    let m = ico_sphere(1.0, 4);
    let one: BTreeSet<u32> = (0..3).collect();
    let open = delete_faces(&m, &one);
    let out = remesh(&open, 50).unwrap();
    closed(&out);
    assert!((out.volume() / m.volume() - 1.0).abs() < 0.03);
}

#[test]
fn hostile_meshes_are_refused_or_done() {
    assert!(remesh(&Mesh::new(), 32).is_err());
    let m = cube(1.0);
    for d in [0, 1, 513, u32::MAX] {
        assert!(remesh(&m, d).is_err());
    }
    // Far away for its size, flat, or a sheet: an error, not a wrong mesh.
    let mut far = m.clone();
    far.map_positions(|_, p| p + Vec3::X * 1e9);
    assert!(remesh(&far, 32).is_err());
    let mut flat = m.clone();
    flat.map_positions(|_, p| p * Vec3::new(1.0, 1.0, 0.0));
    assert!(remesh(&flat, 32).is_err());
    assert!(remesh(&crate::grid(1.0, 1.0, 4, 4), 32).is_err());
}

#[test]
#[ignore = "a measure, not a test"]
fn how_long_remeshing_takes() {
    let m = ico_sphere(1.0, 7);
    for d in [64, 128, 256, 512] {
        let t = std::time::Instant::now();
        let out = remesh(&m, d).unwrap();
        println!("{d}: {} faces in {:?}", out.face_count(), t.elapsed());
    }
}
