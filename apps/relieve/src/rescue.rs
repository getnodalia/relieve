// SPDX-License-Identifier: MIT OR Apache-2.0
//! Safety copies: while a scene has changes that are not saved, a copy of it goes to a folder of its
//! own every few minutes. A copy that nobody has open any more is from a time that ended badly.

use relieve_engine::Session;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub struct Rescue {
    /// Where this window's copy goes; none if it cannot be kept.
    file: Option<PathBuf>,
    /// Locked for as long as this window lives.
    _lock: Option<File>,
    /// The revision that was copied, and when.
    copied: Option<u64>,
    last: Instant,
    writing: Option<Receiver<Result<(), String>>>,
}

fn lock_of(copy: &Path) -> PathBuf {
    copy.with_extension("lock")
}

/// The lock of a copy, if nobody has it.
fn take(copy: &Path) -> Option<File> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_of(copy))
        .ok()?;
    f.try_lock().ok()?;
    Some(f)
}

fn remove(copy: &Path) {
    // One that is not there is as good as removed.
    let _ = std::fs::remove_file(copy);
}

impl Rescue {
    pub fn new(folder: Option<&Path>) -> Rescue {
        let mut r = Rescue {
            file: None,
            _lock: None,
            copied: None,
            last: Instant::now(),
            writing: None,
        };
        let Some(dir) = folder.map(|f| f.join("recovery")) else {
            return r;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return r;
        }
        // A process number may come again, so the first free name counts.
        let id = std::process::id();
        for i in 0..100 {
            let p = dir.join(format!("{id}-{i}.{}", relieve_scene::EXTENSION));
            if p.exists() {
                continue;
            }
            if let Some(l) = take(&p) {
                r.file = Some(p);
                r._lock = Some(l);
                break;
            }
        }
        r
    }

    /// The newest copy that a window left behind.
    pub fn found(&self) -> Option<PathBuf> {
        let dir = self.file.as_ref()?.parent()?;
        let mut all = Vec::new();
        for e in std::fs::read_dir(dir).ok()?.flatten() {
            let p = e.path();
            let is_copy = p.extension().is_some_and(|x| x == relieve_scene::EXTENSION);
            if is_copy && Some(&p) != self.file.as_ref() && take(&p).is_some() {
                all.push((e.metadata().ok()?.modified().ok()?, p));
            }
        }
        all.into_iter().max().map(|a| a.1)
    }

    /// Makes the copy of a former window this one's.
    pub fn adopt(&mut self, copy: &Path) {
        if let Some(f) = &self.file {
            if std::fs::rename(copy, f).is_ok() {
                let _ = std::fs::remove_file(lock_of(copy));
            }
        }
    }

    /// Removes the copy of a former window.
    pub fn drop_copy(&self, copy: &Path) {
        remove(copy);
        let _ = std::fs::remove_file(lock_of(copy));
    }

    /// Copies the scene if it is time and it changed. Gives what went wrong with the last copy.
    pub fn tick(&mut self, every: Duration, s: &Session) -> Option<String> {
        let failed = self
            .writing
            .as_ref()
            .and_then(|w| w.try_recv().ok())
            .and_then(Result::err);
        if self.last.elapsed() >= every && self.copied != Some(s.revision()) {
            self.write(s);
        }
        failed
    }

    fn write(&mut self, s: &Session) {
        let Some(file) = self.file.clone() else {
            return;
        };
        self.last = Instant::now();
        self.copied = Some(s.revision());
        let scene = s.scene().clone();
        let (tell, done) = channel();
        let work = move || {
            let _ = tell.send(relieve_scene::save(&scene, &file).map_err(|e| e.to_string()));
        };
        // Without a thread there is no copy this time.
        let _ = std::thread::Builder::new().name("copy".into()).spawn(work);
        self.writing = Some(done);
    }

    /// Everything is where it should be, so the copy goes.
    pub fn saved(&mut self) {
        if let Some(w) = self.writing.take() {
            // One on its way would come back after being removed.
            let _ = w.recv_timeout(Duration::from_secs(10));
        }
        self.copied = None;
        if let Some(f) = &self.file {
            remove(f);
        }
    }
}

impl Drop for Rescue {
    fn drop(&mut self) {
        // The lock goes with its file unless there is a copy it stands for.
        if let Some(f) = self.file.as_ref().filter(|f| !f.exists()) {
            let _ = std::fs::remove_file(lock_of(f));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_outlives_a_crash_and_not_a_save() {
        let dir = std::env::temp_dir().join(format!("relieve-rescue-{}", std::process::id()));
        let s = Session::recovered(relieve_engine::starting());
        let mut a = Rescue::new(Some(&dir));
        assert!(a.tick(Duration::from_secs(900), &s).is_none());
        assert!(!a.file.as_ref().unwrap().exists());
        a.tick(Duration::ZERO, &s);
        assert_eq!(a.writing.take().unwrap().recv().unwrap(), Ok(()));
        // While the window lives nobody else is offered its copy.
        let mut b = Rescue::new(Some(&dir));
        assert_eq!(b.found(), None);
        drop(a);
        let copy = b.found().unwrap();
        let back = relieve_scene::load(&copy).unwrap();
        assert_eq!(back.objects.len(), s.scene().objects.len());
        b.adopt(&copy);
        assert!(!copy.exists() && b.file.as_ref().unwrap().exists());
        b.saved();
        assert!(!b.file.as_ref().unwrap().exists());
        drop(b);
        assert_eq!(std::fs::read_dir(dir.join("recovery")).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
