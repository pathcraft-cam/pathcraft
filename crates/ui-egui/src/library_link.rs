//! The library as the one source of a job's tools, in the shell (M2i.7, D119; architecture
//! §9.1).
//!
//! A job keeps a copy of each of its tools, which it plans from, and the library the copy came
//! from (`library`, and `library_id` where the copy has another id). The shell keeps the
//! copies of the open job in step with the libraries:
//!
//! - **The refresh** ([`Shell::refresh_from_libraries`]) is the engine's `tools.sync` on the
//!   open job with the libraries the shell holds, so its rules are the command's (the tool
//!   data except the T number, the presets; a library tool the job would not be valid with is
//!   left, with a warning). It runs when a job is opened and when a library changes while one
//!   is open, and only then: a refresh the user undid is not made again until the next of the
//!   two. Each changed value is a message naming the tool, the value and both numbers; one
//!   more sums them up. It is one undo step, and the job is changed until it is saved;
//!   nothing is written to the job's file. A library that is not on this computer, or that
//!   lost the tool, is a message, and the job keeps its copy.
//! - **Editing a linked tool** in the job's inspector edits the library tool
//!   ([`Shell::apply_linked_tool`]): the values applied are stored to the library tool (which
//!   keeps its own id, T number, notes and group) and put into the job as one `job.edit`, one
//!   undo step. The tool's Name and T number are the job's own and go to the job only. It is
//!   all or nothing: the job the edit would leave is validated first, then the library is
//!   checked and written, then the job is edited; when the validation or the store fails,
//!   neither the library nor the job changes. The job's other copies of the same library
//!   tool take the values in the same edit when the job is valid with them; when it is not
//!   (or the edit renames the tool), a message names them, and they show as *not refreshed*.
//!   The library is outside the job's undo: Undo
//!   puts the job's copy back, not the library tool, and the copy then shows as *not
//!   refreshed* until the library next changes or the job is opened again.
//! - **Detach from library** ([`Shell::detach_tool`]) makes a tool the job's alone: one
//!   `job.edit` removing its `library` and `library_id`.
//! - **Add to job** ([`Shell::add_library_tool`]) copies a library tool into the job with its
//!   link, and names the library among the job's `libraries`; a library tool the job holds
//!   already is selected instead. **Save to library** ([`Shell::save_tool_to_library`]) stores
//!   a tool of the job's own in a library (the first of the job's that is loaded, else the
//!   one the window shows) and links it; should the link fail after the store, a message says
//!   that the tool is stored but not linked.

use crate::Shell;
use crate::editors::Place;
use crate::form::Field;
use crate::messages::code;
use crate::tool_library::Link;
use crate::tool_library::entry_for_job;
use crate::tool_library::job_copy;
use crate::tool_library::library_tool_from;
use crate::tool_library::library_tool_id;
use crate::tool_library::link_status;
use crate::tool_library::scope;
use crate::tool_library::with_tool_saved;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;

/// The library `name` as a library file's JSON, for `tools.sync`.
fn document(l: &crate::libraries::LibraryView) -> Value {
    let mut v = json!({
        "schema": crate::tool_library::TOOLS_SCHEMA, "name": l.name, "tools": l.tools
    });
    if !l.lasers.is_empty() {
        v["lasers"] = json!(l.lasers);
    }
    v
}

/// The patch operations that name `library` among `job`'s `libraries`, if it is not there.
fn name_library(job: &Value, library: &str) -> Vec<Value> {
    match job["libraries"].as_array() {
        Some(list) if list.iter().any(|n| n == library) => Vec::new(),
        Some(_) => vec![json!({ "op": "add", "path": "/libraries/-", "value": library })],
        None => vec![json!({ "op": "add", "path": "/libraries", "value": [library] })],
    }
}

impl Shell {
    /// The open job's tools.
    fn job_tools(&self) -> Vec<Value> {
        self.ws
            .job
            .as_ref()
            .and_then(|j| j.job["tools"].as_array().cloned())
            .unwrap_or_default()
    }

    /// The libraries an operation's Tool choice offers (M2i.8): those the job's `libraries`
    /// name that are on this computer, in the job's order. A job that names none, or none
    /// that is on this computer, is offered the library the tool library's window shows; a
    /// copy from it is linked to that library, which the job then names too.
    pub(crate) fn offered_libraries(&self) -> Vec<&crate::libraries::LibraryView> {
        let listed: Vec<&crate::libraries::LibraryView> = self
            .ws
            .job
            .as_ref()
            .and_then(|j| j.job["libraries"].as_array())
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|n| self.library(n))
            .collect();
        if !listed.is_empty() {
            return listed;
        }
        self.library(&self.first_library_name())
            .into_iter()
            .collect()
    }

    /// The patch operations that name the library of the job tool `entry`, a copy about to
    /// be added, among the open job's `libraries`, if it is from one and not named yet.
    pub(crate) fn names_library_of(&self, entry: &Value) -> Vec<Value> {
        match (entry["library"].as_str(), &self.ws.job) {
            (Some(library), Some(j)) => name_library(&j.job, library),
            _ => Vec::new(),
        }
    }

    /// The tools of the offered libraries, each with its library's name under `library`
    /// (`editors/tool_choice.rs`), as last worked out ([`Shell::update_offered`]).
    pub(crate) fn offered_tools(&self) -> std::sync::Arc<Vec<Value>> {
        self.offered.clone()
    }

    /// Works the offered tools out again: after the libraries, the library shown or the job
    /// changed.
    pub(crate) fn update_offered(&mut self) {
        let tools: Vec<Value> = self
            .offered_libraries()
            .into_iter()
            .flat_map(|l| {
                l.tools.iter().map(|t| {
                    let mut t = t.clone();
                    t["library"] = json!(l.name);
                    t
                })
            })
            .collect();
        if *self.offered != tools {
            self.offered = std::sync::Arc::new(tools);
        }
    }

    /// Refreshes the open job's linked tools from the libraries (`tools.sync`), within the
    /// action under way: one undo step, a message per changed value and one that sums them
    /// up. Nothing runs for a job without linked tools, and nothing is said when no tool
    /// differs.
    pub(crate) fn refresh_from_libraries(&mut self) {
        if !self.job_tools().iter().any(|t| t["library"].is_string()) {
            return;
        }
        let libraries: Vec<Value> = self.libraries.iter().map(document).collect();
        let mut v = match self.call(
            "tools.sync",
            json!({ "session": true, "libraries": libraries }),
        ) {
            Ok(v) => v,
            Err(e) => {
                self.msgs.error(&e, "tools.sync");
                return;
            }
        };
        // "Nothing differs" is no news: only what changed or could not be refreshed is said.
        if let Some(list) = v["diagnostics"].as_array_mut() {
            list.retain(|d| d["code"] != pathcraft_engine::code::NO_CHANGE);
        }
        self.msgs.diagnostics(&v, "tools.sync");
        let changes = v["value"]["changes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if changes.is_empty() {
            return;
        }
        let values: usize = changes
            .iter()
            .map(|c| c["fields"].as_array().map_or(0, Vec::len))
            .sum();
        for c in &changes {
            if let Some(id) = c["tool"].as_str() {
                // The editor shows the tool as the job holds it now.
                self.ws.forms.remove(&format!("tool:{id}"));
            }
        }
        self.msgs.push(
            Severity::Info,
            code::TOOLS_REFRESHED,
            format!(
                "{values} value(s) of {} tool(s) were refreshed from their tool libraries; \
                 the job is changed until it is saved, and Undo takes the refresh back",
                changes.len()
            ),
            None,
            None,
        );
        self.refresh();
    }

    /// *Add to job*: the tool `id` of the library `library` copied into the job's tool list
    /// with its link (`job.edit`), so the job stays complete on its own; the copy is selected
    /// in the job tree. A library tool the job holds already is selected, not copied again.
    pub(crate) fn add_library_tool(&mut self, library: &str, id: &str) {
        let Some(tool) = self
            .library(library)
            .and_then(|l| l.tools.iter().find(|t| t["id"] == id).cloned())
        else {
            return;
        };
        let Some(job) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            return;
        };
        if let Some(have) = job_copy(&job, library, id).and_then(|t| t["id"].as_str()) {
            self.select(crate::workspace::Selection::Tool(have.to_owned()));
            return;
        }
        let entry = entry_for_job(&job, library, &tool);
        let new_id = entry["id"].as_str().unwrap_or_default().to_owned();
        self.begin(scope());
        let summary = if new_id == id {
            format!("add tool {id} from the tool library {library}")
        } else {
            format!("add tool {id} from the tool library {library} as {new_id}")
        };
        let mut patch = vec![json!({ "op": "add", "path": "/tools/-", "value": entry })];
        patch.extend(name_library(&job, library));
        if self
            .edit("job.edit", json!({ "patch": patch, "summary": summary }))
            .is_some()
        {
            self.select(crate::workspace::Selection::Tool(new_id));
        }
    }

    /// The library a tool of the job's own is saved to: the first of the job's `libraries`
    /// that is loaded, else the library the window shows; `None` when there is none yet (the first store
    /// makes "My tools").
    fn save_target(&self) -> Option<String> {
        let listed = self.ws.job.as_ref().and_then(|j| {
            j.job["libraries"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .find(|n| self.library(n).is_some())
                .map(str::to_owned)
        });
        listed.or_else(|| {
            self.library(&self.first_library_name())
                .map(|l| l.name.clone())
        })
    }

    /// *Save to library*: the job tool `id`, as applied in the job, saved to a library in
    /// place of the library tool with its id, or added; the job tool is linked to it from
    /// then on (one `job.edit`).
    pub(crate) fn save_tool_to_library(&mut self, id: &str) {
        let Some(entry) = self.job_tool(id) else {
            return;
        };
        self.begin(scope());
        let target = self.save_target();
        let tools = target
            .as_deref()
            .and_then(|n| self.library(n))
            .map(|l| l.tools.clone())
            .unwrap_or_default();
        let mut plain = entry.clone();
        if let Some(m) = plain.as_object_mut() {
            m.remove("library");
            m.remove("library_id");
        }
        let stored = match with_tool_saved(&tools, &plain) {
            None => true,
            Some(tools) => {
                let done = format!("tool {id} saved to the tool library");
                self.linking = true;
                let ok = match &target {
                    Some(name) => self.store_library_tools(name, tools, done),
                    None => self.store_first_library(tools, done),
                };
                self.linking = false;
                ok
            }
        };
        if !stored {
            return;
        }
        let Some(library) = target.or_else(|| self.libraries.first().map(|l| l.name.clone()))
        else {
            return;
        };
        let Some((i, job)) = self
            .ws
            .job
            .as_ref()
            .and_then(|j| Some((j.position("tools", id)?, j.job.clone())))
        else {
            return;
        };
        let mut patch = vec![json!({
            "op": "add", "path": format!("/tools/{i}/library"), "value": library
        })];
        if entry.get("library_id").is_some_and(|v| !v.is_null()) {
            patch.push(json!({ "op": "remove", "path": format!("/tools/{i}/library_id") }));
        }
        patch.extend(name_library(&job, &library));
        let linked = self.edit(
            "job.edit",
            json!({
                "patch": patch,
                "summary": format!("tool {id} linked to the tool library {library}"),
            }),
        );
        if linked.is_none() {
            // The store is done and outside the job's undo: say what state that leaves.
            self.msgs.push(
                Severity::Warning,
                code::LIBRARY_SAVED,
                format!(
                    "tool {id} is stored in the tool library {library} but could not be \
                     linked to it (the error above): the job's tool stays the job's own"
                ),
                None,
                None,
            );
        }
    }

    /// *Detach from library*: the job tool `id` is the job's alone from here on; one
    /// `job.edit`, which Undo takes back.
    pub(crate) fn detach_tool(&mut self, id: &str) {
        let Some((i, entry)) = self.ws.job.as_ref().and_then(|j| {
            let i = j.position("tools", id)?;
            Some((i, j.job["tools"].get(i)?.clone()))
        }) else {
            return;
        };
        let key = format!("tool:{id}");
        self.begin(crate::messages::Scope::Edit(key));
        let patch: Vec<Value> = ["library", "library_id"]
            .iter()
            .filter(|k| entry.get(**k).is_some_and(|v| !v.is_null()))
            .map(|k| json!({ "op": "remove", "path": format!("/tools/{i}/{k}") }))
            .collect();
        if patch.is_empty() {
            return;
        }
        self.edit(
            "job.edit",
            json!({
                "patch": patch,
                "summary": format!("detach tool {id} from its tool library"),
            }),
        );
    }

    /// *Apply tool* on a tool whose library tool is at hand: the values go to the library
    /// tool and into the job as one undo step (the module's rule). `old` is the job tool as
    /// the job holds it, `new` as the form leaves it.
    pub(crate) fn apply_linked_tool(
        &mut self,
        key: &str,
        fields: &[Field],
        place: &Place,
        old: &Value,
        new: &Value,
    ) {
        let (Link::From { library } | Link::NotRefreshed { library }) =
            link_status(&self.libraries, old)
        else {
            return;
        };
        let old_id = old["id"].as_str().unwrap_or_default();
        let lib_id = library_tool_id(old).to_owned();
        // A new Name is the job's: the copy stays linked to the same library tool.
        let mut new = new.clone();
        if let Some(m) = new.as_object_mut() {
            if new_id_of(m) == Some(lib_id.as_str()) {
                m.remove("library_id");
            } else {
                m.insert("library_id".to_owned(), json!(lib_id));
            }
        }
        let Some(lib_tool) = self
            .library(&library)
            .and_then(|l| l.tools.iter().find(|t| t["id"] == lib_id.as_str()).cloned())
        else {
            return;
        };
        let for_library = library_tool_from(&new, &lib_tool);
        let same = for_library["tool"] == lib_tool["tool"]
            && for_library["presets"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                == lib_tool["presets"]
                    .as_array()
                    .map_or(&[][..], Vec::as_slice);
        let tools: Option<Vec<Value>> = (!same).then(|| {
            self.library(&library)
                .map(|l| {
                    l.tools
                        .iter()
                        .map(|t| {
                            if t["id"] == lib_id.as_str() {
                                for_library.clone()
                            } else {
                                t.clone()
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        let done = format!("library tool {lib_id} of {library} changed from tool {old_id}");
        let summary = if tools.is_some() {
            format!("tool {old_id}, with its library tool in {library}")
        } else {
            format!("tool {old_id}")
        };
        // The job's other copies of the library tool take the values in the same edit, when
        // the job is valid with them; otherwise they stay as they are, and a message says so.
        let others = self.other_copies(old_id, &library, &lib_id, &new, &for_library);
        self.patch_checked_after(key, fields, place, old, &new, &summary, |shell| {
            let Some(tools) = tools else {
                return Some(Vec::new());
            };
            // The job takes the values in the edit that follows, as its one undo step.
            shell.linking = true;
            let ok = shell.store_library_tools(&library, tools, done);
            shell.linking = false;
            ok.then_some(others)
        });
    }
}

impl Shell {
    /// The patch operations that give the job's other copies of the library tool `lib_id` of
    /// `library` the values `for_library` (the library tool as the edit of the job tool
    /// `edited` into `new` leaves it). They are part of the edit only when the job is valid
    /// with them (`job.validate` on the job the whole edit would leave); when it is not, or
    /// the edit renames the tool, none is returned, and a message names the copies left as
    /// they are.
    fn other_copies(
        &mut self,
        edited: &str,
        library: &str,
        lib_id: &str,
        new: &Value,
        for_library: &Value,
    ) -> Vec<Value> {
        let Some(job) = self.ws.job.as_ref().map(|j| j.job.clone()) else {
            return Vec::new();
        };
        let tools = job["tools"].as_array().cloned().unwrap_or_default();
        let mut candidate = job.clone();
        let mut ops = Vec::new();
        let mut ids = Vec::new();
        for (i, t) in tools.iter().enumerate() {
            if t["id"] == edited {
                candidate["tools"][i] = new.clone();
                continue;
            }
            if t["library"] != library || library_tool_id(t) != lib_id {
                continue;
            }
            let fresh = crate::tool_library::refreshed_entry(t, for_library);
            if fresh == *t {
                continue;
            }
            candidate["tools"][i] = fresh.clone();
            ops.push(json!({ "op": "replace", "path": format!("/tools/{i}"), "value": fresh }));
            ids.push(t["id"].as_str().unwrap_or_default().to_owned());
        }
        if ops.is_empty() {
            return ops;
        }
        let renamed = new["id"] != edited;
        if !renamed
            && self
                .call("job.validate", json!({ "job": candidate }))
                .is_ok()
        {
            return ops;
        }
        self.msgs.push(
            Severity::Warning,
            code::TOOLS_REFRESHED,
            format!(
                "the job's other copies of library tool {lib_id} ({}) are not refreshed with \
                 this edit{}; they show as not refreshed until the library next changes or \
                 the job is opened again",
                ids.join(", "),
                if renamed {
                    " (it renames the tool)"
                } else {
                    " (the job would not be valid with them)"
                }
            ),
            None,
            None,
        );
        Vec::new()
    }
}

/// The id in a job tool's fields.
fn new_id_of(m: &serde_json::Map<String, Value>) -> Option<&str> {
    m.get("id").and_then(Value::as_str)
}

#[cfg(test)]
mod tests;
