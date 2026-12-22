// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::bvh::{Bvh, Ray, Tri};
use crate::*;
use glam::{Vec2, Vec3};
use relieve_mesh::{grid, uv_sphere};
use relieve_scene::*;
use std::f32::consts::PI;
use std::sync::atomic::AtomicBool;

fn flat_world(s: &mut Scene, light: f32) {
    s.world = World {
        kind: WorldKind::Flat,
        horizon: Vec3::ONE,
        strength: light,
        ..World::default()
    };
}

fn put(s: &mut Scene, mesh: relieve_mesh::Mesh, at: Transform, m: Material) -> ObjectId {
    let id = s.add_material(m);
    let mut d = MeshData::new(mesh);
    d.slots = vec![Some(id)];
    s.add("thing", ObjectKind::Mesh(d), at, None)
}

/// The mean light of the middle of the picture.
fn middle(s: &mut Scene, size: u32, samples: u32) -> Vec3 {
    s.render.width = size;
    s.render.height = size;
    s.render.samples = samples;
    let film = render(s, &AtomicBool::new(false), |_, _| {}).unwrap();
    let light = film.light();
    let (a, b) = (size * 3 / 8, size * 5 / 8);
    let mut sum = Vec3::ZERO;
    for y in a..b {
        for x in a..b {
            let p = light[(y * size + x) as usize];
            sum += Vec3::new(p[0], p[1], p[2]);
        }
    }
    sum / ((b - a) * (b - a)) as f32
}

fn eye(s: &mut Scene, from: Vec3, focal: f32) {
    s.add(
        "eye",
        ObjectKind::Camera(Camera {
            kind: CameraKind::Perspective { focal },
            ..Camera::default()
        }),
        Transform::looking(from, Vec3::ZERO),
        None,
    );
}

fn near(got: f32, want: f32, share: f32, what: &str) {
    assert!(
        (got - want).abs() <= want.abs() * share,
        "{what}: {got} instead of {want}"
    );
}

#[test]
fn the_tree_finds_what_trying_them_all_finds() {
    let mut seed = 5u64;
    let mut num = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut point = |k: f32| (Vec3::new(num(), num(), num()) - 0.5) * k;
    let tris: Vec<Tri> = (0..700)
        .map(|_| Tri {
            a: point(10.0),
            ab: point(2.0),
            ac: point(2.0),
        })
        .collect();
    let all = Bvh::new(&tris);
    let one: Vec<Bvh> = tris
        .iter()
        .map(|t| Bvh::new(std::slice::from_ref(t)))
        .collect();
    let mut hits = 0;
    for _ in 0..500 {
        let ray = Ray {
            from: point(20.0),
            dir: point(1.0).normalize(),
        };
        let a = all.nearest(&ray, f32::MAX).map(|h| h.t);
        let b = one
            .iter()
            .filter_map(|b| b.nearest(&ray, f32::MAX))
            .map(|h| h.t)
            .min_by(f32::total_cmp);
        assert_eq!(a, b);
        hits += usize::from(a.is_some());
    }
    assert!(hits > 50);
    // Thousands in one place must not make a tree too deep.
    let same = vec![tris[0]; 5000];
    let ray = Ray {
        from: tris[0].a + (tris[0].ab + tris[0].ac) * 0.3 + Vec3::Z * 3.0,
        dir: -Vec3::Z,
    };
    assert!(Bvh::new(&same).nearest(&ray, f32::MAX).is_some());
}

#[test]
fn a_white_ball_in_white_light_cannot_be_seen() {
    // Nothing is lost or made up: each material gives back all the light that falls on it.
    for (what, m, share) in [
        (
            "metal",
            Material {
                base_color: Vec3::ONE,
                metallic: 1.0,
                roughness: 0.1,
                ..Material::default()
            },
            0.01,
        ),
        (
            "clear glass",
            Material {
                base_color: Vec3::ONE,
                transmission: 1.0,
                roughness: 0.0,
                ..Material::default()
            },
            0.02,
        ),
        (
            "frosted glass",
            Material {
                base_color: Vec3::ONE,
                transmission: 1.0,
                roughness: 0.3,
                ..Material::default()
            },
            0.05,
        ),
        // The coat takes light from the body on its way out and in, and what it turns back
        // inside is not followed: a few parts in a hundred go missing.
        (
            "plastic",
            Material {
                base_color: Vec3::ONE,
                roughness: 0.4,
                ..Material::default()
            },
            0.08,
        ),
    ] {
        let mut s = Scene::new();
        flat_world(&mut s, 1.0);
        s.render.bounces = 32;
        let mut ball = uv_sphere(1.0, 64, 32);
        ball.set_smooth(true, |_| true);
        put(&mut s, ball, Transform::default(), m);
        eye(&mut s, Vec3::new(0.0, -6.0, 0.0), 60.0);
        let c = middle(&mut s, 32, 128);
        near(c.x, 1.0, share, what);
        assert!(c.max_element() < 1.02, "{what} makes light: {c}");
    }
}

/// A floor seen from straight above, where the light of the lamp above it is known.
fn floor_under(l: Light, high: f32) -> f32 {
    let mut s = Scene::new();
    flat_world(&mut s, 0.0);
    put(
        &mut s,
        grid(20.0, 20.0, 1, 1),
        Transform::default(),
        Material {
            base_color: Vec3::splat(0.5),
            // No coat, so that the floor is only dull.
            ior: 1.0,
            roughness: 1.0,
            ..Material::default()
        },
    );
    s.add(
        "lamp",
        ObjectKind::Light(l),
        Transform::at(Vec3::Z * high),
        None,
    );
    // From one side, so that the lamp is not in the way, at a very small patch.
    eye(&mut s, Vec3::new(3.0, 0.0, 4.0), 5000.0);
    middle(&mut s, 16, 256).x
}

#[test]
fn lamps_give_the_light_they_should() {
    let lamp = |kind, power| Light {
        kind,
        color: Vec3::ONE,
        power,
    };
    let dull = 0.5 / PI;
    let p = floor_under(lamp(LightKind::Point { radius: 0.1 }, 100.0), 2.0);
    near(p, dull * 100.0 / (4.0 * PI * 4.0), 0.01, "point");
    let spot = LightKind::Spot {
        radius: 0.1,
        angle: 40.0,
        blend: 0.3,
    };
    let p = floor_under(lamp(spot, 100.0), 2.0);
    near(p, dull * 100.0 / (4.0 * PI * 4.0), 0.01, "spot");
    let p = floor_under(lamp(LightKind::Sun { angle: 2.0 }, 3.0), 2.0);
    near(p, dull * 3.0, 0.01, "sun");
    // A small sheet far away is a point that shines ahead.
    let sheet = LightKind::Area {
        width: 0.2,
        height: 0.1,
    };
    let p = floor_under(lamp(sheet, 100.0), 4.0);
    near(p, dull * 100.0 / (PI * 16.0), 0.01, "area");
}

#[test]
fn a_glowing_sheet_lights_the_floor() {
    // The light a square of side 2a at height h gives the point under its middle is known.
    let (a, h, glow) = (1.0f32, 1.5f32, 2.0);
    let mut s = Scene::new();
    flat_world(&mut s, 0.0);
    let dull = Material {
        base_color: Vec3::splat(0.5),
        ior: 1.0,
        roughness: 1.0,
        ..Material::default()
    };
    put(&mut s, grid(50.0, 50.0, 1, 1), Transform::default(), dull);
    put(
        &mut s,
        grid(2.0 * a, 2.0 * a, 1, 1),
        Transform::at(Vec3::Z * h),
        Material {
            base_color: Vec3::ZERO,
            ior: 1.0,
            emission: Vec3::splat(glow),
            ..Material::default()
        },
    );
    eye(&mut s, Vec3::new(4.0, 0.0, 1.2), 3000.0);
    s.render.bounces = 1;
    let r = (a * a + h * h).sqrt();
    let form = 4.0 / (2.0 * PI) * 2.0 * (a / r) * (a / r).atan();
    near(
        middle(&mut s, 16, 512).x,
        0.5 * glow * form,
        0.02,
        "glowing sheet",
    );
}

#[test]
fn alpha_lets_the_background_through() {
    let mut s = Scene::new();
    flat_world(&mut s, 1.0);
    put(
        &mut s,
        uv_sphere(1.0, 32, 16),
        Transform::default(),
        Material {
            base_color: Vec3::ZERO,
            ior: 1.0,
            alpha: 0.5,
            alpha_mode: AlphaMode::Blend,
            ..Material::default()
        },
    );
    eye(&mut s, Vec3::new(0.0, -6.0, 0.0), 100.0);
    near(middle(&mut s, 16, 256).x, 0.25, 0.03, "two half walls");
    s.render.transparent = true;
    let film = render(&s, &AtomicBool::new(false), |_, _| {}).unwrap();
    let png = encode_png(&film, &s.render).unwrap();
    let img = image::load_from_memory(&png).unwrap().into_rgba8();
    assert_eq!(img.get_pixel(0, 0).0[3], 0);
    let exr = encode_exr(&film, &s.render).unwrap();
    let back = image::load_from_memory(&exr).unwrap().into_rgba32f();
    assert_eq!(back.as_raw()[..], film.light().concat()[..]);
}

#[test]
fn pictures_are_the_right_way_up() {
    // Red above, blue below, on a sheet that faces the eye.
    let mut img = image::RgbImage::new(4, 4);
    for (_, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgb(if y < 2 { [255, 0, 0] } else { [0, 0, 255] });
    }
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut s = Scene::new();
    let id = s.add_image("flag", png.into_inner());
    flat_world(&mut s, 1.0);
    let mut sheet = grid(2.0, 2.0, 1, 1);
    let uvs: Vec<Vec2> = sheet
        .corners()
        .iter()
        .map(|v| sheet.positions()[*v as usize].truncate() * 0.5 + 0.5)
        .collect();
    sheet.set_uvs(uvs).unwrap();
    put(
        &mut s,
        sheet,
        Transform {
            rotation: Vec3::X * PI * 0.5,
            ..Transform::default()
        },
        Material {
            base_color: Vec3::ONE,
            ior: 1.0,
            base_texture: Some(Texture {
                image: id,
                nearest: true,
                ..Texture::default()
            }),
            ..Material::default()
        },
    );
    eye(&mut s, Vec3::new(0.0, -5.0, 0.0), 100.0);
    s.render.width = 16;
    s.render.height = 16;
    s.render.samples = 16;
    let film = render(&s, &AtomicBool::new(false), |_, _| {}).unwrap();
    let light = film.light();
    let (above, below) = (light[4 * 16 + 8], light[11 * 16 + 8]);
    assert!(above[0] > 0.5 && above[2] < 0.1, "{above:?}");
    assert!(below[2] > 0.5 && below[0] < 0.1, "{below:?}");
}

#[test]
fn it_stops_when_told_and_says_what_is_missing() {
    let mut s = Scene::new();
    assert!(render(&s, &AtomicBool::new(false), |_, _| {}).is_err());
    eye(&mut s, Vec3::X * 3.0, 50.0);
    assert!(render(&s, &AtomicBool::new(true), |_, _| {}).is_err());
}
