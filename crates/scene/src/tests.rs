// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Mat4, Vec3};
use relieve_mesh::modifier::{Entry, Modifier};
use std::collections::HashSet;
use std::sync::Arc;

const HEAD: usize = 32;

fn sample() -> Scene {
    let mut s = Scene::new();
    let img = s.add_image("dot", vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
    let red = s.add_material(Material {
        name: "Red".into(),
        base_color: Vec3::new(0.8, 0.1, 0.1),
        alpha_mode: AlphaMode::Mask(0.4),
        base_texture: Some(Texture {
            image: img,
            rotation: 0.3,
            ..Texture::default()
        }),
        ..Material::default()
    });
    let mut data = MeshData::new(relieve_mesh::monolith(1.0));
    data.slots = vec![Some(red), None];
    data.modifiers = Modifier::KINDS
        .iter()
        .map(|k| Entry {
            name: (*k).into(),
            enabled: *k != "displace",
            modifier: Modifier::starting(k, 1.0).unwrap(),
        })
        .collect();
    let a = s.add(
        "Solid",
        ObjectKind::Mesh(data.clone()),
        Transform::at(Vec3::X),
        None,
    );
    s.add(
        "Solid",
        ObjectKind::Mesh(data),
        Transform::at(Vec3::Y),
        Some(a),
    );
    s.add(
        "Sun",
        ObjectKind::Light(Light {
            kind: LightKind::Spot {
                radius: 0.1,
                angle: 40.0,
                blend: 0.2,
            },
            color: Vec3::ONE,
            power: 100.0,
        }),
        Transform::looking(Vec3::splat(3.0), Vec3::ZERO),
        None,
    );
    s.add(
        "Camera",
        ObjectKind::Camera(Camera::default()),
        Transform::looking(Vec3::new(4.0, -4.0, 3.0), Vec3::ZERO),
        None,
    );
    s
}

#[test]
fn a_file_gives_back_the_same_scene() {
    let s = sample();
    let back = from_bytes(&to_bytes(&s).unwrap()).unwrap();
    assert_eq!(back, s);
    let mesh = |i: usize| back.objects[i].mesh().unwrap().mesh.clone();
    assert!(Arc::ptr_eq(&mesh(0), &mesh(1)), "shared meshes stay shared");
    assert_eq!(back.objects[1].name, "Solid 2");
}

#[test]
fn damaged_files_are_refused_and_never_panic() {
    let good = to_bytes(&sample()).unwrap();
    assert!(matches!(from_bytes(b"hello"), Err(FileError::NotRelieve)));
    for n in (0..good.len()).step_by(37) {
        assert!(from_bytes(&good[..n]).is_err());
    }
    for i in (8..good.len()).step_by(11) {
        let mut bad = good.clone();
        bad[i] ^= 0x41;
        assert!(from_bytes(&bad).is_err(), "byte {i}");
    }
    let json = u32::from_le_bytes(good[12..16].try_into().unwrap()) as usize;
    // With the checksum put right, whatever is read must still hold together.
    for i in (HEAD..good.len()).step_by(5) {
        let mut bad = good.clone();
        bad[i] = bad[i].wrapping_add(1 + (i % 7) as u8);
        let sum = crate::file::checksum(&[&bad[HEAD..HEAD + json], &bad[HEAD + json..]]);
        bad[24..32].copy_from_slice(&sum.to_le_bytes());
        if let Ok(s) = from_bytes(&bad) {
            for o in &s.objects {
                if let Some(m) = o.mesh() {
                    m.mesh.check().unwrap();
                }
            }
        }
    }
}

#[test]
fn saving_replaces_the_file_whole() {
    let dir = std::env::temp_dir().join(format!("relieve-scene-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.relieve");
    save(&Scene::new(), &path).unwrap();
    save(&sample(), &path).unwrap();
    assert_eq!(load(&path).unwrap(), sample());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn removing_and_hanging_keep_things_in_place() {
    let mut s = Scene::new();
    let turned = Transform {
        location: Vec3::new(1.0, 2.0, 3.0),
        rotation: Vec3::new(0.3, -0.4, 1.0),
        scale: Vec3::splat(2.0),
    };
    let a = s.add("a", ObjectKind::Empty, turned, None);
    let b = s.add("b", ObjectKind::Empty, turned, Some(a));
    let c = s.add("c", ObjectKind::Empty, turned, Some(b));
    let place = |s: &Scene, id| s.matrices()[&id];
    let before = place(&s, c);
    assert!(s.set_parent(a, Some(c)).is_err(), "no loops");
    s.remove(&HashSet::from([b]));
    assert_eq!(s.object(c).unwrap().parent, Some(a));
    assert!(place(&s, c).abs_diff_eq(before, 1e-3));
    s.set_parent(c, None).unwrap();
    assert!(place(&s, c).abs_diff_eq(before, 1e-3));
}

#[test]
fn matrices_and_cameras() {
    let t = Transform {
        location: Vec3::new(1.0, 2.0, 3.0),
        rotation: Vec3::new(0.3, -0.7, 2.0),
        scale: Vec3::new(1.0, 2.0, -0.5),
    };
    let (back, exact) = Transform::from_matrix(t.matrix());
    assert!(exact && back.matrix().abs_diff_eq(t.matrix(), 1e-4));
    let skew = Mat4::from_rotation_z(0.5) * Mat4::from_scale(Vec3::new(1.0, 3.0, 1.0));
    assert!(!Transform::from_matrix(skew * Mat4::from_rotation_z(0.5)).1);
    let look = Transform::looking(Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO).matrix();
    assert!(look.transform_vector3(-Vec3::Z).abs_diff_eq(-Vec3::X, 1e-5));
    assert!(look.transform_vector3(Vec3::Y).abs_diff_eq(Vec3::Z, 1e-5));
}

#[test]
fn modifiers_are_worked_out_once() {
    let s = sample();
    let mut ev = Evaluator::default();
    let o = &s.objects[0];
    let first = ev.get(&s, o.id, o.mesh().unwrap()).mesh.clone();
    assert!(first.face_count() > 100);
    assert!(Arc::ptr_eq(
        &first,
        &ev.get(&s, o.id, o.mesh().unwrap()).mesh
    ));
}
