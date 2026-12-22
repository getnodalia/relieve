// SPDX-License-Identifier: MIT OR Apache-2.0
//! Lets a program drive the window, when it was started with `--control <file>`. It listens only on
//! this machine, on a port of its own, and answers only who knows the token written in that file,
//! which only this user can read. Each line is a request, as `{"id":1,"method":"…","params":{…}}`;
//! the first must be `{"token":"…"}`.

use crate::app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

/// The longest request.
const LINE: u64 = 4 << 20;

struct Asked {
    method: String,
    params: Value,
    answer: Sender<Result<Value, String>>,
}

/// A request that takes some frames.
struct Waiting {
    frames: u32,
    then: Then,
    answer: Sender<Result<Value, String>>,
}

enum Then {
    Nothing,
    /// The window as it is, into this file.
    Picture(PathBuf, Option<Receiver<Arc<egui::ColorImage>>>),
}

pub struct Control {
    asked: Receiver<Asked>,
    waiting: Option<Waiting>,
    events: VecDeque<Event>,
    at: Pos2,
}

fn token() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes a file only this user can read. It must not exist, so that nobody has it open.
fn write_secret(path: &Path, text: &str) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)?.write_all(text.as_bytes())
}

/// Starts to listen, and says where in `file`.
pub fn listen(ctx: &egui::Context, file: &Path) -> Result<Control, String> {
    let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
    let port = door.local_addr().map_err(|e| e.to_string())?.port();
    let token = token()?;
    let text = json!({ "port": port, "token": token }).to_string();
    write_secret(file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
    let (tell, asked) = channel();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("control".into())
        .spawn(move || {
            // One at a time: they all drive the same window.
            for s in door.incoming().flatten() {
                let _ = serve(s, &token, &tell, &ctx);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Control {
        asked,
        waiting: None,
        events: VecDeque::new(),
        at: Pos2::ZERO,
    })
}

/// Whether two texts are the same, in a time that does not say where they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn serve(
    s: TcpStream,
    token: &str,
    tell: &Sender<Asked>,
    ctx: &egui::Context,
) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut out = s.try_clone()?;
    let mut lines = BufReader::new(s);
    let mut known = false;
    loop {
        let mut line = Vec::new();
        let n = (&mut lines).take(LINE).read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        let v: Value = match serde_json::from_slice(&line) {
            Ok(v) => v,
            Err(e) => {
                writeln!(out, "{}", json!({ "error": e.to_string() }))?;
                if !known {
                    return Ok(());
                }
                continue;
            }
        };
        if !known {
            known = v["token"].as_str().is_some_and(|t| same(t, token));
            if !known {
                writeln!(out, "{}", json!({ "error": "wrong token" }))?;
                return Ok(());
            }
            lines.get_ref().set_read_timeout(None)?;
            writeln!(out, "{}", json!({ "ok": true }))?;
            continue;
        }
        let (answer, got) = channel();
        let asked = Asked {
            method: v["method"].as_str().unwrap_or("").to_owned(),
            params: v["params"].clone(),
            answer,
        };
        if tell.send(asked).is_err() {
            return Ok(());
        }
        ctx.request_repaint();
        let mut back = match got.recv_timeout(Duration::from_secs(120)) {
            Ok(Ok(v)) => json!({ "result": v }),
            Ok(Err(e)) => json!({ "error": e }),
            Err(_) => json!({ "error": "the window did not answer" }),
        };
        back["id"] = v["id"].clone();
        writeln!(out, "{back}")?;
    }
}

fn mods(p: &Value) -> Modifiers {
    let has = |n: &str| {
        p["modifiers"]
            .as_array()
            .is_some_and(|l| l.iter().any(|m| m.as_str() == Some(n)))
    };
    Modifiers {
        alt: has("alt"),
        ctrl: has("ctrl"),
        shift: has("shift"),
        mac_cmd: false,
        command: has("ctrl"),
    }
}

impl Control {
    /// Hands the next event of a program to the window, one each frame so that none is missed.
    pub fn feed(&mut self, raw: &mut egui::RawInput) {
        if let Some(e) = self.events.pop_front() {
            raw.focused = true;
            if let Event::PointerButton { modifiers, .. } | Event::Key { modifiers, .. } = &e {
                raw.events.push(Event::ModifiersChanged(*modifiers));
            }
            raw.events.push(e);
        }
    }

    fn point(&mut self, p: &Value) -> Result<(), String> {
        let n = |k: &str| p[k].as_f64().map(|v| v as f32).filter(|v| v.is_finite());
        if let (Some(x), Some(y)) = (n("x"), n("y")) {
            self.at = Pos2::new(x, y);
            self.events.push_back(Event::PointerMoved(self.at));
        }
        let button = match p["button"].as_str() {
            None | Some("left") => PointerButton::Primary,
            Some("middle") => PointerButton::Middle,
            Some("right") => PointerButton::Secondary,
            _ => return Err("“button” is left, middle or right".into()),
        };
        let press = |pressed| Event::PointerButton {
            pos: self.at,
            button,
            pressed,
            modifiers: mods(p),
        };
        match p["action"].as_str().unwrap_or("click") {
            "move" => {}
            "down" => self.events.push_back(press(true)),
            "up" => self.events.push_back(press(false)),
            "click" => {
                let (a, b) = (press(true), press(false));
                self.events.extend([a, b]);
            }
            _ => return Err("“action” is move, down, up or click".into()),
        }
        Ok(())
    }

    fn press(&mut self, p: &Value) -> Result<(), String> {
        if let Some(t) = p["text"].as_str() {
            self.events.push_back(Event::Text(t.to_owned()));
            return Ok(());
        }
        let name = p["key"].as_str().unwrap_or("");
        let key = Key::from_name(name).ok_or_else(|| format!("there is no key “{name}”"))?;
        for pressed in [true, false] {
            self.events.push_back(Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: mods(p),
            });
        }
        Ok(())
    }
}

impl App {
    /// Answers what programs asked since the last frame.
    pub fn answer(&mut self, ctx: &egui::Context) {
        let Some(mut c) = self.control.take() else {
            return;
        };
        self.answer_with(ctx, &mut c);
        self.control = Some(c);
    }

    fn answer_with(&mut self, ctx: &egui::Context, c: &mut Control) {
        if let Some(w) = &mut c.waiting {
            ctx.request_repaint();
            if !c.events.is_empty() {
                return;
            }
            if w.frames > 0 {
                w.frames -= 1;
                if let (0, Then::Picture(_, shot)) = (w.frames, &mut w.then) {
                    let (tell, got) = channel();
                    let (asker, ctx) = (ctx, ctx.clone());
                    let done = egui::ScreenshotCallback::new(move |img| {
                        let _ = tell.send(img);
                        ctx.request_repaint();
                    });
                    asker.send_viewport_cmd(egui::ViewportCommand::Screenshot(done));
                    *shot = Some(got);
                }
                return;
            }
            let done = match &w.then {
                Then::Nothing => Ok(self.state()),
                Then::Picture(path, shot) => {
                    let Some(img) = shot.as_ref().and_then(|s| s.try_recv().ok()) else {
                        return;
                    };
                    let rgba = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                    let [a, b] = img.size.map(|v| v as u32);
                    relieve_render::encode_rgba(a, b, rgba)
                        .and_then(|png| {
                            relieve_scene::write_atomic(path, &png).map_err(|e| e.to_string())
                        })
                        .map(|()| json!({ "width": a, "height": b }))
                }
            };
            let _ = w.answer.send(done);
            c.waiting = None;
        }
        while let Ok(a) = c.asked.try_recv() {
            let wait = |frames, then| Waiting {
                frames,
                then,
                answer: a.answer.clone(),
            };
            let p = &a.params;
            let text = |k: &str| p[k].as_str().unwrap_or("");
            let done = match a.method.as_str() {
                "engine.execute" => {
                    let out = self.session.execute(text("command"), &p["params"]);
                    if out.is_ok() && matches!(text("command"), "file.new" | "file.open") {
                        self.show_document();
                    }
                    self.opened = true;
                    self.at_home = false;
                    self.gesture = None;
                    out.map_err(|e| e.0)
                }
                "engine.describe" => Ok(self.session.describe()),
                "ui.state" => Ok(self.state()),
                "ui.start" => match crate::menu::known(text("command")) {
                    Some(id) => {
                        self.start(id);
                        c.waiting = Some(wait(3, Then::Nothing));
                        return;
                    }
                    None => Err(format!("there is no command “{}”", text("command"))),
                },
                "ui.set" => {
                    let done = self.set(ctx, p);
                    if done.is_ok() {
                        c.waiting = Some(wait(3, Then::Nothing));
                        return;
                    }
                    done
                }
                "ui.pointer" | "ui.key" => {
                    let done = if a.method == "ui.key" {
                        c.press(p)
                    } else {
                        c.point(p)
                    };
                    match done {
                        Ok(()) => {
                            c.waiting = Some(wait(2, Then::Nothing));
                            return;
                        }
                        Err(e) => Err(e),
                    }
                }
                "ui.screenshot" => {
                    if text("path").is_empty() {
                        Err("give “path”".into())
                    } else {
                        c.waiting = Some(wait(3, Then::Picture(text("path").into(), None)));
                        ctx.request_repaint();
                        return;
                    }
                }
                m => Err(format!(
                    "there is no method “{m}”; there are engine.execute, engine.describe, ui.state, \
                     ui.start, ui.set, ui.pointer, ui.key and ui.screenshot"
                )),
            };
            let _ = a.answer.send(done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says one line and hands back the line that answers, as it came.
    fn say(s: &mut BufReader<TcpStream>, v: Value) -> String {
        writeln!(s.get_mut(), "{v}").unwrap();
        let mut line = String::new();
        s.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    #[test]
    fn only_who_has_the_token_gets_in() {
        let file = std::env::temp_dir().join(format!("relieve-control-{}", std::process::id()));
        let c = listen(&egui::Context::default(), &file).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let v: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        std::fs::remove_file(&file).unwrap();
        let port = v["port"].as_u64().unwrap() as u16;
        let knock = || BufReader::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());
        for bad in [
            json!({"token": "x"}),
            json!({"method": "ui.state"}),
            json!(3),
        ] {
            assert_eq!(
                say(&mut knock(), bad),
                json!({"error": "wrong token"}).to_string()
            );
        }
        assert!(c.asked.try_recv().is_err());
        let mut s = knock();
        assert_eq!(
            say(&mut s, json!({"token": v["token"]})),
            json!({"ok": true}).to_string()
        );
        std::thread::spawn(move || {
            let a = c.asked.recv().unwrap();
            a.answer.send(Ok(json!(a.method))).unwrap();
        });
        let back = say(&mut s, json!({"id": 7, "method": "ui.state"}));
        assert_eq!(back, json!({"id": 7, "result": "ui.state"}).to_string());
    }
}
