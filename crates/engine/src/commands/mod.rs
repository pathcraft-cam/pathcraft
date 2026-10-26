//! The registry commands, one module per area (AGENTS.md: "Add a command").

pub mod job;
pub mod meta;
pub mod part;
pub mod render;
pub mod run;
pub mod toolpath;

use crate::Registry;

/// Registers every command of this build.
pub fn register(r: &mut Registry) {
    r.add::<meta::List>();
    r.add::<meta::Describe>();
    r.add::<job::Validate>();
    r.add::<part::Import>();
    r.add::<toolpath::Generate>();
    r.add::<run::Run>();
    r.add::<run::Verify>();
    r.add::<render::RenderPng>();
}
