// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the sculpting brushes.

use crate::{grid, ico_sphere, Brush, Mesh, Sculptor, Stroke};
use glam::{Mat4, Vec3};

fn how(brush: Brush) -> Stroke {
    Stroke {
        brush,
        radius: 0.4,
        strength: 0.5,
        invert: false,
        mirror: [false; 3],
    }
}

fn run(m: &Mesh, place: Mat4, how: Stroke, points: &[Vec3]) -> Mesh {
    let mut s = Sculptor::new(m, place, how).unwrap();
    for p in points {
        s.go(m, Some(*p)).unwrap();
    }
    let out = s.mesh(m);
    out.check().unwrap();
    out
}

fn ball() -> Mesh {
    ico_sphere(1.0, 5)
}

/// How far the farthest and the nearest points are from the middle.
fn span(m: &Mesh) -> (f32, f32) {
    m.positions()
        .iter()
        .fold((0.0f32, f32::MAX), |(hi, lo), p| {
            (hi.max(p.length()), lo.min(p.length()))
        })
}

const TOP: Vec3 = Vec3::Z;

#[test]
fn brushes_do_what_they_say_on_a_ball() {
    let m = ball();
    let id = Mat4::IDENTITY;
    for (b, out) in [
        (Brush::Draw, true),
        (Brush::Inflate, true),
        (Brush::Clay, true),
        (Brush::Crease, false),
    ] {
        let mut w = how(b);
        for up in [out, !out] {
            let (hi, lo) = span(&run(&m, id, w, &[TOP; 1]));
            if up {
                assert!(hi > 1.002 && lo > 0.99, "{b:?}: {hi} {lo}");
            } else {
                assert!(lo < 0.998 && hi < 1.01, "{b:?}: {hi} {lo}");
            }
            w.invert = true;
        }
    }
    // A plane through the middle of what is under it: the top goes down, the rim goes up.
    let there: Vec<Vec3> = (0..9)
        .map(|i| TOP + Vec3::X * 0.05 * (i % 2) as f32)
        .collect();
    let (hi, lo) = span(&run(&m, id, how(Brush::Flatten), &there));
    assert!(hi > 1.002 && lo < 0.99, "{hi} {lo}");
}

#[test]
fn only_what_is_under_the_brush_moves() {
    let m = ball();
    for b in [
        Brush::Draw,
        Brush::Clay,
        Brush::Inflate,
        Brush::Smooth,
        Brush::Flatten,
        Brush::Pinch,
        Brush::Crease,
        Brush::Grab,
    ] {
        let points = [TOP, TOP + Vec3::X * 0.1];
        let out = run(&m, Mat4::IDENTITY, how(b), &points);
        let mut some = false;
        for (p, q) in m.positions().iter().zip(out.positions()) {
            if p.distance(TOP) > 0.55 {
                assert_eq!(p, q, "{b:?}");
            }
            some |= p != q;
        }
        assert!(some, "{b:?} did nothing");
    }
}

#[test]
fn smoothing_takes_bumps_away_and_keeps_a_border() {
    let mut m = grid(2.0, 2.0, 40, 40);
    m.map_positions(|i, p| p + Vec3::Z * if i % 2 == 0 { 0.02 } else { -0.02 });
    let before: f32 = m.positions().iter().map(|p| p.z.abs()).sum();
    let mut w = how(Brush::Smooth);
    w.radius = 3.0;
    let out = run(&m, Mat4::IDENTITY, w, &[Vec3::ZERO]);
    let after: f32 = out.positions().iter().map(|p| p.z.abs()).sum();
    assert!(after < before * 0.3, "{after} of {before}");
    // The border is not drawn in.
    let (lo, hi) = out.bounds().unwrap();
    assert!(lo.x < -0.97 && hi.x > 0.97, "{lo} {hi}");
}

#[test]
fn the_same_line_gives_the_same_shape_in_few_points_or_many() {
    let m = grid(2.0, 2.0, 60, 60);
    let (a, b) = (Vec3::new(-0.5, 0.0, 0.0), Vec3::new(0.5, 0.0, 0.0));
    let many: Vec<Vec3> = (0..=100).map(|i| a.lerp(b, i as f32 / 100.0)).collect();
    let one = run(&m, Mat4::IDENTITY, how(Brush::Draw), &[a, b]);
    let two = run(&m, Mat4::IDENTITY, how(Brush::Draw), &many);
    for (p, q) in one.positions().iter().zip(two.positions()) {
        assert!(p.distance(*q) < 2e-3, "{p} {q}");
    }
    let hi = one.bounds().unwrap().1.z;
    assert!((0.05..0.2).contains(&hi), "{hi}");
}

#[test]
fn sides_mirror_each_other_with_no_ridge_between() {
    let m = grid(2.0, 2.0, 40, 40);
    let mut w = how(Brush::Draw);
    let line = [Vec3::new(0.3, -0.2, 0.0), Vec3::new(0.05, 0.2, 0.0)];
    let alone = run(&m, Mat4::IDENTITY, w, &line).bounds().unwrap().1.z;
    for b in [Brush::Draw, Brush::Grab, Brush::Smooth, Brush::Pinch] {
        w.brush = b;
        w.mirror = [true, false, false];
        let out = run(&m, Mat4::IDENTITY, w, &line);
        let p = out.positions();
        for a in p {
            let to = *a * Vec3::new(-1.0, 1.0, 1.0);
            let near = p.iter().map(|q| q.distance(to)).fold(f32::MAX, f32::min);
            assert!(near < 1e-4, "{b:?}: {a} has nothing across it: {near}");
        }
        if b == Brush::Draw {
            assert!(out.bounds().unwrap().1.z < alone * 1.6);
        }
    }
}

#[test]
fn grabbing_follows_the_pointer_and_comes_back() {
    let m = ball();
    let far = TOP + Vec3::new(0.0, 0.0, 0.5);
    let mut w = how(Brush::Grab);
    w.strength = 1.0;
    let out = run(&m, Mat4::IDENTITY, w, &[TOP, far]);
    assert!((span(&out).0 - 1.5).abs() < 0.02);
    let back = run(&m, Mat4::IDENTITY, w, &[TOP, far, TOP]);
    for (p, q) in m.positions().iter().zip(back.positions()) {
        assert!(p.distance(*q) < 1e-6);
    }
}

#[test]
fn works_where_the_object_stands() {
    let m = ball();
    let place = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0))
        * Mat4::from_scale(Vec3::new(-2.0, 2.0, 2.0));
    let top = Vec3::new(5.0, 0.0, 2.0);
    let out = run(&m, place, how(Brush::Draw), &[top]);
    // Raised, though the place turns it inside out.
    assert!(span(&out).0 > 1.001 && span(&out).1 > 0.999);
}

#[test]
fn the_other_side_of_something_thin_stays() {
    let mut m = grid(2.0, 2.0, 30, 30);
    let mut under = m.clone();
    under.flip_all();
    under.map_positions(|_, p| p - Vec3::Z * 0.02);
    let n = m.vertex_count();
    m.append(&under, 0).unwrap();
    let out = run(&m, Mat4::IDENTITY, how(Brush::Draw), &[Vec3::ZERO]);
    assert!(out.positions()[..n].iter().any(|p| p.z > 0.005));
    assert_eq!(out.positions()[n..], m.positions()[n..]);
}

#[test]
fn hostile_strokes_are_refused() {
    let m = ball();
    let id = Mat4::IDENTITY;
    for (r, k) in [
        (0.0, 0.5),
        (f32::NAN, 0.5),
        (-1.0, 0.5),
        (1.0, 7.0),
        (1.0, f32::NAN),
    ] {
        let mut w = how(Brush::Draw);
        (w.radius, w.strength) = (r, k);
        assert!(Sculptor::new(&m, id, w).is_err(), "{r} {k}");
    }
    assert!(Sculptor::new(&m, Mat4::ZERO, how(Brush::Draw)).is_err());
    let mut w = how(Brush::Draw);
    w.radius = 1e-6;
    let mut s = Sculptor::new(&m, id, w).unwrap();
    assert!(s.go(&m, Some(Vec3::splat(f32::INFINITY))).is_err());
    s.go(&m, Some(Vec3::ZERO)).unwrap();
    assert!(s.go(&m, Some(Vec3::X * 1e6)).is_err());
    let empty = Mesh::new();
    let mut s = Sculptor::new(&empty, id, how(Brush::Smooth)).unwrap();
    s.go(&empty, Some(Vec3::ZERO)).unwrap();
    assert!(s.mesh(&empty).is_empty());
}

#[test]
#[ignore = "a measure, not a test"]
fn how_long_a_stroke_takes() {
    let m = ico_sphere(1.0, 8);
    let t = std::time::Instant::now();
    let mut s = Sculptor::new(&m, Mat4::IDENTITY, how(Brush::Draw)).unwrap();
    println!("{} faces: ready in {:?}", m.face_count(), t.elapsed());
    for r in [0.1, 0.4] {
        for b in [Brush::Draw, Brush::Smooth, Brush::Grab] {
            let mut w = how(b);
            w.radius = r;
            s.again(w).unwrap();
            let t = std::time::Instant::now();
            for i in 0..50 {
                let a = i as f32 * r * 0.12;
                s.go(&m, Some(Vec3::new(a.sin(), 0.0, a.cos()))).unwrap();
            }
            println!(
                "{b:?} {r}: {:?} a touch, {} moved",
                t.elapsed() / 50,
                s.moved()
            );
        }
    }
    let t = std::time::Instant::now();
    let _ = s.mesh(&m);
    println!("the mesh: {:?}", t.elapsed());
}
