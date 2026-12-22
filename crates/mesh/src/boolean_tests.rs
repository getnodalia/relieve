// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Mat4, Quat, Vec2, Vec3};
use BooleanKind::{Difference, Intersection, Union};

fn moved(mut m: Mesh, by: [f32; 3]) -> Mesh {
    m.transform(Mat4::from_translation(Vec3::from_array(by)));
    m
}

fn turned(mut m: Mesh, axis: Vec3, angle: f32, by: [f32; 3]) -> Mesh {
    m.transform(Mat4::from_rotation_translation(
        Quat::from_axis_angle(axis.normalize(), angle),
        Vec3::from_array(by),
    ));
    m
}

fn made(a: &Mesh, b: &Mesh, kind: BooleanKind) -> Mesh {
    let m = boolean(a, b, kind).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
    m.check().unwrap();
    // Solids that touch along an edge leave one with four faces, which is as it should be.
    let t = Topology::new(&m);
    assert!(
        crate::boolean::is_solid(&m),
        "{kind:?} leaves {} open and {} branching sides",
        t.border_count(),
        t.branching_count()
    );
    m
}

/// The three operations together: what is in both counts once in the union and is what the
/// difference lacks.
fn adds_up(a: &Mesh, b: &Mesh) -> [f64; 3] {
    let v = [Union, Difference, Intersection].map(|k| made(a, b, k).volume());
    let (va, vb) = (a.volume(), b.volume());
    let near = |x: f64, y: f64| assert!((x - y).abs() < 1e-4 * (va + vb), "{x} is not {y}: {v:?}");
    near(v[0] + v[2], va + vb);
    near(v[1] + v[2], va);
    v
}

fn faces(m: &Mesh) -> usize {
    m.face_count()
}

#[test]
fn two_cubes_that_overlap() {
    let a = cube(2.0);
    let b = moved(cube(2.0), [1.0, 1.0, 1.0]);
    let v = adds_up(&a, &b);
    assert!((v[2] - 1.0).abs() < 1e-6 && (v[0] - 15.0).abs() < 1e-6);
    // Whole faces, not the slivers they were cut into.
    let both = made(&a, &b, Intersection);
    assert_eq!((faces(&both), both.vertex_count()), (6, 8));
    let less = made(&a, &b, Difference);
    assert_eq!((faces(&less), less.vertex_count()), (9, 14));
}

#[test]
fn faces_that_lie_on_each_other() {
    let a = cube(2.0);
    // Side by side, one on another, one in the corner of another, and itself.
    let beside = moved(cube(2.0), [2.0, 0.0, 0.0]);
    assert!((made(&a, &beside, Union).volume() - 16.0).abs() < 1e-6);
    assert!((made(&a, &beside, Difference).volume() - 8.0).abs() < 1e-6);
    assert!(made(&a, &beside, Intersection).is_empty());
    let standing = moved(cube(1.0), [0.0, 0.0, 1.5]);
    let v = adds_up(&a, &standing);
    assert!((v[0] - 9.0).abs() < 1e-6 && v[2] == 0.0);
    let corner = moved(cube(1.0), [0.5, 0.5, 0.5]);
    let v = adds_up(&a, &corner);
    assert!((v[1] - 7.0).abs() < 1e-6);
    assert!((made(&a, &a, Union).volume() - 8.0).abs() < 1e-6);
    assert!((made(&a, &a, Intersection).volume() - 8.0).abs() < 1e-6);
    assert!(made(&a, &a, Difference).is_empty());
}

#[test]
fn a_hole_right_through() {
    let a = cube(2.0);
    let drill = cylinder(0.5, 4.0, 32);
    let v = adds_up(&a, &drill);
    let round = 0.5 * 32.0 * 0.25 * (std::f64::consts::TAU / 32.0).sin();
    assert!((v[1] - (8.0 - 2.0 * round)).abs() < 1e-5);
    let m = made(&a, &drill, Difference);
    // Euler: a solid with one hole through it.
    let t = Topology::new(&m);
    let euler = m.vertex_count() as i64 - t.edges.len() as i64 + faces(&m) as i64;
    assert_eq!(euler, 0);
    // The four sides stay as they were; the wall is one face for each side of the drill.
    assert!(faces(&m) <= 4 + 32 + 2 * 4, "{} faces", faces(&m));
    // The same depth as the cube, so that its ends lie on the cube's.
    let level = cylinder(0.5, 2.0, 32);
    assert!((made(&a, &level, Difference).volume() - v[1]).abs() < 1e-5);
}

#[test]
fn one_inside_the_other_and_apart() {
    let a = cube(2.0);
    let small = cube(1.0);
    let v = adds_up(&a, &small);
    assert!((v[0] - 8.0).abs() < 1e-6 && (v[1] - 7.0).abs() < 1e-6);
    assert_eq!(faces(&made(&a, &small, Union)), 6);
    assert_eq!(faces(&made(&a, &small, Difference)), 12);
    assert!(made(&small, &a, Difference).is_empty());
    let far = moved(cube(1.0), [9.0, 0.0, 0.0]);
    let v = adds_up(&a, &far);
    assert!((v[0] - 9.0).abs() < 1e-5 && v[2] == 0.0);
}

#[test]
fn round_things_at_odd_angles() {
    let shapes = [
        uv_sphere(1.0, 32, 16),
        ico_sphere(1.0, 3),
        torus(0.8, 0.35, 32, 16),
        cylinder(0.7, 2.0, 24),
        cone(1.0, 0.0, 1.8, 24),
        monolith(2.0),
    ];
    for (i, a) in shapes.iter().enumerate() {
        for (j, b) in shapes.iter().enumerate() {
            let k = (i * 7 + j * 3) as f32;
            let axis = Vec3::new(k.sin(), (k * 1.7).cos(), 0.4);
            let b = turned(b.clone(), axis, k * 0.37 + 0.1, [0.31, -0.17, 0.23]);
            adds_up(a, &b);
        }
    }
}

#[test]
fn the_same_shape_barely_turned() {
    let a = uv_sphere(1.0, 24, 12);
    for angle in [1e-6, 1e-4, 1e-2] {
        adds_up(
            &a,
            &turned(a.clone(), Vec3::new(1.0, 2.0, 3.0), angle, [0.0; 3]),
        );
    }
    let t = torus(1.0, 0.4, 24, 12);
    for by in [1e-7, 1e-5, 1e-3] {
        adds_up(&t, &moved(t.clone(), [by, 0.0, by]));
    }
}

#[test]
fn a_side_that_only_touches_a_face() {
    // The octahedron's middle lies in the cube's face, so no triangle of it crosses the face.
    let mut b = uv_sphere(1.0, 4, 2);
    b.map_positions(|_, p| p.round());
    let v = adds_up(&cube(4.0), &moved(b, [0.0, 0.0, 2.0]));
    assert!((v[2] - 2.0 / 3.0).abs() < 1e-5, "{v:?}");
}

#[test]
fn many_cuts_in_a_row() {
    let mut m = cube(2.0);
    let mut want = 8.0;
    for i in 0..5 {
        for j in 0..5 {
            let at = |k: i32| (k - 2) as f32 * 0.38;
            let bit = moved(cylinder(0.12, 3.0, 12), [at(i), at(j), 0.0]);
            want -= bit.volume() / 1.5;
            m = made(&m, &bit, Difference);
        }
    }
    assert!((m.volume() - want).abs() < 1e-3, "{} {want}", m.volume());
}

/// Blocks on a coarse grid, so that faces, sides and corners fall on each other all the time.
#[test]
fn blocks_that_touch_in_every_way() {
    let mut seed = 7u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % n
    };
    let mut block = || {
        let size = Vec3::from_array([0; 3].map(|_| next(3) as f32 + 1.0));
        let at = [0; 3].map(|_| next(5) as f32 * 0.5);
        let mut m = if next(3) == 0 {
            cylinder(0.5, 1.0, 4 + next(5))
        } else {
            cube(1.0)
        };
        m.transform(Mat4::from_scale(size));
        moved(m, at)
    };
    for _ in 0..60 {
        let mut m = block();
        for _ in 0..4 {
            let b = block();
            adds_up(&m, &b);
            m = made(&m, &b, [Union, Difference, Union][m.face_count() % 3]);
            if m.is_empty() {
                break;
            }
        }
    }
}

#[test]
fn pictures_and_materials_come_along() {
    let mut a = cube(2.0);
    a.set_material(1, |_| true);
    let mut b = moved(cube(2.0), [1.0, 1.0, 1.0]);
    b.set_material(4, |_| true);
    let m = made(&a, &b, Difference);
    let of = |s: u16| (0..faces(&m)).filter(|f| m.material(*f) == s).count();
    assert_eq!((of(1), of(4)), (6, 3));
    // A picture laid flat over the solid lies the same on what is left of it.
    let flat = |p: Vec3| Vec2::new(p.x * 0.3 + p.z * 0.1, p.y * 0.2 - p.z * 0.4);
    let uvs = |m: &Mesh| -> Vec<Vec2> {
        let at = |v: &u32| flat(m.positions()[*v as usize]);
        m.corners().iter().map(at).collect()
    };
    a.set_uvs(uvs(&a)).unwrap();
    b.set_uvs(uvs(&b)).unwrap();
    for kind in [Union, Difference, Intersection] {
        let m = made(&a, &b, kind);
        assert!(m.has_uvs());
        for (is, want) in m.uvs().iter().zip(uvs(&m)) {
            assert!(is.distance(want) < 1e-5, "{is} {want}");
        }
    }
}

#[test]
fn far_away_and_tiny() {
    for (size, at) in [(1e-4, 0.0), (1.0, 500.0), (1e5, 0.0)] {
        let s = |mut m: Mesh, by: f32| {
            m.transform(Mat4::from_scale(Vec3::splat(size)));
            moved(m, [at + by * size, at, at])
        };
        let (a, b) = (s(cube(2.0), 0.0), s(uv_sphere(1.0, 16, 8), 1.0));
        let v = [Union, Difference, Intersection].map(|k| made(&a, &b, k).volume());
        let whole = a.volume() + b.volume();
        assert!((v[0] + v[2] - whole).abs() < 2e-3 * whole, "{size}: {v:?}");
    }
}

#[test]
fn what_is_not_a_solid_is_refused() {
    let open = plane(2.0);
    assert!(boolean(&open, &cube(1.0), Union).is_err());
    assert!(boolean(&cube(1.0), &open, Difference).is_err());
    assert!(boolean(&Mesh::new(), &cube(1.0), Union).is_err());
    let mut flat = cube(1.0);
    flat.transform(Mat4::from_scale(Vec3::ZERO));
    assert!(boolean(&flat, &cube(1.0), Union).is_err());
}
#[test]
#[ignore]
fn speed() {
    for n in [64, 256, 512] {
        let a = uv_sphere(1.0, n, n / 2);
        let b = turned(a.clone(), Vec3::ONE, 0.3, [0.5, 0.1, 0.2]);
        let t = std::time::Instant::now();
        let m = made(&a, &b, Difference);
        eprintln!(
            "{} faces each: {:?}, {} left",
            a.face_count(),
            t.elapsed(),
            m.face_count()
        );
    }
}
