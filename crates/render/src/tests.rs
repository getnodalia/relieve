// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::bvh::{Bvh, Ray, Tri};
use crate::*;
use glam::{Vec2, Vec3};
use relieve_mesh::{grid, uv_sphere};
use relieve_scene::nodes as steps;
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

/// Lights the scene with a picture that is black but for what `paint` says of each pixel.
fn picture_world(s: &mut Scene, size: [u32; 2], paint: impl Fn(u32, u32) -> f32) {
    let img = image::Rgb32FImage::from_fn(size[0], size[1], |x, y| image::Rgb([paint(x, y); 3]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::OpenExr)
        .unwrap();
    let id = s.add_image("around.exr", bytes.into_inner());
    s.world = World {
        kind: WorldKind::Picture,
        strength: 1.0,
        picture: Some(id),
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
    s.render.clean = false;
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
        (
            "thin glass",
            Material {
                base_color: Vec3::ONE,
                transmission: 1.0,
                roughness: 0.2,
                thin: true,
                ..Material::default()
            },
            0.03,
        ),
        // Light turns inside until it finds a way out, and none is lost.
        (
            "white smoke",
            Material {
                base_color: Vec3::ONE,
                transmission: 1.0,
                ior: 1.0,
                cloud: 1.5,
                cloud_ahead: 0.5,
                ..Material::default()
            },
            0.03,
        ),
        (
            "varnished metal",
            Material {
                base_color: Vec3::ONE,
                metallic: 1.0,
                roughness: 0.3,
                coat: 1.0,
                coat_roughness: 0.1,
                ..Material::default()
            },
            0.06,
        ),
        // Its dull part loses what plastic does, below.
        (
            "white cloth",
            Material {
                base_color: Vec3::ONE,
                ior: 1.0,
                roughness: 1.0,
                sheen: Vec3::ONE,
                sheen_roughness: 0.5,
                ..Material::default()
            },
            0.08,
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
    floor_through(l, high, None)
}

/// The same with a slab of something half a metre thick between both.
fn floor_through(l: Light, high: f32, slab: Option<Material>) -> f32 {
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
    if let Some(m) = slab {
        let mut b = relieve_mesh::cube(1.0);
        b.transform(glam::Mat4::from_scale(Vec3::new(1.0, 1.0, 0.5)));
        put(&mut s, b, Transform::at(Vec3::Z), m);
    }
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
fn what_is_inside_takes_the_light_it_should() {
    let sun = Light {
        kind: LightKind::Sun { angle: 0.1 },
        color: Vec3::ONE,
        power: 3.0,
    };
    let ball = Light {
        kind: LightKind::Point { radius: 0.01 },
        color: Vec3::ONE,
        power: 100.0,
    };
    let black_smoke = Material {
        base_color: Vec3::ZERO,
        transmission: 1.0,
        ior: 1.0,
        cloud: 2.0,
        ..Material::default()
    };
    for l in [sun, ball] {
        let open = floor_under(l, 2.0);
        let got = floor_through(l, 2.0, Some(black_smoke.clone()));
        near(got / open, (-1.0f32).exp(), 0.02, "through smoke");
    }
    // A pane of tinted glass between the eye and white light: each side reflects a part.
    let mut s = Scene::new();
    flat_world(&mut s, 1.0);
    let mut pane = relieve_mesh::cube(1.0);
    pane.transform(glam::Mat4::from_scale(Vec3::new(40.0, 0.5, 40.0)));
    put(
        &mut s,
        pane,
        Transform::default(),
        Material {
            base_color: Vec3::ONE,
            roughness: 0.0,
            transmission: 1.0,
            depth: 0.25,
            depth_color: Vec3::new(0.5, 1.0, 0.25),
            ..Material::default()
        },
    );
    eye(&mut s, Vec3::new(0.0, -5.0, 0.0), 1000.0);
    s.render.bounces = 24;
    let c = middle(&mut s, 16, 2048);
    let want = |t: f32| 0.04 + 0.96 * 0.96 * t / (1.0 - 0.04 * t);
    near(c.y, 1.0, 0.01, "what is not tinted");
    near(c.x, want(0.25), 0.03, "half every quarter of a metre");
    near(c.z, want(0.0625), 0.03, "a quarter every quarter");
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

/// A room with something of everything in it, seen in a small picture.
fn still_life(width: u32, height: u32) -> Scene {
    let mut s = Scene::new();
    flat_world(&mut s, 0.15);
    let floor = relieve_mesh::cube(1.0);
    let part = |s: &mut Scene, at: [f32; 3], size: [f32; 3], m: Material| {
        let mut b = floor.clone();
        b.transform(glam::Mat4::from_scale(Vec3::from(size)));
        put(s, b, Transform::at(Vec3::from(at)), m);
    };
    let plain = |c: [f32; 3], roughness: f32| Material {
        base_color: Vec3::from(c),
        roughness,
        ..Material::default()
    };
    part(
        &mut s,
        [0.0, 0.0, -0.05],
        [8.0, 8.0, 0.1],
        plain([0.7, 0.68, 0.62], 0.8),
    );
    part(
        &mut s,
        [0.0, 2.5, 2.0],
        [8.0, 0.1, 4.0],
        plain([0.6, 0.25, 0.2], 0.9),
    );
    for i in 0..8 {
        // Fine stripes, which must not be taken for noise.
        let x = i as f32 * 0.12 - 1.9;
        part(
            &mut s,
            [x, 2.4, 1.0],
            [0.06, 0.05, 2.0],
            plain([0.1, 0.2, 0.5], 0.5),
        );
    }
    let ball = |s: &mut Scene, x: f32, y: f32, m: Material| {
        put(
            s,
            relieve_mesh::uv_sphere(0.5, 48, 24),
            Transform::at(Vec3::new(x, y, 0.5)),
            m,
        );
    };
    let mut metal = plain([0.9, 0.7, 0.4], 0.25);
    metal.metallic = 1.0;
    ball(&mut s, -1.2, 0.0, metal);
    let mut glass = plain([1.0; 3], 0.0);
    glass.transmission = 1.0;
    ball(&mut s, 0.0, -0.4, glass);
    let mut car = plain([0.6, 0.05, 0.05], 0.6);
    car.coat = 1.0;
    ball(&mut s, 1.2, 0.0, car);
    s.add(
        "Lamp",
        ObjectKind::Light(Light {
            kind: LightKind::Point { radius: 0.4 },
            color: Vec3::ONE,
            power: 400.0,
        }),
        Transform::at(Vec3::new(-2.0, -2.0, 4.0)),
        None,
    );
    eye(&mut s, Vec3::new(0.0, -6.0, 1.2), 45.0);
    (s.render.width, s.render.height) = (width, height);
    s
}

/// The mean squared difference as the eye sees it.
fn off(a: &Film, b: &Film) -> f32 {
    let s = relieve_scene::RenderSettings::default();
    let (a, b) = (a.pixels(&s), b.pixels(&s));
    let sum: f32 = a
        .iter()
        .zip(&b)
        .map(|(a, b)| (f32::from(*a) - f32::from(*b)).powi(2))
        .sum();
    sum / a.len() as f32
}

fn shot(s: &mut Scene, samples: u32, clean: bool) -> Film {
    s.render.samples = samples;
    s.render.clean = clean;
    render(s, &AtomicBool::new(false), |_, _| {}).unwrap()
}

#[test]
fn cleaning_brings_a_picture_nearer_to_the_true_one() {
    let mut s = still_life(160, 90);
    let truth = shot(&mut s, 1024, false);
    for n in [8, 32] {
        let (rough, clean) = (shot(&mut s, n, false), shot(&mut s, n, true));
        let (was, is) = (off(&rough, &truth), off(&clean, &truth));
        assert!(is < was * 0.5, "{n} paths: {was} became {is}");
        // And brings no light and takes none.
        let all = |f: &Film| f.light().iter().map(|p| p[0] + p[1] + p[2]).sum::<f32>();
        near(all(&clean) / all(&rough), 1.0, 0.02, "light");
    }
}

#[test]
#[ignore = "a measurement, with pictures to look at"]
fn measure_cleaning() {
    let mut s = still_life(960, 540);
    let truth = shot(&mut s, 2048, false);
    let to = std::env::temp_dir().join("clean");
    std::fs::create_dir_all(&to).unwrap();
    let save = |f: &Film, name: &str| {
        let png = encode_png(f, &relieve_scene::RenderSettings::default()).unwrap();
        std::fs::write(to.join(name), png).unwrap();
    };
    save(&truth, "truth.png");
    for n in [8, 32, 128] {
        let t = std::time::Instant::now();
        let rough = shot(&mut s, n, false);
        let a = t.elapsed();
        let clean = shot(&mut s, n, true);
        println!(
            "{n}: {:.2} became {:.2}; {:.1} s, {:.1} s with cleaning",
            off(&rough, &truth),
            off(&clean, &truth),
            a.as_secs_f32(),
            (t.elapsed() - a).as_secs_f32()
        );
        save(&rough, &format!("{n}-rough.png"));
        save(&clean, &format!("{n}-clean.png"));
    }
}

#[test]
fn an_even_picture_is_like_one_colour() {
    for (metallic, roughness) in [(0.0, 1.0), (1.0, 0.3), (1.0, 0.0)] {
        let mut s = Scene::new();
        picture_world(&mut s, [16, 8], |_, _| 0.7);
        let m = Material {
            base_color: Vec3::ONE,
            metallic,
            roughness,
            ..Material::default()
        };
        put(&mut s, uv_sphere(1.0, 48, 24), Transform::default(), m);
        eye(&mut s, Vec3::new(0.0, -6.0, 0.0), 80.0);
        let got = middle(&mut s, 32, 128).x;
        s.world.kind = WorldKind::Flat;
        s.world.horizon = Vec3::splat(0.7);
        near(got, middle(&mut s, 32, 128).x, 0.01, "a white ball");
    }
}

#[test]
fn a_small_sun_in_a_picture_lights_the_floor() {
    // One pixel of 512 by 256, straight ahead and 45 degrees up.
    let light = 1e4;
    let (w, h) = (512, 256);
    let row = h / 4;
    let ends = |y: u32| (y as f32 / h as f32 * PI).cos();
    let sun = light * (ends(row) - ends(row + 1)) * 2.0 * PI / w as f32;
    let up = (ends(row) + ends(row + 1)) * 0.5;
    let scene = |turn: f32| {
        let mut s = Scene::new();
        picture_world(&mut s, [w, h], |x, y| {
            if (x, y) == (w / 2, row) {
                light
            } else {
                0.0
            }
        });
        s.world.turn = turn;
        let white = Material {
            base_color: Vec3::ONE,
            roughness: 1.0,
            ior: 1.0,
            ..Material::default()
        };
        put(
            &mut s,
            grid(2.0, 2.0, 1, 1),
            Transform::default(),
            white.clone(),
        );
        s
    };
    let mut s = scene(0.0);
    eye(&mut s, Vec3::new(0.0, -3.0, 3.0), 80.0);
    near(middle(&mut s, 32, 32).x, sun * up / PI, 0.03, "the floor");
    // A wall between the sun and the floor makes a shadow, until the picture is turned.
    for (turn, lit) in [(0.0, false), (180.0, true)] {
        let mut s = scene(turn);
        let wall = Transform {
            location: Vec3::new(0.0, 1.0, 1.0),
            rotation: Vec3::new(PI / 2.0, 0.0, 0.0),
            ..Transform::default()
        };
        let black = Material {
            base_color: Vec3::ZERO,
            ior: 1.0,
            ..Material::default()
        };
        put(&mut s, grid(20.0, 6.0, 1, 1), wall, black);
        eye(&mut s, Vec3::new(0.0, -3.0, 3.0), 80.0);
        let got = middle(&mut s, 32, 32).x;
        assert!((got > sun * up / PI * 0.9) == lit, "turned {turn}: {got}");
        assert!(lit || got < 0.01, "turned {turn}: {got}");
    }
}

#[test]
fn a_damaged_picture_leaves_the_plain_sky() {
    let mut s = Scene::new();
    let id = s.add_image("no.hdr", b"#?RADIANCE\nnonsense".to_vec());
    s.world.kind = WorldKind::Picture;
    s.world.picture = Some(id);
    let stage = Stage::new(&s);
    assert_eq!(stage.warnings.len(), 1);
    eye(&mut s, Vec3::new(0.0, -3.0, 0.0), 50.0);
    assert!(middle(&mut s, 8, 2).x > 0.1);
    s.world.picture = Some(id + 100);
    assert!(middle(&mut s, 8, 2).x > 0.1);
}

fn ruled(how: impl Fn(&mut steps::Graph)) -> Material {
    let mut m = Material {
        base_color: Vec3::ONE,
        roughness: 1.0,
        ior: 1.0,
        ..Material::default()
    };
    how(&mut m.nodes);
    m
}

fn from(node: u32, out: &str) -> steps::Link {
    steps::Link {
        node,
        out: out.into(),
    }
}

#[test]
fn nodes_take_the_place_of_numbers() {
    let look = |m: Material| {
        let mut s = Scene::new();
        flat_world(&mut s, 1.0);
        put(&mut s, grid(20.0, 20.0, 1, 1), Transform::default(), m);
        eye(&mut s, Vec3::new(0.0, 0.0, 3.0), 50.0);
        middle(&mut s, 32, 64)
    };
    let color = |c: Vec3, input: &'static str| {
        ruled(move |g| {
            let n = g.add(steps::Kind::Color, Vec2::ZERO).unwrap();
            g.node_mut(n).unwrap().values.insert("color".into(), c);
            g.link(from(n, "color"), None, input).unwrap();
        })
    };
    let c = Vec3::new(0.5, 0.25, 0.1);
    let got = look(color(c, "color"));
    let want = look(Material {
        base_color: c,
        ..ruled(|_| ())
    });
    for i in 0..3 {
        near(got[i], want[i], 0.01, "a white sky on a colour");
    }
    let got = look(Material {
        emission_strength: 2.0,
        base_color: Vec3::ZERO,
        ..color(c, "emission")
    });
    near(got.x, 1.0, 0.03, "what a node gives off");
    // Half there: half its black and half the white behind it.
    let got = look(Material {
        alpha_mode: AlphaMode::Blend,
        base_color: Vec3::ZERO,
        ..color(Vec3::splat(0.5), "alpha")
    });
    near(got.x, 0.5, 0.1, "half of it");
}

/// How bright a surface with a relief as steep as `slope` is under a sun, straight or from `turn`.
fn sloped(slope: f32, turn: Transform) -> f32 {
    let mut s = Scene::new();
    flat_world(&mut s, 0.0);
    let m = ruled(|g| {
        let place = g
            .add(
                steps::Kind::Place {
                    space: steps::Space::Object,
                },
                Vec2::ZERO,
            )
            .unwrap();
        let x = g.add(steps::Kind::Split, Vec2::ZERO).unwrap();
        g.link(from(place, "place"), Some(x), "from").unwrap();
        g.link(from(x, "x"), None, "height").unwrap();
        g.depth = slope;
    });
    put(&mut s, grid(20.0, 20.0, 1, 1), turn, m);
    // From where X grows, half way down.
    let sun = Light {
        kind: LightKind::Sun { angle: 0.5 },
        power: PI,
        color: Vec3::ONE,
    };
    let at = Transform::looking(Vec3::new(1.0, 0.0, 1.0), Vec3::ZERO);
    s.add("sun", ObjectKind::Light(sun), at, None);
    eye(&mut s, Vec3::new(0.0, 0.0, 3.0), 50.0);
    middle(&mut s, 32, 32).x
}

#[test]
fn relief_leans_the_surface_as_it_should() {
    // As the surface itself leant as much: z = k x.
    let leant = |k: f32| Transform {
        rotation: Vec3::new(0.0, -k.atan(), 0.0),
        ..Transform::default()
    };
    for k in [0.3f32, -0.3, 0.8] {
        let want = sloped(0.0, leant(k));
        assert!(want > 0.04);
        near(sloped(k, Transform::default()), want, 0.03, "a slope");
    }
    // Seen from its back, what stands out goes away from the eye.
    let turned = Transform {
        rotation: Vec3::new(PI, 0.0, 0.0),
        ..Transform::default()
    };
    near(
        sloped(0.3, turned),
        sloped(0.0, leant(-0.3)),
        0.03,
        "from behind",
    );
}

#[test]
fn a_node_that_glows_is_a_lamp() {
    // As bright below as one that glows without nodes.
    let look = |m: Material| {
        let mut s = Scene::new();
        flat_world(&mut s, 0.0);
        put(
            &mut s,
            grid(20.0, 20.0, 1, 1),
            Transform::default(),
            ruled(|_| ()),
        );
        let up = Transform::at(Vec3::new(1.5, 0.0, 1.0));
        put(&mut s, grid(0.5, 0.5, 1, 1), up, m);
        eye(&mut s, Vec3::new(0.0, 0.0, 3.0), 50.0);
        middle(&mut s, 32, 256).x
    };
    let plain = look(Material {
        emission: Vec3::splat(8.0),
        ..Material::default()
    });
    let noded = look(Material {
        emission_strength: 16.0,
        ..ruled(|g| {
            let n = g.add(steps::Kind::Value, Vec2::ZERO).unwrap();
            g.link(from(n, "value"), None, "emission").unwrap();
        })
    });
    assert!(plain > 0.05);
    near(noded, plain, 0.05, "a lamp of nodes");
}

#[test]
fn a_lone_speck_leaves_no_square() {
    let (w, h, n) = (40u32, 40u32, 16u32);
    let mut film = Film::to_clean(w, h);
    film.passes = n;
    let speck = (20 * w + 20) as usize;
    for i in 0..(w * h) as usize {
        for k in 0..n {
            let light = Vec3::splat(if i == speck && k == 4 { 200.0 } else { 0.2 });
            film.guides[i].add(light, Vec3::splat(0.5), Vec3::Z, k % 2 == 1);
            for c in 0..3 {
                film.sum[i][c] += light[c];
            }
        }
    }
    let clean = film.clean(&AtomicBool::new(false)).unwrap().light();
    for (i, p) in clean.iter().enumerate() {
        assert!((p[0] - 0.2).abs() < 0.02, "{i}: {}", p[0]);
    }
}
