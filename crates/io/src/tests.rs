// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Vec2, Vec3};
use relieve_mesh::{cube, cylinder, monolith};
use relieve_scene::*;
use std::collections::HashMap;

fn picture(shade: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(2, 2, image::Rgb([shade, 10, 20]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn sample() -> Scene {
    let mut s = Scene::new();
    let img = s.add_image("wood", picture(200));
    let tex = Texture {
        image: img,
        offset: Vec2::new(0.25, 0.5),
        scale: Vec2::new(2.0, 3.0),
        rotation: 0.4,
        wrap: [Wrap::Clamp, Wrap::Mirror],
        nearest: true,
    };
    let wood = s.add_material(Material {
        name: "Wood".into(),
        base_color: Vec3::new(0.8, 0.4, 0.2),
        roughness: 0.7,
        coat: 0.8,
        coat_roughness: 0.15,
        sheen: Vec3::new(0.1, 0.2, 0.3),
        sheen_roughness: 0.6,
        base_texture: Some(tex),
        ..Material::default()
    });
    let lamp = s.add_material(Material {
        name: "Lamp".into(),
        emission: Vec3::new(4.0, 2.0, 1.0),
        emission_strength: 3.0,
        transmission: 0.5,
        ior: 1.33,
        depth: 0.2,
        depth_color: Vec3::new(0.9, 0.5, 0.1),
        alpha: 0.5,
        alpha_mode: AlphaMode::Mask(0.3),
        ..Material::default()
    });
    let mut m = cube(1.0);
    m.set_material(1, |f| f < 2);
    let mut data = MeshData::new(m);
    data.slots = vec![Some(wood), Some(lamp)];
    let turned = Transform {
        location: Vec3::new(1.0, 2.0, 3.0),
        rotation: Vec3::new(0.4, 0.2, -0.9),
        scale: Vec3::new(1.0, 2.0, 0.5),
    };
    let base = s.add("Table", ObjectKind::Mesh(data.clone()), turned, None);
    let mut round = MeshData::new(cylinder(0.5, 1.0, 12));
    round.slots = vec![Some(wood)];
    s.add(
        "Leg",
        ObjectKind::Mesh(round),
        Transform::at(Vec3::Y),
        Some(base),
    );
    s.add(
        "Copy",
        ObjectKind::Mesh(data),
        Transform::at(Vec3::X * 4.0),
        None,
    );
    let cam = s.add(
        "Eye",
        ObjectKind::Camera(Camera::default()),
        Transform::looking(Vec3::new(5.0, -5.0, 4.0), Vec3::ZERO),
        None,
    );
    for (name, kind, power) in [
        ("Sun", LightKind::Sun { angle: 0.53 }, 3.0),
        ("Bulb", LightKind::Point { radius: 0.02 }, 60.0),
        (
            "Spot",
            LightKind::Spot {
                radius: 0.02,
                angle: 50.0,
                blend: 0.25,
            },
            40.0,
        ),
    ] {
        s.add(
            name,
            ObjectKind::Light(Light {
                kind,
                color: Vec3::new(1.0, 0.9, 0.8),
                power,
            }),
            Transform::at(Vec3::Z * 2.0),
            Some(cam),
        );
    }
    s
}

fn again(s: &Scene, format: Format, o: &ExportOptions) -> Import {
    let name = format!("a.{}", format.extension());
    let files: HashMap<String, Vec<u8>> = export_bytes(s, format, &name, o)
        .unwrap()
        .into_iter()
        .collect();
    import_bytes(
        &files[&name],
        format,
        "a",
        &ImportOptions::default(),
        &|n| files.get(n).cloned().ok_or_else(|| format!("no {n}")),
    )
    .unwrap()
}

/// The faces of every mesh in the world, as points and coordinates, in an order of their own.
fn triangles(s: &Scene) -> Vec<Vec<i64>> {
    let places = s.matrices();
    let mut out = Vec::new();
    for o in &s.objects {
        let Some(d) = o.mesh() else { continue };
        let m = &d.mesh;
        for f in 0..m.face_count() {
            let r = m.range(f);
            m.triangles_of(f, |t| {
                let mut c: Vec<Vec<i64>> = t
                    .iter()
                    .map(|i| {
                        let p = places[&o.id]
                            .transform_point3(m.positions()[m.corners()[r.start + i] as usize]);
                        let u = m.uvs().get(r.start + i).copied().unwrap_or_default();
                        [p.x, p.y, p.z, u.x, u.y]
                            .iter()
                            .map(|v| (v * 1000.0).round() as i64)
                            .collect()
                    })
                    .collect();
                let least = (0..3).min_by_key(|i| c[*i].clone()).unwrap();
                c.rotate_left(least);
                out.push(c.concat());
            });
        }
    }
    out.sort();
    out
}

fn same(a: &Scene, b: &Scene, what: &str) {
    let (x, y) = (triangles(a), triangles(b));
    assert_eq!(x.len(), y.len(), "{what}");
    for (x, y) in x.iter().zip(&y) {
        let far = x.iter().zip(y).map(|(a, b)| (a - b).abs()).max().unwrap();
        assert!(far <= 3, "{what}: {x:?} {y:?}");
    }
}

#[test]
fn gltf_gives_back_the_scene() {
    let s = sample();
    for format in [Format::Glb, Format::Gltf] {
        let i = again(&s, format, &ExportOptions::default());
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
        same(&s, &i.scene, "glTF");
        assert_eq!(i.scene.objects.len(), s.objects.len());
        let (from, to) = (s.matrices(), i.scene.matrices());
        for o in &s.objects {
            let p = i.scene.objects.iter().find(|p| p.name == o.name).unwrap();
            let far = |a: glam::Mat4, b: glam::Mat4| {
                a.to_cols_array()
                    .iter()
                    .zip(b.to_cols_array())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max)
            };
            let d = far(from[&o.id], to[&p.id]);
            assert!(d < 1e-3, "{} moved {d}", o.name);
            match (&o.kind, &p.kind) {
                (ObjectKind::Light(a), ObjectKind::Light(b)) => {
                    assert!((a.power - b.power).abs() < 1e-3 * a.power, "{a:?} {b:?}");
                    if let (LightKind::Spot { angle, .. }, LightKind::Spot { angle: b, .. }) =
                        (a.kind, b.kind)
                    {
                        assert!((angle - b).abs() < 1e-2);
                    }
                }
                (ObjectKind::Camera(a), ObjectKind::Camera(b)) => {
                    let (
                        CameraKind::Perspective { focal: a },
                        CameraKind::Perspective { focal: b },
                    ) = (a.kind, b.kind)
                    else {
                        panic!("the camera changed its kind")
                    };
                    assert!((a - b).abs() < 1e-3);
                }
                (ObjectKind::Mesh(_), ObjectKind::Mesh(_)) => {}
                other => panic!("{other:?}"),
            }
        }
        for m in &s.materials {
            let n = i.scene.materials.iter().find(|n| n.name == m.name).unwrap();
            assert!((n.base_color - m.base_color).length() < 1e-5);
            assert!(
                (n.emission * n.emission_strength - m.emission * m.emission_strength).length()
                    < 1e-3
            );
            assert_eq!(
                (
                    n.roughness,
                    n.metallic,
                    n.transmission,
                    n.ior,
                    n.alpha,
                    n.alpha_mode
                ),
                (
                    m.roughness,
                    m.metallic,
                    m.transmission,
                    m.ior,
                    m.alpha,
                    m.alpha_mode
                )
            );
            let more = |m: &Material| (m.thin, m.depth, m.depth_color, m.coat, m.sheen);
            assert_eq!(more(n), more(m));
            if m.coat > 0.0 {
                assert_eq!(n.coat_roughness, m.coat_roughness);
            }
            if m.sheen != Vec3::ZERO {
                assert_eq!(n.sheen_roughness, m.sheen_roughness);
            }
            if let (Some(a), Some(b)) = (m.base_texture, n.base_texture) {
                for uv in [Vec2::ZERO, Vec2::new(0.3, 0.8)] {
                    assert!((a.place(uv) - b.place(uv)).length() < 1e-5);
                }
                assert_eq!((a.wrap, a.nearest), (b.wrap, b.nearest));
                let (x, y) = (s.image(a.image).unwrap(), i.scene.image(b.image).unwrap());
                assert_eq!(x.bytes, y.bytes);
            }
        }
    }
}

#[test]
fn the_plain_formats_give_back_the_shapes() {
    let mut s = Scene::new();
    let turned = Transform {
        rotation: Vec3::new(0.3, 0.1, 2.0),
        scale: Vec3::new(1.0, -2.0, 1.0),
        ..Transform::at(Vec3::new(3.0, 1.0, 0.5))
    };
    s.add(
        "a",
        ObjectKind::Mesh(MeshData::new(monolith(1.0))),
        turned,
        None,
    );
    s.add(
        "b",
        ObjectKind::Mesh(MeshData::new(cylinder(1.0, 2.0, 9))),
        Transform::default(),
        None,
    );
    for text in [false, true] {
        let o = ExportOptions {
            text,
            ..ExportOptions::default()
        };
        let i = again(&s, Format::Obj, &o);
        assert_eq!(i.scene.objects.len(), 2);
        let faces = |s: &Scene| -> usize {
            s.objects
                .iter()
                .filter_map(|o| o.mesh())
                .map(|m| m.mesh.face_count())
                .sum()
        };
        assert_eq!(faces(&i.scene), faces(&s), "polygons stay whole");
        // A mirrored object is written with its faces the right way round.
        let volume = |s: &Scene| -> f64 {
            s.objects
                .iter()
                .filter_map(|o| {
                    Some(o.mesh()?.mesh.volume() * f64::from(o.transform.scale.y.abs()))
                })
                .sum()
        };
        for f in [Format::Obj, Format::Stl, Format::Ply] {
            let i = again(&s, f, &o);
            assert!((volume(&i.scene) - volume(&s)).abs() < 1e-3, "{f:?}");
        }
        assert_eq!(faces(&again(&s, Format::Ply, &o).scene), faces(&s));
    }
}

#[test]
fn numbers_in_a_file_can_be_millimetres() {
    let mut s = Scene::new();
    let mesh = ObjectKind::Mesh(MeshData::new(cylinder(1.0, 2.0, 9)));
    s.add("a", mesh, Transform::at(Vec3::X), None);
    for format in [Format::Obj, Format::Stl, Format::Ply] {
        let o = ExportOptions {
            scale: 0.001,
            ..ExportOptions::default()
        };
        let bytes = export_bytes(&s, format, "a", &o).unwrap().remove(0).1;
        let read = |scale| {
            let o = ImportOptions { y_up: None, scale };
            let i = import_bytes(&bytes, format, "a", &o, &|_| Err(String::new())).unwrap();
            i.scene.objects[0].mesh().unwrap().mesh.bounds().unwrap()
        };
        let (lo, hi) = read(1.0);
        assert!((hi.z - lo.z - 2000.0).abs() < 0.01, "{format:?} {lo} {hi}");
        let (lo, hi) = read(0.001);
        assert!((hi.z - lo.z - 2.0).abs() < 1e-4, "{format:?} {lo} {hi}");
        assert!((hi.x - 2.0).abs() < 1e-4, "{format:?} {lo} {hi}");
    }
}

#[test]
fn obj_materials_come_back() {
    let i = again(&sample(), Format::Obj, &ExportOptions::default());
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    let m = |n: &str| i.scene.materials.iter().find(|m| m.name == n).unwrap();
    assert!((m("Wood").base_color - Vec3::new(0.8, 0.4, 0.2)).length() < 1e-5);
    assert!((m("Wood").roughness - 0.7).abs() < 1e-5);
    assert!(m("Wood").base_texture.is_some());
    assert!((m("Lamp").emission.x - 12.0).abs() < 1e-4);
}

#[test]
fn an_obj_gets_the_mean_of_a_picture_it_has_no_place_for() {
    let mut s = sample();
    let mut png = std::io::Cursor::new(Vec::new());
    // Half of it rough, all of it a fifth metal.
    image::RgbaImage::from_fn(8, 8, |x, _| {
        image::Rgba([0, if x < 4 { 255 } else { 0 }, 51, 255])
    })
    .write_to(&mut png, image::ImageFormat::Png)
    .unwrap();
    let image = s.add_image("half.png", png.into_inner());
    let m = s.materials.iter_mut().find(|m| m.name == "Wood").unwrap();
    (m.roughness, m.metallic) = (1.0, 1.0);
    m.rough_metal_texture = Some(Texture {
        image,
        ..Texture::default()
    });
    let i = again(&s, Format::Obj, &ExportOptions::default());
    let m = i.scene.materials.iter().find(|m| m.name == "Wood").unwrap();
    assert!((m.roughness - 0.5).abs() < 1e-3 && (m.metallic - 0.2).abs() < 1e-3);
}

#[test]
fn obj_oddities() {
    let text = b"# odd\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0 1 0 0\nvt 0 0\nvt 1 0\nvt 1 1\n\
        f -4/1 -3/2 \\\n -2/3\ng second\nusemtl nowhere\nf 1 3 4\nf 1 1 2\nl 1 2\n";
    let i = import_bytes(text, Format::Obj, "odd", &ImportOptions::default(), &|n| {
        Err(n.to_owned())
    })
    .unwrap();
    assert_eq!(i.scene.objects[0].mesh().unwrap().mesh.face_count(), 2);
    assert_eq!(i.warnings.len(), 3, "{:?}", i.warnings);
    let wrong = b"v 0 0 0\nf 1 2 3\n";
    assert!(
        import_bytes(wrong, Format::Obj, "w", &ImportOptions::default(), &|_| {
            Err(String::new())
        })
        .is_err()
    );
}

#[test]
fn broken_files_never_panic() {
    let s = sample();
    for format in Format::ALL {
        for text in [false, true] {
            let o = ExportOptions {
                text,
                ..ExportOptions::default()
            };
            let files = export_bytes(&s, format, "x", &o).unwrap();
            let good = &files[0].1;
            let mut seed = 77u64;
            for round in 0..1500 {
                let mut bad = good.clone();
                for _ in 0..1 + round % 4 {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    // Half of the damage goes to the beginning, where the counts are.
                    let span = if seed & 1 == 0 { bad.len() } else { 400 };
                    let at = (seed >> 20) as usize % span.min(bad.len());
                    match (seed >> 8) % 4 {
                        0 => bad[at] = (seed >> 40) as u8,
                        1 => bad[at] = b'9',
                        2 => {
                            bad.remove(at);
                        }
                        _ => bad.truncate(at.max(8)),
                    }
                }
                let r = import_bytes(&bad, format, "x", &ImportOptions::default(), &|n| {
                    files
                        .iter()
                        .find(|f| f.0 == n)
                        .map(|f| f.1.clone())
                        .ok_or_else(String::new)
                });
                if let Ok(i) = r {
                    for m in i.scene.objects.iter().filter_map(|o| o.mesh()) {
                        m.mesh.check().unwrap();
                    }
                }
            }
        }
    }
}

#[test]
fn files_outside_the_folder_are_not_read() {
    let dir = std::env::temp_dir().join(format!("relieve-io-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("in")).unwrap();
    std::fs::write(dir.join("secret.mtl"), "newmtl secret\n").unwrap();
    std::fs::write(
        dir.join("in/a.obj"),
        "mtllib ../secret.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl secret\nf 1 2 3\n",
    )
    .unwrap();
    let i = import(&dir.join("in/a.obj"), &ImportOptions::default()).unwrap();
    assert!(i.warnings[0].contains("outside"), "{:?}", i.warnings);
    let s = sample();
    let done = export(&s, &dir.join("in/b.gltf"), &ExportOptions::default()).unwrap();
    assert_eq!(done.len(), 3);
    let i = import(&done[0], &ImportOptions::default()).unwrap();
    same(&s, &i.scene, "on disk");
    std::fs::remove_dir_all(&dir).unwrap();
}
