//! The registry commands, one module per area (AGENTS.md: "Add a command").

pub mod edit;
pub mod job;
pub mod libraries;
pub mod machine;
pub mod meta;
pub mod nest;
pub mod part;
pub mod region;
pub mod render;
pub mod replace;
pub mod run;
pub mod sim;
pub mod toolpath;
pub mod tools;
pub mod view;

use crate::Registry;

/// Registers every command of this build.
pub fn register(r: &mut Registry) {
    r.add::<meta::List>();
    r.add::<meta::Describe>();
    r.add::<job::Validate>();
    r.add::<edit::New>();
    r.add::<edit::Open>();
    r.add::<edit::Close>();
    r.add::<edit::Get>();
    r.add::<edit::Save>();
    r.add::<edit::Edit>();
    r.add::<nest::Nest>();
    r.add::<edit::OpAdd>();
    r.add::<edit::OpUpdate>();
    r.add::<edit::OpRemove>();
    r.add::<edit::OpMove>();
    r.add::<region::Region>();
    r.add::<edit::References>();
    r.add::<edit::Rename>();
    r.add::<edit::Undo>();
    r.add::<edit::Redo>();
    r.add::<machine::List>();
    r.add::<machine::Get>();
    r.add::<machine::Check>();
    r.add::<machine::Add>();
    r.add::<machine::Remove>();
    r.add::<machine::Dialects>();
    r.add::<tools::Load>();
    r.add::<tools::Check>();
    r.add::<tools::Save>();
    r.add::<libraries::List>();
    r.add::<libraries::Sync>();
    r.add::<part::Import>();
    r.add::<part::Transform>();
    r.add::<part::Pose>();
    r.add::<replace::Replace>();
    r.add::<toolpath::Generate>();
    r.add::<toolpath::Plans>();
    r.add::<run::Run>();
    r.add::<run::Verify>();
    r.add::<render::RenderPng>();
    r.add::<view::Scene>();
    r.add::<sim::Stock>();
    r.add::<sim::Advance>();
}
