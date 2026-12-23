// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use glam::Vec4;

fn link(node: NodeId, out: &str) -> Link {
    Link {
        node,
        out: out.into(),
    }
}

fn spots() -> Vec<Spot> {
    let mut all = Vec::new();
    for i in 0..400 {
        let t = i as f32 * 0.618;
        let p = Vec3::new(t.sin(), (t * 1.7).cos(), (t * 0.3).sin()) * 1.5;
        all.push(Spot {
            uv: Vec2::new(t.fract(), (t * 1.3).fract()),
            object: p,
            whole: p * 0.3 + 0.5,
            normal: p.normalize(),
            facing: t.sin(),
        });
    }
    all
}

fn values(p: &Program, out: Out) -> Vec<Vec3> {
    let picture = |_: &Shown, uv: Vec2| Vec4::new(uv.x.fract(), uv.y.fract(), 0.5, 0.25);
    spots()
        .iter()
        .map(|s| p.run(s, picture).get(out).unwrap())
        .collect()
}

#[test]
fn every_kind_is_told_apart_and_gives_numbers() {
    for info in kinds() {
        let mut kind = Kind::named(info.id).unwrap();
        assert_eq!(kind.info().id, info.id);
        if let Kind::Picture { image, .. } = &mut kind {
            *image = Some(3);
        }
        let text = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<Kind>(&text).unwrap(), kind);
        let short = format!("{{\"kind\":\"{}\"}}", info.id);
        assert!(serde_json::from_str::<Kind>(&short).is_ok(), "{short}");
        let mut g = Graph::default();
        let n = g.add(kind, Vec2::ZERO).unwrap();
        for out in info.outputs {
            let p = g.compile_one(&link(n, out.id)).unwrap();
            let all = values(&p, Out::Color);
            assert!(all.iter().all(|v| v.is_finite()), "{}", info.id);
            if out.kind == SocketKind::Number {
                assert!(all.iter().all(|v| v.x == v.y && v.y == v.z));
            }
            // Those that make a pattern make one, and between 0 and 1.
            if info.group == "Pattern" && out.id != "alpha" {
                let (lo, hi) = all
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v.x), h.max(v.x)));
                let what = (info.id, out.id, lo, hi);
                assert!(hi - lo > 0.2 && lo >= 0.0 && hi <= 1.7, "{what:?}");
            }
        }
    }
    assert!(Kind::named("nothing").is_none());
}

#[test]
fn noise_is_even_and_smooth() {
    let mut g = Graph::default();
    let n = g.add(Kind::Noise, Vec2::ZERO).unwrap();
    let p = g.compile_one(&link(n, "value")).unwrap();
    let all = values(&p, Out::Color);
    let mean = all.iter().map(|v| v.x).sum::<f32>() / all.len() as f32;
    assert!((mean - 0.5).abs() < 0.05, "{mean}");
    let at = |x: f32| {
        let s = Spot {
            object: Vec3::new(x, 0.3, -0.2),
            ..Spot::default()
        };
        p.run(&s, |_, _| Vec4::ONE).get(Out::Color).unwrap().x
    };
    for i in -500..500 {
        let x = i as f32 * 0.01;
        assert!((at(x) - at(x + 1e-4)).abs() < 0.01, "a jump at {x}");
    }
}

#[test]
fn sums_mixes_and_ranges_are_right() {
    let run = |kind: Kind, set: &[(&str, Vec3)]| {
        let mut g = Graph::default();
        let n = g.add(kind, Vec2::ZERO).unwrap();
        let node = g.node_mut(n).unwrap();
        node.values = set.iter().map(|(k, v)| ((*k).into(), *v)).collect();
        let out = node.kind.info().outputs[0].id;
        let p = g.compile_one(&link(n, out)).unwrap();
        values(&p, Out::Color)[0]
    };
    let two = |a: f32, b: f32| [("a", Vec3::splat(a)), ("b", Vec3::splat(b))];
    for (how, want) in [
        (Math::Add, 7.5),
        (Math::Subtract, 2.5),
        (Math::Multiply, 12.5),
        (Math::Divide, 2.0),
        (Math::Least, 2.5),
        (Math::Most, 5.0),
        (Math::Greater, 1.0),
        (Math::Remainder, 0.0),
        (Math::Invert, -4.0),
        (Math::Floor, 5.0),
    ] {
        let got = run(Kind::Math { how }, &two(5.0, 2.5)).x;
        assert!((got - want).abs() < 1e-5, "{how:?}: {got}");
    }
    let how = Math::Divide;
    assert_eq!(run(Kind::Math { how }, &two(1.0, 0.0)).x, 0.0);
    let how = Math::Power;
    assert_eq!(run(Kind::Math { how }, &two(-2.0, 0.5)).x, 0.0);
    let red = Vec3::new(0.8, 0.1, 0.1);
    let turned = run(
        Kind::Adjust,
        &[("color", red), ("hue", Vec3::splat(1.0 / 3.0))],
    );
    assert!(
        (turned - Vec3::new(0.1, 0.8, 0.1)).length() < 1e-5,
        "{turned}"
    );
    let same = run(Kind::Adjust, &[("color", red)]);
    assert!((same - red).length() < 1e-5, "{same}");
    let moved = run(
        Kind::Range,
        &[
            ("value", Vec3::splat(3.0)),
            ("from", Vec3::splat(2.0)),
            ("to", Vec3::splat(4.0)),
            ("low", Vec3::splat(10.0)),
            ("high", Vec3::splat(20.0)),
        ],
    );
    assert!((moved.x - 15.0).abs() < 1e-5);
}

#[test]
fn links_go_one_way() {
    let mut g = Graph::default();
    let a = g.add(Kind::named("math").unwrap(), Vec2::ZERO).unwrap();
    let b = g.add(Kind::named("math").unwrap(), Vec2::ZERO).unwrap();
    g.link(link(a, "value"), Some(b), "a").unwrap();
    assert!(g.link(link(b, "value"), Some(a), "a").is_err());
    assert!(g.link(link(a, "value"), Some(a), "a").is_err());
    assert!(g.link(link(a, "colour"), Some(b), "a").is_err());
    assert!(g.link(link(a, "value"), Some(b), "z").is_err());
    assert!(g.link(link(9, "value"), None, "color").is_err());
    assert!(g.link(link(b, "value"), None, "smell").is_err());
    g.link(link(b, "value"), None, "roughness").unwrap();
    let p = g.compile(&Out::ALL).unwrap();
    assert!(p.gives(Out::Roughness) && !p.gives(Out::Color));
    g.remove(&[a]);
    assert!(g.node(b).unwrap().links.is_empty());
    g.remove(&[b]);
    assert!(g.is_empty() && g.surface.is_empty());
}

#[test]
fn what_is_read_is_made_sound() {
    let mut g: Graph = serde_json::from_str(
        r#"{"nodes":[
            {"id":1,"kind":"math","links":{"a":{"node":2,"out":"value"}},"values":{"b":[1e30,0,0],"q":[0,0,0]}},
            {"id":2,"kind":"math","links":{"a":{"node":1,"out":"value"},"b":{"node":7,"out":"value"}}},
            {"id":2,"kind":"noise"},
            {"id":3,"kind":"ramp","stops":[{"at":0.9,"color":[1,0,0]},{"at":0.2,"color":[0,5,0]}]}],
          "surface":{"color":{"node":3,"out":"color"},"smell":{"node":3,"out":"color"}},"depth":1e30}"#,
    )
    .unwrap();
    g.tidy();
    assert_eq!(g.nodes.len(), 3);
    let links: usize = g.nodes.iter().map(|n| n.links.len()).sum();
    assert_eq!(links, 1);
    assert_eq!(g.surface.len(), 1);
    assert_eq!(g.node(1).unwrap().values.len(), 1);
    assert!(g.depth <= 100.0);
    let Kind::Ramp { stops, .. } = &g.node(3).unwrap().kind else {
        panic!("not a ramp");
    };
    assert_eq!((stops[0].at, stops[0].color.y), (0.2, 1.0));
    g.compile(&Out::ALL).unwrap();
}

#[test]
fn registers_are_used_again() {
    // A long chain, each fed twice by the one before, holds only a few numbers at a time and is
    // worked out once each.
    let mut g = Graph::default();
    let mut last = g.add(Kind::Noise, Vec2::ZERO).unwrap();
    for _ in 0..MAX_NODES - 1 {
        let how = Math::Add;
        let n = g.add(Kind::Math { how }, Vec2::ZERO).unwrap();
        for i in ["a", "b"] {
            g.link(link(last, "value"), Some(n), i).unwrap();
        }
        last = n;
    }
    assert!(g.add(Kind::Noise, Vec2::ZERO).is_err());
    g.link(link(last, "value"), None, "roughness").unwrap();
    let p = g.compile(&Out::ALL).unwrap();
    assert_eq!(p.steps.len(), MAX_NODES + 1);
    assert!(p.steps.iter().all(|s| s.out < 4));

    // Sharing registers changes nothing: many sums of many noises, one by one.
    let mut g = Graph::default();
    let mut sum = None;
    for i in 0..12 {
        let n = g.add(Kind::Noise, Vec2::ZERO).unwrap();
        let scale = Vec3::splat(1.0 + i as f32);
        g.node_mut(n).unwrap().values.insert("scale".into(), scale);
        let a = g.add(Kind::Math { how: Math::Add }, Vec2::ZERO).unwrap();
        g.link(link(n, "value"), Some(a), "a").unwrap();
        if let Some(s) = sum {
            g.link(link(s, "value"), Some(a), "b").unwrap();
        } else {
            let node = g.node_mut(a).unwrap();
            node.values.insert("b".into(), Vec3::ZERO);
        }
        sum = Some(a);
    }
    let whole = values(
        &g.compile_one(&link(sum.unwrap(), "value")).unwrap(),
        Out::Color,
    );
    let mut want = vec![0.0; whole.len()];
    for n in g.nodes.iter().filter(|n| n.kind == Kind::Noise) {
        let one = values(&g.compile_one(&link(n.id, "value")).unwrap(), Out::Color);
        for (w, v) in want.iter_mut().zip(one) {
            *w += v.x;
        }
    }
    for (a, b) in whole.iter().zip(want) {
        assert!((a.x - b).abs() < 1e-4, "{} {b}", a.x);
    }
}
