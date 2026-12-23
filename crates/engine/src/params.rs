// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reading the parameters of a command, which come from anywhere.

use crate::EngineError;
use glam::{Vec2, Vec3};
use relieve_scene::Unit;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// The parameters of a command.
#[derive(Clone, Copy, Debug)]
pub struct Params<'a>(pub &'a Value);

type Got<T> = Result<T, EngineError>;

fn wrong<T>(name: &str, want: &str, got: &Value) -> Got<T> {
    Err(EngineError(format!("“{name}” must be {want}, not {got}")))
}

impl<'a> Params<'a> {
    /// The value, unless it is missing or null.
    pub fn get(&self, name: &str) -> Option<&'a Value> {
        self.0.get(name).filter(|v| !v.is_null())
    }

    /// A finite number, if there is one.
    pub fn number(&self, name: &str) -> Got<Option<f32>> {
        match self.get(name) {
            None => Ok(None),
            Some(v) => match v.as_f64().map(|n| n as f32).filter(|n| n.is_finite()) {
                Some(n) => Ok(Some(n)),
                None => wrong(name, "a number", v),
            },
        }
    }

    /// A finite number, or `or`.
    pub fn f32(&self, name: &str, or: f32) -> Got<f32> {
        Ok(self.number(name)?.unwrap_or(or))
    }

    /// A number greater than zero, or `or`.
    pub fn size(&self, name: &str, or: f32) -> Got<f32> {
        match self.f32(name, or)? {
            n if n > 0.0 && n <= 1e6 => Ok(n),
            n => wrong(name, "greater than 0 and at most 1000000", &n.into()),
        }
    }

    /// A whole number from `lo` to `hi`, or `or`.
    pub fn count(&self, name: &str, or: u32, lo: u32, hi: u32) -> Got<u32> {
        match self.get(name) {
            None => Ok(or),
            Some(v) => match v.as_u64() {
                Some(n) if n >= u64::from(lo) && n <= u64::from(hi) => Ok(n as u32),
                _ => wrong(name, &format!("a whole number from {lo} to {hi}"), v),
            },
        }
    }

    /// Yes or no, or `or`.
    pub fn flag(&self, name: &str, or: bool) -> Got<bool> {
        match self.get(name) {
            None => Ok(or),
            Some(Value::Bool(b)) => Ok(*b),
            Some(v) => wrong(name, "true or false", v),
        }
    }

    /// A text, if there is one.
    pub fn text(&self, name: &str) -> Got<Option<&'a str>> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(v) => wrong(name, "a text", v),
        }
    }

    /// A text that must be there.
    pub fn need_text(&self, name: &str) -> Got<&'a str> {
        self.text(name)?
            .filter(|t| !t.is_empty())
            .ok_or_else(|| EngineError(format!("give “{name}”")))
    }

    /// One of a few words, or the first.
    pub fn choice(&self, name: &str, of: &[&'static str]) -> Got<&'static str> {
        let Some(t) = self.text(name)? else {
            return Ok(of.first().copied().unwrap_or(""));
        };
        match of.iter().find(|o| **o == t) {
            Some(o) => Ok(o),
            None => wrong(name, &format!("one of {}", of.join(", ")), &t.into()),
        }
    }

    fn numbers<const N: usize>(&self, name: &str, says: &str) -> Got<Option<[f32; N]>> {
        let Some(v) = self.get(name) else {
            return Ok(None);
        };
        let list: Option<Vec<f32>> = v.as_array().and_then(|a| {
            a.iter()
                .map(|n| n.as_f64().map(|n| n as f32).filter(|n| n.is_finite()))
                .collect()
        });
        match list.and_then(|l| <[f32; N]>::try_from(l).ok()) {
            Some(n) => Ok(Some(n)),
            None => wrong(name, says, v),
        }
    }

    /// A unit of length by its sign.
    pub fn unit(&self, name: &str) -> Got<Option<Unit>> {
        let Some(t) = self.text(name)? else {
            return Ok(None);
        };
        match Unit::ALL.into_iter().find(|u| u.sign() == t) {
            Some(u) => Ok(Some(u)),
            None => Err(EngineError(format!(
                "“{name}” must be one of mm, cm, m, in, ft"
            ))),
        }
    }

    /// Two finite numbers, if there are.
    pub fn vec2(&self, name: &str) -> Got<Option<Vec2>> {
        let n = self.numbers::<2>(name, "two numbers, as [u, v]")?;
        Ok(n.map(Vec2::from))
    }

    /// Three finite numbers, if there are.
    pub fn vec3(&self, name: &str) -> Got<Option<Vec3>> {
        let n = self.numbers::<3>(name, "three numbers, as [x, y, z]")?;
        Ok(n.map(Vec3::from))
    }

    /// A list of whole numbers, which must be there.
    pub fn indices(&self, name: &str) -> Got<Vec<u32>> {
        let Some(v) = self.get(name) else {
            return Err(EngineError(format!("give “{name}”")));
        };
        let list: Option<Vec<u32>> = v.as_array().and_then(|a| {
            a.iter()
                .map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect()
        });
        list.map_or_else(|| wrong(name, "a list of whole numbers", v), Ok)
    }
}

/// `value` with the fields that `patch` names changed. A field that is not there is an error.
pub fn patched<T: Serialize + DeserializeOwned>(value: &T, patch: &Value, skip: &[&str]) -> Got<T> {
    let bad = |e: serde_json::Error| EngineError(format!("a setting is wrong: {e}"));
    let mut v = serde_json::to_value(value).map_err(bad)?;
    let known: Vec<String> = v
        .as_object()
        .map(|o| o.keys().filter(|k| *k != "id").cloned().collect())
        .unwrap_or_default();
    for (k, new) in patch.as_object().into_iter().flatten() {
        if skip.contains(&k.as_str()) {
            continue;
        }
        if !known.contains(k) {
            return Err(EngineError(format!(
                "there is no setting “{k}”; there are {}",
                known.join(", ")
            )));
        }
        v[k.as_str()] = new.clone();
    }
    serde_json::from_value(v).map_err(bad)
}
