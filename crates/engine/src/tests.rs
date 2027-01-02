// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::*;
use glam::{Vec2, Vec3};
use relieve_scene::{AlphaMode, Around, ObjectId, Scene, WorldKind};
use serde_json::{json, Value};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p)
        .unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn fail(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.scene().clone();
    let e = s.execute(id, &p).expect_err(id).0;
    assert!(*s.scene() == before, "{id} changed the scene and failed");
    e
}

fn new() -> Session {
    Session::new(Scene::new())
}

fn at(s: &Session, id: ObjectId) -> Vec3 {
    s.scene().matrices()[&id].w_axis.truncate()
}

fn near(a: Vec3, b: Vec3) {
    assert!((a - b).length() < 1e-4, "{a} is not {b}");
}

fn id(v: &Value) -> ObjectId {
    v["object"].as_u64().unwrap() as u32
}

#[test]
fn ids_and_shortcuts_are_their_own() {
    let mut ids = std::collections::HashSet::new();
    let mut keys = std::collections::HashSet::new();
    for c in commands() {
        assert!(ids.insert(c.id), "{} is there twice", c.id);
        // The same keys may do one thing to objects and another inside a mesh.
        let inside = matches!(c.needs, Needs::Parts | Needs::EditMode);
        if !c.shortcut.is_empty() {
            assert!(keys.insert((c.shortcut, inside)), "{} twice", c.shortcut);
        }
        assert!(
            c.params.is_empty() || c.param_names().count() > 0,
            "{}",
            c.id
        );
    }
}

#[test]
fn a_box_is_modelled_step_by_step() {
    let mut s = new();
    run(&mut s, "object.add", json!({"kind": "cube", "size": 2}));
    run(&mut s, "mode.toggle", json!({}));
    let top = {
        let m = &s.editing().unwrap().1.mesh;
        (0..6).find(|f| m.face_normal(*f).z > 0.9).unwrap()
    };
    run(&mut s, "select.parts", json!({"faces": [top]}));
    run(&mut s, "mesh.inset", json!({"amount": 0.5}));
    run(&mut s, "mesh.extrude", json!({"distance": 1}));
    let volume = |s: &Session| s.editing().unwrap().1.mesh.volume();
    assert!((volume(&s) - 9.0).abs() < 1e-4, "{}", volume(&s));
    // The last step again with another number, and only that step.
    s.adjust(&json!({"distance": 3})).unwrap();
    assert!((volume(&s) - 11.0).abs() < 1e-4);
    run(&mut s, "edit.undo", json!({}));
    assert!((volume(&s) - 8.0).abs() < 1e-4);
    run(&mut s, "edit.redo", json!({}));
    assert!((volume(&s) - 11.0).abs() < 1e-4);
    assert!(s.adjust(&json!({})).is_err());
    run(&mut s, "select.all", json!({}));
    run(&mut s, "transform.scale", json!({"by": 0.5}));
    assert!((volume(&s) - 11.0 / 8.0).abs() < 1e-4);
}

#[test]
fn a_gesture_is_one_step_and_can_be_given_up() {
    let mut s = new();
    let o = id(&run(&mut s, "object.add", json!({})));
    let clean = s.revision();
    for i in 0..10 {
        s.preview("transform.move", &json!({"by": [i, 0, 0]}))
            .unwrap();
        near(at(&s, o), Vec3::X * i as f32);
    }
    s.cancel();
    near(at(&s, o), Vec3::ZERO);
    assert_eq!(s.revision(), clean);
    s.preview("transform.move", &json!({"by": [5, 0, 0]}))
        .unwrap();
    s.commit("transform.move", &json!({"by": [2, 0, 0]}))
        .unwrap();
    near(at(&s, o), Vec3::X * 2.0);
    run(&mut s, "edit.undo", json!({}));
    near(at(&s, o), Vec3::ZERO);
}

#[test]
fn children_follow_and_are_not_moved_twice() {
    let mut s = new();
    let a = id(&run(
        &mut s,
        "object.add",
        json!({"name": "a", "location": [1, 0, 0]}),
    ));
    let b = id(&run(
        &mut s,
        "object.add",
        json!({"name": "b", "location": [3, 0, 0]}),
    ));
    run(&mut s, "select.objects", json!({"objects": ["b", "a"]}));
    run(&mut s, "object.parent", json!({}));
    near(at(&s, b), Vec3::X * 3.0);
    run(&mut s, "transform.move", json!({"by": [0, 1, 0]}));
    near(at(&s, a), Vec3::new(1.0, 1.0, 0.0));
    near(at(&s, b), Vec3::new(3.0, 1.0, 0.0));
    let turn = json!({"angle": 90, "pivot": [1, 1, 0]});
    run(&mut s, "transform.rotate", turn);
    near(at(&s, b), Vec3::new(1.0, 3.0, 0.0));
    let copy = run(&mut s, "object.duplicate", json!({"by": [0, 0, 2]}));
    let copies: Vec<u32> = serde_json::from_value(copy["objects"].clone()).unwrap();
    near(at(&s, copies[0]), Vec3::new(1.0, 3.0, 2.0));
    assert_eq!(s.scene().object(copies[0]).unwrap().parent, Some(copies[1]));
    let e = fail(&mut s, "object.parent", json!({"to": copies[0]}));
    assert!(e.contains("hang"), "{e}");
}

#[test]
fn applying_a_transform_changes_nothing_that_is_seen() {
    let mut s = new();
    let a = id(&run(&mut s, "object.add", json!({"kind": "monolith"})));
    let set = json!({"location": [1, 2, 3], "rotation": [30, 40, 50], "scale": [1, -2, 0.5]});
    run(&mut s, "transform.set", set);
    let b = id(&run(&mut s, "object.add", json!({"location": [5, 5, 5]})));
    run(&mut s, "object.parent", json!({"to": a}));
    run(&mut s, "select.objects", json!({"objects": [a]}));
    let corner = |s: &Session| {
        let m = &s.scene().object(a).unwrap().mesh().unwrap().mesh;
        s.scene().matrices()[&a].transform_point3(m.positions()[3])
    };
    let (was, child) = (corner(&s), at(&s, b));
    run(&mut s, "transform.origin", json!({}));
    near(corner(&s), was);
    run(&mut s, "transform.apply", json!({}));
    near(corner(&s), was);
    near(at(&s, b), child);
    let m = &s.scene().object(a).unwrap().mesh().unwrap().mesh;
    assert!(m.volume() > 0.0, "a mirrored mesh keeps its outside out");
}

#[test]
fn proportional_editing_fades_with_distance() {
    let mut s = new();
    run(&mut s, "object.add", json!({"kind": "grid", "size": 10}));
    run(&mut s, "mode.toggle", json!({}));
    let mid = {
        let m = &s.editing().unwrap().1.mesh;
        m.positions()
            .iter()
            .position(|p| p.length() < 1e-4)
            .unwrap()
    };
    run(&mut s, "select.parts", json!({"vertices": [mid]}));
    run(
        &mut s,
        "transform.move",
        json!({"by": [0, 0, 1], "proportional": 3}),
    );
    let m = &s.editing().unwrap().1.mesh;
    let high = |x: f32| {
        m.positions()
            .iter()
            .find(|p| (p.x - x).abs() < 1e-3 && p.y.abs() < 1e-3)
            .unwrap()
            .z
    };
    assert!((high(0.0) - 1.0).abs() < 1e-5);
    assert!(high(1.0) > high(2.0) && high(2.0) > 0.0);
    assert_eq!(high(3.0), 0.0);
}

#[test]
fn materials_go_where_they_should() {
    let mut s = new();
    run(&mut s, "object.add", json!({}));
    let red = json!({"name": "Red", "baseColor": [1, 0, 0], "roughness": 0.2});
    run(&mut s, "material.add", red);
    assert_eq!(s.material().unwrap().name, "Red");
    run(&mut s, "mode.toggle", json!({}));
    run(&mut s, "select.parts", json!({"faces": [2]}));
    run(&mut s, "material.add", json!({"name": "Blue"}));
    assert_eq!(s.material().unwrap().name, "Blue");
    run(&mut s, "mode.toggle", json!({}));
    assert_eq!(s.material().unwrap().name, "Red");
    let e = fail(&mut s, "material.set", json!({"colour": 1}));
    assert!(e.contains("baseColor"), "{e}");
    run(&mut s, "material.remove", json!({"material": "Red"}));
    assert!(s.material().is_none());
}

#[test]
fn joining_keeps_shapes_and_materials() {
    let mut s = new();
    run(&mut s, "object.add", json!({"location": [5, 0, 0]}));
    run(&mut s, "material.add", json!({"name": "a"}));
    run(
        &mut s,
        "modifier.add",
        json!({"type": "subdivision", "levels": 1, "simple": true}),
    );
    run(&mut s, "object.add", json!({}));
    run(&mut s, "material.add", json!({"name": "b"}));
    run(
        &mut s,
        "select.objects",
        json!({"objects": ["Cube", "Cube 2"]}),
    );
    run(&mut s, "object.join", json!({}));
    let d = s.active().unwrap().mesh().unwrap();
    assert_eq!((s.scene().objects.len(), d.mesh.face_count()), (1, 6 + 24));
    assert!((d.mesh.volume() - 16.0).abs() < 1e-3);
    assert_eq!(d.slots.len(), 2);
    assert!((d.mesh.bounds().unwrap().1.x - 6.0).abs() < 1e-4);
}

#[test]
fn solids_combine_and_keep_their_materials() {
    let start = || {
        let mut s = new();
        run(&mut s, "object.add", json!({"location": [1, 1, 1]}));
        run(&mut s, "material.add", json!({"name": "tool"}));
        run(&mut s, "object.add", json!({"location": [0, 0, 0]}));
        run(&mut s, "material.add", json!({"name": "body"}));
        run(
            &mut s,
            "select.objects",
            json!({"objects": ["Cube", "Cube 2"]}),
        );
        s
    };
    for (operation, volume, faces) in [
        ("union", 15.0, 12),
        ("difference", 7.0, 9),
        ("intersection", 1.0, 6),
    ] {
        let mut s = start();
        run(&mut s, "object.boolean", json!({"operation": operation}));
        let d = s.active().unwrap().mesh().unwrap();
        assert!((d.mesh.volume() - volume).abs() < 1e-5, "{operation}");
        assert_eq!((d.mesh.face_count(), d.slots.len()), (faces, 2));
        assert_eq!(s.scene().objects.len(), 1);
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(s.scene().objects.len(), 2);
    }
    let mut s = start();
    run(&mut s, "object.boolean", json!({"keep": true}));
    assert_eq!(s.scene().objects.len(), 2);
}

#[test]
fn with_everything_selected_a_mesh_leads() {
    let mut s = new();
    run(&mut s, "object.add", json!({}));
    run(&mut s, "empty.add", json!({}));
    assert!(s.active().unwrap().mesh().is_none());
    run(&mut s, "select.all", json!({}));
    assert!(s.active().unwrap().mesh().is_some());
    run(&mut s, "uv.unwrap", json!({}));
}

#[test]
fn seams_decide_where_the_map_comes_apart() {
    let mut s = new();
    run(
        &mut s,
        "file.new",
        json!({"start": "empty", "discard": true}),
    );
    run(&mut s, "object.add", json!({"kind": "cylinder"}));
    run(&mut s, "mode.toggle", json!({}));
    run(&mut s, "select.sharp", json!({"angle": 60}));
    assert_eq!(run(&mut s, "uv.markSeam", json!({}))["seams"], 64);
    let flat = run(&mut s, "uv.unwrap", json!({}));
    assert_eq!((&flat["charts"], &flat["cuts"]), (&json!(3), &json!(1)));
    assert!(flat["stretch"].as_f64().unwrap() < 1e-4);
    // The cut it had to add can be kept.
    let all = run(&mut s, "uv.markSeam", json!({"from": "map"}));
    assert_eq!(all["seams"], 65);
    run(&mut s, "select.seams", json!({}));
    assert_eq!(s.parts().edges.len(), 65);
    let copy = relieve_scene::from_bytes(&relieve_scene::to_bytes(s.scene()).unwrap());
    let kept = copy.unwrap().objects[0].mesh().unwrap().mesh.clone();
    assert_eq!(kept.seams().len(), 65);
    assert_eq!(
        run(&mut s, "uv.markSeam", json!({"clear": true}))["seams"],
        0
    );
}

#[test]
fn a_pinned_point_holds_while_the_rest_of_the_map_follows() {
    let mut s = new();
    run(
        &mut s,
        "file.new",
        json!({"start": "empty", "discard": true}),
    );
    run(&mut s, "object.add", json!({"kind": "grid"}));
    run(&mut s, "mode.toggle", json!({}));
    run(
        &mut s,
        "uv.unwrap",
        json!({"method": "planar", "margin": 0}),
    );
    let map = |s: &Session| s.active().unwrap().mesh().unwrap().mesh.uvs().to_vec();
    let mesh = s.active().unwrap().mesh().unwrap().mesh.clone();
    let end = mesh.vertex_count() as u32 - 1;
    let of = |v: u32| mesh.corners().iter().position(|c| *c == v).unwrap();
    let before = map(&s);
    run(&mut s, "select.vertexMode", json!({}));
    run(&mut s, "select.parts", json!({"vertices": [0]}));
    assert_eq!(run(&mut s, "uv.pin", json!({}))["pins"], 1);
    let copy = relieve_scene::from_bytes(&relieve_scene::to_bytes(s.scene()).unwrap());
    let kept = copy.unwrap().objects[0].mesh().unwrap().mesh.clone();
    assert_eq!(kept.pins().len(), 1);

    run(&mut s, "select.parts", json!({"vertices": [end]}));
    run(
        &mut s,
        "uv.move",
        json!({"by": [0.2, -0.2], "follow": true}),
    );
    let after = map(&s);
    assert!(after[of(0)].distance(before[of(0)]) < 1e-6);
    let want = before[of(end)] + glam::Vec2::new(0.2, -0.2);
    assert!(after[of(end)].distance(want) < 1e-6);
    let gone = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert!(gone > before.len() * 9 / 10, "{gone}");

    // With nothing holding it but the pin, it becomes itself again.
    run(&mut s, "select.all", json!({}));
    run(&mut s, "uv.relax", json!({"rounds": 1000}));
    let last = map(&s);
    let apart = |m: &[glam::Vec2], a: u32, b: u32| m[of(a)].distance(m[of(b)]);
    let now = apart(&last, 0, end) / apart(&before, 0, end);
    assert!((now - 1.0).abs() < 0.02, "{now}");
    run(&mut s, "select.pins", json!({}));
    assert_eq!(s.parts().verts.len(), 1);
    assert_eq!(run(&mut s, "uv.pin", json!({"clear": true}))["pins"], 0);
}

#[test]
fn a_boolean_modifier_follows_the_other_object() {
    let mut s = new();
    let tool = run(&mut s, "object.add", json!({"location": [1, 1, 1]}));
    let body = run(&mut s, "object.add", json!({}));
    let (tool, body) = (tool["object"].clone(), body["object"].clone());
    run(&mut s, "select.objects", json!({"objects": [tool, body]}));
    run(
        &mut s,
        "modifier.add",
        json!({"type": "boolean", "hide": true}),
    );
    let id = body.as_u64().unwrap() as u32;
    let mut ev = relieve_scene::Evaluator::default();
    let mut volume = |s: &Session| {
        let d = s.scene().object(id).unwrap().mesh().unwrap();
        let e = ev.get(s.scene(), id, d);
        assert!(e.failed.is_empty(), "{:?}", e.failed);
        e.mesh.volume()
    };
    assert!((volume(&s) - 7.0).abs() < 1e-5);
    run(&mut s, "select.objects", json!({"objects": [tool]}));
    assert!(!s.active().unwrap().visible);
    assert!(s.scene().object(id).unwrap().mesh().unwrap().smooth_angle < 90.0);
    run(&mut s, "transform.move", json!({"by": [-1, 0, 0]}));
    assert!((volume(&s) - 6.0).abs() < 1e-5);
    // Neither may need the other in turn, nor itself.
    for with in [&body, &tool] {
        let p = json!({"type": "boolean", "with": with});
        assert!(s.execute("modifier.add", &p).is_err());
    }
    run(&mut s, "select.objects", json!({"objects": [body]}));
    run(&mut s, "modifier.apply", json!({}));
    let d = s.active().unwrap().mesh().unwrap();
    assert!((d.mesh.volume() - 6.0).abs() < 1e-5 && d.modifiers.is_empty());
}

#[test]
fn unsaved_work_is_not_lost_in_silence() {
    let dir = std::env::temp_dir().join(format!("relieve-engine-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |n: &str| dir.join(n).to_string_lossy().into_owned();
    let mut s = new();
    assert!(!s.is_unsaved());
    run(&mut s, "object.add", json!({"kind": "torus"}));
    assert!(s.is_unsaved());
    let e = fail(&mut s, "file.new", json!({}));
    assert!(e.contains("unsaved"), "{e}");
    run(&mut s, "file.save", json!({"path": path("a")}));
    assert!(!s.is_unsaved());
    run(&mut s, "edit.undo", json!({}));
    assert!(s.is_unsaved());
    run(&mut s, "edit.redo", json!({}));
    assert!(!s.is_unsaved());
    let kept = s.scene().clone();
    run(&mut s, "file.export", json!({"path": path("a.glb")}));
    run(&mut s, "file.new", json!({"start": "vases"}));
    run(&mut s, "file.import", json!({"path": path("a.glb")}));
    assert_eq!(s.active().unwrap().name, "Torus");
    run(
        &mut s,
        "file.open",
        json!({"path": path("a.rel"), "discard": true}),
    );
    assert!(*s.scene() == kept);
    s.execute("file.open", &json!({"path": path("none.glb")}))
        .unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_scene_saved_under_the_older_extension_still_opens() {
    let dir = std::env::temp_dir().join(format!("relieve-older-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = new();
    let saved = run(&mut s, "file.save", json!({"path": dir.join("a")}));
    assert_eq!(saved["path"], json!(dir.join("a.rel")));
    let older = dir.join("b.relieve");
    std::fs::copy(dir.join("a.rel"), &older).unwrap();
    let mut other = new();
    run(
        &mut other,
        "file.open",
        json!({"path": older, "discard": true}),
    );
    assert!(*other.scene() == *s.scene());
    run(&mut other, "file.save", json!({}));
    assert!(older.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn samples_are_sound() {
    for (id, _) in SAMPLES {
        let mut s = sample(id).unwrap();
        s.check().unwrap();
        assert!(s.camera.is_some());
        let mut ev = relieve_scene::Evaluator::default();
        for o in &s.objects {
            if let Some(d) = o.mesh() {
                d.mesh.check().unwrap();
                let e = ev.get(&s, o.id, d);
                assert!(e.failed.is_empty(), "{}: {:?}", o.name, e.failed);
            }
        }
    }
    assert!(sample("nothing").is_none());
}

/// Every command, with everything wrong a parameter can be, in every state.
#[test]
fn no_command_breaks_whatever_it_is_given() {
    let odd = [
        json!(null),
        json!(true),
        json!(-1),
        json!(0),
        json!(1e30),
        json!(1e-30),
        json!(4294967295u32),
        json!("x"),
        json!(""),
        json!([]),
        json!([1]),
        json!([0, 0, 0]),
        json!([1e30, -1e30, 1e30]),
        json!([[0, 1]]),
        json!({"a": 1}),
    ];
    let setups: [&[(&str, Value)]; 4] = [
        &[],
        &[("select.all", json!({}))],
        &[
            ("select.objects", json!({"objects": ["Cube"]})),
            ("modifier.add", json!({"type": "bevel"})),
            ("material.ready", json!({"kind": "rust"})),
            ("node.add", json!({"kind": "picture"})),
            ("material.add", json!({})),
            ("node.add", json!({"kind": "ramp"})),
            ("node.link", json!({"from": 1})),
        ],
        &[
            ("select.objects", json!({"objects": ["Cube"]})),
            ("mode.toggle", json!({})),
        ],
    ];
    let scratch = std::env::temp_dir().join(format!("relieve-junk-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    for setup in setups {
        let start = || {
            let mut s = Session::new(starting());
            for (c, p) in setup {
                run(&mut s, c, p.clone());
            }
            s
        };
        for c in commands() {
            if c.id == "render.image" {
                continue;
            }
            let extra = ["type", "levels", "count", "roughness", "power"];
            let names: Vec<&str> = c
                .param_names()
                .chain(c.open.then_some(extra).into_iter().flatten())
                .collect();
            let mut tries = vec![json!({})];
            if !names.contains(&"paths") {
                tries.extend([json!(null), json!(3)]);
            }
            for n in &names {
                tries.extend(odd.iter().map(|o| json!({ *n: o })));
            }
            for mut p in tries {
                // A name that would do as a file's is written where tests write.
                if let Some(v) = p.get_mut("path") {
                    if v.as_str().is_some_and(|v| !v.is_empty()) {
                        *v = json!(scratch.join("junk").to_string_lossy());
                    }
                }
                // Gathering light takes long at the sizes that are usual.
                if names.contains(&"paths") {
                    for (n, small) in [("size", 16), ("paths", 4)] {
                        if let Some(o) = p.as_object_mut() {
                            o.entry(n).or_insert(json!(small));
                        }
                    }
                }
                let mut s = start();
                if let Err(e) = s.execute(c.id, &p) {
                    assert!(!e.0.contains("broke inside"), "{} {p}: {e}", c.id);
                }
                s.scene()
                    .clone()
                    .check()
                    .unwrap_or_else(|e| panic!("{} {p}: {e}", c.id));
            }
        }
    }
    std::fs::remove_dir_all(&scratch).unwrap();
}

/// Long random work, where undoing everything must bring back the beginning.
#[test]
fn random_work_stays_sound_and_can_be_undone() {
    let steps: Vec<(&str, Value)> = vec![
        ("mesh.extrude", json!({"distance": 0.3})),
        (
            "mesh.extrude",
            json!({"distance": -0.1, "individual": true}),
        ),
        ("mesh.inset", json!({"amount": 0.05})),
        ("mesh.bevel", json!({"width": 0.02, "segments": 2})),
        ("mesh.subdivide", json!({})),
        ("mesh.merge", json!({"distance": 0.01})),
        ("mesh.merge", json!({})),
        ("mesh.delete", json!({})),
        ("mesh.dissolve", json!({})),
        ("mesh.fill", json!({})),
        ("mesh.duplicate", json!({"by": [0.2, 0.1, 0]})),
        ("mesh.separate", json!({})),
        ("mesh.smooth", json!({"times": 2})),
        ("mesh.flip", json!({})),
        ("mesh.outside", json!({})),
        ("mesh.loopCut", json!({"cuts": 2})),
        ("uv.markSeam", json!({})),
        ("uv.unwrap", json!({})),
        ("uv.pin", json!({})),
        ("uv.relax", json!({"rounds": 5})),
        ("uv.move", json!({"by": [0.1, 0], "follow": true})),
        (
            "transform.move",
            json!({"by": [0.1, 0, 0.2], "proportional": 0.4}),
        ),
        ("transform.rotate", json!({"angle": 25, "axis": [1, 1, 0]})),
        ("transform.scale", json!({"by": [1.1, 0.9, 1]})),
        (
            "object.add",
            json!({"kind": "cylinder", "segments": 8, "size": 0.5}),
        ),
        ("modifier.add", json!({"type": "mirror"})),
        ("modifier.add", json!({"type": "subdivision", "levels": 1})),
        ("modifier.apply", json!({})),
        ("material.add", json!({})),
        ("object.duplicate", json!({"by": [1, 0, 0]})),
        (
            "object.boolean",
            json!({"operation": "union", "keep": true}),
        ),
        ("modifier.add", json!({"type": "boolean"})),
        ("object.join", json!({})),
        ("mode.toggle", json!({})),
        ("select.all", json!({})),
        ("select.none", json!({})),
        ("select.invert", json!({})),
        ("select.more", json!({})),
        ("select.less", json!({})),
        ("select.linked", json!({})),
        ("select.edgeMode", json!({})),
        ("select.faceMode", json!({})),
        ("select.vertexMode", json!({})),
    ];
    // Set it to try other work than the usual.
    let seed = std::env::var("RELIEVE_SEED").ok();
    let mut seed: u64 = seed.and_then(|s| s.parse().ok()).unwrap_or(11);
    let mut total = 0;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for _ in 0..12 {
        let mut s = Session::new(starting());
        run(&mut s, "select.objects", json!({"objects": ["Cube"]}));
        let mut done = 0;
        let start = s.scene().clone();
        for _ in 0..90 {
            let big = |s: &Session| {
                let o = s.active().and_then(|o| o.mesh());
                o.map_or(0, |m| m.mesh.face_count()) > 4000
            };
            if big(&s) {
                break;
            }
            if s.editing().is_ok() && next(3) > 0 {
                let n = s.editing().unwrap().1.mesh.face_count();
                if n > 0 {
                    let faces = [next(n), next(n), next(n)];
                    run(&mut s, "select.parts", json!({"faces": faces}));
                }
            }
            let (c, p) = &steps[next(steps.len())];
            match s.execute(c, p) {
                Ok(_) => done += usize::from(command(c).unwrap().changes),
                Err(e) => assert!(!e.0.contains("broke inside"), "{c}: {e}"),
            }
            for o in &s.scene().objects {
                if let Some(m) = o.mesh() {
                    m.mesh.check().unwrap_or_else(|e| panic!("{c}: {e}"));
                }
            }
            if let Ok((_, d)) = s.editing() {
                let last = s.parts().verts.last().copied().unwrap_or(0) as usize;
                assert!(s.parts().is_empty() || last < d.mesh.vertex_count(), "{c}");
            }
        }
        total += done;
        for _ in 0..done {
            run(&mut s, "edit.undo", json!({}));
        }
        assert!(s.scene().objects == start.objects);
        assert!(s.execute("edit.undo", &json!({})).is_err());
    }
    assert!(total > 100, "only {total} changes were made");
}

#[test]
fn a_piece_of_the_map_is_taken_moved_and_packed() {
    let mut s = new();
    run(&mut s, "object.add", json!({}));
    run(&mut s, "uv.unwrap", json!({ "method": "charts" }));
    run(&mut s, "mode.toggle", json!({}));
    run(&mut s, "select.none", json!({}));
    let map = |s: &Session| s.editing().unwrap().1.mesh.uvs().to_vec();
    assert!(s.execute("uv.move", &json!({ "by": [1, 0] })).is_err());
    run(&mut s, "select.faceMode", json!({}));
    run(&mut s, "select.mapPiece", json!({ "face": 3 }));
    assert_eq!(s.parts().faces.len(), 1);
    let before = map(&s);
    run(&mut s, "uv.move", json!({ "by": [1.0, 0.5] }));
    let after = map(&s);
    let moved = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert_eq!(moved, 4);
    run(&mut s, "uv.rotate", json!({ "angle": 360 }));
    run(&mut s, "uv.scale", json!({ "by": [2, 2] }));
    run(&mut s, "uv.pack", json!({}));
    assert!(map(&s)
        .iter()
        .all(|u| u.max_element() < 1.0001 && u.min_element() > -0.0001));
    assert!(s
        .execute("select.mapPiece", &json!({ "face": 99 }))
        .is_err());
    assert!(s.execute("uv.move", &json!({ "by": [1] })).is_err());
    run(&mut s, "edit.undo", json!({}));
}

/// A field of what `measure` says.
fn told(s: &mut Session, p: Value, key: &str) -> f64 {
    let v = run(s, "measure", p);
    v[key].as_f64().unwrap_or_else(|| panic!("{key}: {v}"))
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-4 * b.abs().max(1.0), "{a} {b}");
}

#[test]
fn things_are_measured_as_they_stand() {
    let mut s = Session::new(relieve_scene::Scene::new());
    let a = id(&run(
        &mut s,
        "object.add",
        json!({"kind": "cube", "size": 2, "location": [1000, 0, 0]}),
    ));
    run(
        &mut s,
        "transform.set",
        json!({"object": a, "scale": [1, 2, 0.5], "rotation": [0, 0, 90]}),
    );
    let m = run(&mut s, "measure", json!({}));
    close(m["volume"].as_f64().unwrap(), 8.0);
    close(m["area"].as_f64().unwrap(), 2.0 * (8.0 + 2.0 + 4.0));
    // Turned a quarter, its long side goes along X.
    for (i, v) in [4.0, 2.0, 1.0].into_iter().enumerate() {
        close(m["size"][i].as_f64().unwrap(), v);
    }
    // Along its own axes, one side at a time, and undone in one step.
    run(&mut s, "transform.size", json!({"size": [2, 1, 1]}));
    near(
        s.size_of(&mut Default::default(), a).unwrap(),
        Vec3::new(2.0, 1.0, 1.0),
    );
    near(
        s.scene().object(a).unwrap().transform.scale,
        Vec3::new(1.0, 0.5, 0.5),
    );
    // An array is measured with its copies.
    run(
        &mut s,
        "modifier.add",
        json!({"type": "array", "count": 3, "relative": [0, 0, 2]}),
    );
    close(told(&mut s, json!({}), "volume"), 6.0);
    let b = id(&run(
        &mut s,
        "object.add",
        json!({"kind": "plane", "location": [1000, 3, 4]}),
    ));
    let e = fail(&mut s, "transform.size", json!({"size": [2, 2, 1]}));
    assert!(e.contains("flat"), "{e}");
    run(&mut s, "transform.size", json!({"size": [4, 2, 0]}));
    run(&mut s, "select.objects", json!({"objects": [a, b]}));
    let m = run(&mut s, "measure", json!({}));
    close(m["distance"].as_f64().unwrap(), 5.0);
    // A sheet holds nothing.
    assert!(m["volume"].is_null(), "{m}");
}

#[test]
fn parts_of_a_mesh_are_measured() {
    let mut s = Session::new(starting());
    run(&mut s, "select.objects", json!({"objects": ["Cube"]}));
    run(&mut s, "transform.set", json!({"scale": [1, 1, 3]}));
    run(&mut s, "mode.toggle", json!({}));
    let mesh = s.editing().unwrap().1.mesh.clone();
    let side = |axis: usize, up: bool| {
        (0..mesh.face_count())
            .find(|f| {
                (mesh.face_normal(*f)[axis] > 0.9) == up && mesh.face_normal(*f)[axis].abs() > 0.9
            })
            .unwrap()
    };
    let faces = |s: &mut Session, f: &[usize]| run(s, "select.parts", json!({"faces": f}));
    run(&mut s, "select.faceMode", json!({}));
    faces(&mut s, &[side(0, true)]);
    close(told(&mut s, json!({}), "area"), 12.0);
    close(told(&mut s, json!({}), "perimeter"), 16.0);
    faces(&mut s, &[side(0, true), side(2, true)]);
    close(told(&mut s, json!({}), "angle"), 90.0);
    faces(&mut s, &[side(2, false), side(2, true)]);
    close(told(&mut s, json!({}), "distance"), 6.0);
    // Three corners of the top: two edges at a right angle.
    let top = mesh.face(side(2, true));
    let two = [[top[0], top[1]], [top[1], top[2]]];
    run(&mut s, "select.edgeMode", json!({}));
    run(&mut s, "select.parts", json!({"edges": two}));
    close(told(&mut s, json!({}), "length"), 4.0);
    close(told(&mut s, json!({}), "angle"), 90.0);
    run(&mut s, "select.vertexMode", json!({}));
    run(
        &mut s,
        "select.parts",
        json!({"vertices": [top[0], top[2]]}),
    );
    close(told(&mut s, json!({}), "distance"), 8f64.sqrt());
}

#[test]
fn paths_and_units() {
    let mut s = Session::new(starting());
    let two = json!({"points": [[0, 0, 0], [3, 4, 0]]});
    close(told(&mut s, two, "distance"), 5.0);
    let three = json!({"points": [[1, 0, 0], [0, 0, 0], [1, 1, 0]]});
    close(told(&mut s, three, "angle"), 45.0);
    fail(&mut s, "measure", json!({"points": [[0, 0, 0]]}));
    assert!(!s.is_unsaved());
    run(&mut s, "scene.units", json!({"unit": "mm"}));
    assert_eq!(s.scene().units, relieve_scene::Unit::Millimetres);
    // Kept in the file, and in metres for programs all the same.
    let back = relieve_scene::from_bytes(&relieve_scene::to_bytes(s.scene()).unwrap()).unwrap();
    assert_eq!(back.units, relieve_scene::Unit::Millimetres);
    let two = json!({"points": [[0, 0, 0], [3, 4, 0]]});
    close(told(&mut s, two, "distance"), 5.0);
    fail(&mut s, "scene.units", json!({"unit": "miles"}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.scene().units, relieve_scene::Unit::Metres);
    // Written and read in millimetres.
    let path = std::env::temp_dir().join(format!("relieve-units-{}.stl", std::process::id()));
    run(&mut s, "file.export", json!({"path": path, "scale": 0.001}));
    let p = json!({"path": path, "unit": "mm", "discard": true});
    run(&mut s, "file.open", p);
    std::fs::remove_file(&path).unwrap();
    let o = s.scene().objects[0].id;
    let size = s.size_of(&mut Default::default(), o).unwrap();
    near(size, Vec3::splat(2.0));
    assert_eq!(s.scene().units, relieve_scene::Unit::Millimetres);
    run(&mut s, "file.new", json!({"unit": "in", "discard": true}));
    assert_eq!(s.scene().units, relieve_scene::Unit::Inches);
}

#[test]
fn a_picture_lights_the_world_and_goes_with_the_scene() {
    let dir = std::env::temp_dir().join(format!("relieve-sky-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("around.hdr");
    // Four by two pixels, plain.
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n".to_vec();
    bytes.extend([128u8, 128, 128, 129].repeat(8));
    std::fs::write(&file, bytes).unwrap();
    let mut s = new();
    let before = s.scene().world;
    assert!(fail(&mut s, "world.set", json!({"kind": "picture"})).contains("world.picture"));
    fail(&mut s, "world.set", json!({"picture": 77}));
    run(&mut s, "world.picture", json!({ "path": file }));
    let w = s.scene().world;
    assert_eq!((w.kind, w.strength), (WorldKind::Picture, 1.0));
    let light = Around::read(s.scene().sky_picture().unwrap()).unwrap();
    assert!((light.at(Vec3::X).x - 1.0).abs() < 0.02);

    // It stays while a sky is shown, and when pictures of materials come and go.
    run(&mut s, "world.set", json!({"kind": "sky", "turn": -90}));
    let m = run(&mut s, "material.add", json!({}))["material"].clone();
    run(&mut s, "material.remove", json!({ "material": m }));
    run(&mut s, "world.set", json!({"kind": "picture"}));
    assert_eq!(s.scene().world.turn, 270.0);

    let saved = dir.join("sky.rel");
    run(&mut s, "file.save", json!({ "path": saved }));
    let mut other = new();
    run(&mut other, "file.open", json!({ "path": saved }));
    assert_eq!(other.scene().world, s.scene().world);
    assert!(other.scene().sky_picture().is_some());
    // Bringing the file into another scene leaves that one's world and does not carry the picture.
    let mut third = new();
    run(&mut third, "file.import", json!({ "path": saved }));
    assert!(third.scene().images.is_empty());

    // What is not a picture changes nothing.
    std::fs::write(&file, b"#?RADIANCE\n\n-Y 99999 +X 99999\n").unwrap();
    fail(&mut s, "world.picture", json!({ "path": file }));
    assert_eq!(s.scene().images.len(), 1);
    run(&mut s, "world.picture", json!({"path": false}));
    assert_eq!(s.scene().world.kind, WorldKind::Sky);
    assert!(s.scene().images.is_empty());
    run(&mut s, "edit.undo", json!({}));
    assert!(s.scene().sky_picture().is_some());
    while s.scene().world != before {
        run(&mut s, "edit.undo", json!({}));
    }
    assert_eq!(s.scene().world, before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nodes_are_built_changed_and_undone() {
    let mut s = Session::new(starting());
    run(&mut s, "select.objects", json!({"objects": ["Cube"]}));
    run(&mut s, "material.add", json!({}));
    let id = |v: Value| v["node"].as_u64().unwrap();
    let noise = id(run(
        &mut s,
        "node.add",
        json!({"kind": "noise", "at": [10, 20], "values": {"scale": 8}}),
    ));
    let ramp = id(run(
        &mut s,
        "node.add",
        json!({"kind": "ramp", "soft": true}),
    ));
    run(&mut s, "node.link", json!({"from": noise, "to": ramp}));
    run(&mut s, "node.link", json!({"from": ramp}));
    run(
        &mut s,
        "node.link",
        json!({"from": noise, "input": "alpha"}),
    );
    let m = s.material().unwrap();
    assert_eq!(m.alpha_mode, AlphaMode::Blend);
    assert_eq!(m.nodes.surface["color"].node as u64, ramp);
    assert_eq!(m.nodes.node(1).unwrap().values["scale"], Vec3::splat(8.0));

    // What cannot be is refused and leaves everything as it was.
    let round = fail(
        &mut s,
        "node.link",
        json!({"from": ramp, "to": noise, "input": "scale"}),
    );
    assert!(round.contains("circle"), "{round}");
    fail(&mut s, "node.add", json!({"kind": "soup"}));
    fail(
        &mut s,
        "node.set",
        json!({"node": noise, "values": {"salt": 1}}),
    );
    fail(&mut s, "node.set", json!({"node": noise, "soft": true}));
    fail(&mut s, "node.set", json!({"node": 99}));
    fail(&mut s, "node.unlink", json!({"input": "height"}));
    let pic = id(run(&mut s, "node.add", json!({"kind": "picture"})));
    fail(&mut s, "node.set", json!({"node": pic, "image": 7}));
    fail(
        &mut s,
        "node.picture",
        json!({"node": noise, "path": false}),
    );

    let mix = id(run(
        &mut s,
        "node.add",
        json!({"kind": "mix", "from": [ramp, "color"], "feeds": [null, "sheen"]}),
    ));
    let m = s.material().unwrap();
    assert_eq!(
        m.nodes.node(mix as u32).unwrap().links["a"].node as u64,
        ramp
    );
    assert_eq!(m.nodes.surface["sheen"].node as u64, mix);

    // A copy takes the links between its nodes along.
    let v = run(&mut s, "node.duplicate", json!({"nodes": [noise, ramp]}));
    let new: Vec<u32> = serde_json::from_value(v["nodes"].clone()).unwrap();
    let copy = s.material().unwrap().nodes.node(new[1]).unwrap().clone();
    assert_eq!(copy.links["value"].node, new[0]);
    run(
        &mut s,
        "node.move",
        json!({"nodes": new, "by": [5, 6], "surface": true}),
    );
    assert_eq!(s.material().unwrap().nodes.at, Vec2::new(5.0, 6.0));
    run(&mut s, "node.remove", json!({"nodes": [noise]}));
    let m = s.material().unwrap();
    assert!(!m.nodes.surface.contains_key("alpha"));
    assert!(m.nodes.node(ramp as u32).unwrap().links.is_empty());
    run(&mut s, "edit.undo", json!({}));
    assert!(s.material().unwrap().nodes.surface.contains_key("alpha"));
    run(&mut s, "node.clear", json!({}));
    assert!(s.material().unwrap().nodes.is_plain());
}

#[test]
fn a_file_without_nodes_says_which_materials_lost_theirs() {
    let dir = std::env::temp_dir().join(format!("relieve-lost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = new();
    run(&mut s, "object.add", json!({}));
    run(
        &mut s,
        "material.ready",
        json!({"kind": "wood", "name": "Oak"}),
    );
    let mut lost = |ending: &str| {
        let path = dir.join(format!("a.{ending}"));
        let r = run(
            &mut s,
            "file.export",
            json!({ "path": path, "pictures": 0 }),
        );
        r["warnings"].as_array().unwrap().len()
    };
    assert_eq!((lost("glb"), lost("obj"), lost("stl")), (1, 1, 0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_without_nodes_get_pictures_of_them() {
    let dir = std::env::temp_dir().join(format!("relieve-baked-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = new();
    run(&mut s, "object.add", json!({}));
    for r in READY {
        run(&mut s, "material.ready", json!({"kind": r.id}));
        for ending in ["glb", "gltf", "obj"] {
            let path = dir.join(format!("a.{ending}"));
            let p = json!({ "path": path, "pictures": 64 });
            run(&mut s, "file.export", p);
            let back = relieve_io::import(&path, &Default::default()).unwrap();
            assert!(back.warnings.is_empty(), "{}: {:?}", r.id, back.warnings);
            let m = &back.scene.materials[0];
            assert_eq!(m.name.replace('_', " "), r.label);
            // The colour of lacquer is the same all over, and the rest has no place in an obj.
            let plain = ending == "obj" && r.id == "lacquer";
            assert!(plain || m.textures().count() > 0, "{} {ending}", r.id);
        }
        assert!(!s.material().unwrap().nodes.is_plain());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nodes_become_pictures_and_come_back() {
    let mut s = new();
    run(&mut s, "object.add", json!({}));
    assert!(s.execute("object.bake", &json!({})).is_err());
    run(&mut s, "material.ready", json!({"kind": "wood"}));
    assert!(s.execute("object.bake", &json!({"size": 3})).is_err());
    let r = run(&mut s, "object.bake", json!({"size": 64}));
    assert!(r["pictures"].as_u64().unwrap() > 0);
    assert!(s.material().unwrap().nodes.is_plain());
    run(&mut s, "edit.undo", json!({}));
    assert!(!s.material().unwrap().nodes.is_plain());
    // Done elsewhere it is one step too, unless something changed meanwhile.
    let size = json!({"size": 32});
    let job = s.baking("object.bake", &size).unwrap();
    let late = s.baking("object.bake", &size).unwrap();
    s.take_baked(job.run().unwrap()).unwrap();
    assert!(s.material().unwrap().nodes.is_plain());
    run(&mut s, "edit.undo", json!({}));
    assert!(!s.material().unwrap().nodes.is_plain());
    run(&mut s, "object.set", json!({"name": "Other"}));
    assert!(s.take_baked(late.run().unwrap()).is_err());
}

#[test]
fn ready_made_materials_work_and_are_kept_in_files() {
    let mut s = Session::new(starting());
    run(&mut s, "select.objects", json!({"objects": ["Cube"]}));
    let plain = relieve_scene::to_bytes(s.scene()).unwrap();
    assert_eq!(plain[8], 1);
    for r in READY {
        run(&mut s, "material.ready", json!({"kind": r.id}));
        let m = s.material().unwrap();
        assert_eq!(m.name, r.label);
        let before = m.nodes.clone();
        let mut after = before.clone();
        after.tidy();
        assert_eq!(before, after, "{}", r.id);
        assert!(!m.nodes.surface.is_empty());
    }
    let bytes = relieve_scene::to_bytes(s.scene()).unwrap();
    assert_eq!(bytes[8], 2);
    let back = relieve_scene::from_bytes(&bytes).unwrap();
    assert_eq!(back.materials, s.scene().materials);
}

/// A stroke across the top of a ball, in so many points.
fn across(n: usize) -> Vec<[f32; 3]> {
    (0..n)
        .map(|i| {
            let a = i as f32 / 10.0 - 0.4;
            [a.sin(), 0.0, a.cos()]
        })
        .collect()
}

#[test]
fn a_stroke_grows_with_the_pointer_and_is_one_step() {
    let mut s = new();
    run(&mut s, "object.add", json!({"kind": "icosphere"}));
    let mesh = |s: &Session| s.active().unwrap().mesh().unwrap().mesh.clone();
    let before = mesh(&s);
    let stroke = |n: usize| json!({"brush": "clay", "points": across(n), "mirror": "y"});
    for n in 1..=9 {
        s.preview("sculpt.stroke", &stroke(n)).unwrap();
    }
    s.commit("sculpt.stroke", &stroke(9)).unwrap();
    let live = mesh(&s);
    assert!(before.positions() != live.positions());
    run(&mut s, "edit.undo", Value::Null);
    assert!(before.positions() == mesh(&s).positions());
    // The whole stroke at once, as a program would send it.
    run(&mut s, "sculpt.stroke", stroke(9));
    for (a, b) in live.positions().iter().zip(mesh(&s).positions()) {
        near(*a, *b);
    }
    // Another right after it goes on from there; given up, it leaves nothing.
    let one = mesh(&s);
    s.preview("sculpt.stroke", &stroke(3)).unwrap();
    assert!(one.positions() != mesh(&s).positions());
    s.cancel();
    assert!(one.positions() == mesh(&s).positions());
    s.preview("sculpt.stroke", &stroke(2)).unwrap();
    s.cancel();
    assert!(one.positions() == mesh(&s).positions());

    for (p, says) in [
        (json!({}), "points"),
        (json!({"points": []}), "points"),
        (json!({"points": [null]}), "points"),
        (json!({"points": [[0, 0]]}), "points"),
        (json!({"points": [[0, 0, 1]], "mirror": "w"}), "mirror"),
        (json!({"points": [[0, 0, 1]], "radius": 0}), "radius"),
    ] {
        assert!(fail(&mut s, "sculpt.stroke", p).contains(says));
    }
}

#[test]
fn a_mesh_is_remade_to_sculpt_on() {
    let mut s = new();
    run(&mut s, "object.add", json!({"kind": "cube"}));
    let v = run(&mut s, "mesh.remesh", json!({"detail": 24}));
    assert!(v["faces"].as_u64().unwrap() > 24 * 24 * 5);
    assert_eq!(s.warnings.len(), 1);
    run(&mut s, "edit.undo", Value::Null);
    run(&mut s, "mode.toggle", Value::Null);
    run(&mut s, "select.all", Value::Null);
    run(&mut s, "mesh.remesh", json!({"detail": 8}));
    assert!(s.parts().is_empty());
    assert!(fail(&mut s, "mesh.remesh", json!({"detail": 9999})).contains("detail"));
}

#[test]
fn shade_light_and_detail_become_pictures() {
    let mut s = new();
    // A coarse ball inside of a fine one, neither with a material yet.
    let fine = run(
        &mut s,
        "object.add",
        json!({"kind": "sphere", "segments": 48, "rings": 24}),
    );
    let coarse = run(
        &mut s,
        "object.add",
        json!({"kind": "sphere", "segments": 8, "rings": 6}),
    );
    let (fine, coarse) = (fine["object"].clone(), coarse["object"].clone());
    let small = json!({"size": 32, "paths": 8});
    // One alone has nothing to take after.
    assert!(s.execute("object.bakeDetail", &small).is_err());
    assert!(s
        .execute("object.bakeShade", &json!({"distance": -1}))
        .is_err());
    assert!(s.execute("object.bakeShade", &json!({"paths": 1})).is_err());
    run(
        &mut s,
        "object.add",
        json!({"kind": "torus", "location": [5, 0, 0]}),
    );
    let r = run(&mut s, "object.bakeShade", small.clone());
    assert_eq!(r["pictures"], 1);
    let m = s.material().unwrap();
    assert!(m.occlusion_texture.is_some() && m.normal_texture.is_none());
    run(&mut s, "object.bakeShade", small.clone());
    assert_eq!(s.scene().images.len(), 1, "the one before is gone");

    run(&mut s, "select.objects", json!({"objects": [fine, coarse]}));
    run(&mut s, "object.bakeDetail", small.clone());
    let m = s.material().unwrap();
    assert!(m.normal_texture.is_some());
    let named = s.history().0;
    assert_eq!(named, Some("Detail from finer meshes…"));

    let job = s.baking("object.bakeLight", &small).unwrap();
    let watch = job.watch.clone();
    s.take_baked(job.run().unwrap()).unwrap();
    assert_eq!(watch.share(), 1.0);
    let m = s.material().unwrap();
    assert!(m.emission.max_element() > 0.0 && m.base_color == Vec3::ZERO);
    run(&mut s, "edit.undo", json!({}));
    assert!(s.material().unwrap().normal_texture.is_some());
    let job = s.baking("object.bakeLight", &small).unwrap();
    job.watch
        .stop
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(job.run().is_err());
    assert!(s.baking("object.add", &small).is_err());
}

#[test]
fn a_model_goes_to_an_orbe_project_and_again() {
    let scratch = std::env::temp_dir().join(format!("relieve-orbe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let game = scratch.join("game");
    std::fs::create_dir_all(&game).unwrap();
    let mut s = Session::new(crate::starting());
    let saved = scratch.join("models/vase.rel");
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    s.execute("file.save", &json!({ "path": saved })).unwrap();
    let to = json!({ "project": game, "pictures": 0 });

    // Only into a project of Orbe.
    assert!(s.execute("file.sendToOrbe", &to).is_err());
    std::fs::write(game.join("project.godot"), "config_version=5\n").unwrap();

    s.execute("file.sendToOrbe", &to).unwrap();
    let model = game.join("assets/vase.glb");
    let side = game.join("assets/vase.nodalia.toml");
    let back = relieve_io::import(&model, &Default::default()).unwrap();
    assert!(back.scene.objects.iter().any(|o| o.mesh().is_some()));
    let text = std::fs::read_to_string(&side).unwrap();
    assert!(text.contains("source_app = \"relieve\""), "{text}");
    assert!(
        text.contains("source = \"../../models/vase.rel\""),
        "{text}"
    );
    let hash: String = {
        use sha2::{Digest, Sha256};
        let bytes = std::fs::read(&model).unwrap();
        Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert!(text.contains(&hash));

    // Sending again replaces what Relieve wrote, whatever is now in the model.
    s.execute("object.add", &json!({ "kind": "torus" }))
        .unwrap();
    s.execute("file.sendToOrbe", &to).unwrap();
    assert!(!std::fs::read_to_string(&side).unwrap().contains(&hash));

    // A model that somebody else put there stays, unless told.
    std::fs::write(game.join("assets/hero.glb"), b"theirs").unwrap();
    let named = json!({ "project": game.join("project.godot"), "name": "hero", "pictures": 0 });
    assert!(s.execute("file.sendToOrbe", &named).is_err());
    assert_eq!(
        std::fs::read(game.join("assets/hero.glb")).unwrap(),
        b"theirs"
    );
    let told = json!({
        "project": game, "name": "hero", "pictures": 0, "replace": true
    });
    s.execute("file.sendToOrbe", &told).unwrap();

    // A name cannot lead out of the folder.
    let out = json!({ "project": game, "name": "../../escaped", "pictures": 0 });
    s.execute("file.sendToOrbe", &out).unwrap();
    assert!(!scratch.join("escaped.glb").exists());
    assert!(game.join("assets/_.._escaped.glb").exists());
    std::fs::remove_dir_all(&scratch).unwrap();
}
