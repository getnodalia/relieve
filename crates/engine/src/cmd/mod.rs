// SPDX-License-Identifier: MIT OR Apache-2.0
//! The commands.

mod bake;
mod file;
mod look;
mod map;
mod modifiers;
mod nodes;
mod object;
mod orbe;
mod parts;
mod sculpt;
mod select;
mod transform;

pub(crate) use bake::prepare;
pub use file::write_out;
pub use orbe::{is_orbe_project, send_to_orbe, Sent};
pub(crate) use sculpt::Live;

use crate::params::Params;
use crate::{Done, Session};

/// What must be there for a command to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Nothing.
    Nothing,
    /// To be outside edit mode.
    ObjectMode,
    /// Selected objects, outside edit mode.
    Objects,
    /// An active object that is a mesh.
    Mesh,
    /// To be inside a mesh.
    EditMode,
    /// Selected parts of a mesh.
    Parts,
    /// Selected objects, or parts in edit mode.
    Selection,
    /// Something to undo.
    Undo,
    /// Something to redo.
    Redo,
}

type Run = fn(&mut Session, Params<'_>) -> Done;

/// Something that can be done.
#[derive(Clone, Copy)]
pub struct Command {
    /// Its name for programs.
    pub id: &'static str,
    /// Its name for people, in English.
    pub label: &'static str,
    /// The menu it is in; empty for none.
    pub menu: &'static str,
    /// Its keys, as “Ctrl+B”; empty for none.
    pub shortcut: &'static str,
    /// Each parameter with what it means, as `name: meaning; other: meaning`.
    pub params: &'static str,
    /// What must be there.
    pub needs: Needs,
    /// Whether it changes the document, and so goes into the history.
    pub changes: bool,
    /// Whether it only changes what is selected.
    pub selects: bool,
    /// Whether it makes sense to run it again with other settings.
    pub adjustable: bool,
    /// Whether its parameters are the settings of something else, checked there.
    pub open: bool,
    /// Does it.
    pub run: Run,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Command({})", self.id)
    }
}

impl Command {
    /// The names of its parameters.
    pub fn param_names(&self) -> impl Iterator<Item = &'static str> {
        self.params
            .split("; ")
            .filter_map(|p| p.split_once(':').map(|(n, _)| n.trim()))
    }

    const fn adjustable(mut self) -> Command {
        self.adjustable = true;
        self
    }

    const fn open(mut self) -> Command {
        self.open = true;
        self
    }

    /// Leaves the document alone.
    const fn quiet(mut self) -> Command {
        self.changes = false;
        self
    }
}

/// A command that changes the document.
const fn edit(
    id: &'static str,
    label: &'static str,
    menu: &'static str,
    shortcut: &'static str,
    needs: Needs,
    params: &'static str,
    run: Run,
) -> Command {
    Command {
        id,
        label,
        menu,
        shortcut,
        params,
        needs,
        changes: true,
        selects: false,
        adjustable: false,
        open: false,
        run,
    }
}

/// A command that changes the selection. It is not a step in the history: undo brings back the
/// selection there was with the document.
const fn pick(
    id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    needs: Needs,
    params: &'static str,
    run: Run,
) -> Command {
    let mut c = edit(id, label, "Select", shortcut, needs, params, run).quiet();
    c.selects = true;
    c
}

const LISTS: [&[Command]; 11] = [
    file::LIST,
    select::LIST,
    transform::LIST,
    object::LIST,
    bake::LIST,
    modifiers::LIST,
    parts::LIST,
    sculpt::LIST,
    map::LIST,
    look::LIST,
    nodes::LIST,
];

/// Every command.
pub fn commands() -> impl Iterator<Item = &'static Command> {
    LISTS.into_iter().flatten()
}

/// The command with that id.
pub fn command(id: &str) -> Option<&'static Command> {
    commands().find(|c| c.id == id)
}
