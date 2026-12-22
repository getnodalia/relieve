// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used)]
//! The real program, on real files.

use std::path::PathBuf;
use std::process::Command;

fn cli(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_relieve-cli"))
        .args(args)
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (out.status.success(), text(out.stdout), text(out.stderr))
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("relieve-cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_model_is_made_converted_checked_and_drawn() {
    let d = dir("all");
    let at = |n: &str| d.join(n).to_string_lossy().into_owned();
    let (scene, glb, back, png) = (at("a.relieve"), at("a.glb"), at("b.stl"), at("a.png"));
    let (ok, out, err) = cli(&[
        "run",
        "--cmd",
        "object.add={\"kind\": \"torus\"}",
        "--cmd",
        "camera.add",
        "--save",
        &scene,
    ]);
    assert!(ok, "{out}{err}");
    for (from, to) in [(&scene, &glb), (&glb, &back)] {
        let (ok, out, err) = cli(&["convert", from, to]);
        assert!(ok, "{out}{err}");
    }
    let (ok, out, _) = cli(&["validate", &back]);
    assert!(ok && out.contains("1 meshes, 0 problems"), "{out}");
    let (_, out, _) = cli(&["info", &back]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["objects"][0]["faces"], 32 * 12 * 2);
    let (ok, _, err) = cli(&["render", &scene, &png, "--samples", "2", "--size", "40x30"]);
    assert!(ok, "{err}");
    assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn mistakes_are_explained() {
    for (args, says) in [
        (&["dance"][..], "dance"),
        (&["info"], "give a file"),
        (&["info", "/nowhere.glb"], "/nowhere.glb"),
        (&["render", "sample:study", "/tmp/x.gif"], ".png or .exr"),
        (&["convert", "sample:study", "x.obj", "--loud"], "--loud"),
    ] {
        let (ok, _, err) = cli(args);
        assert!(!ok && err.contains(says), "{args:?}: {err}");
    }
    let (ok, out, _) = cli(&["run", "--cmd", "mesh.inset"]);
    assert!(!ok && out.contains("edit mode"), "{out}");
}
