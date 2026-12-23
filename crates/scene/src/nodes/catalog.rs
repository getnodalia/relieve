// SPDX-License-Identifier: MIT OR Apache-2.0
//! The kinds of nodes there are, with what comes into and out of each.

use crate::material::{ImageId, Wrap};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// What goes through a socket. All are three numbers inside; a single number is three alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketKind {
    /// One number.
    Number,
    /// A colour, linear.
    Color,
    /// A place or a direction.
    Vector,
}

/// A way in or out of a node.
#[derive(Clone, Copy, Debug)]
pub struct Socket {
    /// Its name for files and programs.
    pub id: &'static str,
    /// Its name for people, in English.
    pub label: &'static str,
    /// What goes through.
    pub kind: SocketKind,
    /// What it is with nothing linked.
    pub value: Vec3,
    /// The least and the most it can be.
    pub range: [f32; 2],
    /// Where it is on the surface when nothing is linked and it has no number of its own.
    pub space: Option<Space>,
}

impl Socket {
    /// Brings a value into its range.
    pub fn tidy(&self, v: Vec3) -> Vec3 {
        if !v.is_finite() {
            return self.value;
        }
        let v = v.clamp(Vec3::splat(self.range[0]), Vec3::splat(self.range[1]));
        match self.kind {
            SocketKind::Number => Vec3::splat(v.x),
            _ => v,
        }
    }
}

const fn socket(
    id: &'static str,
    label: &'static str,
    kind: SocketKind,
    value: [f32; 3],
    range: [f32; 2],
) -> Socket {
    Socket {
        id,
        label,
        kind,
        value: Vec3::from_array(value),
        range,
        space: None,
    }
}

const fn number(id: &'static str, label: &'static str, v: f32, lo: f32, hi: f32) -> Socket {
    socket(id, label, SocketKind::Number, [v; 3], [lo, hi])
}

const fn color(id: &'static str, label: &'static str, v: [f32; 3]) -> Socket {
    socket(id, label, SocketKind::Color, v, [0.0, 1.0])
}

const fn vector(id: &'static str, label: &'static str, v: [f32; 3], most: f32) -> Socket {
    socket(id, label, SocketKind::Vector, v, [-most, most])
}

const fn place(space: Space) -> Socket {
    let mut s = vector("place", "Place", [0.0; 3], FAR);
    s.space = Some(space);
    s
}

const fn out(id: &'static str, label: &'static str, kind: SocketKind) -> Socket {
    socket(id, label, kind, [0.0; 3], [-FAR, FAR])
}

/// As far as a number goes.
const FAR: f32 = 1e6;
use SocketKind::{Color, Number, Vector};

/// How a point of the surface is named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Space {
    /// On the texture map.
    Map,
    /// In metres, from the origin of the object.
    #[default]
    Object,
    /// From 0 to 1 across the object.
    Whole,
    /// Where the surface looks to.
    Normal,
}

/// What a sum node does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Math {
    /// A + B.
    #[default]
    Add,
    /// A - B.
    Subtract,
    /// A × B.
    Multiply,
    /// A ÷ B; 0 when B is.
    Divide,
    /// A to the power of B; 0 for less than nothing.
    Power,
    /// The lesser.
    Least,
    /// The greater.
    Most,
    /// 1 if A is greater than B.
    Greater,
    /// What is left of A after taking B away as often as it goes.
    Remainder,
    /// A without its sign.
    Absolute,
    /// A rounded down.
    Floor,
    /// The part of A after the point.
    Fraction,
    /// The sine of A, in turns.
    Sine,
    /// The square root of A.
    Root,
    /// 1 - A.
    Invert,
}

impl Math {
    /// All of them with their names.
    pub const ALL: [(Math, &'static str, &'static str); 15] = [
        (Math::Add, "add", "Add"),
        (Math::Subtract, "subtract", "Subtract"),
        (Math::Multiply, "multiply", "Multiply"),
        (Math::Divide, "divide", "Divide"),
        (Math::Power, "power", "Power"),
        (Math::Least, "least", "Least"),
        (Math::Most, "most", "Most"),
        (Math::Greater, "greater", "Greater than"),
        (Math::Remainder, "remainder", "Remainder"),
        (Math::Absolute, "absolute", "Without sign"),
        (Math::Floor, "floor", "Round down"),
        (Math::Fraction, "fraction", "Fraction"),
        (Math::Sine, "sine", "Sine"),
        (Math::Root, "root", "Square root"),
        (Math::Invert, "invert", "Invert"),
    ];

    /// Whether it takes a second number.
    pub fn takes_two(self) -> bool {
        (self as u32) < Math::Absolute as u32
    }
}

/// How two colours are put together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blend {
    /// The second over the first.
    #[default]
    Mix,
    /// The sum.
    Add,
    /// The difference, not below black.
    Subtract,
    /// One through the other.
    Multiply,
    /// Both shone on a screen.
    Screen,
    /// Dark gets darker and light lighter.
    Overlay,
    /// The darker of each.
    Darken,
    /// The lighter of each.
    Lighten,
    /// How far apart they are.
    Difference,
}

impl Blend {
    /// All of them with their names.
    pub const ALL: [(Blend, &'static str, &'static str); 9] = [
        (Blend::Mix, "mix", "Mix"),
        (Blend::Add, "add", "Add"),
        (Blend::Subtract, "subtract", "Subtract"),
        (Blend::Multiply, "multiply", "Multiply"),
        (Blend::Screen, "screen", "Screen"),
        (Blend::Overlay, "overlay", "Overlay"),
        (Blend::Darken, "darken", "Darken"),
        (Blend::Lighten, "lighten", "Lighten"),
        (Blend::Difference, "difference", "Difference"),
    ];
}

/// The way waves go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Wave {
    /// Along X.
    #[default]
    Bands,
    /// Around Z, as the rings of a tree.
    Rings,
}

/// A colour of a ramp.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// Where, from 0 to 1.
    pub at: f32,
    /// Which.
    pub color: Vec3,
}

/// How many colours a ramp can have.
pub const MAX_STOPS: usize = 8;

/// What a node does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Kind {
    /// Where the point is.
    Place {
        /// Told how.
        #[serde(default)]
        space: Space,
    },
    /// Moves, turns and scales a place.
    Move,
    /// A number.
    Value,
    /// A colour.
    Color,
    /// How much the surface looks away from the eye.
    Facing,
    /// A picture.
    Picture {
        /// Which.
        #[serde(default)]
        image: Option<ImageId>,
        /// What happens past its edges.
        #[serde(default)]
        wrap: [Wrap; 2],
        /// Shows its pixels as squares.
        #[serde(default)]
        nearest: bool,
        /// Whether it holds numbers and not colours.
        #[serde(default)]
        data: bool,
    },
    /// Clouds.
    Noise,
    /// Cells, as of a skin or a stone wall.
    Cells,
    /// Cubes of two colours.
    Checker,
    /// A wall.
    Bricks,
    /// Bands or rings.
    Waves {
        /// Which.
        #[serde(default)]
        shape: Wave,
    },
    /// From 0 to 1 along X, or from the middle outwards.
    Gradient {
        /// From the middle.
        #[serde(default)]
        round: bool,
    },
    /// A sum.
    Math {
        /// Which.
        #[serde(default)]
        how: Math,
    },
    /// Two colours put together.
    Mix {
        /// How.
        #[serde(default)]
        how: Blend,
    },
    /// Colours along a number.
    Ramp {
        /// Two or more, in order.
        #[serde(default = "two_stops")]
        stops: Vec<Stop>,
        /// Goes softly from one to the next.
        #[serde(default)]
        soft: bool,
    },
    /// Stretches a number from one range to another.
    Range,
    /// Hue, saturation, brightness and contrast.
    Adjust,
    /// A colour or place taken apart.
    Split,
    /// Three numbers put together.
    Join,
}

fn two_stops() -> Vec<Stop> {
    [(0.0, Vec3::ZERO), (1.0, Vec3::ONE)]
        .map(|(at, color)| Stop { at, color })
        .to_vec()
}

/// What there is to know of a kind.
#[derive(Clone, Copy, Debug)]
pub struct KindInfo {
    /// Its name for files and programs.
    pub id: &'static str,
    /// Its name for people, in English.
    pub label: &'static str,
    /// The group it is listed under.
    pub group: &'static str,
    /// What comes in.
    pub inputs: &'static [Socket],
    /// What goes out.
    pub outputs: &'static [Socket],
}

const COLOR_OUT: &[Socket] = &[out("color", "Color", Color)];
const VALUE_OUT: &[Socket] = &[out("value", "Value", Number)];
const PLACE_OUT: &[Socket] = &[out("place", "Place", Vector)];
const DARK: [f32; 3] = [0.05; 3];
const PALE: [f32; 3] = [0.8; 3];

const INFO: &[KindInfo] = &[
    KindInfo {
        id: "place",
        label: "Place",
        group: "Start",
        inputs: &[],
        outputs: PLACE_OUT,
    },
    KindInfo {
        id: "move",
        label: "Move",
        group: "Change",
        inputs: &[
            place(Space::Object),
            vector("move", "Location", [0.0; 3], FAR),
            vector("turn", "Rotation", [0.0; 3], 36000.0),
            vector("scale", "Scale", [1.0; 3], 1e4),
        ],
        outputs: PLACE_OUT,
    },
    KindInfo {
        id: "value",
        label: "Value",
        group: "Start",
        inputs: &[number("value", "Value", 0.5, -FAR, FAR)],
        outputs: VALUE_OUT,
    },
    KindInfo {
        id: "color",
        label: "Color",
        group: "Start",
        inputs: &[color("color", "Color", [0.6; 3])],
        outputs: COLOR_OUT,
    },
    KindInfo {
        id: "facing",
        label: "Rim",
        group: "Start",
        inputs: &[number("power", "Sharpness", 3.0, 0.1, 20.0)],
        outputs: VALUE_OUT,
    },
    KindInfo {
        id: "picture",
        label: "Picture",
        group: "Pattern",
        inputs: &[place(Space::Map)],
        outputs: &[
            out("color", "Color", Color),
            out("alpha", "Opacity", Number),
        ],
    },
    KindInfo {
        id: "noise",
        label: "Noise",
        group: "Pattern",
        inputs: &[
            place(Space::Object),
            number("scale", "Scale", 5.0, 0.0, 1e4),
            number("detail", "Detail", 3.0, 0.0, 8.0),
            number("rough", "Roughness", 0.5, 0.0, 1.0),
            number("warp", "Distortion", 0.0, 0.0, 10.0),
        ],
        outputs: &[out("value", "Value", Number), out("color", "Color", Color)],
    },
    KindInfo {
        id: "cells",
        label: "Cells",
        group: "Pattern",
        inputs: &[
            place(Space::Object),
            number("scale", "Scale", 5.0, 0.0, 1e4),
            number("random", "Disorder", 1.0, 0.0, 1.0),
        ],
        outputs: &[
            out("value", "Distance", Number),
            out("edge", "Border", Number),
            out("color", "Color", Color),
        ],
    },
    KindInfo {
        id: "checker",
        label: "Checker",
        group: "Pattern",
        inputs: &[
            place(Space::Object),
            number("scale", "Scale", 5.0, 0.0, 1e4),
            color("a", "First color", PALE),
            color("b", "Second color", DARK),
        ],
        outputs: &[out("color", "Color", Color), out("value", "Value", Number)],
    },
    KindInfo {
        id: "bricks",
        label: "Bricks",
        group: "Pattern",
        inputs: &[
            place(Space::Map),
            number("scale", "Scale", 5.0, 0.0, 1e4),
            number("width", "Width", 0.5, 0.01, 100.0),
            number("height", "Height", 0.25, 0.01, 100.0),
            number("gap", "Joint", 0.02, 0.0, 1.0),
            color("a", "First color", [0.42, 0.13, 0.07]),
            color("b", "Second color", [0.23, 0.06, 0.035]),
            color("joint", "Joint color", [0.5, 0.47, 0.42]),
        ],
        outputs: &[out("color", "Color", Color), out("value", "Joint", Number)],
    },
    KindInfo {
        id: "waves",
        label: "Waves",
        group: "Pattern",
        inputs: &[
            place(Space::Object),
            number("scale", "Scale", 5.0, 0.0, 1e4),
            number("warp", "Distortion", 0.0, 0.0, 100.0),
            number("detail", "Detail", 2.0, 0.0, 8.0),
        ],
        outputs: VALUE_OUT,
    },
    KindInfo {
        id: "gradient",
        label: "Gradient",
        group: "Pattern",
        inputs: &[place(Space::Whole)],
        outputs: VALUE_OUT,
    },
    KindInfo {
        id: "math",
        label: "Math",
        group: "Change",
        inputs: &[
            number("a", "A", 0.5, -FAR, FAR),
            number("b", "B", 0.5, -FAR, FAR),
        ],
        outputs: VALUE_OUT,
    },
    KindInfo {
        id: "mix",
        label: "Mix",
        group: "Change",
        inputs: &[
            number("amount", "Amount", 0.5, 0.0, 1.0),
            color("a", "First color", DARK),
            color("b", "Second color", PALE),
        ],
        outputs: COLOR_OUT,
    },
    KindInfo {
        id: "ramp",
        label: "Color ramp",
        group: "Change",
        inputs: &[number("value", "Value", 0.5, -FAR, FAR)],
        outputs: COLOR_OUT,
    },
    KindInfo {
        id: "range",
        label: "Range",
        group: "Change",
        inputs: &[
            number("value", "Value", 0.5, -FAR, FAR),
            number("from", "From", 0.0, -FAR, FAR),
            number("to", "To", 1.0, -FAR, FAR),
            number("low", "New from", 0.0, -FAR, FAR),
            number("high", "New to", 1.0, -FAR, FAR),
        ],
        outputs: VALUE_OUT,
    },
    KindInfo {
        id: "adjust",
        label: "Adjust color",
        group: "Change",
        inputs: &[
            color("color", "Color", [0.6; 3]),
            number("hue", "Hue", 0.0, -0.5, 0.5),
            number("saturation", "Saturation", 1.0, 0.0, 4.0),
            number("brightness", "Brightness", 1.0, 0.0, 10.0),
            number("contrast", "Contrast", 1.0, 0.0, 10.0),
        ],
        outputs: COLOR_OUT,
    },
    KindInfo {
        id: "split",
        label: "Split",
        group: "Change",
        inputs: &[vector("from", "Color or place", [0.0; 3], FAR)],
        outputs: &[
            out("x", "X or red", Number),
            out("y", "Y or green", Number),
            out("z", "Z or blue", Number),
        ],
    },
    KindInfo {
        id: "join",
        label: "Join",
        group: "Change",
        inputs: &[
            number("x", "X or red", 0.0, -FAR, FAR),
            number("y", "Y or green", 0.0, -FAR, FAR),
            number("z", "Z or blue", 0.0, -FAR, FAR),
        ],
        outputs: &[out("to", "Color or place", Vector)],
    },
];

const SURFACE: &[Socket] = &[
    color("color", "Color", [0.6; 3]),
    number("metallic", "Metal", 0.0, 0.0, 1.0),
    number("roughness", "Roughness", 0.5, 0.0, 1.0),
    number("alpha", "Opacity", 1.0, 0.0, 1.0),
    number("height", "Relief", 0.0, -FAR, FAR),
    number("coat", "Varnish", 0.0, 0.0, 1.0),
    number("coatRoughness", "Varnish roughness", 0.05, 0.0, 1.0),
    color("sheen", "Sheen", [0.0; 3]),
    color("emission", "Glow", [0.0; 3]),
];

/// Every kind there is.
pub fn kinds() -> &'static [KindInfo] {
    INFO
}

/// The input that suits what comes out of a node best: one of its kind, or the first.
pub fn fitting(inputs: &'static [Socket], what: SocketKind) -> Option<&'static Socket> {
    let same = inputs.iter().find(|s| s.kind == what);
    same.or_else(|| inputs.iter().find(|s| s.space.is_none()))
        .or(inputs.first())
}

/// What comes into the surface.
pub fn surface_sockets() -> &'static [Socket] {
    SURFACE
}

impl Kind {
    /// The kind of that name, as it starts.
    pub fn named(id: &str) -> Option<Kind> {
        Some(match id {
            "place" => Kind::Place {
                space: Space::default(),
            },
            "move" => Kind::Move,
            "value" => Kind::Value,
            "color" => Kind::Color,
            "facing" => Kind::Facing,
            "picture" => Kind::Picture {
                image: None,
                wrap: [Wrap::Repeat; 2],
                nearest: false,
                data: false,
            },
            "noise" => Kind::Noise,
            "cells" => Kind::Cells,
            "checker" => Kind::Checker,
            "bricks" => Kind::Bricks,
            "waves" => Kind::Waves {
                shape: Wave::default(),
            },
            "gradient" => Kind::Gradient { round: false },
            "math" => Kind::Math {
                how: Math::default(),
            },
            "mix" => Kind::Mix {
                how: Blend::default(),
            },
            "ramp" => Kind::Ramp {
                stops: two_stops(),
                soft: false,
            },
            "range" => Kind::Range,
            "adjust" => Kind::Adjust,
            "split" => Kind::Split,
            "join" => Kind::Join,
            _ => return None,
        })
    }

    /// What there is to know of it.
    pub fn info(&self) -> &'static KindInfo {
        let i = match self {
            Kind::Place { .. } => 0,
            Kind::Move => 1,
            Kind::Value => 2,
            Kind::Color => 3,
            Kind::Facing => 4,
            Kind::Picture { .. } => 5,
            Kind::Noise => 6,
            Kind::Cells => 7,
            Kind::Checker => 8,
            Kind::Bricks => 9,
            Kind::Waves { .. } => 10,
            Kind::Gradient { .. } => 11,
            Kind::Math { .. } => 12,
            Kind::Mix { .. } => 13,
            Kind::Ramp { .. } => 14,
            Kind::Range => 15,
            Kind::Adjust => 16,
            Kind::Split => 17,
            Kind::Join => 18,
        };
        // As many as there are kinds: a test goes through them all.
        INFO.get(i).unwrap_or(&INFO[0])
    }

    pub(super) fn tidy(&mut self) {
        if let Kind::Ramp { stops, .. } = self {
            stops.truncate(MAX_STOPS);
            for s in stops.iter_mut() {
                s.at = if s.at.is_finite() {
                    s.at.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                s.color = if s.color.is_finite() {
                    s.color.clamp(Vec3::ZERO, Vec3::splat(1.0))
                } else {
                    Vec3::ZERO
                };
            }
            stops.sort_by(|a, b| a.at.total_cmp(&b.at));
            if stops.is_empty() {
                *stops = two_stops();
            }
        }
    }
}
