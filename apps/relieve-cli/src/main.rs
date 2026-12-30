// SPDX-License-Identifier: MIT OR Apache-2.0
//! Relieve from the command line. Everything goes through the same commands as in the window.

use relieve_engine::{commands, Session};
use relieve_scene::{Evaluator, Scene};
use serde_json::{json, Value};
use std::io::Write;
use std::process::ExitCode;

const HELP: &str = "\
relieve-cli: 3D scenes from the command line

  relieve-cli info FILE                    what is in it, as JSON
  relieve-cli validate FILE                checks every mesh and modifier
  relieve-cli convert FROM TO [--text] [--y-up|--z-up]
                                           between relieve, glb, gltf, obj, stl and ply
  relieve-cli render FILE PICTURE [--samples N] [--size WxH]
                                           draws it from its camera, as png or exr
  relieve-cli run [FILE] [--cmd 'ID={…}']… [--script LINES] [--save FILE]
                                           runs commands and prints what each gives back;
                                           a script has one {\"command\": ID, \"params\": {…}}
                                           per line, and - reads it from the input
  relieve-cli commands                     every command, with its parameters
  relieve-cli version

FILE can also be sample:study or sample:vases.
";

type Out = Result<ExitCode, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match start(&args) {
        Ok(code) => code,
        Err(e) => {
            // Nothing can be done if even this cannot be written.
            let _ = writeln!(std::io::stderr(), "relieve-cli: {e}");
            ExitCode::from(2)
        }
    }
}

/// Prints without breaking when whoever reads has left.
fn say(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn start(args: &[String]) -> Out {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("info") => info(&Args::new(rest, &[], &[])?),
        Some("validate") => validate(&Args::new(rest, &[], &[])?),
        Some("convert") => convert(&Args::new(rest, &[], &["--text", "--y-up", "--z-up"])?),
        Some("render") => render(&Args::new(rest, &["--samples", "--size"], &[])?),
        Some("run") => run(&Args::new(rest, &["--cmd", "--script", "--save"], &[])?),
        Some("commands") => {
            for c in commands() {
                say(&format!("{}  {}", c.id, c.label));
                for p in c.params.split("; ").filter(|p| !p.is_empty()) {
                    say(&format!("    {p}"));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Some("version" | "--version" | "-V") => {
            say(&format!("relieve-cli {}", env!("CARGO_PKG_VERSION")));
            Ok(ExitCode::SUCCESS)
        }
        None | Some("help" | "--help" | "-h") => {
            say(HELP.trim_end());
            Ok(ExitCode::SUCCESS)
        }
        Some(other) => Err(format!("there is no “{other}”; see relieve-cli help")),
    }
}

struct Args<'a> {
    plain: Vec<&'a str>,
    /// In the order they came, which matters to `run`.
    values: Vec<(&'a str, &'a str)>,
    flags: Vec<&'a str>,
}

impl<'a> Args<'a> {
    fn new(args: &'a [String], values: &[&str], flags: &[&str]) -> Result<Args<'a>, String> {
        let mut out = Args {
            plain: Vec::new(),
            values: Vec::new(),
            flags: Vec::new(),
        };
        let mut it = args.iter().map(String::as_str);
        while let Some(a) = it.next() {
            if values.contains(&a) {
                let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                out.values.push((a, v));
            } else if flags.contains(&a) {
                out.flags.push(a);
            } else if a.starts_with("--") {
                return Err(format!("there is no option {a} here"));
            } else {
                out.plain.push(a);
            }
        }
        Ok(out)
    }

    fn value(&self, name: &str) -> Option<&'a str> {
        self.values.iter().rev().find(|v| v.0 == name).map(|v| v.1)
    }

    fn need(&self, i: usize, what: &str) -> Result<&'a str, String> {
        self.plain
            .get(i)
            .copied()
            .ok_or_else(|| format!("give {what}; see relieve-cli help"))
    }
}

fn open(what: &str) -> Result<Session, String> {
    let mut s = Session::new(Scene::new());
    let (id, params) = match what.strip_prefix("sample:") {
        Some(name) => ("file.new", json!({ "start": name })),
        None => ("file.open", json!({ "path": what })),
    };
    s.execute(id, &params).map_err(|e| e.to_string())?;
    warn(&s);
    Ok(s)
}

fn warn(s: &Session) {
    for w in &s.warnings {
        let _ = writeln!(std::io::stderr(), "warning: {w}");
    }
}

fn info(a: &Args<'_>) -> Out {
    let s = open(a.need(0, "a file")?)?;
    say(&format!("{:#}", s.describe()));
    Ok(ExitCode::SUCCESS)
}

fn validate(a: &Args<'_>) -> Out {
    let s = open(a.need(0, "a file")?)?;
    let mut bad = 0;
    let mut ev = Evaluator::default();
    if let Err(e) = s.scene().clone().check() {
        say(&format!("scene: {e}"));
        bad += 1;
    }
    let mut meshes = 0;
    for o in &s.scene().objects {
        let Some(d) = o.mesh() else { continue };
        meshes += 1;
        if let Err(e) = d.mesh.check() {
            say(&format!("{}: {e}", o.name));
            bad += 1;
        }
        for (i, e) in &ev.get(s.scene(), o.id, d).failed {
            let name = d.modifiers.get(*i).map_or("", |m| m.name.as_str());
            say(&format!("{}, modifier {name}: {e}", o.name));
            bad += 1;
        }
    }
    say(&format!("{meshes} meshes, {bad} problems"));
    Ok(ExitCode::from(u8::from(bad > 0)))
}

fn convert(a: &Args<'_>) -> Out {
    let (from, to) = (a.need(0, "a file")?, a.need(1, "the file to write")?);
    let mut s = open(from)?;
    let own = relieve_scene::is_own_path(std::path::Path::new(to));
    let (id, mut params) = if own {
        ("file.save", json!({ "path": to }))
    } else {
        let text = a.flags.contains(&"--text");
        ("file.export", json!({ "path": to, "text": text }))
    };
    if !own {
        if a.flags.contains(&"--y-up") {
            params["yUp"] = json!(true);
        } else if a.flags.contains(&"--z-up") {
            params["yUp"] = json!(false);
        }
    }
    let out = s.execute(id, &params).map_err(|e| e.to_string())?;
    warn(&s);
    say(&out.to_string());
    Ok(ExitCode::SUCCESS)
}

fn render(a: &Args<'_>) -> Out {
    let (from, to) = (a.need(0, "a file")?, a.need(1, "the picture to write")?);
    let mut s = open(from)?;
    let mut params = json!({ "path": to });
    let number = |t: &str| {
        t.parse::<u32>()
            .map_err(|_| format!("“{t}” is not a whole number"))
    };
    if let Some(n) = a.value("--samples") {
        params["samples"] = json!(number(n)?);
    }
    if let Some(size) = a.value("--size") {
        let (w, h) = size.split_once('x').ok_or("--size is like 1920x1080")?;
        params["width"] = json!(number(w)?);
        params["height"] = json!(number(h)?);
    }
    let out = s
        .execute("render.image", &params)
        .map_err(|e| e.to_string())?;
    say(&out.to_string());
    Ok(ExitCode::SUCCESS)
}

/// The command and parameters in `id={…}`, `id` or a line of a script.
fn read(text: &str) -> Result<(String, Value), String> {
    let bad = |e: serde_json::Error| format!("“{text}”: {e}");
    if text.trim_start().starts_with('{') {
        let v: Value = serde_json::from_str(text).map_err(bad)?;
        let id = v["command"]
            .as_str()
            .ok_or_else(|| format!("“{text}” has no \"command\""))?;
        return Ok((id.to_owned(), v["params"].clone()));
    }
    match text.split_once('=') {
        Some((id, p)) => Ok((id.trim().into(), serde_json::from_str(p).map_err(bad)?)),
        None => Ok((text.trim().into(), Value::Null)),
    }
}

fn run(a: &Args<'_>) -> Out {
    let mut s = match a.plain.first() {
        Some(f) => open(f)?,
        None => Session::new(Scene::new()),
    };
    let mut todo = Vec::new();
    for (name, v) in &a.values {
        match *name {
            "--cmd" => todo.push(read(v)?),
            "--script" => {
                let text = if *v == "-" {
                    std::io::read_to_string(std::io::stdin())
                } else {
                    std::fs::read_to_string(v)
                }
                .map_err(|e| format!("{v}: {e}"))?;
                for line in text.lines().map(str::trim) {
                    if !line.is_empty() && !line.starts_with('#') {
                        todo.push(read(line)?);
                    }
                }
            }
            _ => {}
        }
    }
    for (id, params) in todo {
        match s.execute(&id, &params) {
            Ok(v) => {
                warn(&s);
                say(&json!({ "command": id, "result": v }).to_string());
            }
            Err(e) => {
                say(&json!({ "command": id, "error": e.to_string() }).to_string());
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    if let Some(path) = a.value("--save") {
        s.execute("file.save", &json!({ "path": path }))
            .map_err(|e| e.to_string())?;
    }
    Ok(ExitCode::SUCCESS)
}
