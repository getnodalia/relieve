// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scenes to start from.

use glam::{Vec2, Vec3};
use relieve_mesh::modifier::{Entry, Modifier};
use relieve_mesh::{cube, cylinder, ico_sphere, monolith, torus, uv_sphere, Mesh};
use relieve_scene::{
    Camera, CameraKind, Light, LightKind, Material, MaterialId, MeshData, ObjectId, ObjectKind,
    Scene, Transform, World,
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// The samples: their id and their name.
pub const SAMPLES: [(&str, &str); 2] = [("study", "Study in stone"), ("vases", "Three vases")];

/// A cube, a light and a camera.
pub fn starting() -> Scene {
    let mut s = Scene::new();
    s.add(
        "Cube",
        ObjectKind::Mesh(MeshData::new(cube(2.0))),
        Transform::at(Vec3::Z),
        None,
    );
    light(&mut s, "Light", [4.0, -3.0, 6.0], 2.0, 700.0, [1.0; 3]);
    eye(&mut s, [7.0, -7.5, 5.0], [0.0, 0.0, 0.9], 50.0);
    s
}

/// The sample with that id.
pub fn sample(id: &str) -> Option<Scene> {
    let mut s = Scene::new();
    s.world = World {
        strength: 0.45,
        ..World::default()
    };
    match id {
        "study" => study(&mut s),
        "vases" => vases(&mut s),
        _ => return None,
    }
    Some(s)
}

fn eye(s: &mut Scene, from: [f32; 3], to: [f32; 3], focal: f32) {
    let (from, to) = (Vec3::from(from), Vec3::from(to));
    let camera = Camera {
        kind: CameraKind::Perspective { focal },
        focus: from.distance(to),
        ..Camera::default()
    };
    let t = Transform::looking(from, to);
    s.add("Camera", ObjectKind::Camera(camera), t, None);
}

fn light(s: &mut Scene, name: &str, at: [f32; 3], size: f32, power: f32, color: [f32; 3]) {
    let light = Light {
        kind: LightKind::Area {
            width: size,
            height: size,
        },
        color: Vec3::from(color),
        power,
    };
    let t = Transform::looking(Vec3::from(at), Vec3::Z * 0.5);
    s.add(name, ObjectKind::Light(light), t, None);
}

fn stuff(s: &mut Scene, name: &str, color: [f32; 3], roughness: f32, metallic: f32) -> MaterialId {
    s.add_material(Material {
        name: name.into(),
        base_color: Vec3::from(color),
        roughness,
        metallic,
        ..Material::default()
    })
}

/// Adds a shape; faces that turn more than `smooth` degrees show an edge.
fn put(
    s: &mut Scene,
    name: &str,
    mut m: Mesh,
    t: Transform,
    of: MaterialId,
    smooth: f32,
) -> ObjectId {
    m.set_smooth(true, |_| true);
    let mut d = MeshData::new(m);
    d.slots = vec![Some(of)];
    d.smooth_angle = smooth;
    s.add(name, ObjectKind::Mesh(d), t, None)
}

fn modify(s: &mut Scene, id: ObjectId, name: &str, modifier: Modifier) {
    if let Some(d) = s.object_mut(id).and_then(|o| o.mesh_mut()) {
        d.modifiers.push(Entry {
            name: name.into(),
            enabled: true,
            modifier,
        });
    }
}

fn round_edges(s: &mut Scene, id: ObjectId, width: f32) {
    let m = Modifier::Bevel {
        width,
        segments: 3,
        angle: 25.0,
    };
    modify(s, id, "Bevel", m);
}

/// A floor that rises into a wall behind, without an edge between them.
fn backdrop(s: &mut Scene, color: [f32; 3]) {
    let paper = stuff(s, "Paper", color, 0.9, 0.0);
    let mut profile = vec![Vec2::new(-9.0, 0.0), Vec2::new(2.2, 0.0)];
    for i in 1..=10 {
        let a = i as f32 / 10.0 * FRAC_PI_2;
        profile.push(Vec2::new(2.2 + a.sin() * 2.2, 2.2 - a.cos() * 2.2));
    }
    profile.push(Vec2::new(4.4, 9.0));
    let mut mesh = Mesh::new();
    for p in &profile {
        for x in [-14.0, 14.0] {
            mesh.push_vertex(Vec3::new(x, p.x, p.y));
        }
    }
    for i in 0..profile.len() as u32 - 1 {
        let a = i * 2;
        mesh.push_face(&[a, a + 1, a + 3, a + 2], &[], 0, true);
    }
    put(s, "Backdrop", mesh, Transform::default(), paper, 180.0);
}

/// A shape turned around Z from half its outline, from the foot up.
fn turned(outline: &Outline, around: u32) -> Mesh {
    let mut m = Mesh::new();
    for (r, z) in outline {
        for i in 0..around {
            let a = i as f32 / around as f32 * TAU;
            m.push_vertex(Vec3::new(a.cos() * r, a.sin() * r, *z));
        }
    }
    let at = |ring: usize, i: u32| ring as u32 * around + i % around;
    let last = outline.len().saturating_sub(1);
    for ring in 0..last {
        for i in 0..around {
            let quad = [
                at(ring, i),
                at(ring, i + 1),
                at(ring + 1, i + 1),
                at(ring + 1, i),
            ];
            m.push_face(&quad, &[], 0, true);
        }
    }
    let foot: Vec<u32> = (0..around).rev().collect();
    let top: Vec<u32> = (0..around).map(|i| at(last, i)).collect();
    m.push_face(&foot, &[], 0, true);
    m.push_face(&top, &[], 0, true);
    m
}

/// The solid and the sphere are those of an engraving from 1514.
fn study(s: &mut Scene) {
    backdrop(s, [0.52, 0.47, 0.41]);
    let stone = stuff(s, "Limestone", [0.66, 0.62, 0.55], 0.75, 0.0);
    let clay = stuff(s, "Terracotta", [0.55, 0.20, 0.11], 0.6, 0.0);
    let brass = stuff(s, "Brass", [0.83, 0.61, 0.28], 0.22, 1.0);
    let slate = stuff(s, "Slate", [0.09, 0.12, 0.15], 0.45, 0.0);
    let shape = monolith(2.4);
    let low = shape.bounds().map_or(0.0, |b| b.0.z);
    let t = Transform {
        rotation: Vec3::Z * 0.5,
        ..Transform::at(Vec3::new(-0.75, 0.5, 0.24 - low))
    };
    let solid = put(s, "Solid", shape, t, stone, 20.0);
    round_edges(s, solid, 0.025);
    let mut slab = cube(1.0);
    slab.transform(glam::Mat4::from_scale(Vec3::new(3.0, 2.6, 0.24)));
    let t = Transform::at(Vec3::new(-0.75, 0.5, 0.12));
    let slab = put(s, "Plinth", slab, t, slate, 20.0);
    round_edges(s, slab, 0.02);
    let t = Transform::at(Vec3::new(1.55, -0.55, 0.62));
    put(s, "Sphere", uv_sphere(0.62, 64, 32), t, clay, 180.0);
    let t = Transform::at(Vec3::new(0.35, -1.5, 0.055));
    put(s, "Ring", torus(0.42, 0.055, 96, 24), t, brass, 180.0);
    let t = Transform::at(Vec3::new(0.35, -1.5, 0.16));
    put(s, "Pearl", ico_sphere(0.16, 4), t, stone, 180.0);
    light(
        s,
        "Window",
        [-4.5, -3.2, 5.0],
        2.6,
        900.0,
        [1.0, 0.93, 0.82],
    );
    light(
        s,
        "Fill light",
        [5.5, -4.0, 3.0],
        3.0,
        120.0,
        [0.75, 0.86, 1.0],
    );
    eye(s, [1.6, -8.4, 3.0], [0.15, 0.0, 0.95], 50.0);
}

/// Half the outline of a turned shape: distance from the axis, and height.
type Outline = [(f32, f32)];

const BOTTLE: [(f32, f32); 9] = [
    (0.30, 0.0),
    (0.36, 0.05),
    (0.52, 0.55),
    (0.50, 1.05),
    (0.26, 1.55),
    (0.17, 1.85),
    (0.25, 2.1),
    (0.21, 2.1),
    (0.13, 1.85),
];
const JAR: [(f32, f32); 8] = [
    (0.30, 0.0),
    (0.40, 0.04),
    (0.66, 0.35),
    (0.64, 0.75),
    (0.34, 1.0),
    (0.30, 1.1),
    (0.25, 1.1),
    (0.28, 0.98),
];
const BOWL: [(f32, f32); 7] = [
    (0.20, 0.0),
    (0.24, 0.05),
    (0.50, 0.22),
    (0.62, 0.48),
    (0.57, 0.48),
    (0.45, 0.24),
    (0.18, 0.1),
];

fn vases(s: &mut Scene) {
    backdrop(s, [0.62, 0.60, 0.55]);
    let glaze = stuff(s, "Celadon glaze", [0.20, 0.32, 0.25], 0.18, 0.0);
    let clay = stuff(s, "Raw clay", [0.60, 0.36, 0.24], 0.85, 0.0);
    let ink = stuff(s, "Ink glaze", [0.05, 0.08, 0.13], 0.12, 0.0);
    let oak = stuff(s, "Oak", [0.42, 0.26, 0.14], 0.55, 0.0);
    let thick = 0.16;
    let list: [(&str, &Outline, [f32; 2], MaterialId); 3] = [
        ("Bottle", &BOTTLE, [-0.95, 0.25], glaze),
        ("Jar", &JAR, [0.35, 0.35], ink),
        ("Bowl", &BOWL, [1.35, -0.45], clay),
    ];
    for (name, outline, [x, y], of) in list {
        let t = Transform::at(Vec3::new(x, y, thick));
        let id = put(s, name, turned(outline, 24), t, of, 180.0);
        let m = Modifier::Subdivision {
            levels: 2,
            simple: false,
        };
        modify(s, id, "Subdivision", m);
    }
    let mut board = cylinder(2.3, thick, 96);
    board.transform(glam::Mat4::from_scale(Vec3::new(1.0, 0.62, 1.0)));
    let t = Transform::at(Vec3::new(0.15, 0.0, thick * 0.5));
    let board = put(s, "Board", board, t, oak, 25.0);
    round_edges(s, board, 0.03);
    light(
        s,
        "Window",
        [-4.0, -2.4, 4.6],
        2.4,
        650.0,
        [1.0, 0.95, 0.87],
    );
    eye(s, [0.8, -8.0, 2.9], [0.1, 0.0, 0.85], 55.0);
}
