// SPDX-License-Identifier: MIT OR Apache-2.0
//! The words of the interface. English is the key; the rest are in tables beside this file.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static IN_SPANISH: AtomicBool = AtomicBool::new(false);

/// Each line is an English text and its Spanish one, with a tab between them, in order.
const TABLE: &str = include_str!("es.tsv");

fn spanish() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| TABLE.lines().filter_map(|l| l.split_once('\t')).collect())
}

/// Speaks the language with that code, or the system's if it is empty.
pub fn choose(code: &str) {
    let of = match code {
        "" => sys_locale::get_locale().unwrap_or_default(),
        c => c.to_owned(),
    };
    IN_SPANISH.store(of.to_lowercase().starts_with("es"), Ordering::Relaxed);
}

pub fn is_spanish() -> bool {
    IN_SPANISH.load(Ordering::Relaxed)
}

/// A text of the interface in the chosen language.
pub fn tr(text: &str) -> String {
    if IN_SPANISH.load(Ordering::Relaxed) {
        if let Some(t) = spanish().get(text) {
            return (*t).to_owned();
        }
    }
    text.to_owned()
}

/// The same with each `{}` filled in, in order.
pub fn trf(text: &str, with: &[&str]) -> String {
    with.iter().fold(tr(text), |t, w| t.replacen("{}", w, 1))
}

/// What the engine said, which may have names and numbers in it.
pub fn said(text: &str) -> String {
    if !IN_SPANISH.load(Ordering::Relaxed) {
        return text.to_owned();
    }
    if let Some(t) = spanish().get(text) {
        return (*t).to_owned();
    }
    // The one that says the most by itself is the best match.
    let best = spanish()
        .keys()
        .filter(|k| k.contains("{}"))
        .filter_map(|k| Some((k, holes(k, text)?)))
        .max_by_key(|(k, _)| k.len());
    match best {
        Some((k, found)) => {
            let found: Vec<String> = found.iter().map(|f| tr(f)).collect();
            let found: Vec<&str> = found.iter().map(String::as_str).collect();
            trf(k, &found)
        }
        None => text.to_owned(),
    }
}

/// What stands for each `{}`, if the text was made from that pattern.
fn holes<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = pattern.split("{}");
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut found = Vec::new();
    let mut parts = parts.peekable();
    while let Some(p) = parts.next() {
        let at = match (p.is_empty(), parts.peek().is_none()) {
            (true, true) => rest.len(),
            (_, true) => rest.strip_suffix(p)?.len(),
            _ => rest.find(p)?,
        };
        found.push(rest.get(..at)?);
        rest = rest.get(at + p.len()..)?;
    }
    rest.is_empty().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use relieve_scene::nodes::{kinds, surface_sockets, Blend, Math, Socket};
    use std::collections::BTreeSet;

    /// Everything in quotes that looks like words for people: a capital and a small letter first.
    fn literals() -> Vec<String> {
        // Names, keys and what only a terminal shows.
        const NOT: [&str; 15] = [
            "Ctrl",
            "Alt",
            "Esc",
            "Español",
            "English",
            "OpenEXR",
            "Period",
            "Comma",
            "Usage",
            "Plus",
            "Minus",
            "Library/",
            "Shift+Z",
            "relieve {}",
            "Relieve.app",
        ];
        let mut all = Vec::new();
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let text = std::fs::read_to_string(f.unwrap().path()).unwrap_or_default();
            let text = text.split("#[cfg(test)]").next().unwrap();
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                // Those over several lines are left to the search for calls.
                for w in line.split('"').skip(1).step_by(2) {
                    let mut c = w.chars();
                    let words = c.next().is_some_and(char::is_uppercase)
                        && c.next().is_some_and(char::is_lowercase);
                    // A part of a line about a gesture.
                    let part = w.ends_with(" {}") && w.starts_with(char::is_lowercase);
                    let words = words || part;
                    if words && !w.contains("Ctrl+") && !NOT.iter().any(|n| w.starts_with(n)) {
                        all.push(w.to_owned());
                    }
                }
            }
        }
        all
    }

    /// The texts given to `tr` and its kin in the sources of the window.
    fn used() -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        for f in std::fs::read_dir(dir).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            // Written so that this very line is not one of them.
            for call in ["tr", "trf", "t"].map(|c| format!("{c}(")) {
                for (i, _) in text.match_indices(&call) {
                    let before = text[..i].chars().next_back().unwrap_or(' ');
                    if before.is_alphanumeric() || "_.".contains(before) {
                        continue;
                    }
                    let rest = text[i + call.len()..].trim_start();
                    if let Some(rest) = rest.strip_prefix('"') {
                        all.insert(rest.split('"').next().unwrap().to_owned());
                    }
                }
            }
        }
        for w in literals() {
            all.insert(w);
        }
        for c in relieve_engine::commands() {
            all.insert(c.label.to_owned());
        }
        let ready = relieve_engine::READY.iter().map(|r| r.label);
        let math = Math::ALL.iter().map(|x| x.2);
        let blend = Blend::ALL.iter().map(|x| x.2);
        let sockets = |s: &'static [Socket]| s.iter().map(|s| s.label);
        all.extend(ready.chain(math).chain(blend).map(str::to_owned));
        all.extend(sockets(surface_sockets()).map(str::to_owned));
        for k in kinds() {
            let words = [k.label, k.group].into_iter();
            let words = words.chain(sockets(k.inputs)).chain(sockets(k.outputs));
            all.extend(words.map(str::to_owned));
        }
        all
    }

    #[test]
    fn the_samples_are_named_in_spanish() {
        let mut all: Vec<String> = Vec::new();
        let scenes = relieve_engine::SAMPLES
            .iter()
            .filter_map(|s| relieve_engine::sample(s.0));
        for s in scenes.chain([relieve_engine::starting()]) {
            all.extend(s.materials.iter().map(|m| m.name.clone()));
            for o in &s.objects {
                all.push(o.name.clone());
                if let relieve_scene::ObjectKind::Mesh(d) = &o.kind {
                    all.extend(d.modifiers.iter().map(|m| m.name.clone()));
                }
            }
        }
        all.retain(|n| !spanish().contains_key(n.as_str()));
        assert!(all.is_empty(), "not in Spanish: {all:?}");
    }

    #[test]
    fn everything_is_said_in_spanish() {
        let keys: Vec<&str> = TABLE
            .lines()
            .map(|l| {
                let (k, v) = l.split_once('\t').expect(l);
                assert!(!v.trim().is_empty() && !v.contains('\t'), "{l}");
                assert_eq!(k.matches("{}").count(), v.matches("{}").count(), "{l}");
                k
            })
            .collect();
        for w in keys.windows(2) {
            assert!(w[0] < w[1], "“{}” goes before “{}”", w[1], w[0]);
        }
        let missing: Vec<_> = used()
            .into_iter()
            .filter(|u| !spanish().contains_key(u.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "not in Spanish:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn patterns_are_undone() {
        assert_eq!(holes("a {} b", "a 1 2 b"), Some(vec!["1 2"]));
        assert_eq!(holes("“{}” has {}", "“x” has y"), Some(vec!["x", "y"]));
        assert_eq!(holes("a {} b", "a b"), None);
        assert_eq!(holes("{}", "é"), Some(vec!["é"]));
    }
}
