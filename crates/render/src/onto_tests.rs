// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Vec2, Vec3};
use relieve_mesh::{cube, grid, uv_sphere, Mesh};
use relieve_scene::*;
use std::sync::atomic::Ordering;

fn put(s: &mut Scene, mesh: Mesh, m: &Material, at: Vec3) -> ObjectId {
    let m = s.add_material(m.clone());
    let mut d = MeshData::new(mesh);
    d.slots = vec![Some(m)];
    s.add("thing", ObjectKind::Mesh(d), Transform::at(at), None)
}

fn chalk(color: Vec3) -> Material {
    Material {
        base_color: color,
        roughness: 1.0,
        ior: 1.0,
        ..Material::default()
    }
}

fn dark() -> Scene {
    let mut s = Scene::new();
    s.world.strength = 0.0;
    s
}

fn how(what: Onto, size: u32, paths: u32) -> Bake {
    Bake {
        what,
        size,
        paths,
        far: 0.0,
    }
}

fn material(s: &Scene, id: ObjectId) -> &Material {
    let slot = s.object(id).unwrap().mesh().unwrap().slots[0].unwrap();
    s.material(slot).unwrap()
}

/// What a picture says at a place of the map, from 0 to 1.
fn read(s: &Scene, t: Option<Texture>, uv: Vec2) -> Vec3 {
    let p = s.image(t.unwrap().image).unwrap().decode().unwrap();
    let x = (uv.x * p.width as f32) as usize;
    let y = ((1.0 - uv.y) * p.height as f32) as usize;
    let i = (y * p.width as usize + x) * 4;
    Vec3::new(p.rgba[i].into(), p.rgba[i + 1].into(), p.rgba[i + 2].into()) / 255.0
}

#[test]
fn shade_is_what_a_wall_takes_of_the_sky() {
    let mut s = dark();
    let m = chalk(Vec3::ONE);
    let floor = put(&mut s, grid(2.0, 2.0, 1, 1), &m, Vec3::ZERO);
    // A wall at x = 1 that is one metre high and all but endless.
    let mut wall = cube(2.0);
    wall.transform(glam::Mat4::from_scale(Vec3::new(0.01, 500.0, 0.5)));
    put(&mut s, wall, &m, Vec3::new(1.011, 0.0, 0.5));
    let mut b = how(Onto::Shade, 64, 256);
    // So far that what is near counts in full.
    b.far = 5000.0;
    let (out, warnings) = bake_onto(&s, &[floor], &b, &Watch::default()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let uv = out.object(floor).unwrap().mesh().unwrap().mesh.clone();
    for x in [0.0f32, 0.5, 0.9] {
        // The corners of the grid tell where its map has this place.
        let (mut low, mut high) = (Vec2::ZERO, Vec2::ZERO);
        for (c, v) in uv.corners().iter().enumerate() {
            let p = uv.positions()[*v as usize];
            if p.x < 0.0 && p.y < 0.0 {
                low = uv.uvs()[c];
            }
            if p.x > 0.0 && p.y > 0.0 {
                high = uv.uvs()[c];
            }
        }
        let at = low + (high - low) * Vec2::new((x + 1.0) / 2.0, 0.5);
        let away = 1.0 - x;
        let expected = 1.0 - (1.0 - away / (1.0 + away * away).sqrt()) / 2.0;
        let got = read(&out, material(&out, floor).occlusion_texture, at).x;
        assert!((got - expected).abs() < 0.03, "{x}: {got} for {expected}");
    }
}

#[test]
fn pictures_of_light_look_as_the_lamps_left_it() {
    let mut s = dark();
    let floor = put(
        &mut s,
        grid(4.0, 4.0, 1, 1),
        &chalk(Vec3::new(0.8, 0.5, 0.3)),
        Vec3::ZERO,
    );
    let ball = put(
        &mut s,
        uv_sphere(0.6, 32, 16),
        &chalk(Vec3::splat(0.7)),
        Vec3::Z,
    );
    let lamp = Light {
        kind: LightKind::Sun { angle: 10.0 },
        power: 3.0,
        color: Vec3::ONE,
    };
    let at = Transform::looking(Vec3::new(2.0, -1.0, 3.0), Vec3::ZERO);
    let lamp = s.add("sun", ObjectKind::Light(lamp), at, None);
    let eye = Camera {
        kind: CameraKind::Perspective { focal: 35.0 },
        ..Camera::default()
    };
    let at = Transform::looking(Vec3::new(2.5, -4.0, 3.0), Vec3::new(0.0, 0.0, 0.3));
    s.camera = Some(s.add("eye", ObjectKind::Camera(eye), at, None));
    s.render.width = 64;
    s.render.height = 48;
    s.render.samples = 64;
    s.render.clean = false;
    let shot = |s: &Scene| render(s, &Default::default(), |_, _| {}).unwrap().light();
    let before = shot(&s);
    let watch = Watch::default();
    let b = how(Onto::Light, 256, 64);
    let (mut out, _) = bake_onto(&s, &[floor, ball], &b, &watch).unwrap();
    assert_eq!(watch.share(), 1.0);
    out.remove(&[lamp].into());
    let after = shot(&out);
    let sum = |f: &dyn Fn(usize) -> f32| (0..before.len()).map(f).sum::<f32>();
    let far = sum(&|i| (0..3).map(|k| (before[i][k] - after[i][k]).abs()).sum());
    let all = sum(&|i| (0..3).map(|k| before[i][k]).sum());
    assert!(far / all < 0.04, "{}", far / all);
}

#[test]
fn the_relief_of_a_fine_mesh_shows_on_a_coarse_one() {
    let mut s = dark();
    let coarse = put(&mut s, grid(2.0, 2.0, 1, 1), &chalk(Vec3::ONE), Vec3::ZERO);
    // Waves along x, some above the coarse one and some below it.
    let (deep, k) = (0.03f32, 6.0f32);
    let mut waves = grid(2.0, 2.0, 200, 200);
    waves.map_positions(|_, p| Vec3::new(p.x, p.y, deep * (k * p.x).sin()));
    let red = Vec3::new(0.8, 0.1, 0.1);
    let fine = put(&mut s, waves, &chalk(red), Vec3::ZERO);
    let what = Onto::Detail {
        from: vec![fine],
        color: true,
        shade: true,
    };
    let (out, warnings) = bake_onto(&s, &[coarse], &how(what, 128, 16), &Watch::default()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let m = material(&out, coarse);
    assert!((m.base_color - red).abs().max_element() < 0.01);
    assert!(m.occlusion_texture.is_some());
    let mesh = &out.object(coarse).unwrap().mesh().unwrap().mesh;
    for i in 1..12 {
        let uv = Vec2::new(i as f32 / 12.0, 0.4);
        // Where the map has this place, and which way it goes there.
        let c = mesh.range(0);
        let at = |i: usize| {
            let c = c.start + i;
            (mesh.positions()[mesh.corners()[c] as usize], mesh.uvs()[c])
        };
        let (a, b, d) = (at(0), at(1), at(3));
        let (e, f) = (b.1 - a.1, d.1 - a.1);
        let q = uv - a.1;
        let det = e.perp_dot(f);
        let (u, v) = (q.perp_dot(f) / det, e.perp_dot(q) / det);
        let p = a.0 + (b.0 - a.0) * u + (d.0 - a.0) * v;
        if p.x.abs() > 0.95 || p.y.abs() > 0.95 {
            continue;
        }
        let right = ((b.0 - a.0) * f.y - (d.0 - a.0) * e.y) / det;
        let up = ((d.0 - a.0) * e.x - (b.0 - a.0) * f.x) / det;
        let n = read(&out, m.normal_texture, uv) * 2.0 - 1.0;
        let n = (right.normalize() * n.x + up.normalize() * n.y + Vec3::Z * n.z).normalize();
        let expected = Vec3::new(-deep * k * (k * p.x).cos(), 0.0, 1.0).normalize();
        assert!(n.dot(expected) > 0.999, "{p}: {n} for {expected}");
    }
}

#[test]
fn a_sculpted_ball_gives_its_shape_to_one_of_few_faces() {
    let mut s = dark();
    let coarse = put(&mut s, uv_sphere(1.0, 12, 8), &chalk(Vec3::ONE), Vec3::ZERO);
    let fine = put(
        &mut s,
        uv_sphere(1.0, 96, 48),
        &chalk(Vec3::ONE),
        Vec3::ZERO,
    );
    let what = |from| Onto::Detail {
        from,
        color: false,
        shade: false,
    };
    let (out, warnings) = bake_onto(
        &s,
        &[coarse],
        &how(what(vec![fine]), 256, 4),
        &Watch::default(),
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    // Seen through its picture, the coarse ball faces everywhere as a round one does.
    let mut alone = out.clone();
    alone.remove(&[fine].into());
    let stage = Stage::new(&alone);
    let mut worst = 1.0f32;
    for (i, t) in stage.tris.iter().enumerate() {
        let hit = crate::bvh::Hit {
            t: 1.0,
            tri: i as u32,
            u: 0.3,
            v: 0.3,
        };
        let at = t.a + t.ab * 0.3 + t.ac * 0.3;
        let ray = crate::bvh::Ray {
            from: at * 2.0,
            dir: -at.normalize(),
        };
        worst = worst.min(stage.surface(&ray, &hit).normal.dot(at.normalize()));
    }
    assert!(worst > 0.995, "{worst}");
    // What is too far off is not taken.
    let mut apart = s.clone();
    apart.object_mut(fine).unwrap().transform.location = Vec3::X * 9.0;
    let b = how(what(vec![fine]), 64, 4);
    assert!(bake_onto(&apart, &[coarse], &b, &Watch::default()).is_err());
    let b = how(what(vec![coarse]), 64, 4);
    assert!(bake_onto(&s, &[coarse], &b, &Watch::default()).is_err());
}

#[test]
fn pictures_of_one_object_show_on_no_other() {
    let mut s = dark();
    let a = put(&mut s, cube(1.0), &chalk(Vec3::ONE), Vec3::ZERO);
    let mut twin = s.object(a).unwrap().clone();
    twin.transform.location = Vec3::X * 1.2;
    let b = s.add("twin", twin.kind, twin.transform, None);
    let bake = how(Onto::Shade, 32, 16);
    let (out, _) = bake_onto(&s, &[a, a], &bake, &Watch::default()).unwrap();
    assert!(material(&out, a).occlusion_texture.is_some());
    assert!(material(&out, b).occlusion_texture.is_none());
    let (out, _) = bake_onto(&s, &[a, b], &bake, &Watch::default()).unwrap();
    let of = |o| material(&out, o).occlusion_texture.unwrap().image;
    assert_ne!(of(a), of(b));
    // Again: what it has gets replaced, and no materials pile up.
    let (again, _) = bake_onto(&out, &[a, b], &bake, &Watch::default()).unwrap();
    assert_eq!(again.materials.len(), out.materials.len());
}

#[test]
fn it_can_be_stopped_and_odd_wishes_do_no_harm() {
    let mut s = dark();
    let a = put(&mut s, cube(1.0), &chalk(Vec3::ONE), Vec3::ZERO);
    let e = put(&mut s, Mesh::default(), &chalk(Vec3::ONE), Vec3::ZERO);
    let watch = Watch::default();
    watch.stop.store(true, Ordering::Relaxed);
    assert!(bake_onto(&s, &[a], &how(Onto::Shade, 32, 4), &watch).is_err());
    assert!(bake_onto(&s, &[], &how(Onto::Shade, 32, 4), &Watch::default()).is_err());
    for what in [Onto::Shade, Onto::Light] {
        for far in [f32::NAN, f32::INFINITY, -1.0, 1e-30, 1e30] {
            let b = Bake {
                what: what.clone(),
                size: 0,
                paths: 0,
                far,
            };
            bake_onto(&s, &[a, e, 999], &b, &Watch::default()).unwrap();
        }
    }
    s.object_mut(a).unwrap().transform.scale = Vec3::ZERO;
    let _ = bake_onto(&s, &[a], &how(Onto::Light, 32, 4), &Watch::default());
}
