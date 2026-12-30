// SPDX-License-Identifier: MIT OR Apache-2.0
//! Materials worked out from nodes: small steps, each with numbers coming in and going out, that
//! say what a surface is like at each of its points.

mod catalog;
mod program;
mod steps;

pub use catalog::{
    fitting, kinds, surface_sockets, Blend, Kind, KindInfo, Math, Socket, SocketKind, Space, Stop,
    Wave, MAX_STOPS,
};
pub use program::{
    Out, Program, Shown, Spot, Step, Values, FIXED, MAX_CONSTS, MAX_PICTURES, MAX_REGISTERS,
    MAX_STEPS,
};
pub use steps::op;

use crate::material::ImageId;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Names a node in its material.
pub type NodeId = u32;

/// How many nodes a material can have.
pub const MAX_NODES: usize = 200;

/// Where the value of a socket comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The node.
    pub node: NodeId,
    /// Which of its outputs.
    pub out: String,
}

/// One step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Its own number.
    pub id: NodeId,
    /// What it does, with its settings.
    #[serde(flatten)]
    pub kind: Kind,
    /// Where it is drawn.
    #[serde(default)]
    pub at: Vec2,
    /// The numbers of its inputs that are not as they start.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, Vec3>,
    /// The inputs that come from other nodes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub links: BTreeMap<String, Link>,
}

impl Node {
    /// What an input is when nothing is linked to it.
    pub fn value(&self, socket: &Socket) -> Vec3 {
        self.values.get(socket.id).copied().unwrap_or(socket.value)
    }
}

/// The nodes of a material. What is linked to the surface takes the place of the material's own
/// number or picture for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graph {
    /// The nodes.
    pub nodes: Vec<Node>,
    /// What comes into the surface.
    pub surface: BTreeMap<String, Link>,
    /// Where the surface is drawn.
    pub at: Vec2,
    /// How many metres a relief of 1 stands out.
    pub depth: f32,
}

impl Default for Graph {
    fn default() -> Self {
        Graph {
            nodes: Vec::new(),
            surface: BTreeMap::new(),
            at: Vec2::ZERO,
            depth: 0.01,
        }
    }
}

impl Graph {
    /// Whether there is nothing in it.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Whether it is as it starts.
    pub fn is_plain(&self) -> bool {
        *self == Graph::default()
    }

    /// The node with that number.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The node with that number, to change it.
    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Whether something is linked to that part of the surface.
    pub fn gives(&self, out: Out) -> bool {
        self.surface.contains_key(out.id())
    }

    /// The pictures its nodes show.
    pub fn pictures(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.nodes.iter().filter_map(|n| match &n.kind {
            Kind::Picture { image, .. } => *image,
            _ => None,
        })
    }

    /// Gives its pictures other numbers, or takes them off where there is none.
    pub fn renumber(&mut self, new: impl Fn(ImageId) -> Option<ImageId>) {
        for n in &mut self.nodes {
            if let Kind::Picture { image, .. } = &mut n.kind {
                *image = image.and_then(&new);
            }
        }
    }

    /// Puts a node in, and returns its number.
    pub fn add(&mut self, kind: Kind, at: Vec2) -> Result<NodeId, String> {
        if self.nodes.len() >= MAX_NODES {
            return Err(format!("a material can have up to {MAX_NODES} nodes"));
        }
        let id = self.nodes.iter().map(|n| n.id).max().unwrap_or(0);
        let id = id.checked_add(1).ok_or("there are no numbers left")?;
        self.nodes.push(Node {
            id,
            kind,
            at,
            values: BTreeMap::new(),
            links: BTreeMap::new(),
        });
        Ok(id)
    }

    /// Takes nodes out, and what came from them.
    pub fn remove(&mut self, ids: &[NodeId]) {
        self.nodes.retain(|n| !ids.contains(&n.id));
        let keep = |l: &Link| !ids.contains(&l.node);
        self.surface.retain(|_, l| keep(l));
        for n in &mut self.nodes {
            n.links.retain(|_, l| keep(l));
        }
    }

    /// Links an output to an input; `to` is `None` for the surface.
    pub fn link(&mut self, from: Link, to: Option<NodeId>, input: &str) -> Result<(), String> {
        let source = self.node(from.node).ok_or("there is no such node")?;
        if !source.kind.info().outputs.iter().any(|s| s.id == from.out) {
            return Err(format!("the node has no output “{}”", from.out));
        }
        let Some(to) = to else {
            if !surface_sockets().iter().any(|s| s.id == input) {
                return Err(format!("the surface has no input “{input}”"));
            }
            self.surface.insert(input.to_owned(), from);
            return Ok(());
        };
        if self.leads_to(to, from.node) {
            return Err("the nodes would go round in a circle".into());
        }
        let node = self.node_mut(to).ok_or("there is no such node")?;
        if !node.kind.info().inputs.iter().any(|s| s.id == input) {
            return Err(format!("the node has no input “{input}”"));
        }
        node.links.insert(input.to_owned(), from);
        Ok(())
    }

    /// Whether `to` is `from` or gets something from it.
    fn leads_to(&self, from: NodeId, to: NodeId) -> bool {
        let mut seen = HashSet::new();
        let mut left = vec![to];
        while let Some(n) = left.pop() {
            if n == from {
                return true;
            }
            if seen.insert(n) {
                left.extend(
                    self.node(n)
                        .into_iter()
                        .flat_map(|n| n.links.values().map(|l| l.node)),
                );
            }
        }
        false
    }

    /// Makes one read from a file or a program sound: every link leads somewhere, none in a
    /// circle, and every number is one.
    pub fn tidy(&mut self) {
        self.nodes.truncate(MAX_NODES);
        let mut seen = HashSet::new();
        self.nodes.retain(|n| seen.insert(n.id));
        let place = |p: &mut Vec2| {
            *p = if p.is_finite() {
                p.clamp(Vec2::splat(-1e5), Vec2::splat(1e5))
            } else {
                Vec2::ZERO
            }
        };
        place(&mut self.at);
        self.depth = if self.depth.is_finite() {
            self.depth.clamp(-100.0, 100.0)
        } else {
            0.0
        };
        // Linked again one at a time, so that what would close a circle is left out.
        let surface = std::mem::take(&mut self.surface);
        let mut links = Vec::new();
        for n in &mut self.nodes {
            place(&mut n.at);
            n.kind.tidy();
            let inputs = n.kind.info().inputs;
            n.values.retain(|id, v| {
                let socket = inputs.iter().find(|s| s.id == id);
                *v = socket.map_or(*v, |s| s.tidy(*v));
                socket.is_some()
            });
            links.extend(std::mem::take(&mut n.links).into_iter().map(|l| (n.id, l)));
        }
        for (to, (input, from)) in links {
            let _ = self.link(from, Some(to), &input);
        }
        for (input, from) in surface {
            let _ = self.link(from, None, &input);
        }
    }

    /// Gets it ready to be worked out for the parts of the surface in `want` that it gives.
    pub fn compile(&self, want: &[Out]) -> Result<Program, String> {
        program::compile(self, want)
    }

    /// The same for one output of a node, to show what it does.
    pub fn compile_one(&self, link: &Link) -> Result<Program, String> {
        program::compile_one(self, link)
    }
}

#[cfg(test)]
mod tests;
