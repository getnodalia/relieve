// SPDX-License-Identifier: MIT OR Apache-2.0
//! Nodes put in the order they are worked out in, as a flat list that the render and the view
//! both run.

use super::catalog::{Kind, Socket, SocketKind, Space};
use super::steps::{self, op};
use super::{Graph, Link, NodeId};
use crate::material::{ImageId, Wrap};
use glam::{Vec2, Vec3, Vec4};
use std::collections::HashMap;

/// The most steps a program can have.
pub const MAX_STEPS: usize = 512;
/// The most numbers it can hold at a time.
pub const MAX_REGISTERS: usize = 48;
/// The most fixed numbers it can have.
pub const MAX_CONSTS: usize = 2048;
/// The most pictures it can show.
pub const MAX_PICTURES: usize = 8;
/// Marks an argument as one of the fixed numbers.
pub const FIXED: u32 = 1 << 16;

/// A part of the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Out {
    /// Its colour.
    Color,
    /// How much of a metal it is.
    Metallic,
    /// How rough.
    Roughness,
    /// How much it covers.
    Alpha,
    /// How far it stands out, as a share of the depth of the relief.
    Height,
    /// How much varnish it has.
    Coat,
    /// How rough the varnish is.
    CoatRoughness,
    /// The colour of its fuzz.
    Sheen,
    /// What it gives off.
    Emission,
}

impl Out {
    /// All of them, in the order of the inputs of the surface.
    pub const ALL: [Out; 9] = [
        Out::Color,
        Out::Metallic,
        Out::Roughness,
        Out::Alpha,
        Out::Height,
        Out::Coat,
        Out::CoatRoughness,
        Out::Sheen,
        Out::Emission,
    ];

    /// The name of that input.
    pub fn id(self) -> &'static str {
        match self {
            Out::Color => "color",
            Out::Metallic => "metallic",
            Out::Roughness => "roughness",
            Out::Alpha => "alpha",
            Out::Height => "height",
            Out::Coat => "coat",
            Out::CoatRoughness => "coatRoughness",
            Out::Sheen => "sheen",
            Out::Emission => "emission",
        }
    }
}

/// One step: what to do, how, where to leave it and what to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// One of [`op`].
    pub op: u32,
    /// How, which depends on what.
    pub mode: u32,
    /// The register it leaves its value in.
    pub out: u32,
    /// Registers, or fixed numbers when marked with [`FIXED`].
    pub args: [u32; 8],
}

/// A picture that a program shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// Which.
    pub image: ImageId,
    /// Past its edges.
    pub wrap: [Wrap; 2],
    /// Its pixels as squares.
    pub nearest: bool,
    /// Numbers, not colours.
    pub data: bool,
}

/// Where on the surface it is worked out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    /// On the texture map.
    pub uv: Vec2,
    /// In the measure of the object.
    pub object: Vec3,
    /// From 0 to 1 across the object.
    pub whole: Vec3,
    /// Where the surface looks to, in the object.
    pub normal: Vec3,
    /// The cosine of the angle with the direction of the eye.
    pub facing: f32,
}

/// Nodes ready to be worked out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// In order.
    pub steps: Vec<Step>,
    /// The fixed numbers.
    pub consts: Vec<Vec4>,
    /// The pictures.
    pub pictures: Vec<Shown>,
    /// What it gives, and the argument it is in.
    pub outs: Vec<(Out, u32)>,
}

/// What a program held at the end.
pub struct Values<'a> {
    program: &'a Program,
    registers: [Vec3; MAX_REGISTERS],
}

impl Values<'_> {
    /// That part of the surface, if the program gives it.
    pub fn get(&self, out: Out) -> Option<Vec3> {
        let a = self.program.outs.iter().find(|o| o.0 == out)?.1;
        Some(steps::take(&self.registers, &self.program.consts, a))
    }
}

impl Program {
    /// Whether it gives nothing.
    pub fn is_empty(&self) -> bool {
        self.outs.is_empty()
    }

    /// Whether it gives that.
    pub fn gives(&self, out: Out) -> bool {
        self.outs.iter().any(|o| o.0 == out)
    }

    /// Works it out at a spot. `picture` gives the colour of one of the pictures there.
    pub fn run(&self, spot: &Spot, picture: impl Fn(&Shown, Vec2) -> Vec4) -> Values<'_> {
        let mut registers = [Vec3::ZERO; MAX_REGISTERS];
        for s in &self.steps {
            let v = steps::step(s, &registers, &self.consts, spot, |i, uv| {
                self.pictures.get(i).map_or(Vec4::ONE, |p| picture(p, uv))
            });
            if let Some(r) = registers.get_mut(s.out as usize) {
                *r = v;
            }
        }
        Values {
            program: self,
            registers,
        }
    }
}

struct Maker<'a> {
    graph: &'a Graph,
    program: Program,
    done: HashMap<(NodeId, &'static str), u32>,
    places: HashMap<Space, u32>,
}

/// While it is made, each step has a register of its own; `settle` shares them out.
impl Maker<'_> {
    fn fixed(&mut self, v: Vec4) -> Result<u32, String> {
        let i = self.program.consts.len();
        if i >= MAX_CONSTS {
            return Err("the nodes have too many numbers".into());
        }
        self.program.consts.push(v);
        Ok(i as u32 | FIXED)
    }

    fn put(&mut self, op: u32, mode: u32, args: &[u32]) -> Result<u32, String> {
        let i = self.program.steps.len();
        if i >= MAX_STEPS {
            return Err("the nodes take too many steps".into());
        }
        let mut all = [FIXED; 8];
        for (to, a) in all.iter_mut().zip(args) {
            *to = *a;
        }
        self.program.steps.push(Step {
            op,
            mode,
            out: i as u32,
            args: all,
        });
        Ok(i as u32)
    }

    fn place(&mut self, space: Space) -> Result<u32, String> {
        if let Some(r) = self.places.get(&space) {
            return Ok(*r);
        }
        let r = self.put(op::PLACE, space as u32, &[])?;
        self.places.insert(space, r);
        Ok(r)
    }

    /// What comes through a link, as the kind that is wanted.
    fn linked(&mut self, l: &Link, want: SocketKind) -> Result<u32, String> {
        let node = self.graph.node(l.node).ok_or("a link leads nowhere")?;
        let outputs = node.kind.info().outputs;
        let out = outputs.iter().find(|s| s.id == l.out);
        let out = out.ok_or("a link leads nowhere")?;
        let r = self.output(node.id, out)?;
        match (out.kind, want) {
            (SocketKind::Color, SocketKind::Number) => self.put(op::GRAY, 0, &[r]),
            (SocketKind::Vector, SocketKind::Number) => self.put(op::AVERAGE, 0, &[r]),
            _ => Ok(r),
        }
    }

    fn output(&mut self, id: NodeId, out: &'static Socket) -> Result<u32, String> {
        if let Some(r) = self.done.get(&(id, out.id)) {
            return Ok(*r);
        }
        let node = self.graph.node(id).ok_or("a link leads nowhere")?;
        let info = node.kind.info();
        let mut a = Vec::with_capacity(8);
        for s in info.inputs {
            a.push(match (node.links.get(s.id), s.space) {
                (Some(l), _) => self.linked(l, s.kind)?,
                (None, Some(space)) => self.place(space)?,
                (None, None) => self.fixed(s.tidy(node.value(s)).extend(0.0))?,
            });
        }
        let which = info.outputs.iter().position(|s| s.id == out.id);
        let which = which.unwrap_or(0) as u32;
        let first = a.first().copied().unwrap_or(FIXED);
        let r = match &node.kind {
            Kind::Place { space } => self.place(*space)?,
            Kind::Move => self.put(op::MOVE, 0, &a)?,
            Kind::Value | Kind::Color => first,
            Kind::Facing => self.put(op::FACING, 0, &a)?,
            Kind::Picture { image: None, .. } => self.fixed(Vec4::ONE)?,
            Kind::Picture {
                image: Some(image),
                wrap,
                nearest,
                data,
            } => {
                let p = Shown {
                    image: *image,
                    wrap: *wrap,
                    nearest: *nearest,
                    data: *data,
                };
                let all = &mut self.program.pictures;
                let i = all.iter().position(|q| *q == p).unwrap_or(all.len());
                if i >= MAX_PICTURES {
                    return Err(format!(
                        "the nodes of a material can show up to {MAX_PICTURES} pictures"
                    ));
                }
                if i == all.len() {
                    all.push(p);
                }
                self.put(op::PICTURE, i as u32 | which << 8, &a)?
            }
            Kind::Noise => self.put(op::NOISE, which, &a)?,
            Kind::Cells => self.put(op::CELLS, which, &a)?,
            Kind::Checker => self.put(op::CHECKER, which, &a)?,
            Kind::Bricks => self.put(op::BRICKS, which, &a)?,
            Kind::Waves { shape } => self.put(op::WAVES, *shape as u32, &a)?,
            Kind::Gradient { round } => self.put(op::GRADIENT, u32::from(*round), &a)?,
            Kind::Math { how } => self.put(op::MATH, *how as u32, &a)?,
            Kind::Mix { how } => self.put(op::MIX, *how as u32, &a)?,
            Kind::Ramp { stops, soft } => {
                let mut from = FIXED;
                for (i, s) in stops.iter().enumerate() {
                    let r = self.fixed(s.color.extend(s.at))?;
                    if i == 0 {
                        from = r;
                    }
                }
                let mode = stops.len() as u32 | u32::from(*soft) << 8;
                self.put(op::RAMP, mode, &[first, from])?
            }
            Kind::Range => self.put(op::RANGE, 0, &a)?,
            Kind::Adjust => self.put(op::ADJUST, 0, &a)?,
            Kind::Split => self.put(op::SPLIT, which, &a)?,
            Kind::Join => self.put(op::JOIN, 0, &a)?,
        };
        self.done.insert((id, out.id), r);
        Ok(r)
    }

    /// Shares the registers out, so that one is used again once nothing more is taken from it.
    fn settle(mut self) -> Result<Program, String> {
        let p = &mut self.program;
        let mut last = vec![0usize; p.steps.len()];
        for (i, s) in p.steps.iter().enumerate() {
            for a in s.args.iter().filter(|a| **a & FIXED == 0) {
                last[*a as usize] = i;
            }
        }
        for (_, a) in p.outs.iter().filter(|o| o.1 & FIXED == 0) {
            last[*a as usize] = usize::MAX;
        }
        let mut free: Vec<u32> = (0..MAX_REGISTERS as u32).rev().collect();
        let mut is = vec![0u32; p.steps.len()];
        for i in 0..p.steps.len() {
            let mut args = p.steps[i].args;
            for a in args.iter_mut().filter(|a| **a & FIXED == 0) {
                let from = *a as usize;
                *a = is[from];
                if last[from] == i {
                    // Only once, though it may be taken twice in the same step.
                    last[from] = usize::MAX - 1;
                    free.push(is[from]);
                }
            }
            is[i] = free
                .pop()
                .ok_or("the nodes hold too many values at a time")?;
            p.steps[i].args = args;
            p.steps[i].out = is[i];
        }
        for (_, a) in p.outs.iter_mut().filter(|o| o.1 & FIXED == 0) {
            *a = is[*a as usize];
        }
        Ok(self.program)
    }
}

fn maker(graph: &Graph) -> Maker<'_> {
    Maker {
        graph,
        // What a missing argument is.
        program: Program {
            consts: vec![Vec4::ZERO],
            ..Program::default()
        },
        done: HashMap::new(),
        places: HashMap::new(),
    }
}

pub(super) fn compile(graph: &Graph, want: &[Out]) -> Result<Program, String> {
    let mut m = maker(graph);
    for (out, socket) in Out::ALL.iter().zip(super::surface_sockets()) {
        if let Some(l) = graph.surface.get(out.id()).filter(|_| want.contains(out)) {
            let a = m.linked(l, socket.kind)?;
            m.program.outs.push((*out, a));
        }
    }
    m.settle()
}

pub(super) fn compile_one(graph: &Graph, link: &Link) -> Result<Program, String> {
    let mut m = maker(graph);
    let a = m.linked(link, SocketKind::Vector)?;
    m.program.outs.push((Out::Color, a));
    m.settle()
}
