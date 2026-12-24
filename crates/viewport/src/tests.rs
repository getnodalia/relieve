// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Vec2, Vec3};
use relieve_mesh::{cube, SelectMode, Selection, Topology};
use relieve_scene::{Evaluator, MeshData, ObjectKind, Scene, Transform};
use std::sync::Arc;

const SIZE: Vec2 = Vec2::new(400.0, 300.0);

fn near(a: Vec2, b: Vec2) {
    assert!((a - b).length() < 0.05, "{a} is not {b}");
}

#[test]
fn what_is_projected_comes_back() {
    for flat in [false, true] {
        let mut eye = Eye {
            flat,
            ..Eye::default()
        };
        for i in 0..20 {
            eye.orbit(0.7, (i as f32).sin() * 0.4);
            eye.zoom(1.1);
            eye.pan(Vec2::new(13.0, -7.0), SIZE.x);
            let v = eye.view(SIZE);
            near(v.project(eye.target).unwrap().0, SIZE * 0.5);
            for p in [
                Vec3::new(1.0, -0.5, 0.3),
                Vec3::ZERO,
                Vec3::new(-2.0, 1.0, 1.0),
            ] {
                let Some((at, _)) = v.project(p) else {
                    continue;
                };
                let (o, d) = v.ray(at);
                let away = (p - o).cross(d).length();
                assert!(away < 2e-3, "{flat} {i}: {away}");
            }
        }
    }
}

#[test]
fn nearer_is_deeper_and_right_is_right() {
    for flat in [false, true] {
        let mut eye = Eye::default();
        eye.look_from(Side::Front);
        eye.flat = flat;
        let v = eye.view(SIZE);
        let at = |x: f32, y: f32, z: f32| v.project(Vec3::new(x, y, z + 0.8)).unwrap();
        assert!(at(1.0, 0.0, 0.0).0.x > SIZE.x * 0.5);
        assert!(at(0.0, 0.0, 1.0).0.y < SIZE.y * 0.5);
        assert!(at(0.0, -1.0, 0.0).1 > at(0.0, 1.0, 0.0).1);
        assert_eq!(eye.side(), Some(Side::Front));
    }
}

#[test]
fn a_drag_keeps_what_is_held_under_the_pointer() {
    let mut eye = Eye::default();
    let was = eye.target;
    eye.pan(Vec2::new(30.0, -20.0), SIZE.x);
    near(
        eye.view(SIZE).project(was).unwrap().0,
        SIZE * 0.5 + Vec2::new(30.0, -20.0),
    );
}

#[test]
fn framing_shows_all_of_it() {
    for aspect in [0.4, 1.0, 2.5] {
        for flat in [false, true] {
            let mut eye = Eye {
                flat,
                ..Eye::default()
            };
            let (lo, hi) = (Vec3::new(3.0, 4.0, 5.0), Vec3::new(9.0, 5.0, 20.0));
            eye.frame(lo, hi, aspect);
            let size = Vec2::new(500.0 * aspect, 500.0);
            let v = eye.view(size);
            for i in 0..8 {
                let pick = |b: usize, l: f32, h: f32| if i >> b & 1 == 0 { l } else { h };
                let p = Vec3::new(
                    pick(0, lo.x, hi.x),
                    pick(1, lo.y, hi.y),
                    pick(2, lo.z, hi.z),
                );
                let at = v.project(p).unwrap().0;
                assert!(
                    at.cmpge(Vec2::ZERO).all() && at.cmple(size).all(),
                    "{aspect} {flat} {at}"
                );
            }
        }
    }
}

fn two_cubes() -> Scene {
    let mut s = Scene::new();
    let at = |y| Transform::at(Vec3::new(0.0, y, 0.8));
    let c = || ObjectKind::Mesh(MeshData::new(cube(2.0)));
    s.add("Near", c(), at(-3.0), None);
    s.add("Far", c(), at(3.0), None);
    s
}

#[test]
fn the_nearest_object_is_picked() {
    let mut s = two_cubes();
    let mut ev = Evaluator::default();
    let mut eye = Eye::default();
    eye.look_from(Side::Front);
    let marks = Marks::default();
    for flat in [true, false] {
        eye.flat = flat;
        let v = eye.view(SIZE);
        let hit = object_at(&s, &mut ev, &v, &marks, SIZE * 0.5).unwrap();
        assert_eq!(s.object(hit.id).unwrap().name, "Near");
        assert!((hit.at.y + 4.0).abs() < 1e-3, "{}", hit.at);
        assert!(object_at(&s, &mut ev, &v, &marks, Vec2::ONE).is_none());
        // One surface alone, though another is in front of it.
        for o in &s.objects.clone() {
            let far = o.name == "Far";
            let on = Surface::new(&s, &mut ev, o.id).unwrap();
            let t = on.touch(&v, SIZE * 0.5).unwrap();
            assert_eq!((t.at.y + 4.0).abs() > 1e-3, far, "{}", t.at);
            assert!(t.normal.abs_diff_eq(-Vec3::Y, 1e-5));
            assert!(on.touch(&v, Vec2::ONE).is_none());
        }
        let both = objects_in(&s, &mut ev, &v, &marks, Vec2::ZERO, SIZE);
        assert_eq!(both.len(), 2);
    }
    s.objects[0].visible = false;
    let hit = object_at(&s, &mut ev, &eye.view(SIZE), &marks, SIZE * 0.5).unwrap();
    assert_eq!(s.object(hit.id).unwrap().name, "Far");
}

#[test]
fn hidden_parts_are_only_picked_through() {
    let mesh = cube(2.0);
    let topo = Topology::new(&mesh);
    let mut eye = Eye {
        target: Vec3::ZERO,
        ..Eye::default()
    };
    eye.yaw = 0.3;
    eye.pitch = 0.2;
    let v = eye.view(SIZE);
    let place = glam::Mat4::IDENTITY;
    // The corner at the back, seen by nobody.
    let back = Vec3::new(-1.0, 1.0, -1.0);
    let i = mesh.positions().iter().position(|p| *p == back).unwrap() as u32;
    let at = v.project(back).unwrap().0;
    let pick = |through| part_at(&mesh, &topo, &place, &v, SelectMode::Vertex, at, through);
    assert_eq!(pick(true), Some(Part::Vertex(i)));
    assert_ne!(pick(false), Some(Part::Vertex(i)));
    let count =
        |mode, through| parts_in(&mesh, &topo, &place, &v, mode, Vec2::ZERO, SIZE, through).len();
    assert_eq!(
        (
            count(SelectMode::Vertex, true),
            count(SelectMode::Vertex, false)
        ),
        (8, 7)
    );
    assert_eq!(
        (
            count(SelectMode::Edge, true),
            count(SelectMode::Edge, false)
        ),
        (12, 9)
    );
    assert_eq!(
        (
            count(SelectMode::Face, true),
            count(SelectMode::Face, false)
        ),
        (6, 3)
    );
}

/// A device, unless the machine has none.
fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    pollster::block_on(adapter.request_device(&Default::default())).ok()
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, t: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (t.width(), t.height());
    let row = (w * 4).next_multiple_of(256);
    let b = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = device.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &b,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        t.size(),
    );
    queue.submit([e.finish()]);
    b.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let all = b.get_mapped_range(..).unwrap();
    all.chunks(row as usize)
        .flat_map(|r| r[..w as usize * 4].to_vec())
        .collect()
}

const COLORS: Colors = Colors {
    back: [0.93, 0.93, 0.94],
    grid: [0.5, 0.5, 0.55, 0.5],
    axis_x: [0.85, 0.3, 0.3],
    axis_y: [0.35, 0.65, 0.3],
    accent: [0.95, 0.45, 0.1],
    seam: [0.8, 0.1, 0.4],
    ink: [0.15, 0.16, 0.2],
    clay: [0.75, 0.74, 0.72],
};

/// Draws in every way. With `RELIEVE_SHOTS` the pictures are kept in that folder, to look at.
#[test]
fn every_way_of_drawing_works() {
    let Some((device, queue)) = device() else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    let wrong = Arc::new(std::sync::Mutex::new(Vec::new()));
    let w = wrong.clone();
    device.on_uncaptured_error(Arc::new(move |e| w.lock().unwrap().push(e.to_string())));
    let mut painter = Painter::new(device.clone(), queue.clone());
    let shots = std::env::var("RELIEVE_SHOTS").ok();
    for name in ["study", "vases"] {
        let s = relieve_engine::sample(name).unwrap();
        let mut ev = Evaluator::default();
        let eye = Eye {
            yaw: 0.25,
            pitch: 0.3,
            ..Eye::default()
        };
        let size = Vec2::new(720.0, 450.0);
        let view = eye.view(size);
        let marks = Marks::of(&s, None, |p| view.scale_at(p) * 40.0);
        let first = s.objects[1].id;
        let mesh = s.objects[1].mesh().unwrap().mesh.clone();
        let topo = Topology::new(&mesh);
        let faces = (0..mesh.face_count() as u32 * 2 / 3).collect();
        let parts = Selection::from_faces(&mesh, SelectMode::Face, faces);
        for (way, shading, editing) in [
            ("wire", Shading::Wire, false),
            ("solid", Shading::Solid, false),
            ("material", Shading::Material, false),
            ("edit", Shading::Solid, true),
        ] {
            let order = Order {
                scene: &s,
                view: &view,
                scale: 1.0,
                shading,
                colors: COLORS,
                selected: &[s.objects[2].id, first],
                cage: editing.then_some(Cage {
                    id: first,
                    mesh: &mesh,
                    topo: &topo,
                    parts: &parts,
                }),
                marks: &marks,
                grid: true,
                plane: [Vec3::X, Vec3::Y],
                through: false,
            };
            let (t, _) = painter.paint(&mut ev, &order);
            let px = read(&device, &queue, &t.clone());
            if let Some(d) = &shots {
                let img = image::RgbaImage::from_raw(t.width(), t.height(), px.clone()).unwrap();
                img.save(format!("{d}/{name}-{way}.png")).unwrap();
            }
            assert!(
                wrong.lock().unwrap().is_empty(),
                "{name} {way}: {:#?}",
                wrong.lock().unwrap().first()
            );
            let back = COLORS.back.map(|c| (c * 255.0 + 0.5) as u8);
            let drawn = px.chunks(4).filter(|p| p[..3] != back).count();
            assert!(drawn > px.len() / 4 / 20, "{name} {way}: only {drawn}");
            let accent = COLORS.accent.map(|c| (c * 255.0 + 0.5) as u8);
            let close = |p: &[u8]| (0..3).all(|i| p[i].abs_diff(accent[i]) < 12);
            assert!(
                px.chunks(4).filter(|p| close(p)).count() > 50,
                "{name} {way}: the selection does not show"
            );
        }
    }
}

/// The light of a picture of one ball with this material, row after row.
fn ball(gpu: &(wgpu::Device, wgpu::Queue), m: relieve_scene::Material) -> Vec<f32> {
    let mut s = Scene::new();
    let id = s.add_material(m);
    let mut d = MeshData::new(relieve_mesh::uv_sphere(1.0, 48, 24));
    d.slots = vec![Some(id)];
    s.add("Ball", ObjectKind::Mesh(d), Transform::default(), None);
    s.add(
        "Lamp",
        ObjectKind::Light(relieve_scene::Light {
            kind: relieve_scene::LightKind::Point { radius: 0.1 },
            color: Vec3::ONE,
            power: 300.0,
        }),
        Transform::at(Vec3::new(-3.0, -3.0, 3.0)),
        None,
    );
    let size = Vec2::new(200.0, 200.0);
    let eye = Eye {
        distance: 6.0,
        ..Eye::default()
    };
    let view = eye.view(size);
    let order = Order {
        scene: &s,
        view: &view,
        scale: 1.0,
        shading: Shading::Material,
        colors: COLORS,
        selected: &[],
        cage: None,
        marks: &Marks::of(&s, None, |_| 1.0),
        grid: false,
        plane: [Vec3::X, Vec3::Y],
        through: false,
    };
    let mut painter = Painter::new(gpu.0.clone(), gpu.1.clone());
    let (t, _) = painter.paint(&mut Evaluator::default(), &order);
    let px = read(&gpu.0, &gpu.1, &t.clone());
    px.chunks(4)
        .map(|p| f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2]))
        .collect()
}

#[test]
fn what_lies_over_and_in_a_surface_shows() {
    use relieve_scene::Material;
    let Some(gpu) = device() else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    let dark = Material {
        base_color: Vec3::splat(0.02),
        roughness: 1.0,
        ..Material::default()
    };
    let top = |v: &[f32]| v[60 * 200..140 * 200].iter().copied().fold(0.0, f32::max);
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    let plain = ball(&gpu, dark.clone());
    let varnished = ball(
        &gpu,
        Material {
            coat: 1.0,
            ..dark.clone()
        },
    );
    assert!(sum(&varnished) != sum(&plain) && top(&varnished) >= top(&plain));
    let cloth = ball(
        &gpu,
        Material {
            sheen: Vec3::ONE,
            ..dark.clone()
        },
    );
    assert!(sum(&cloth) > sum(&plain) * 1.02);
    // The denser, the less of the bright background comes through.
    let smoke = |cloud| {
        sum(&ball(
            &gpu,
            Material {
                transmission: 1.0,
                ior: 1.0,
                cloud,
                ..dark.clone()
            },
        ))
    };
    assert!(smoke(20.0) < smoke(2.0) && smoke(2.0) < smoke(0.0));
}

#[test]
fn the_ruler_holds_on_to_corners_edges_and_the_ground() {
    let s = two_cubes();
    let mut ev = Evaluator::default();
    let mut eye = Eye {
        target: Vec3::new(0.0, -3.0, 0.0),
        ..Eye::default()
    };
    (eye.yaw, eye.pitch) = (0.4, 0.5);
    let near = s.objects.iter().find(|o| o.name == "Near").unwrap();
    let (lo, hi) = near.mesh().unwrap().mesh.bounds().unwrap();
    let m = s.matrix(near.id);
    let (lo, hi) = (m.transform_point3(lo), m.transform_point3(hi));
    for flat in [false, true] {
        eye.flat = flat;
        let v = eye.view(SIZE);
        let mut at = |p: Vec3, off: Vec2| {
            let q = v.project(p).unwrap().0 + off;
            spot_at(&s, &mut ev, &v, q).unwrap()
        };
        // The upper corner to the front, from its faces and from outside of it.
        let corner = Vec3::new(hi.x, lo.y, hi.z);
        for off in [Vec2::new(5.0, 5.0), Vec2::new(-5.0, 3.0), Vec2::Y * -6.0] {
            let spot = at(corner, off);
            assert_eq!(spot.snap, Snap::Corner, "{spot:?}");
            assert!(spot.at.distance(corner) < 1e-4, "{spot:?}");
        }
        let edge = |t: f32| corner.lerp(Vec3::new(lo.x, lo.y, hi.z), t);
        let spot = at(edge(0.5), Vec2::Y * 3.0);
        assert_eq!(spot.snap, Snap::Middle);
        assert!(spot.at.distance(edge(0.5)) < 1e-4, "{spot:?}");
        let spot = at(edge(0.3), Vec2::ZERO);
        assert_eq!(spot.snap, Snap::Edge);
        assert!(spot.at.distance(edge(0.3)) < 1e-3, "{spot:?}");
        // The corner at the back below is hidden behind the faces.
        let back = Vec3::new(lo.x, hi.y, lo.z);
        assert!(at(back, Vec2::ZERO).at.distance(back) > 0.1);
        let spot = at(Vec3::new(4.0, -4.0, 0.0), Vec2::ZERO);
        assert_eq!(spot.snap, Snap::Ground);
        assert!(
            spot.at.distance(Vec3::new(4.0, -4.0, 0.0)) < 1e-2,
            "{spot:?}"
        );
    }
}

#[test]
fn a_picture_around_the_scene_looks_as_in_the_render() {
    use relieve_scene::{Material, ToneMap, World, WorldKind};
    let Some(gpu) = device() else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    // Four colours around, bright above and dark below.
    let img = image::Rgb32FImage::from_fn(64, 32, |x, y| {
        let up = 1.2 - y as f32 / 32.0;
        let c = [[0.9, 0.2, 0.1], [0.2, 0.7, 0.2], [0.1, 0.3, 0.9], [0.8; 3]];
        image::Rgb(c[x as usize / 16].map(|v: f32| v * up * 0.7))
    });
    let mut file = std::io::Cursor::new(Vec::new());
    img.write_to(&mut file, image::ImageFormat::OpenExr)
        .unwrap();
    let mut s = Scene::new();
    let picture = s.add_image("around.exr", file.into_inner());
    s.world = World {
        kind: WorldKind::Picture,
        strength: 1.0,
        picture: Some(picture),
        turn: 50.0,
        ..World::default()
    };
    s.render.tone = ToneMap::Standard;
    let looks = [(0.0, 1.0), (1.0, 0.0), (1.0, 0.45), (1.0, 0.9)];
    for (i, (metallic, roughness)) in looks.into_iter().enumerate() {
        let m = s.add_material(Material {
            base_color: Vec3::splat(0.8),
            metallic,
            roughness,
            ..Material::default()
        });
        let mut d = MeshData::new(relieve_mesh::uv_sphere(1.0, 96, 48));
        d.slots = vec![Some(m)];
        d.smooth_angle = 180.0;
        let at = Transform::at(Vec3::new(i as f32 * 2.4 - 3.6, 0.0, 0.0));
        s.add("Ball", ObjectKind::Mesh(d), at, None);
    }
    let (w, h) = (320, 160);
    let eye = Eye {
        distance: 11.0,
        yaw: 0.2,
        ..Eye::default()
    };
    let view = eye.view(Vec2::new(w as f32, h as f32));
    let order = Order {
        scene: &s,
        view: &view,
        scale: 1.0,
        shading: Shading::Material,
        colors: COLORS,
        selected: &[],
        cage: None,
        marks: &Marks::of(&s, None, |_| 1.0),
        grid: false,
        plane: [Vec3::X, Vec3::Y],
        through: false,
    };
    let mut ev = Evaluator::default();
    let mut painter = Painter::new(gpu.0.clone(), gpu.1.clone());
    painter.paint(&mut ev, &order);
    while painter.busy() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        painter.paint(&mut ev, &order);
    }
    let (t, _) = painter.paint(&mut ev, &order);
    let live = read(&gpu.0, &gpu.1, &t.clone());

    // The same from a camera at the eye.
    let mut s = s.clone();
    let mid = |v: &[u8], x: u32, y: u32| {
        let mut sum = Vec3::ZERO;
        for (i, j) in (0..64).map(|i| (i % 8, i / 8)) {
            let p = ((y + j - 4) * w + x + i - 4) as usize * 4;
            sum += Vec3::new(v[p].into(), v[p + 1].into(), v[p + 2].into());
        }
        sum / 64.0
    };
    s.add(
        "Eye",
        ObjectKind::Camera(Default::default()),
        Transform::looking(eye.place().w_axis.truncate(), eye.target),
        None,
    );
    (s.render.width, s.render.height, s.render.samples) = (w, h, 48);
    let made = relieve_render::render(&s, &false.into(), |_, _| {}).unwrap();
    let made = made.pixels(&s.render);
    if let Ok(d) = std::env::var("RELIEVE_SHOTS") {
        for (name, px) in [("live", &live), ("render", &made)] {
            let img = image::RgbaImage::from_raw(w, h, px.clone()).unwrap();
            img.save(format!("{d}/around-{name}.png")).unwrap();
        }
    }
    // Between and over the balls, and in the middle of each.
    let mut spots = vec![(20, 20), (160, 20), (300, 20), (20, 140), (300, 60)];
    for o in &s.objects[..4] {
        let p = view.project(o.transform.location).unwrap().0;
        spots.push((p.x as u32, p.y as u32));
    }
    // This view does not know that the balls light each other, so those are only alike.
    for (i, (x, y)) in spots.into_iter().enumerate() {
        let far = if i < 5 { 4.0 } else { 20.0 };
        let (a, b) = (mid(&live, x, y), mid(&made, x, y));
        assert!(
            (a - b).abs().max_element() < far,
            "at {x}, {y}: {a} and {b}"
        );
    }
}

/// A board of four metres turned and stretched, seen from above, with what a node gives as its glow
/// in the dark.
struct Board {
    scene: Scene,
    at: Transform,
    view: View,
    painter: Painter,
    gpu: (wgpu::Device, wgpu::Queue),
}

const WIDE: u32 = 96;

impl Board {
    fn new(gpu: (wgpu::Device, wgpu::Queue)) -> Board {
        use relieve_scene::{Material, ToneMap, World, WorldKind};
        let mut scene = Scene::new();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_fn(16, 16, |x, y| {
            image::Rgba([x as u8 * 16, y as u8 * 16, 128, 255 - x as u8 * 8])
        })
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        scene.add_image("squares.png", png.into_inner());
        scene.world = World {
            kind: WorldKind::Flat,
            horizon: Vec3::ZERO,
            ..World::default()
        };
        scene.render.tone = ToneMap::Standard;
        scene.add_material(Material {
            base_color: Vec3::ZERO,
            roughness: 1.0,
            ..Material::default()
        });
        let mut d = MeshData::new(relieve_mesh::grid(4.0, 4.0, 1, 1));
        d.slots = vec![Some(scene.materials[0].id)];
        let at = Transform {
            location: Vec3::new(0.1, -0.05, 0.2),
            rotation: Vec3::new(0.2, -0.15, 0.4),
            scale: Vec3::new(1.4, 1.1, 1.0),
        };
        scene.add("Board", ObjectKind::Mesh(d), at, None);
        let eye = Eye {
            distance: 2.6,
            pitch: 1.35,
            ..Eye::default()
        };
        let view = eye.view(Vec2::splat(WIDE as f32));
        let painter = Painter::new(gpu.0.clone(), gpu.1.clone());
        Board {
            scene,
            at,
            view,
            painter,
            gpu,
        }
    }

    fn picture(&mut self) -> Vec<u8> {
        let order = Order {
            scene: &self.scene,
            view: &self.view,
            scale: 1.0,
            shading: Shading::Material,
            colors: COLORS,
            selected: &[],
            cage: None,
            marks: &Marks::default(),
            grid: false,
            plane: [Vec3::X, Vec3::Y],
            through: false,
        };
        let mut ev = Evaluator::default();
        self.painter.paint(&mut ev, &order);
        while self.painter.busy() {
            std::thread::sleep(std::time::Duration::from_millis(2));
            self.painter.paint(&mut ev, &order);
        }
        let (t, _) = self.painter.paint(&mut ev, &order);
        read(&self.gpu.0, &self.gpu.1, &t.clone())
    }

    /// Where the middle of each pixel is, for nodes.
    fn spots(&self) -> Vec<relieve_scene::nodes::Spot> {
        let place = self.at.matrix();
        let back = place.inverse();
        let n = back.transpose().transform_vector3(Vec3::Z).normalize();
        (0..WIDE * WIDE)
            .map(|i| {
                let p = Vec2::new((i % WIDE) as f32 + 0.5, (i / WIDE) as f32 + 0.5);
                let (from, dir) = self.view.ray(p);
                let t = (place.w_axis.truncate() - from).dot(n) / dir.dot(n);
                let object = back.transform_point3(from + dir * t);
                relieve_scene::nodes::Spot {
                    uv: object.truncate() * 0.25 + 0.5,
                    object,
                    whole: Vec3::new(object.x * 0.25 + 0.5, object.y * 0.25 + 0.5, 0.0),
                    normal: Vec3::Z,
                    facing: n.dot(dir),
                }
            })
            .collect()
    }
}

#[test]
fn nodes_give_the_same_in_the_view() {
    use relieve_scene::nodes::*;
    let Some(gpu) = device() else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    let mut board = Board::new(gpu);
    let image = board.scene.images[0].id;
    let pixels = board.scene.images[0].decode().unwrap();
    let spots = board.spots();
    let mut all: Vec<Kind> = kinds().iter().map(|k| Kind::named(k.id).unwrap()).collect();
    all.extend(Math::ALL.map(|m| Kind::Math { how: m.0 }));
    all.extend(Blend::ALL.map(|b| Kind::Mix { how: b.0 }));
    all.extend(
        [Space::Map, Space::Object, Space::Whole, Space::Normal].map(|space| Kind::Place { space }),
    );
    all.push(Kind::Gradient { round: true });
    all.push(Kind::Waves { shape: Wave::Rings });
    let stop = |at, color| Stop { at, color };
    let stops = vec![
        stop(0.2, Vec3::X),
        stop(0.5, Vec3::Y),
        stop(0.9, Vec3::new(0.2, 0.1, 0.8)),
    ];
    all.push(Kind::Ramp { stops, soft: true });
    let number = |v| Vec3::splat(v);
    for mut kind in all {
        if let Kind::Picture { image: i, .. } = &mut kind {
            *i = Some(image);
        }
        let info = kind.info();
        for out in info.outputs {
            let mut g = Graph::default();
            // What is given numbers and colours gets some that change from place to place.
            let noise = g.add(Kind::Noise, Vec2::ZERO).unwrap();
            let place = g.add(Kind::Move, Vec2::ZERO).unwrap();
            let node = g.node_mut(place).unwrap();
            for (id, v) in [
                ("turn", Vec3::new(20.0, 40.0, -30.0)),
                ("scale", Vec3::new(0.9, 0.7, 1.0)),
                ("move", number(0.35)),
            ] {
                node.values.insert(id.into(), v);
            }
            let n = g.add(kind.clone(), Vec2::ZERO).unwrap();
            let link = |node, out: &str| Link {
                node,
                out: out.into(),
            };
            for s in info.inputs {
                let from = match s.id {
                    "place" if info.id != "picture" && info.id != "bricks" => link(place, "place"),
                    "a" | "color" | "from" | "value" | "x" => link(noise, "color"),
                    "amount" | "b" | "y" => link(noise, "value"),
                    "warp" => {
                        let node = g.node_mut(n).unwrap();
                        node.values.insert("warp".into(), number(0.4));
                        continue;
                    }
                    "hue" => {
                        let node = g.node_mut(n).unwrap();
                        node.values.insert("hue".into(), number(0.3));
                        continue;
                    }
                    _ => continue,
                };
                g.link(from, Some(n), s.id).unwrap();
            }
            // Half of it and a little more, so that what is below nothing or above one shows too.
            let half = g
                .add(
                    Kind::Mix {
                        how: Blend::Multiply,
                    },
                    Vec2::ZERO,
                )
                .unwrap();
            let node = g.node_mut(half).unwrap();
            node.values.insert("amount".into(), number(1.0));
            node.values.insert("b".into(), number(0.5));
            g.link(link(n, out.id), Some(half), "a").unwrap();
            let last = g.add(Kind::Mix { how: Blend::Add }, Vec2::ZERO).unwrap();
            let node = g.node_mut(last).unwrap();
            node.values.insert("amount".into(), number(1.0));
            node.values.insert("b".into(), number(0.25));
            g.link(link(half, "color"), Some(last), "a").unwrap();
            g.link(link(last, "color"), None, "emission").unwrap();
            let program = g.compile(&Out::ALL).unwrap();
            board.scene.materials[0].nodes = g;
            let live = board.picture();
            let (mut far, mut worst) = (0, 0);
            for (s, got) in spots.iter().zip(live.chunks(4)) {
                let v = program.run(s, |shown, uv| {
                    assert!(shown.image == image && !shown.nearest);
                    smooth(&pixels, uv)
                });
                let v = v.get(Out::Emission).unwrap();
                let want = v.to_array().map(|l| {
                    let l = l.clamp(0.0, 1.0);
                    let s = if l <= 0.0031308 {
                        l * 12.92
                    } else {
                        1.055 * l.powf(1.0 / 2.4) - 0.055
                    };
                    (s * 255.0).round() as i32
                });
                let off = (0..3)
                    .map(|i| (want[i] - i32::from(got[i])).abs())
                    .max()
                    .unwrap();
                worst = worst.max(off);
                far += usize::from(off > 3);
            }
            // Where a pattern jumps, a pixel may fall on either side.
            let share = far as f32 / spots.len() as f32;
            assert!(
                share < 0.01,
                "{kind:?} “{}”: {share} differ, by up to {worst}",
                out.id
            );
        }
    }
}

/// A picture between its pixels, in linear light.
fn smooth(p: &relieve_scene::Pixels, uv: Vec2) -> glam::Vec4 {
    let at = |x: f32, y: f32| {
        let (x, y) = (x.rem_euclid(16.0) as usize, y.rem_euclid(16.0) as usize);
        let c = &p.rgba[((15 - y) * 16 + x) * 4..][..4];
        let l = |v: u8| (f32::from(v) / 255.0 + 0.055) / 1.055;
        let l = |v: u8| {
            if v < 11 {
                f32::from(v) / 255.0 / 12.92
            } else {
                l(v).powf(2.4)
            }
        };
        glam::Vec4::new(l(c[0]), l(c[1]), l(c[2]), f32::from(c[3]) / 255.0)
    };
    let q = uv * 16.0 - 0.5;
    let (i, f) = (q.floor(), q - q.floor());
    at(i.x, i.y)
        .lerp(at(i.x + 1.0, i.y), f.x)
        .lerp(at(i.x, i.y + 1.0).lerp(at(i.x + 1.0, i.y + 1.0), f.x), f.y)
}

#[test]
fn relief_leans_the_surface_in_the_view() {
    use relieve_scene::nodes::*;
    let Some(gpu) = device() else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    let mut board = Board::new(gpu);
    let m = &mut board.scene.materials[0];
    m.base_color = Vec3::splat(0.5);
    m.ior = 1.0;
    let sun = relieve_scene::Light {
        kind: relieve_scene::LightKind::Sun { angle: 0.0 },
        power: 3.0,
        color: Vec3::ONE,
    };
    let at = Transform::looking(Vec3::new(1.0, 0.0, 1.0), Vec3::ZERO);
    board.scene.add("Sun", ObjectKind::Light(sun), at, None);
    let mut look = |slope: Option<f32>| {
        // The same slope as a relief, and by turning the board itself.
        let x = 0.35f32;
        let o = &mut board.scene.objects[0];
        o.transform = Transform::default();
        let m = &mut board.scene.materials[0];
        m.nodes = Graph::default();
        if let Some(k) = slope {
            let g = &mut m.nodes;
            let space = Space::Object;
            let a = g.add(Kind::Place { space }, Vec2::ZERO).unwrap();
            let b = g.add(Kind::Split, Vec2::ZERO).unwrap();
            let link = |node, out: &str| Link {
                node,
                out: out.into(),
            };
            g.link(link(a, "place"), Some(b), "from").unwrap();
            g.link(link(b, "x"), None, "height").unwrap();
            g.depth = k;
        } else {
            o.transform.rotation.y = -x.atan();
        }
        let px = board.picture();
        i32::from(px[((WIDE / 2 * WIDE + WIDE / 2) * 4) as usize])
    };
    let (flat, up, down, turned) = (
        look(Some(0.0)),
        look(Some(0.35)),
        look(Some(-0.35)),
        look(None),
    );
    assert!(down > flat + 5 && up < flat - 5, "{down} {flat} {up}");
    assert!((up - turned).abs() <= 2, "{up} {turned}");
}

#[test]
fn a_picture_of_shade_keeps_the_light_of_the_world_off() {
    let Some(gpu) = device() else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    let mut board = Board::new(gpu);
    let image = board.scene.images[0].id;
    let spots = board.spots();
    board.scene.world.horizon = Vec3::ONE;
    let m = &mut board.scene.materials[0];
    m.base_color = Vec3::splat(0.5);
    m.emission = Vec3::ZERO;
    let open = board.picture();
    board.scene.materials[0].occlusion_texture = Some(relieve_scene::Texture {
        image,
        ..Default::default()
    });
    let shaded = board.picture();
    let linear = |v: u8| ((f32::from(v) / 255.0 + 0.055) / 1.055).powf(2.4);
    let mut seen = 0;
    for (i, s) in spots.iter().enumerate() {
        // It goes from left to right in sixteen steps.
        let red = (s.uv.x * 16.0 - 0.5) * 16.0 / 255.0;
        let (a, b) = (linear(open[i * 4 + 1]), linear(shaded[i * 4 + 1]));
        if (0.1..0.9).contains(&s.uv.x) && a > 0.05 {
            assert!((b / a - red).abs() < 0.06, "{i}: {b} of {a} for {red}");
            seen += 1;
        }
    }
    assert!(seen > 20, "{seen}");
}

#[test]
fn nodes_do_not_stop_a_gpu_without_storage_buffers() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let small = wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits::downlevel_webgl2_defaults(),
        ..Default::default()
    };
    let gpu = pollster::block_on(instance.request_adapter(&Default::default()))
        .ok()
        .and_then(|a| pollster::block_on(a.request_device(&small)).ok());
    let Some((device, queue)) = gpu else {
        eprintln!("skipped: this machine has no GPU, not even one in software");
        return;
    };
    assert_eq!(device.limits().max_storage_buffers_per_shader_stage, 0);
    let wrong = Arc::new(std::sync::Mutex::new(Vec::new()));
    let w = wrong.clone();
    device.on_uncaptured_error(Arc::new(move |e| w.lock().unwrap().push(e.to_string())));
    let mut s = relieve_engine::Session::new(Scene::new());
    for (command, params) in [
        ("object.add", serde_json::json!({ "kind": "cube" })),
        ("material.add", serde_json::json!({})),
        (
            "node.add",
            serde_json::json!({ "kind": "checker", "feeds": [null, "color"] }),
        ),
    ] {
        s.execute(command, &params).unwrap();
    }
    let m = s.scene().materials.last().unwrap().clone();
    assert!(!m.nodes.surface.is_empty());
    let lit = ball(&(device, queue), m);
    assert!(
        wrong.lock().unwrap().is_empty(),
        "{:?}",
        wrong.lock().unwrap()
    );
    assert!(lit.iter().any(|v| *v > 0.0));
}
