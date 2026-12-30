// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Affine2, Vec2, Vec3};
use std::collections::BTreeSet;

fn faces(list: impl IntoIterator<Item = u32>, m: &Mesh) -> Selection {
    Selection::from_faces(m, SelectMode::Face, list.into_iter().collect())
}

fn boxed() -> Mesh {
    let mut m = cube(1.0);
    m.map_positions(|_, p| p * Vec3::new(1.0, 2.0, 3.0));
    unwrap_charts(&mut m, 1.0, 0.02);
    m
}

fn room(m: &Mesh, f: usize) -> (Vec2, Vec2) {
    let u = m.face_uvs(f);
    u.iter()
        .fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)))
}

#[test]
fn a_piece_moves_alone_and_one_face_pulls_its_neighbours() {
    let mut m = boxed();
    assert_eq!(map_pieces(&m), vec![0, 1, 2, 3, 4, 5]);
    let before = m.uvs().to_vec();
    let own = map_corners(&m, &faces([2], &m), None);
    assert_eq!(own, m.range(2).collect::<Vec<_>>());
    map_transform(&mut m, &own, Affine2::from_translation(Vec2::X)).unwrap();
    for (c, (a, b)) in before.iter().zip(m.uvs()).enumerate() {
        let want = if own.contains(&c) { *a + Vec2::X } else { *a };
        assert!(want.distance(*b) < 1e-6);
    }

    let mut g = grid(2.0, 2.0, 3, 3);
    unwrap_planar(&mut g, Vec3::Z);
    assert_eq!(map_pieces(&g), vec![0; 9]);
    // The one in the middle shares its four corners with the other eight.
    let pulled = map_corners(&g, &faces([4], &g), None);
    assert_eq!(pulled.len(), 16);
    map_transform(&mut g, &pulled, Affine2::from_scale(Vec2::splat(0.9))).unwrap();
    assert!(map_borders(&g).is_empty());
    let far = Affine2::from_translation(Vec2::splat(1e9));
    assert!(map_transform(&mut g, &pulled, far).is_err());
}

#[test]
fn a_vertex_is_in_several_pieces_and_can_be_moved_in_one() {
    let m = boxed();
    let topo = Topology::new(&m);
    let one = Selection::from_verts(&m, &topo, SelectMode::Vertex, BTreeSet::from([0]));
    assert_eq!(map_corners(&m, &one, None).len(), 3);
    let f = topo.edges.iter().find(|e| e.key.0 == 0).unwrap().faces[0];
    let own = map_corners(&m, &one, Some(f));
    assert_eq!(own.len(), 1);
    assert!(m.range(f as usize).contains(&own[0]));
    assert!(map_corners(&m, &one, Some(99)).is_empty());
}

#[test]
fn packing_keeps_pieces_apart_inside_the_picture_and_as_detailed_as_each_other() {
    let mut m = boxed();
    let c = map_corners(&m, &faces([0], &m), None);
    map_transform(&mut m, &c, Affine2::from_scale(Vec2::splat(9.0))).unwrap();
    assert_eq!(pack_map(&mut m, 0.02, true, true).unwrap(), 6);
    for f in 0..6 {
        let (lo, hi) = room(&m, f);
        assert!(lo.min_element() > -1e-5 && hi.max_element() < 1.0 + 1e-5);
        for g in 0..f {
            let (l, h) = room(&m, g);
            assert!((lo.cmpge(h) | l.cmpge(hi)).any(), "{f} is over {g}");
        }
    }
    let detail = |f: usize| {
        let (lo, hi) = room(&m, f);
        (hi - lo).element_product() / m.face_area_vector(f).length()
    };
    for f in 1..6 {
        assert!((detail(f) / detail(0) - 1.0).abs() < 1e-3);
    }
    assert!(pack_map(&mut Mesh::new(), 0.0, true, true).is_err());
}

#[test]
fn joining_all_around_a_box_lays_it_out_as_a_cross() {
    let mut m = boxed();
    let topo = Topology::new(&m);
    // One piece turned, shrunk and seen from behind still fits.
    let c = map_corners(&m, &faces([1], &m), None);
    let odd = Affine2::from_scale_angle_translation(Vec2::new(-0.3, 0.3), 1.0, Vec2::X);
    map_transform(&mut m, &c, odd).unwrap();
    let mut done = BTreeSet::from([0u32]);
    let mut edges = BTreeSet::new();
    // A tree over the faces: each is joined to one that is in.
    while done.len() < 6 {
        let e = topo
            .edges
            .iter()
            .find(|e| e.faces.iter().filter(|f| done.contains(f)).count() == 1)
            .unwrap();
        edges.insert(e.key);
        done.extend(&e.faces);
    }
    m.mark_seams(topo.edges.iter().map(|e| e.key), true);
    let mut times = 0;
    while map_pieces(&m).iter().any(|p| *p > 0) {
        times += join_map(&mut m, &edges).unwrap();
    }
    assert_eq!(times, 5);
    assert_eq!(map_borders(&m).len(), 7);
    assert_eq!(m.seams().len(), 7);
    // Nothing is out of shape: lengths in the map are all the same times the real ones.
    let mut k: Vec<f32> = Vec::new();
    for f in 0..6 {
        let (v, u) = (m.face(f), m.face_uvs(f));
        for i in 0..4 {
            let j = (i + 1) % 4;
            let real = m.positions()[v[i] as usize].distance(m.positions()[v[j] as usize]);
            k.push(u[i].distance(u[j]) / real);
        }
    }
    assert!(k.iter().all(|x| (x / k[0] - 1.0).abs() < 1e-3), "{k:?}");
    assert!(join_map(&mut m, &edges).is_err());
}

/// How far apart lengths in the map and on the surface are, once both are of the same size.
fn uneven(m: &Mesh) -> f32 {
    let mut both = Vec::new();
    for f in 0..m.face_count() {
        let (ring, uv) = (m.face(f), m.face_uvs(f));
        for i in 0..ring.len() {
            let j = (i + 1) % ring.len();
            let at = |v: u32| m.positions()[v as usize];
            both.push((at(ring[i]).distance(at(ring[j])), uv[i].distance(uv[j])));
        }
    }
    let k = both.iter().map(|b| b.1 / b.0).sum::<f32>() / both.len() as f32;
    let off = both.iter().map(|b| (b.1 / b.0 / k - 1.0).abs());
    off.sum::<f32>() / both.len() as f32
}

fn sheet(n: u32) -> Mesh {
    let mut g = grid(2.0, 2.0, n, n);
    unwrap_planar(&mut g, Vec3::Z);
    g
}

#[test]
fn a_crumpled_map_gets_even_again_at_its_size_and_place() {
    let mut m = sheet(12);
    let flat = m.uvs().to_vec();
    // Mirrored too: that has to stay.
    let bent = |u: &Vec2| Vec2::new(-u.x * (1.0 + u.x) * 0.5, u.y + (u.x * 5.0).sin() * 0.05);
    m.set_uvs(flat.iter().map(bent).collect()).unwrap();
    let before = uneven(&m);
    let middle = |m: &Mesh| m.uvs().iter().sum::<Vec2>() / m.corner_count() as f32;
    let (was, all) = (middle(&m), (0..m.corner_count()).collect::<Vec<_>>());
    assert_eq!(relax_map(&mut m, &all, 1000, false).unwrap(), 1);
    assert!(
        before > 0.1 && uneven(&m) < 0.005,
        "{before} {}",
        uneven(&m)
    );
    assert!(middle(&m).distance(was) < 0.02);
    let turn = |f: usize| {
        let u = m.face_uvs(f);
        (u[1] - u[0]).perp_dot(u[2] - u[0])
    };
    assert!((0..m.face_count()).all(|f| turn(f) < 0.0));
}

#[test]
fn what_is_pinned_or_on_the_outline_or_not_meant_holds_still() {
    let mut m = sheet(8);
    let all: Vec<usize> = (0..m.corner_count()).collect();
    let bent = |u: &Vec2| Vec2::new(u.x * u.x, u.y);
    m.set_uvs(m.uvs().iter().map(bent).collect()).unwrap();
    let before = m.uvs().to_vec();
    let still = |m: &Mesh, c: usize| m.uvs()[c] == before[c];

    let mut some = m.clone();
    some.pin([20, 40, 9999], true);
    assert_eq!(some.pins().len(), 2);
    relax_map(&mut some, &all, 50, false).unwrap();
    for c in 0..all.len() {
        assert_eq!(still(&some, c), [20, 40].contains(&some.corners()[c]));
    }

    let mut rim = m.clone();
    relax_map(&mut rim, &all, 50, true).unwrap();
    let topo = Topology::new(&rim);
    let open: BTreeSet<u32> = topo
        .edges
        .iter()
        .filter(|e| e.faces.len() == 1)
        .flat_map(|e| [e.key.0, e.key.1])
        .collect();
    for c in 0..all.len() {
        assert_eq!(still(&rim, c), open.contains(&rim.corners()[c]));
    }

    let half = map_corners(&m, &faces(0..20, &m), None);
    let mut part = m.clone();
    relax_map(&mut part, &half, 50, false).unwrap();
    assert!((0..all.len()).all(|c| still(&part, c) != half.contains(&c)));
}

#[test]
fn pins_stay_on_their_vertices() {
    let mut m = cube(1.0);
    m.pin([6], true);
    let at = m.positions()[6];
    let mut two = m.clone();
    two.append(&m, 0).unwrap();
    assert_eq!(two.pins(), &BTreeSet::from([6, 14]));
    assert_eq!(catmull_clark(&m, 1, false).unwrap().pins().len(), 1);
    let mut left = m.with_faces(|f| f != 0 && m.face(f).contains(&6));
    left.compact();
    let pin = *left.pins().iter().next().unwrap();
    assert_eq!(left.positions()[pin as usize], at);
    left.pin([pin], false);
    assert!(left.pins().is_empty());
}

#[test]
fn odd_maps_do_no_harm_when_relaxed() {
    let mut m = cube(1.0);
    m.set_uvs(Vec::new()).unwrap();
    assert!(relax_map(&mut m, &[0], 5, false).is_err());
    assert!(map_rest(&m, &[0]).is_empty());
    let all: Vec<usize> = (0..m.corner_count()).collect();
    for uv in [Vec2::ZERO, Vec2::splat(f32::MAX), Vec2::splat(1e-30)] {
        let n = m.corner_count();
        m.set_uvs((0..n).map(|i| uv * ((i % 7) as f32 * 0.1)).collect())
            .unwrap();
        relax_map(&mut m, &all, 5, false).unwrap();
        assert!(m.check().is_ok());
    }
    relax_map(&mut m, &[usize::MAX], 5, false).unwrap();
}

#[test]
#[ignore = "a measurement"]
fn how_long_the_rest_takes_to_follow() {
    for n in [32, 100, 200] {
        let mut m = sheet(n);
        let own = [m.range(0).start];
        let v = m.corners()[own[0]];
        let own: Vec<usize> = (0..m.corner_count())
            .filter(|c| m.corners()[*c] == v)
            .collect();
        map_transform(&mut m, &own, Affine2::from_translation(Vec2::splat(-0.2))).unwrap();
        let from = std::time::Instant::now();
        let rest = map_rest(&m, &own);
        relax_map(&mut m, &rest, 30, false).unwrap();
        println!("{} faces: {:?}, {}", n * n, from.elapsed(), uneven(&m));
    }
}
