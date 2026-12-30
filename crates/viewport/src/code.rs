// SPDX-License-Identifier: MIT OR Apache-2.0
//! The nodes of a material as the shader reads them; `nodes.wgsl` says how they are laid out.

use relieve_scene::nodes::{op, Out, Program, Shown};
use relieve_scene::Material;

/// For a part of the surface that no node gives.
const NOTHING: u32 = u32::MAX;
/// Where the steps begin.
const HEAD: usize = 5;

pub(crate) struct Code {
    pub words: Vec<[u32; 4]>,
    pub pictures: Vec<Shown>,
}

impl Code {
    /// `None` if the material has no nodes that change it, or they cannot be used.
    pub fn new(m: &Material) -> Option<Code> {
        if m.nodes.surface.is_empty() {
            return None;
        }
        let rest: Vec<Out> = Out::ALL.into_iter().filter(|o| *o != Out::Height).collect();
        let main = m.nodes.compile(&rest).ok()?;
        let relief = m.nodes.compile(&[Out::Height]).ok()?;
        let mut pictures = main.pictures.clone();
        let mut words = vec![[NOTHING; 4]; HEAD];
        for (o, a) in &main.outs {
            let i = Out::ALL.iter().position(|p| p == o)?;
            words[2 + i / 4][i % 4] = *a;
        }
        let first = words.len() as u32;
        steps(&main, &mut pictures, &mut words);
        let second = words.len() as u32;
        // Without anything to stand out there is nothing to work out.
        let height = relief.outs.first().filter(|_| m.nodes.depth != 0.0);
        if height.is_some() {
            steps(&relief, &mut pictures, &mut words);
        }
        let fixed = words.len() as u32;
        words[0] = [first, main.steps.len() as u32, second, 0];
        words[1] = [
            fixed,
            fixed + main.consts.len() as u32,
            height.map_or(NOTHING, |h| h.1),
            0,
        ];
        if height.is_some() {
            words[0][3] = relief.steps.len() as u32;
        }
        let all = main.consts.iter().chain(&relief.consts);
        words.extend(all.map(|c| c.to_array().map(f32::to_bits)));
        Some(Code { words, pictures })
    }
}

fn steps(p: &Program, pictures: &mut Vec<Shown>, words: &mut Vec<[u32; 4]>) {
    for s in &p.steps {
        let mut mode = s.mode;
        if s.op == op::PICTURE {
            // Its place among those of both programs.
            if let Some(shown) = p.pictures.get((mode & 255) as usize) {
                let i = pictures.iter().position(|q| q == shown);
                let i = i.unwrap_or_else(|| {
                    pictures.push(*shown);
                    pictures.len() - 1
                });
                mode = mode & !255 | i as u32;
            }
        }
        let [a, b, c, d, e, f, g, h] = s.args;
        words.extend([[s.op, mode, s.out, 0], [a, b, c, d], [e, f, g, h]]);
    }
}
