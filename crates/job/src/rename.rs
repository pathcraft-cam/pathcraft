//! Renaming an item of a job: its id and every field that names it (M2c.1).
//!
//! An item's id is its one name (tools, lasers, parts, setups and operations; the UI shows it
//! as "Name"). Ids are unique per kind, operations across the whole job, and tools and lasers
//! share theirs. Tools, lasers, parts and operations are named by other fields: an operation's
//! `tool` (a tool or a laser); a setup's `verify_part`, its `from_part` stock and `part_point`
//! origin, its nesting instances' `part`, and its operations' `geometry.part` and the
//! `onto.part` of a projected engraving or laser line; an operation by the links of D79, the
//! `pocket.clears` of a pocket that clears its floor and the `vcarve.inlay.of` of its plug.
//! Nothing names a setup. A rename changes the id and every one of those fields together, so
//! the job stays valid; [`Job::references`] lists the fields, so that a front end can put the
//! rename in the same edit as other changes (one undo step).

use crate::DataError;
use crate::error::code;
use crate::error::ptr;
use crate::job::*;
use crate::machine::check_id;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

/// The kinds of item a job names by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Tool,
    // A laser head of the job's `lasers` (M2m.3).
    Laser,
    Part,
    Setup,
    Operation,
}

impl ItemKind {
    /// The kind in words: `tool`, `laser`, `part`, `setup`, `operation`.
    pub fn name(self) -> &'static str {
        match self {
            ItemKind::Tool => "tool",
            ItemKind::Laser => "laser",
            ItemKind::Part => "part",
            ItemKind::Setup => "setup",
            ItemKind::Operation => "operation",
        }
    }
}

impl Job {
    /// The ids of every item of `kind`, with the JSON pointer of each, in file order.
    pub fn ids(&self, kind: ItemKind) -> Vec<(String, &str)> {
        match kind {
            ItemKind::Tool => self
                .tools
                .iter()
                .enumerate()
                .map(|(i, t)| (ptr(&ptr("/tools", i), "id"), t.id.as_str()))
                .collect(),
            ItemKind::Laser => self
                .lasers
                .iter()
                .enumerate()
                .map(|(i, l)| (ptr(&ptr("/lasers", i), "id"), l.id.as_str()))
                .collect(),
            ItemKind::Part => self
                .parts
                .iter()
                .enumerate()
                .map(|(i, p)| (ptr(&ptr("/parts", i), "id"), p.id.as_str()))
                .collect(),
            ItemKind::Setup => self
                .setups
                .iter()
                .enumerate()
                .map(|(i, s)| (ptr(&ptr("/setups", i), "id"), s.id.as_str()))
                .collect(),
            ItemKind::Operation => self
                .setups
                .iter()
                .enumerate()
                .flat_map(|(i, s)| {
                    let at = ptr(&ptr("/setups", i), "operations");
                    s.operations
                        .iter()
                        .enumerate()
                        .map(move |(j, o)| (ptr(&ptr(&at, j), "id"), o.id.as_str()))
                })
                .collect(),
        }
    }

    /// The JSON pointer of the id of item `id` of `kind` (the first, should the job hold it
    /// twice), or `None` when the job has no such item.
    pub fn id_pointer(&self, kind: ItemKind, id: &str) -> Option<String> {
        self.ids(kind)
            .into_iter()
            .find(|(_, i)| *i == id)
            .map(|(p, _)| p)
    }

    /// Every field that names item `id` of `kind`, as JSON pointers into the job file (the
    /// item's own id not among them), in file order. Empty for a setup: nothing names one.
    pub fn references(&self, kind: ItemKind, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (i, s) in self.setups.iter().enumerate() {
            let at = ptr("/setups", i);
            match kind {
                ItemKind::Tool | ItemKind::Laser => {}
                ItemKind::Part => {
                    if let StockShape::FromPart { part, .. } = &s.stock.shape
                        && part == id
                    {
                        let shape = ptr(&ptr(&at, "stock"), "shape");
                        out.push(ptr(&ptr(&shape, "from_part"), "part"));
                    }
                    if let WcsOrigin::PartPoint { part, .. } = &s.wcs.origin
                        && part == id
                    {
                        let origin = ptr(&ptr(&at, "wcs"), "origin");
                        out.push(ptr(&ptr(&origin, "part_point"), "part"));
                    }
                    if s.verify_part.as_deref() == Some(id) {
                        out.push(ptr(&at, "verify_part"));
                    }
                    let instances = ptr(&ptr(&at, "nesting"), "instances");
                    for (k, _) in s.instances_of(id) {
                        out.push(ptr(&ptr(&instances, k), "part"));
                    }
                }
                ItemKind::Setup => return out,
                ItemKind::Operation => {}
            }
            for (j, op) in s.operations.iter().enumerate() {
                let oa = ptr(&ptr(&at, "operations"), j);
                match kind {
                    ItemKind::Tool | ItemKind::Laser if op.tool == id => {
                        out.push(ptr(&oa, "tool"));
                    }
                    ItemKind::Part => {
                        if op.geometry.part.as_deref() == Some(id) {
                            out.push(ptr(&ptr(&oa, "geometry"), "part"));
                        }
                        if let Some((part, kind)) = op.kind.onto()
                            && part == id
                        {
                            out.push(ptr(&ptr(&ptr(&ptr(&oa, "kind"), kind), "onto"), "part"));
                        }
                    }
                    // The links between operations (D79, `validate/links.rs`).
                    ItemKind::Operation => match &op.kind {
                        OpKind::Pocket(p) if p.clears.as_deref() == Some(id) => {
                            out.push(ptr(&ptr(&ptr(&oa, "kind"), "pocket"), "clears"));
                        }
                        OpKind::Vcarve(v) if v.inlay.as_ref().is_some_and(|l| l.of == id) => {
                            let inlay = ptr(&ptr(&ptr(&oa, "kind"), "vcarve"), "inlay");
                            out.push(ptr(&inlay, "of"));
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        out
    }

    /// Renames item `from` of `kind` to `to`: its id and every field that names it
    /// ([`Job::references`]). Returns the JSON pointers of the fields changed, the id's
    /// first; none when `to` is `from`. Nothing changes on an error: no such item
    /// (`unknown_reference`), `to` not an id (`invalid_value`), or `to` the id of another item
    /// of the kind (`duplicate_id`); each points at the item's id.
    pub fn rename(
        &mut self,
        kind: ItemKind,
        from: &str,
        to: &str,
    ) -> Result<Vec<String>, DataError> {
        let what = kind.name();
        let Some(at) = self.id_pointer(kind, from) else {
            return Err(DataError::at(
                code::UNKNOWN_REFERENCE,
                "",
                format!("no {what} `{from}` in the job"),
            ));
        };
        if from == to {
            return Ok(Vec::new());
        }
        if let Err(m) = check_id(to) {
            return Err(DataError::at(code::INVALID_VALUE, at, m));
        }
        if kind == ItemKind::Tool && self.laser(to).is_some() {
            return Err(DataError::at(
                code::DUPLICATE_ID,
                at,
                format!("the job has a laser `{to}` already; tools and lasers share their ids"),
            ));
        }
        if kind == ItemKind::Laser && self.tool(to).is_some() {
            return Err(DataError::at(
                code::DUPLICATE_ID,
                at,
                format!("the job has a tool `{to}` already; tools and lasers share their ids"),
            ));
        }
        if self.id_pointer(kind, to).is_some() {
            return Err(DataError::at(
                code::DUPLICATE_ID,
                at,
                format!("the job has a {what} `{to}` already"),
            ));
        }
        let mut changed = vec![at];
        changed.extend(self.references(kind, from));
        let to = to.to_owned();
        let rename = |s: &mut String| {
            if s == from {
                s.clone_from(&to);
            }
        };
        match kind {
            ItemKind::Tool => {
                self.tools.iter_mut().for_each(|t| rename(&mut t.id));
                for s in &mut self.setups {
                    s.operations.iter_mut().for_each(|o| rename(&mut o.tool));
                }
            }
            ItemKind::Laser => {
                self.lasers.iter_mut().for_each(|l| rename(&mut l.id));
                for s in &mut self.setups {
                    s.operations.iter_mut().for_each(|o| rename(&mut o.tool));
                }
            }
            ItemKind::Part => {
                self.parts.iter_mut().for_each(|p| rename(&mut p.id));
                for s in &mut self.setups {
                    if let StockShape::FromPart { part, .. } = &mut s.stock.shape {
                        rename(part);
                    }
                    if let WcsOrigin::PartPoint { part, .. } = &mut s.wcs.origin {
                        rename(part);
                    }
                    if let Some(p) = &mut s.verify_part {
                        rename(p);
                    }
                    for i in s.nesting.iter_mut().flat_map(|n| &mut n.instances) {
                        rename(&mut i.part);
                    }
                    for o in &mut s.operations {
                        if let Some(p) = &mut o.geometry.part {
                            rename(p);
                        }
                        if let Some(p) = o.kind.onto_part_mut() {
                            rename(p);
                        }
                    }
                }
            }
            ItemKind::Setup => self.setups.iter_mut().for_each(|s| rename(&mut s.id)),
            ItemKind::Operation => {
                for o in self.setups.iter_mut().flat_map(|s| &mut s.operations) {
                    rename(&mut o.id);
                    match &mut o.kind {
                        OpKind::Pocket(p) => p.clears.iter_mut().for_each(&rename),
                        OpKind::Vcarve(v) => {
                            v.inlay.iter_mut().for_each(|l| rename(&mut l.of));
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(changed)
    }
}
