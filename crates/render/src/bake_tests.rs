// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::Vec3;
use relieve_mesh::{cube, grid, uv_sphere, Mesh};
use relieve_scene::nodes::{Kind, Link, NodeId};
use relieve_scene::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn link(m: &mut Material, node: NodeId, out: &str, to: Option<NodeId>, input: &str) {
    let out = out.into();
    m.nodes.link(Link { node, out }, to, input).unwrap();
}

fn node(m: &mut Material, id: &str) -> NodeId {
    m.nodes
        .add(Kind::named(id).unwrap(), Default::default())
        .unwrap()
}

/// A soft pattern in the space of the object that everything of the surface follows.
fn clouds() -> Material {
    let mut m = Material {
        name: "Clouds".into(),
        ..Material::default()
    };
    let n = node(&mut m, "noise");
    let g = m.nodes.node_mut(n).unwrap();
    g.values.insert("scale".into(), Vec3::splat(2.0));
    g.values.insert("detail".into(), Vec3::splat(1.0));
    let ramp = node(&mut m, "ramp");
    link(&mut m, n, "value", Some(ramp), "value");
    link(&mut m, ramp, "color", None, "color");
    link(&mut m, n, "value", None, "roughness");
    link(&mut m, n, "value", None, "height");
    m.nodes.depth = 0.2;
    m
}

fn add(s: &mut Scene, mesh: Mesh, m: MaterialId, at: Vec3) -> ObjectId {
    let mut d = MeshData::new(mesh);
    d.slots = vec![Some(m)];
    s.add("thing", ObjectKind::Mesh(d), Transform::at(at), None)
}

fn shot(s: &Scene) -> Vec<[f32; 4]> {
    let mut s = s.clone();
    s.render.width = 48;
    s.render.height = 48;
    s.render.samples = 24;
    s.render.clean = false;
    let eye = Camera {
        kind: CameraKind::Perspective { focal: 50.0 },
        ..Camera::default()
    };
    let at = Transform::looking(Vec3::new(1.6, -2.6, 1.8), Vec3::ZERO);
    let id = s.add("eye", ObjectKind::Camera(eye), at, None);
    s.camera = Some(id);
    let sun = Light {
        kind: LightKind::Sun { angle: 5.0 },
        power: 3.0,
        color: Vec3::ONE,
    };
    let at = Transform::looking(Vec3::new(3.0, -1.0, 2.0), Vec3::ZERO);
    s.add("sun", ObjectKind::Light(sun), at, None);
    let film = render(&s, &AtomicBool::new(false), |_, _| {}).unwrap();
    film.light().to_vec()
}

/// The mean difference between two pictures, as a share of how bright the first is.
fn apart(a: &Scene, b: &Scene) -> f32 {
    let (a, b) = (shot(a), shot(b));
    let sum = |f: &dyn Fn(usize) -> f32| (0..a.len()).map(f).sum::<f32>();
    let far = sum(&|i| (0..3).map(|k| (a[i][k] - b[i][k]).abs()).sum());
    far / sum(&|i| (0..3).map(|k| a[i][k]).sum())
}

fn baked(s: &Scene, size: u32) -> (Scene, Vec<String>) {
    let all: Vec<ObjectId> = s.objects.iter().map(|o| o.id).collect();
    let r = bake(s, &all, size, &AtomicBool::new(false), |_, _| {}).unwrap();
    assert!(r.0.clone().check().is_ok());
    r
}

fn only(s: &Scene) -> &Material {
    assert_eq!(s.materials.len(), 1);
    &s.materials[0]
}

#[test]
fn pictures_look_like_the_nodes_they_come_from() {
    for (what, mesh) in [("ball", uv_sphere(1.0, 48, 24)), ("box", cube(1.6))] {
        let mut s = Scene::new();
        let m = s.add_material(clouds());
        add(&mut s, mesh, m, Vec3::ZERO);
        let (flat, warnings) = baked(&s, 512);
        assert!(warnings.is_empty());
        let m = only(&flat);
        assert_eq!(m.name, "Clouds");
        assert!(m.nodes.is_plain());
        assert_eq!(m.textures().count(), 3, "{what}");
        assert_eq!(
            (m.roughness, m.metallic, m.base_color),
            (1.0, 1.0, Vec3::ONE)
        );
        let far = apart(&s, &flat);
        assert!(far < 0.03, "{what}: {far}");
        // And it is the pattern that makes the picture, and its relief.
        let mut bare = flat.clone();
        bare.materials[0].normal_texture = None;
        assert!(
            apart(&s, &bare) > 2.0 * far,
            "{what}: the relief is not seen"
        );
    }
}

#[test]
fn a_good_map_and_its_modifiers_stay_and_a_bad_one_is_laid_anew() {
    let mut s = Scene::new();
    let m = s.add_material(clouds());
    let good = add(&mut s, grid(2.0, 2.0, 2, 2), m, Vec3::ZERO);
    let (flat, _) = baked(&s, 64);
    let data = |s: &Scene, id| s.object(id).unwrap().mesh().unwrap().clone();
    assert!(Arc::ptr_eq(&data(&s, good).mesh, &data(&flat, good).mesh));
    // Every face on the same pixels.
    let mut heap = grid(2.0, 2.0, 2, 2);
    let one = heap.uvs()[..4].to_vec();
    heap.set_uvs(one.repeat(4)).unwrap();
    let bad = add(&mut s, heap, m, Vec3::ZERO);
    let (flat, _) = baked(&s, 64);
    assert!(Arc::ptr_eq(&data(&s, good).mesh, &data(&flat, good).mesh));
    assert!(!Arc::ptr_eq(&data(&s, bad).mesh, &data(&flat, bad).mesh));
    assert_eq!(flat.materials.len(), 2);
}

#[test]
fn a_new_map_takes_the_pictures_there_were_along() {
    let mut s = Scene::new();
    // Red on the left and blue on the right, over each face.
    let rgba = (0..64 * 64).flat_map(|i| {
        if i % 64 < 32 {
            [220, 20, 20, 255]
        } else {
            [20, 20, 220, 255]
        }
    });
    let picture = s.add_image("half.png", encode_rgba(64, 64, rgba.collect()).unwrap());
    let mut m = clouds();
    m.nodes.surface.remove("color");
    m.base_color = Vec3::ONE;
    m.base_texture = Some(Texture {
        image: picture,
        ..Texture::default()
    });
    let m = s.add_material(m);
    let mut mesh = cube(1.6);
    let face = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(glam::Vec2::from);
    mesh.set_uvs(face.repeat(6)).unwrap();
    add(&mut s, mesh, m, Vec3::ZERO);
    let (flat, _) = baked(&s, 512);
    assert_ne!(only(&flat).base_texture.unwrap().image, picture);
    let far = apart(&s, &flat);
    assert!(far < 0.04, "{far}");
}

#[test]
fn what_is_the_same_all_over_needs_no_picture() {
    let mut s = Scene::new();
    let mut m = Material::default();
    let c = node(&mut m, "color");
    let blue = Vec3::new(0.1, 0.2, 0.8);
    m.nodes
        .node_mut(c)
        .unwrap()
        .values
        .insert("color".into(), blue);
    link(&mut m, c, "color", None, "color");
    let v = node(&mut m, "value");
    link(&mut m, v, "value", None, "emission");
    link(&mut m, v, "value", None, "coat");
    let m = s.add_material(m);
    let a = add(&mut s, grid(1.0, 1.0, 1, 1), m, Vec3::ZERO);
    let mut twin = s.object(a).unwrap().clone();
    twin.transform = Transform::at(Vec3::X * 3.0);
    s.add("twin", twin.kind, twin.transform, None);
    let (flat, _) = baked(&s, 32);
    // The two share their material still.
    let m = only(&flat);
    assert!(flat.images.is_empty());
    assert!(m.base_color.abs_diff_eq(blue, 1e-3), "{}", m.base_color);
    assert!((m.coat - 0.5).abs() < 1e-3 && (m.emission.x - 0.5).abs() < 1e-3);
}

#[test]
fn what_no_picture_can_hold_is_said() {
    let mut s = Scene::new();
    let mut m = clouds();
    let rim = node(&mut m, "facing");
    link(&mut m, rim, "value", None, "sheen");
    let n = node(&mut m, "noise");
    link(&mut m, n, "value", None, "coat");
    let m = s.add_material(m);
    add(&mut s, uv_sphere(1.0, 16, 8), m, Vec3::ZERO);
    let (_, warnings) = baked(&s, 64);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    let all = [s.objects[0].id];
    assert!(bake(&s, &all, 64, &AtomicBool::new(true), |_, _| {}).is_err());
}

#[test]
fn odd_meshes_and_maps_do_no_harm() {
    let mut s = Scene::new();
    let m = s.add_material(clouds());
    add(&mut s, Mesh::new(), m, Vec3::ZERO);
    for uv in [f32::MAX, -1e9, 1e-30, 900.0] {
        let mut g = grid(1.0, 1.0, 1, 1);
        g.set_uvs(vec![glam::Vec2::splat(uv); 4]).ok();
        add(&mut s, g, m, Vec3::ZERO);
    }
    let thin = add(&mut s, grid(1e-7, 1e7, 1, 1), m, Vec3::ZERO);
    s.object_mut(thin).unwrap().transform.scale = Vec3::new(1.0, 0.0, 1.0);
    baked(&s, 0);
}
