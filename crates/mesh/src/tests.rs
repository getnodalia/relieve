// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::modifier::{run, sharp_edges, Entry, Modifier};
use crate::topology::ring_edges;
use crate::*;
use glam::{Vec2, Vec3};
use std::collections::BTreeSet;

fn set(v: impl IntoIterator<Item = u32>) -> BTreeSet<u32> {
    v.into_iter().collect()
}

fn all(m: &Mesh) -> BTreeSet<u32> {
    set(0..m.face_count() as u32)
}

fn solid(m: &Mesh, what: &str) {
    m.check().unwrap_or_else(|e| panic!("{what}: {e}"));
    let t = Topology::new(m);
    assert!(
        t.is_closed(),
        "{what} is open: {} border, {} branching, manifold {}",
        t.border_count(),
        t.branching_count(),
        t.is_manifold()
    );
    assert!(m.volume() > 0.0, "{what} is inside out: {}", m.volume());
}

fn top_face(m: &Mesh) -> u32 {
    (0..m.face_count())
        .max_by(|a, b| m.face_centre(*a).z.total_cmp(&m.face_centre(*b).z))
        .unwrap() as u32
}

/// A small repeatable source of numbers.
struct Dice(u64);
impl Dice {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % below.max(1)
    }
}

#[test]
fn solids_are_closed_and_have_their_volume() {
    use std::f64::consts::PI;
    let cases: [(&str, Mesh, f64, f64); 7] = [
        ("cube", cube(2.0), 8.0, 1e-5),
        ("cylinder", cylinder(1.0, 2.0, 256), 2.0 * PI, 1e-3),
        ("cone", cone(1.0, 0.0, 3.0, 256), PI, 1e-3),
        ("frustum", cone(2.0, 1.0, 3.0, 256), 7.0 * PI, 1e-3),
        ("uv sphere", uv_sphere(1.0, 128, 64), 4.0 / 3.0 * PI, 3e-3),
        ("ico sphere", ico_sphere(1.0, 5), 4.0 / 3.0 * PI, 3e-3),
        (
            "torus",
            torus(2.0, 0.5, 128, 64),
            2.0 * PI * PI * 2.0 * 0.25,
            3e-3,
        ),
    ];
    for (name, m, volume, tol) in cases {
        solid(&m, name);
        assert!(
            (m.volume() - volume).abs() < tol * volume,
            "{name}: {} instead of {volume}",
            m.volume()
        );
        assert!(m.has_uvs(), "{name} has texture coordinates");
    }
    solid(&monolith(1.6), "monolith");
    assert_eq!(monolith(1.6).face_count(), 8);
}

#[test]
fn extrude_moves_the_region_and_stays_closed() {
    let c = cube(2.0);
    let top = set([top_face(&c)]);
    let (m, sel) = extrude_faces(&c, &top, 1.0, Vec3::ZERO, false).unwrap();
    solid(&m, "extruded cube");
    assert!((m.volume() - 12.0).abs() < 1e-4);
    assert_eq!((m.face_count(), sel.len()), (10, 1));
    // A flat sheet becomes a block, whichever way it goes.
    let g = grid(2.0, 2.0, 3, 3);
    let (m, _) = extrude_faces(&g, &all(&g), 0.5, Vec3::ZERO, false).unwrap();
    solid(&m, "extruded grid");
    assert!((m.volume() - 2.0).abs() < 1e-4);
    // Each face on its own.
    let (m, sel) = extrude_faces(&c, &all(&c), 0.5, Vec3::ZERO, true).unwrap();
    solid(&m, "each face");
    assert_eq!((m.face_count(), sel.len()), (30, 6));
    assert!((m.volume() - 20.0).abs() < 1e-3);
    assert!(extrude_faces(&c, &set([]), 1.0, Vec3::ZERO, false).is_err());
    assert!(extrude_faces(&c, &top, f32::NAN, Vec3::ZERO, false).is_err());
}

#[test]
fn inset_keeps_the_shape() {
    let c = cube(2.0);
    let (m, sel) = inset_faces(&c, &set([top_face(&c)]), 0.25, 0.0, false).unwrap();
    solid(&m, "inset");
    assert!((m.volume() - 8.0).abs() < 1e-4);
    let f = *sel.iter().next().unwrap() as usize;
    assert!((m.face_area_vector(f).length() * 0.5 - 2.25).abs() < 1e-4);
    let (m, _) = inset_faces(&c, &set([top_face(&c)]), 0.25, -0.5, false).unwrap();
    solid(&m, "inset inwards");
    assert!(m.volume() < 8.0);
}

#[test]
fn bevel_rounds_every_edge_of_a_cube() {
    let c = cube(2.0);
    let edges = sharp_edges(&c, 0.5);
    assert_eq!(edges.len(), 12);
    let (m, _) = bevel_edges(&c, &edges, 0.2, 1).unwrap();
    solid(&m, "chamfer");
    assert_eq!(m.face_count(), 6 + 12 + 8);
    // Each of 12 edges loses a prism, each of 8 corners is shared by three of them.
    assert!(m.volume() < 8.0 && m.volume() > 7.4, "{}", m.volume());
    for segments in [2, 3, 5] {
        let (m, _) = bevel_edges(&c, &edges, 0.2, segments).unwrap();
        solid(&m, "rounded cube");
        assert!(m.volume() < 8.0 && m.volume() > 7.6, "{}", m.volume());
    }
    // One edge alone.
    for segments in [1, 4] {
        let one = edges.iter().take(1).copied().collect();
        let (m, _) = bevel_edges(&c, &one, 0.3, segments).unwrap();
        solid(&m, "one edge");
        assert!(m.volume() < 8.0 && m.volume() > 7.8);
    }
    // Two that meet, and all around the top.
    let v = *edges.iter().next().unwrap();
    let two = edges
        .iter()
        .filter(|e| e.0 == v.0)
        .take(2)
        .copied()
        .collect();
    solid(&bevel_edges(&c, &two, 0.2, 2).unwrap().0, "two edges");
    let top = Selection::from_faces(&c, SelectMode::Face, set([top_face(&c)]));
    solid(&bevel_edges(&c, &top.edges, 0.2, 3).unwrap().0, "top edges");
    let cy = cylinder(1.0, 2.0, 32);
    let (m, _) = bevel_edges(&cy, &sharp_edges(&cy, 0.6), 0.1, 3).unwrap();
    solid(&m, "cylinder rims");
    assert!(m.volume() < cy.volume());
    let mono = monolith(1.0);
    solid(
        &bevel_edges(&mono, &sharp_edges(&mono, 0.3), 0.03, 2)
            .unwrap()
            .0,
        "monolith",
    );
}

#[test]
fn loops_and_cuts() {
    let c = cube(2.0);
    let e = Topology::new(&c).edges[0].key;
    assert_eq!(edge_ring(&c, e).len(), 4);
    let (m, fresh) = loop_cut(&c, e, 3, 0.0).unwrap();
    solid(&m, "cut cube");
    assert_eq!((m.face_count(), fresh.len()), (6 + 4 * 3, 12));
    assert!((m.volume() - 8.0).abs() < 1e-4);
    let one = *fresh.iter().next().unwrap();
    assert_eq!(edge_loop(&m, one).len(), 4);
    let (m, _) = loop_cut(&c, e, 1, 0.8).unwrap();
    solid(&m, "slid cut");
    let g = grid(2.0, 2.0, 4, 4);
    let t = Topology::new(&g);
    let inner = t.edges.iter().find(|e| e.faces.len() == 2).unwrap().key;
    assert_eq!(edge_loop(&g, inner).len(), 4);
    let border = t.edges.iter().find(|e| e.faces.len() == 1).unwrap().key;
    assert_eq!(edge_loop(&g, border).len(), 16);
    // A ring that ends at a face with other than four sides still gives a sound mesh.
    let cy = cone(1.0, 0.0, 1.0, 8);
    for e in &Topology::new(&cy).edges {
        solid(&loop_cut(&cy, e.key, 2, 0.1).unwrap().0, "cut cone");
    }
}

#[test]
fn subdivision_converges_and_keeps_solids_closed() {
    let c = cube(2.0);
    let m = catmull_clark(&c, 3, false).unwrap();
    solid(&m, "subdivided cube");
    assert_eq!(m.face_count(), 6 * 64);
    // The limit of a cube of side 2 has a known corner at 5/9 of the old one.
    let far = m.positions().iter().map(|p| p.x).fold(0.0, f32::max);
    assert!(far < 0.9 && far > 0.6, "{far}");
    let s = catmull_clark(&c, 2, true).unwrap();
    assert!((s.volume() - 8.0).abs() < 1e-4);
    let (m, sel) = subdivide_faces(&c, &set([0])).unwrap();
    solid(&m, "one face split");
    assert_eq!((m.face_count(), sel.len()), (9, 4));
    let i = ico_sphere(1.0, 0);
    let (m, _) = subdivide_faces(&i, &all(&i)).unwrap();
    solid(&m, "split triangles");
    assert_eq!(m.face_count(), 80);
    assert_eq!(
        catmull_clark(&uv_sphere(1.0, 512, 512), 8, false),
        Err(MeshError::TooBig)
    );
}

#[test]
fn deleting_filling_and_bridging() {
    let c = cube(2.0);
    let open = delete_faces(&c, &set([top_face(&c)]));
    assert_eq!(Topology::new(&open).border_count(), 4);
    let rim = Topology::new(&open)
        .edges
        .iter()
        .filter(|e| e.faces.len() == 1)
        .flat_map(|e| [e.key.0, e.key.1])
        .collect();
    let (m, _) = fill(&open, &rim).unwrap();
    solid(&m, "filled");
    assert!((m.volume() - 8.0).abs() < 1e-5);
    assert!(fill(&c, &rim).is_err(), "there is a face there already");
    // Two cubes, joined through the sides that face each other.
    let mut two = c.clone();
    let mut far = cube(2.0);
    far.transform(glam::Mat4::from_translation(Vec3::new(0.0, 0.0, 5.0)));
    two.append(&far, 0).unwrap();
    let inner: BTreeSet<u32> = (0..two.face_count())
        .filter(|f| {
            let (z, n) = (two.face_centre(*f).z, two.face_normal(*f).z);
            (z > 0.5 && z < 1.5 && n > 0.5) || (z > 3.5 && z < 4.5 && n < -0.5)
        })
        .map(|f| f as u32)
        .collect();
    assert_eq!(inner.len(), 2);
    let holes = delete_faces(&two, &inner);
    let rims = Topology::new(&holes)
        .edges
        .iter()
        .filter(|e| e.faces.len() == 1)
        .flat_map(|e| [e.key.0, e.key.1])
        .collect();
    let (m, _) = bridge(&holes, &rims).unwrap();
    solid(&m, "bridged");
    assert!((m.volume() - 28.0).abs() < 1e-3, "{}", m.volume());
}

#[test]
fn dissolving_and_merging() {
    let g = grid(2.0, 2.0, 2, 2);
    let inner = Topology::new(&g)
        .edges
        .iter()
        .filter(|e| e.faces.len() == 2)
        .map(|e| e.key)
        .collect();
    let (m, _) = dissolve_edges(&g, &inner).unwrap();
    assert_eq!(m.face_count(), 1);
    assert!((m.area() - 4.0).abs() < 1e-5);
    let mut twice = cube(1.0);
    twice.append(&cube(1.0), 0).unwrap();
    let (m, gone) = merge_by_distance(&twice, 0.001, None);
    assert_eq!((m.vertex_count(), gone), (8, 8));
    let c = cube(2.0);
    let (m, sel) = merge_at_centre(&c, &c.face(0).iter().copied().collect()).unwrap();
    solid(&m, "face merged to a point");
    assert_eq!((m.vertex_count(), sel.len()), (5, 1));
}

#[test]
fn mirror_and_solidify() {
    let mut half = cube(1.0);
    half.transform(glam::Mat4::from_translation(Vec3::X * 0.5));
    let m = mirror_geometry(&half, 0, 0.001).unwrap();
    solid(&m, "mirrored");
    assert!((m.volume() - 2.0).abs() < 1e-4);
    assert_eq!(m.vertex_count(), 12);
    let g = grid(2.0, 2.0, 2, 2);
    for offset in [-1.0, 0.0, 1.0] {
        let m = solidify(&g, 0.1, offset).unwrap();
        solid(&m, "solidified");
        assert!((m.volume() - 0.4).abs() < 1e-4);
    }
}

#[test]
fn every_modifier_starts_well_on_a_solid() {
    for base in [
        cube(2.0),
        monolith(1.5),
        torus(1.0, 0.3, 24, 12),
        cylinder(1.0, 2.0, 24),
    ] {
        for kind in Modifier::KINDS {
            let mut modifier = Modifier::starting(kind, 2.0).unwrap();
            if let Modifier::Boolean { with, .. } = &mut modifier {
                *with = Some(1);
            }
            assert_eq!(modifier.kind(), kind);
            let e = Entry {
                name: kind.into(),
                enabled: true,
                modifier,
            };
            let (m, failed) = run(&base, std::slice::from_ref(&e), &mut |_| Ok(cube(1.0)));
            assert!(failed.is_empty(), "{kind}: {failed:?}");
            m.check().unwrap();
            // Mirroring a shape across its own middle folds it onto itself.
            assert!(
                kind == "mirror" || Topology::new(&m).is_manifold(),
                "{kind}"
            );
        }
    }
}

#[test]
fn deforming_keeps_what_it_should() {
    let c = catmull_clark(&cube(2.0), 4, true).unwrap();
    let t = simple_deform(&c, DeformKind::Twist, Axis::Z, 1.0);
    solid(&t, "twist");
    assert!((t.volume() - 8.0).abs() < 0.05, "{}", t.volume());
    let b = simple_deform(&c, DeformKind::Bend, Axis::Z, 1.0);
    solid(&b, "bend");
    assert!((b.volume() - 8.0).abs() < 0.1, "{}", b.volume());
    let d = displace(&ico_sphere(1.0, 4), 0.1, 0.3, 3, 7);
    solid(&d, "displaced");
    for p in d.positions() {
        assert!((p.length() - 1.0).abs() <= 0.1001);
    }
    let s = smooth_vertices(&c, 0.5, 10, None);
    solid(&s, "smoothed");
    assert!(s.volume() < 8.0);
}

#[test]
fn selection_modes_agree() {
    let g = grid(6.0, 6.0, 6, 6);
    let t = Topology::new(&g);
    let s = Selection::from_faces(&g, SelectMode::Face, set([14]));
    assert_eq!((s.verts.len(), s.edges.len()), (4, 4));
    let big = grow(&g, &t, &s);
    assert_eq!(big.faces.len(), 9);
    assert_eq!(shrink(&g, &t, &big).faces, s.faces);
    assert_eq!(linked(&g, &t, &s).faces.len(), 36);
    assert_eq!(Selection::all(&g, &t, SelectMode::Edge).edges.len(), 84);
}

#[test]
fn charts_do_not_overlap_and_fit() {
    for mut m in [cube(2.0), monolith(1.0), cylinder(1.0, 2.0, 32)] {
        unwrap_charts(&mut m, 1.15, 0.02);
        let inside = |u: &Vec2| u.min_element() >= -1e-5 && u.max_element() <= 1.0 + 1e-5;
        assert!(m.uvs().iter().all(inside));
        let area: f32 = m
            .starts()
            .windows(2)
            .map(|w| {
                let uv = &m.uvs()[w[0] as usize..w[1] as usize];
                let turn = |i: usize| (uv[i] - uv[0]).perp_dot(uv[i + 1] - uv[0]);
                ((1..uv.len() - 1).map(turn).sum::<f32>() * 0.5).abs()
            })
            .sum();
        assert!(area > 0.25 && area <= 1.0, "used {area}");
    }
}

/// Whether every face keeps its side up in the map.
fn unfolded(m: &Mesh) -> bool {
    (0..m.face_count()).all(|f| {
        let uv = m.face_uvs(f);
        let turn = |i: usize| (uv[i] - uv[0]).perp_dot(uv[i + 1] - uv[0]);
        (1..uv.len() - 1).map(turn).sum::<f32>() > 0.0
    })
}

#[test]
fn a_tube_unrolls_exactly_along_its_seams() {
    let mut m = cylinder(1.0, 3.0, 32);
    let caps = sharp_edges(&m, 1.0);
    m.mark_seams(caps, true);
    let up = m.face(0).to_vec();
    m.mark_seams(
        ring_edges(&up)
            .filter(|(a, b)| {
                let d = m.positions()[*a as usize] - m.positions()[*b as usize];
                d.z.abs() > 1.0
            })
            .take(1)
            .collect::<Vec<_>>(),
        true,
    );
    let flat = unwrap_seams(&mut m, 10, 0.01).unwrap();
    assert_eq!((flat.charts, flat.cuts), (3, 0));
    assert!(flat.stretch < 1e-4, "{flat:?}");
    assert!(unfolded(&m));
}

#[test]
fn what_will_not_lie_flat_is_cut_open() {
    // A tube without its lengthwise seam, a closed box, a ring, balls and a cone on its base.
    let mut hat = cone(1.0, 0.0, 2.0, 24);
    let base = sharp_edges(&hat, 1.0);
    hat.mark_seams(base, true);
    let mut tube = cylinder(1.0, 3.0, 24);
    let caps = sharp_edges(&tube, 1.0);
    tube.mark_seams(caps, true);
    let shapes = [
        (tube, 3, 1e-4),
        (cube(2.0), 1, 1e-4),
        (hat, 2, 1e-4),
        (torus(1.0, 0.25, 24, 12), 1, 0.35),
        (uv_sphere(1.0, 24, 12), 1, 0.8),
        (ico_sphere(1.0, 3), 1, 0.8),
    ];
    for (i, (mut m, charts, most)) in shapes.into_iter().enumerate() {
        let flat = unwrap_seams(&mut m, 20, 0.01).unwrap();
        println!("{i}: {flat:?} {}", unfolded(&m));
        assert_eq!(flat.charts, charts, "{i}");
        assert!(flat.cuts > 0 && flat.stretch < most, "{i}: {flat:?}");
        assert!(unfolded(&m), "{i}");
        let inside = |u: &Vec2| u.min_element() >= -1e-5 && u.max_element() <= 1.0 + 1e-5;
        assert!(m.uvs().iter().all(inside));
        m.check().unwrap();
    }
}

#[test]
fn seams_stay_on_their_edges() {
    let mut m = cube(2.0);
    m.mark_seams([(0, 1), (0, 1), (900, 2)], true);
    let edge = m.seams().iter().copied().next();
    let Some(e) = edge else {
        // Vertices 0 and 1 may not share an edge: take one that exists.
        panic!("no edge between the first two vertices");
    };
    let (cut, _) = loop_cut(&m, e, 3, 0.0).unwrap();
    assert_eq!(cut.seams().len(), 4);
    assert!(cut
        .seams()
        .iter()
        .all(|k| Topology::new(&cut).edge(*k).is_some()));
    let round = catmull_clark(&m, 2, false).unwrap();
    assert_eq!(round.seams().len(), 4);
    let gone = delete_vertices(&m, &set([e.0]));
    assert!(gone.seams().is_empty() || !gone.seams().contains(&e));
    let mut two = cube(1.0);
    two.append(&m, 0).unwrap();
    assert_eq!(two.seams().iter().next(), Some(&(e.0 + 8, e.1 + 8)));
}

#[test]
#[ignore = "a measurement"]
fn unwrap_speed() {
    for n in [32, 128, 360] {
        let mut m = torus(1.0, 0.4, n * 2, n);
        let t = std::time::Instant::now();
        let flat = unwrap_seams(&mut m, 10, 0.01).unwrap();
        println!("{} faces: {:?} {flat:?}", m.face_count(), t.elapsed());
    }
}

#[test]
fn any_sequence_of_operations_leaves_a_sound_mesh() {
    for seed in 0..60 {
        let mut d = Dice(seed * 7919 + 3);
        let mut m = match seed % 5 {
            0 => cube(2.0),
            1 => monolith(1.5),
            2 => cylinder(1.0, 2.0, 7),
            3 => ico_sphere(1.0, 1),
            _ => grid(2.0, 2.0, 3, 3),
        };
        for step in 0..14 {
            if m.face_count() == 0 || m.face_count() > 4000 {
                break;
            }
            let nf = m.face_count() as u64;
            let faces: BTreeSet<u32> = (0..1 + d.next(4)).map(|_| d.next(nf) as u32).collect();
            let topo = Topology::new(&m);
            let edges: BTreeSet<EdgeKey> = (0..1 + d.next(4))
                .map(|_| topo.edges[d.next(topo.edges.len() as u64) as usize].key)
                .collect();
            let verts: BTreeSet<u32> = edges.iter().flat_map(|e| [e.0, e.1]).collect();
            let edge = *edges.iter().next().unwrap();
            let op = d.next(16);
            let was = topo.is_closed();
            let next = match op {
                0 => extrude_faces(&m, &faces, 0.2, Vec3::ZERO, false).map(|r| r.0),
                1 => extrude_faces(&m, &faces, 0.1, Vec3::X * 0.1, true).map(|r| r.0),
                2 => inset_faces(&m, &faces, 0.05, 0.02, false).map(|r| r.0),
                3 => bevel_edges(&m, &edges, 0.05, 1 + step % 3).map(|r| r.0),
                4 => loop_cut(&m, edge, 1 + step % 2, 0.2).map(|r| r.0),
                5 => subdivide_faces(&m, &faces).map(|r| r.0),
                6 => Ok(delete_faces(&m, &faces)),
                7 => Ok(delete_edges(&m, &edges)),
                8 => dissolve_edges(&m, &edges).map(|r| r.0),
                9 => fill(&m, &verts).map(|r| r.0),
                10 => bridge(&m, &verts).map(|r| r.0),
                11 => merge_at_centre(&m, &verts).map(|r| r.0),
                12 => mirror_geometry(&m, (step % 3) as usize, 0.001),
                13 => solidify(&m, 0.05, 0.0),
                14 => Ok(merge_by_distance(&m, 0.05, None).0),
                _ => Ok(smooth_vertices(&m, 0.3, 1, None)),
            };
            if let Ok(n) = next {
                n.check()
                    .unwrap_or_else(|e| panic!("seed {seed} step {step} op {op}: {e}"));
                if was && matches!(op, 0..=5 | 15) {
                    let t = Topology::new(&n);
                    assert!(
                        t.is_closed(),
                        "seed {seed} step {step} op {op} opened the solid: {} {}",
                        t.border_count(),
                        t.branching_count()
                    );
                }
                m = n;
            }
        }
    }
}

#[test]
fn hostile_parts_are_refused() {
    let p = vec![Vec3::ZERO, Vec3::X, Vec3::Y];
    let ok = |starts: Vec<u32>, corners: Vec<u32>, m: usize| {
        Mesh::from_parts(
            p.clone(),
            starts,
            corners,
            vec![],
            vec![],
            vec![0; m],
            vec![false; m],
        )
    };
    assert!(ok(vec![0, 3], vec![0, 1, 2], 1).is_ok());
    assert!(ok(vec![0, 3], vec![0, 1, 9], 1).is_err());
    assert!(ok(vec![0, 3], vec![0, 1, 1], 1).is_err());
    assert!(ok(vec![0, 9, 3], vec![0, 1, 2], 2).is_err());
    assert!(ok(vec![], vec![], 0).is_err());
    assert!(ok(vec![0, 3], vec![0, 1, 2], 4).is_err());
}
