// SPDX-License-Identifier: MIT OR Apache-2.0
//! Materials ready to use, made of nodes that can be changed afterwards.

use glam::{Vec2, Vec3};
use relieve_scene::nodes::{Blend, Graph, Kind, Link, Math, NodeId, Space, Stop, Wave};
use relieve_scene::Material;

/// One that is ready.
#[derive(Clone, Copy)]
pub struct Ready {
    /// Its name for programs.
    pub id: &'static str,
    /// Its name for people, in English.
    pub label: &'static str,
    make: fn(&mut Kit) -> Result<(), String>,
}

impl std::fmt::Debug for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ready({})", self.id)
    }
}

/// All of them.
pub const READY: &[Ready] = &[
    one("wood", "Wood", wood),
    one("marble", "Marble", marble),
    one("bricks", "Brick wall", bricks),
    one("concrete", "Concrete", concrete),
    one("terrazzo", "Terrazzo", terrazzo),
    one("checkered", "Checkered floor", checkered),
    one("rust", "Rusty iron", rust),
    one("hammered", "Hammered copper", hammered),
    one("leather", "Leather", leather),
    one("cloth", "Cloth", cloth),
    one("lacquer", "Car paint", lacquer),
    one("lava", "Lava", lava),
];

const fn one(
    id: &'static str,
    label: &'static str,
    make: fn(&mut Kit) -> Result<(), String>,
) -> Ready {
    Ready { id, label, make }
}

/// The material of that name for something `size` metres big.
pub fn ready(id: &str, size: f32) -> Result<Material, String> {
    let r = READY.iter().find(|r| r.id == id);
    let r = r.ok_or_else(|| format!("there is no ready-made material “{id}”"))?;
    let mut kit = Kit {
        m: Material::default(),
        size,
    };
    kit.m.nodes.at = Vec2::new(COLUMN * 4.0, 0.0);
    (r.make)(&mut kit)?;
    kit.m.nodes.depth *= size;
    Ok(kit.m)
}

const COLUMN: f32 = 230.0;

/// A material being made.
struct Kit {
    m: Material,
    size: f32,
}

type Made = Result<NodeId, String>;

impl Kit {
    fn nodes(&mut self) -> &mut Graph {
        &mut self.m.nodes
    }

    /// Puts a node in a column, that far down, with numbers of its own.
    fn node(&mut self, column: f32, y: f32, kind: Kind, values: &[(&str, Vec3)]) -> Made {
        let id = self.nodes().add(kind, Vec2::new(column * COLUMN, y))?;
        if let Some(n) = self.nodes().node_mut(id) {
            n.values = values.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
        }
        Ok(id)
    }

    fn link(&mut self, from: (NodeId, &str), to: NodeId, input: &str) -> Result<(), String> {
        let l = Link {
            node: from.0,
            out: from.1.to_owned(),
        };
        self.nodes().link(l, Some(to), input)
    }

    fn surface(&mut self, from: (NodeId, &str), input: &str) -> Result<(), String> {
        let l = Link {
            node: from.0,
            out: from.1.to_owned(),
        };
        self.nodes().link(l, None, input)
    }

    /// The place on the object, as if it were a metre big and stretched by `stretch`.
    fn place(&mut self, y: f32, stretch: Vec3) -> Made {
        let v = stretch / self.size;
        self.node(0.0, y, Kind::Move, &[("scale", v)])
    }

    fn noise(&mut self, column: f32, y: f32, from: NodeId, v: [f32; 4]) -> Made {
        let [scale, detail, rough, warp] = v.map(Vec3::splat);
        let values = [
            ("scale", scale),
            ("detail", detail),
            ("rough", rough),
            ("warp", warp),
        ];
        let n = self.node(column, y, Kind::Noise, &values)?;
        self.link((from, "place"), n, "place")?;
        Ok(n)
    }

    fn cells(&mut self, column: f32, y: f32, from: NodeId, scale: f32, random: f32) -> Made {
        let values = [
            ("scale", Vec3::splat(scale)),
            ("random", Vec3::splat(random)),
        ];
        let n = self.node(column, y, Kind::Cells, &values)?;
        self.link((from, "place"), n, "place")?;
        Ok(n)
    }

    fn ramp(&mut self, column: f32, y: f32, from: (NodeId, &str), l: &[(f32, [f32; 3])]) -> Made {
        let stops = l.iter().map(|(at, c)| Stop {
            at: *at,
            color: Vec3::from_array(*c),
        });
        let kind = Kind::Ramp {
            stops: stops.collect(),
            soft: false,
        };
        let n = self.node(column, y, kind, &[])?;
        self.link(from, n, "value")?;
        Ok(n)
    }

    fn range(&mut self, column: f32, y: f32, from: (NodeId, &str), v: [f32; 4]) -> Made {
        let [a, b, low, high] = v.map(Vec3::splat);
        let values = [("from", a), ("to", b), ("low", low), ("high", high)];
        let n = self.node(column, y, Kind::Range, &values)?;
        self.link(from, n, "value")?;
        Ok(n)
    }

    fn math(&mut self, column: f32, y: f32, how: Math, a: (NodeId, &str), b: Num) -> Made {
        let n = self.node(column, y, Kind::Math { how }, &[])?;
        self.link(a, n, "a")?;
        match b {
            Num::Is(v) => {
                if let Some(n) = self.nodes().node_mut(n) {
                    n.values.insert("b".into(), Vec3::splat(v));
                }
            }
            Num::From(id, out) => self.link((id, out), n, "b")?,
        }
        Ok(n)
    }
}

enum Num {
    Is(f32),
    From(NodeId, &'static str),
}

fn wood(k: &mut Kit) -> Result<(), String> {
    // The rings run along Z, wavier along it than across.
    let p = k.place(0.0, Vec3::new(1.0, 1.0, 0.12))?;
    let w = k.node(
        1.0,
        0.0,
        Kind::Waves { shape: Wave::Rings },
        &[
            ("scale", Vec3::splat(9.0)),
            ("warp", Vec3::splat(1.6)),
            ("detail", Vec3::splat(1.0)),
        ],
    )?;
    k.link((p, "place"), w, "place")?;
    let light = [0.52, 0.29, 0.13];
    let dark = [0.24, 0.1, 0.04];
    let c = k.ramp(
        2.0,
        0.0,
        (w, "value"),
        &[(0.0, light), (0.6, [0.42, 0.21, 0.085]), (1.0, dark)],
    )?;
    let fine = k.place(320.0, Vec3::new(1.0, 1.0, 0.03))?;
    let pores = k.noise(1.0, 320.0, fine, [90.0, 2.0, 0.6, 0.0])?;
    let shade = k.range(2.0, 320.0, (pores, "value"), [0.25, 0.75, 0.55, 1.15])?;
    let m = k.node(
        3.0,
        0.0,
        Kind::Mix {
            how: Blend::Multiply,
        },
        &[("amount", Vec3::ONE)],
    )?;
    k.link((c, "color"), m, "a")?;
    k.link((shade, "value"), m, "b")?;
    k.surface((m, "color"), "color")?;
    let r = k.range(3.0, 320.0, (pores, "value"), [0.2, 0.8, 0.6, 0.35])?;
    k.surface((r, "value"), "roughness")?;
    k.surface((pores, "value"), "height")?;
    k.m.nodes.depth = 0.001;
    Ok(())
}

fn marble(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let n = k.noise(1.0, 0.0, p, [1.6, 7.0, 0.55, 0.9])?;
    // A vein runs where the noise crosses its middle.
    let d = k.math(2.0, 0.0, Math::Subtract, (n, "value"), Num::Is(0.5))?;
    let a = k.math(2.0, 200.0, Math::Absolute, (d, "value"), Num::Is(0.0))?;
    let veins = k.ramp(
        3.0,
        0.0,
        (a, "value"),
        &[
            (0.0, [0.12, 0.125, 0.14]),
            (0.018, [0.42, 0.42, 0.44]),
            (0.07, [0.8, 0.79, 0.77]),
            (0.3, [0.9, 0.89, 0.87]),
        ],
    )?;
    k.surface((veins, "color"), "color")?;
    k.m.roughness = 0.12;
    k.m.coat = 0.4;
    Ok(())
}

fn bricks(k: &mut Kit) -> Result<(), String> {
    let map = k.node(-1.0, 0.0, Kind::Place { space: Space::Map }, &[])?;
    let p = k.node(0.0, 0.0, Kind::Move, &[("scale", Vec3::splat(4.0))])?;
    k.link((map, "place"), p, "place")?;
    let b = k.node(
        1.0,
        0.0,
        Kind::Bricks,
        &[("scale", Vec3::ONE), ("gap", Vec3::splat(0.03))],
    )?;
    k.link((p, "place"), b, "place")?;
    let grain = k.noise(1.0, 420.0, p, [14.0, 6.0, 0.65, 0.0])?;
    let shade = k.range(2.0, 420.0, (grain, "value"), [0.2, 0.8, 0.55, 1.3])?;
    let m = k.node(
        3.0,
        0.0,
        Kind::Mix {
            how: Blend::Multiply,
        },
        &[("amount", Vec3::ONE)],
    )?;
    k.link((b, "color"), m, "a")?;
    k.link((shade, "value"), m, "b")?;
    k.surface((m, "color"), "color")?;
    let out = k.math(2.0, 0.0, Math::Invert, (b, "value"), Num::Is(0.0))?;
    let rough = k.math(2.0, 200.0, Math::Multiply, (grain, "value"), Num::Is(0.5))?;
    let h = k.math(
        3.0,
        240.0,
        Math::Add,
        (out, "value"),
        Num::From(rough, "value"),
    )?;
    k.surface((h, "value"), "height")?;
    k.m.nodes.depth = 0.008;
    k.m.roughness = 0.9;
    Ok(())
}

fn concrete(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let big = k.noise(1.0, 0.0, p, [2.5, 6.0, 0.6, 0.4])?;
    let c = k.ramp(
        2.0,
        0.0,
        (big, "value"),
        &[
            (0.25, [0.27, 0.265, 0.25]),
            (0.55, [0.4, 0.39, 0.37]),
            (0.8, [0.5, 0.49, 0.47]),
        ],
    )?;
    k.surface((c, "color"), "color")?;
    let holes = k.cells(1.0, 320.0, p, 22.0, 1.0)?;
    // Only the middles of a few cells are holes.
    let pits = k.range(2.0, 320.0, (holes, "value"), [0.08, 0.2, 0.0, 1.0])?;
    let fine = k.noise(1.0, 560.0, p, [40.0, 4.0, 0.6, 0.0])?;
    let f = k.math(2.0, 560.0, Math::Multiply, (fine, "value"), Num::Is(0.35))?;
    let h = k.math(
        3.0,
        320.0,
        Math::Add,
        (pits, "value"),
        Num::From(f, "value"),
    )?;
    k.surface((h, "value"), "height")?;
    k.m.nodes.depth = 0.003;
    k.m.roughness = 0.85;
    Ok(())
}

fn terrazzo(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let chips = k.cells(1.0, 0.0, p, 16.0, 1.0)?;
    let s = k.node(2.0, 0.0, Kind::Split, &[])?;
    k.link((chips, "color"), s, "from")?;
    let c = k.ramp(
        3.0,
        0.0,
        (s, "x"),
        &[
            (0.0, [0.55, 0.2, 0.12]),
            (0.25, [0.75, 0.5, 0.33]),
            (0.5, [0.2, 0.27, 0.25]),
            (0.75, [0.72, 0.7, 0.64]),
            (1.0, [0.12, 0.13, 0.15]),
        ],
    )?;
    let wide = k.range(2.0, 240.0, (chips, "edge"), [0.16, 0.2, 0.0, 1.0])?;
    let m = k.node(
        3.0,
        240.0,
        Kind::Mix { how: Blend::Mix },
        &[("a", Vec3::new(0.78, 0.75, 0.69))],
    )?;
    k.link((wide, "value"), m, "amount")?;
    k.link((c, "color"), m, "b")?;
    k.surface((m, "color"), "color")?;
    k.m.roughness = 0.18;
    k.m.coat = 0.3;
    Ok(())
}

fn checkered(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let c = k.node(
        1.0,
        0.0,
        Kind::Checker,
        &[
            ("scale", Vec3::splat(6.0)),
            ("a", Vec3::new(0.82, 0.8, 0.75)),
            ("b", Vec3::new(0.03, 0.032, 0.036)),
        ],
    )?;
    k.link((p, "place"), c, "place")?;
    let n = k.noise(1.0, 300.0, p, [5.0, 6.0, 0.6, 1.2])?;
    let shade = k.range(2.0, 300.0, (n, "value"), [0.3, 0.7, 0.75, 1.1])?;
    let m = k.node(
        3.0,
        0.0,
        Kind::Mix {
            how: Blend::Multiply,
        },
        &[("amount", Vec3::ONE)],
    )?;
    k.link((c, "color"), m, "a")?;
    k.link((shade, "value"), m, "b")?;
    k.surface((m, "color"), "color")?;
    k.m.roughness = 0.1;
    Ok(())
}

fn rust(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let where_ = k.noise(1.0, 0.0, p, [2.2, 7.0, 0.62, 0.5])?;
    let mask = k.range(2.0, 0.0, (where_, "value"), [0.42, 0.56, 0.0, 1.0])?;
    let fine = k.noise(1.0, 300.0, p, [18.0, 6.0, 0.65, 0.4])?;
    let c = k.ramp(
        2.0,
        300.0,
        (fine, "value"),
        &[
            (0.25, [0.09, 0.028, 0.012]),
            (0.5, [0.27, 0.085, 0.025]),
            (0.75, [0.5, 0.2, 0.06]),
        ],
    )?;
    let m = k.node(
        3.0,
        0.0,
        Kind::Mix { how: Blend::Mix },
        &[("a", Vec3::new(0.42, 0.41, 0.4))],
    )?;
    k.link((mask, "value"), m, "amount")?;
    k.link((c, "color"), m, "b")?;
    k.surface((m, "color"), "color")?;
    let metal = k.math(3.0, 240.0, Math::Invert, (mask, "value"), Num::Is(0.0))?;
    k.surface((metal, "value"), "metallic")?;
    let r = k.range(3.0, 440.0, (mask, "value"), [0.0, 1.0, 0.32, 0.92])?;
    k.surface((r, "value"), "roughness")?;
    let h = k.math(
        2.0,
        520.0,
        Math::Multiply,
        (mask, "value"),
        Num::From(fine, "value"),
    )?;
    k.surface((h, "value"), "height")?;
    k.m.nodes.depth = 0.012;
    Ok(())
}

fn hammered(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let c = k.cells(1.0, 0.0, p, 12.0, 0.8)?;
    // Each blow leaves a bowl.
    let h = k.math(
        2.0,
        0.0,
        Math::Multiply,
        (c, "value"),
        Num::From(c, "value"),
    )?;
    k.surface((h, "value"), "height")?;
    let n = k.noise(1.0, 260.0, p, [3.0, 5.0, 0.6, 0.6])?;
    let r = k.range(2.0, 260.0, (n, "value"), [0.3, 0.7, 0.16, 0.38])?;
    k.surface((r, "value"), "roughness")?;
    k.m.base_color = Vec3::new(0.93, 0.5, 0.35);
    k.m.metallic = 1.0;
    k.m.nodes.depth = 0.03;
    Ok(())
}

fn leather(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let c = k.cells(1.0, 0.0, p, 34.0, 0.9)?;
    let h = k.range(2.0, 0.0, (c, "edge"), [0.0, 0.3, 0.0, 1.0])?;
    k.surface((h, "value"), "height")?;
    let n = k.noise(1.0, 260.0, p, [2.5, 5.0, 0.6, 0.3])?;
    let tone = k.ramp(
        2.0,
        260.0,
        (n, "value"),
        &[(0.25, [0.13, 0.045, 0.018]), (0.75, [0.27, 0.105, 0.045])],
    )?;
    let folds = k.range(3.0, 260.0, (h, "value"), [0.0, 1.0, 0.5, 1.0])?;
    let m = k.node(
        3.0,
        0.0,
        Kind::Mix {
            how: Blend::Multiply,
        },
        &[("amount", Vec3::ONE)],
    )?;
    k.link((tone, "color"), m, "a")?;
    k.link((folds, "value"), m, "b")?;
    k.surface((m, "color"), "color")?;
    k.m.roughness = 0.48;
    k.m.nodes.depth = 0.004;
    Ok(())
}

fn cloth(k: &mut Kit) -> Result<(), String> {
    let map = k.node(-1.0, 0.0, Kind::Place { space: Space::Map }, &[])?;
    let across = k.node(0.0, 0.0, Kind::Move, &[("scale", Vec3::splat(60.0))])?;
    let along = k.node(
        0.0,
        260.0,
        Kind::Move,
        &[
            ("scale", Vec3::splat(60.0)),
            ("turn", Vec3::new(0.0, 0.0, 90.0)),
        ],
    )?;
    let mut threads = Vec::new();
    for (p, y) in [(across, 0.0), (along, 260.0)] {
        k.link((map, "place"), p, "place")?;
        let shape = Wave::Bands;
        let w = k.node(1.0, y, Kind::Waves { shape }, &[("scale", Vec3::ONE)])?;
        k.link((p, "place"), w, "place")?;
        threads.push(w);
    }
    let &[a, b] = threads.as_slice() else {
        return Err("a cloth has two threads".into());
    };
    let h = k.math(
        2.0,
        0.0,
        Math::Multiply,
        (a, "value"),
        Num::From(b, "value"),
    )?;
    let c = k.ramp(
        3.0,
        0.0,
        (h, "value"),
        &[(0.0, [0.035, 0.07, 0.13]), (1.0, [0.11, 0.22, 0.37])],
    )?;
    k.surface((c, "color"), "color")?;
    k.surface((h, "value"), "height")?;
    k.m.sheen = Vec3::new(0.35, 0.42, 0.5);
    k.m.roughness = 0.95;
    k.m.nodes.depth = 0.002;
    Ok(())
}

fn lacquer(k: &mut Kit) -> Result<(), String> {
    let e = k.node(1.0, 0.0, Kind::Facing, &[("power", Vec3::splat(1.6))])?;
    let c = k.ramp(
        2.0,
        0.0,
        (e, "value"),
        &[(0.0, [0.55, 0.018, 0.02]), (1.0, [0.09, 0.0, 0.03])],
    )?;
    k.surface((c, "color"), "color")?;
    let p = k.place(260.0, Vec3::ONE)?;
    let flakes = k.cells(1.0, 260.0, p, 320.0, 1.0)?;
    let s = k.node(2.0, 260.0, Kind::Split, &[])?;
    k.link((flakes, "color"), s, "from")?;
    let r = k.range(3.0, 260.0, (s, "x"), [0.0, 1.0, 0.25, 0.55])?;
    k.surface((r, "value"), "roughness")?;
    k.m.metallic = 0.75;
    k.m.coat = 1.0;
    k.m.coat_roughness = 0.02;
    Ok(())
}

fn lava(k: &mut Kit) -> Result<(), String> {
    let p = k.place(0.0, Vec3::ONE)?;
    let n = k.noise(1.0, 0.0, p, [2.0, 6.0, 0.55, 0.8])?;
    let d = k.math(2.0, 0.0, Math::Subtract, (n, "value"), Num::Is(0.5))?;
    let a = k.math(2.0, 200.0, Math::Absolute, (d, "value"), Num::Is(0.0))?;
    let glow = k.ramp(
        3.0,
        0.0,
        (a, "value"),
        &[
            (0.0, [1.0, 0.55, 0.12]),
            (0.004, [1.0, 0.16, 0.01]),
            (0.014, [0.22, 0.008, 0.0]),
            (0.03, [0.0; 3]),
        ],
    )?;
    k.surface((glow, "color"), "emission")?;
    let h = k.range(3.0, 260.0, (a, "value"), [0.0, 0.12, 0.0, 1.0])?;
    let fine = k.noise(2.0, 420.0, p, [14.0, 6.0, 0.65, 0.3])?;
    let both = k.math(
        3.0,
        480.0,
        Math::Add,
        (h, "value"),
        Num::From(fine, "value"),
    )?;
    k.surface((both, "value"), "height")?;
    k.m.base_color = Vec3::splat(0.018);
    k.m.roughness = 0.8;
    k.m.emission = Vec3::ONE;
    k.m.emission_strength = 4.0;
    k.m.nodes.depth = 0.03;
    Ok(())
}
