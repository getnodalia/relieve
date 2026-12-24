// SPDX-License-Identifier: MIT OR Apache-2.0
//! Relieve's session: a scene being worked on, what is selected in it, its history, and every
//! action as a command with an id. The window, the command line and scripts all do things by
//! running these commands, so they all do exactly the same. Nothing here draws or asks.

mod cmd;
mod measure;
mod params;
mod ready;
mod sample;
mod session;

pub use cmd::{command, commands, is_orbe_project, send_to_orbe, write_out, Command, Needs, Sent};
pub use measure::{between, Amount, Reading};
pub use params::Params;
pub use ready::{ready, Ready, READY};
pub use relieve_render::Watch;
pub use sample::{sample, starting, SAMPLES};
pub use session::{Baked, Baking, Last, Mode, Session};

/// Why a command did not run. The document is as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError(pub String);

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EngineError {}

impl From<String> for EngineError {
    fn from(s: String) -> Self {
        EngineError(s)
    }
}

impl From<&str> for EngineError {
    fn from(s: &str) -> Self {
        EngineError(s.to_owned())
    }
}

macro_rules! from_errors {
    ($($t:ty),*) => {$(
        impl From<$t> for EngineError {
            fn from(e: $t) -> Self {
                EngineError(e.to_string())
            }
        }
    )*};
}
from_errors!(
    relieve_mesh::MeshError,
    relieve_scene::SceneError,
    relieve_scene::FileError,
    relieve_io::IoError
);

/// What a command gives back.
pub type Done = Result<serde_json::Value, EngineError>;

#[cfg(test)]
mod tests;
