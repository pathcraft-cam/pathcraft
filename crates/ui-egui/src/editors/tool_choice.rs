//! An operation's Tool choice (M2b.18, the owner on #140): the job's tools, then the tools of
//! the libraries the job uses (M2i.8: those its `libraries` name that are on this computer;
//! for a job that names none, the library the tool library's window shows), each labelled as
//! coming from a library. A tool is no step of its own before an operation.
//!
//! The offered tools are library tools as `tools.load` hands them out, each with the name of
//! its library under `library` ([`crate::Shell::offered_tools`]). One is chosen under a value
//! no job tool id can have ([`library_choice`]: the job format's ids have no `:`). Applying
//! the operation copies the tool into the job as *Add to job* does
//! ([`crate::tool_library::entry_for_job`]: linked to its library tool, with a free id and T
//! number where the job uses its own, never overwriting one; the choice says which id it
//! gets) and adds or changes the operation in the same `job.edit`, so the two are one undo
//! step. A library tool the job already holds a copy of is offered once, as the job's.

use serde_json::Value;

/// The start of a library tool's choice value: `library:flat6.35@My tools`.
pub(crate) const FROM_LIBRARY: &str = "library:";

/// The library an offered tool is in; empty when it names none.
fn library_of(tool: &Value) -> &str {
    tool["library"].as_str().unwrap_or_default()
}

/// The choice value of the offered library tool `tool`: its id, then `@` and its library
/// (an id has no `@`; a library's name may have anything).
pub(crate) fn library_choice(tool: &Value) -> String {
    let id = tool["id"].as_str().unwrap_or_default();
    match library_of(tool) {
        "" => format!("{FROM_LIBRARY}{id}"),
        name => format!("{FROM_LIBRARY}{id}@{name}"),
    }
}

/// The id of the library tool a choice value names, if it names one.
pub(crate) fn library_id(choice: &str) -> Option<&str> {
    let rest = choice.strip_prefix(FROM_LIBRARY)?;
    Some(rest.split_once('@').map_or(rest, |(id, _)| id))
}

/// The offered library tool a choice value names.
pub(crate) fn chosen_library_tool<'a>(library: &'a [Value], choice: &str) -> Option<&'a Value> {
    library_id(choice)?;
    library.iter().find(|t| library_choice(t) == choice)
}

/// The library tools offered beside the job's: those the job holds no copy of (M2i.7: a
/// copy is the job tool linked to it).
fn offered<'a>(job: &'a Value, library: &'a [Value]) -> impl Iterator<Item = &'a Value> {
    library.iter().filter(move |t| {
        t["id"]
            .as_str()
            .is_some_and(|id| crate::tool_library::job_copy(job, library_of(t), id).is_none())
    })
}

/// The choices of the Tool field: the job's tool ids, then the offered library tools, each
/// with the words it shows: "flat6.35 (from your tool library, demo)", or, where the job uses
/// its id, "flat6 (from your tool library, added as flat6-2)"; with tools of several
/// libraries, each names its own ("from Shop"). A job tool shows its id.
///
/// Only the tools an operation of `kind` (as in the job file) plans with are offered
/// (`pathcraft_engine::commands::tools::operation_takes_tool`, M2l.7), as it is or with its
/// kind's defaults, and the tool `chosen`, so a choice made before stays shown and planning
/// names what is wrong with it.
pub(crate) fn tool_choices(
    job: &Value,
    library: &[Value],
    kind: &Value,
    chosen: &str,
) -> (Vec<String>, Vec<(String, String)>) {
    // The kind as saved, or with its defaults: a switch in the form (adaptive passes, isolation)
    // may change what it takes before it is applied, so the chooser offers both, and planning
    // names a tool the edited operation refuses.
    let plain = kind
        .as_object()
        .and_then(|m| m.keys().next())
        .map(|name| serde_json::json!({ name: {} }));
    let takes = |t: &Value| {
        let takes = |k: &Value| pathcraft_engine::commands::tools::operation_takes_tool(k, t);
        takes(kind) || plain.as_ref().is_some_and(takes)
    };
    let mut values: Vec<String> = job["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| takes(t) || t["id"] == chosen)
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect();
    let several = library
        .first()
        .is_some_and(|f| library.iter().any(|t| library_of(t) != library_of(f)));
    let mut texts = Vec::new();
    for t in offered(job, library).filter(|t| takes(t) || library_choice(t) == chosen) {
        let id = t["id"].as_str().unwrap_or_default();
        let entry = crate::tool_library::entry_for_job(job, library_of(t), t);
        let mut notes = vec![if several {
            format!("from {}", library_of(t))
        } else {
            "from your tool library".to_owned()
        }];
        if crate::tool_library::is_demo(t) {
            notes.push("demo".to_owned());
        }
        match entry["id"].as_str() {
            Some(new) if new != id => notes.push(format!("added as {new}")),
            _ => {}
        }
        let value = library_choice(t);
        texts.push((value.clone(), format!("{id} ({})", notes.join(", "))));
        values.push(value);
    }
    (values, texts)
}

/// The tool a choice value stands for, as the job would hold it: the job's tool, or the
/// library tool as its copy would be (for the presets and the diameter a new operation's
/// fields show).
pub(crate) fn chosen_tool(job: &Value, library: &[Value], choice: &str) -> Option<Value> {
    match library_id(choice) {
        Some(_) => chosen_library_tool(library, choice)
            .map(|t| crate::tool_library::entry_for_job(job, library_of(t), t)),
        None => job["tools"]
            .as_array()?
            .iter()
            .find(|t| t["id"] == choice)
            .cloned(),
    }
}

/// An operation whose tool is a library tool, for `job`: the operation naming the copy's id,
/// and the copy to add to the job's tools. `Ok(None)` when its tool is not a library tool;
/// `Err` says why when the library has no such tool (any more).
pub(crate) fn with_library_tool(
    job: &Value,
    library: &[Value],
    op: &Value,
) -> Result<Option<(Value, Value)>, String> {
    let choice = op["tool"].as_str().unwrap_or_default();
    let Some(id) = library_id(choice) else {
        return Ok(None);
    };
    let Some(tool) = chosen_library_tool(library, choice) else {
        let name = choice.split_once('@').map_or("", |(_, name)| name);
        // Its library is still offered but lost the tool, or is no longer offered (it left
        // the job's libraries, by an undo for one, or this computer).
        return Err(if name.is_empty() {
            format!("your tool library has no tool {id} (any more): choose another tool")
        } else if library.iter().any(|t| library_of(t) == name) {
            format!("the tool library {name} has no tool {id} (any more): choose another tool")
        } else {
            format!(
                "the tool library {name} is no longer offered to this job, so its tool {id} \
                 cannot be copied: choose another tool"
            )
        });
    };
    let entry = crate::tool_library::entry_for_job(job, library_of(tool), tool);
    let mut op = op.clone();
    op["tool"] = entry["id"].clone();
    Ok(Some((op, entry)))
}

/// What the Messages tab says of a library tool copied with its operation: "tool flat6.35
/// from the tool library", or, where the job uses its id, "tool flat6 from the
/// tool library as flat6-2".
pub(crate) fn copied_text(op_tool: &str, entry: &Value) -> String {
    let id = library_id(op_tool).unwrap_or(op_tool);
    match entry["id"].as_str() {
        Some(new) if new != id => format!("tool {id} from the tool library as {new}"),
        _ => format!("tool {id} from the tool library"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A tool of the library `library` as the shell offers it.
    fn lib_tool(library: &str, id: &str, d: f64, demo: bool) -> Value {
        json!({
            "id": id,
            "tool": { "number": 1, "name": id, "cutter": { "kind": "flat", "d": d } },
            "demo": demo,
            "library": library,
        })
    }

    /// The job's tools first, then the library's, labelled; a clash names the copy's id, and
    /// a library tool the job holds a copy of (a tool linked to it) is offered once.
    #[test]
    fn the_choices_are_the_jobs_then_the_librarys() {
        let library = [
            lib_tool("Shop", "flat3", 3.0, true),
            lib_tool("Shop", "flat6", 6.0, false),
            lib_tool("Shop", "ball6", 6.0, false),
        ];
        let job = json!({ "tools": [
            { "id": "flat6", "tool": { "number": 1, "name": "flat6",
              "cutter": { "kind": "flat", "d": 5.0 } } },
            { "id": "ball6", "library": "Shop", "tool": { "number": 7, "name": "ball6",
              "cutter": { "kind": "flat", "d": 6.0 } } },
        ] });
        let (values, texts) = tool_choices(&job, &library, &Value::Null, "");
        assert_eq!(
            values,
            ["flat6", "ball6", "library:flat3@Shop", "library:flat6@Shop"]
        );
        assert_eq!(
            texts,
            [
                (
                    "library:flat3@Shop".to_owned(),
                    "flat3 (from your tool library, demo)".to_owned()
                ),
                (
                    "library:flat6@Shop".to_owned(),
                    "flat6 (from your tool library, added as flat6-2)".to_owned()
                ),
            ]
        );
        // No job tools: the library's alone.
        let (values, _) = tool_choices(&json!({ "tools": [] }), &library, &Value::Null, "");
        assert_eq!(
            values,
            [
                "library:flat3@Shop",
                "library:flat6@Shop",
                "library:ball6@Shop"
            ]
        );
    }

    /// Tools of several libraries each name their library; two libraries may hold a tool of
    /// one id, and the job's copy of the one hides only that one.
    #[test]
    fn tools_of_several_libraries_name_their_library() {
        let library = [
            lib_tool("Shop", "flat6", 6.0, false),
            lib_tool("Bench @ home", "flat6", 6.0, true),
        ];
        let job = json!({ "tools": [] });
        let (values, texts) = tool_choices(&job, &library, &Value::Null, "");
        assert_eq!(values, ["library:flat6@Shop", "library:flat6@Bench @ home"]);
        assert_eq!(texts[0].1, "flat6 (from Shop)");
        assert_eq!(texts[1].1, "flat6 (from Bench @ home, demo)");
        assert_eq!(library_id("library:flat6@Bench @ home"), Some("flat6"));
        let op = json!({ "tool": "library:flat6@Bench @ home" });
        let (_, entry) = with_library_tool(&job, &library, &op).unwrap().unwrap();
        assert_eq!(entry["library"], "Bench @ home");
        // With Shop's copy in the job, Bench's is still offered, under a free id.
        let job = json!({ "tools": [{ "id": "flat6", "library": "Shop",
            "tool": { "number": 1, "cutter": { "kind": "flat", "d": 6.0 } } }] });
        let (values, texts) = tool_choices(&job, &library, &Value::Null, "");
        assert_eq!(values, ["flat6", "library:flat6@Bench @ home"]);
        assert_eq!(
            texts[0].1,
            "flat6 (from Bench @ home, demo, added as flat6-2)"
        );
        let (op, entry) = with_library_tool(&job, &library, &op).unwrap().unwrap();
        assert_eq!(op["tool"], "flat6-2");
        assert_eq!(
            (&entry["library"], &entry["library_id"]),
            (&json!("Bench @ home"), &json!("flat6"))
        );
    }

    /// An operation naming a library tool names its copy, which never takes a job tool's id.
    #[test]
    fn a_library_tool_is_copied_under_a_free_id() {
        let library = [lib_tool("Shop", "flat6", 6.0, false)];
        let job = json!({ "tools": [
            { "id": "flat6", "tool": { "number": 1, "cutter": { "kind": "flat", "d": 5.0 } } },
        ] });
        let op = json!({ "tool": "library:flat6@Shop", "kind": { "pocket": {} } });
        let (op, entry) = with_library_tool(&job, &library, &op).unwrap().unwrap();
        assert_eq!(op["tool"], "flat6-2");
        assert_eq!(entry["id"], "flat6-2");
        // The copy is linked to its library tool (M2i.7).
        assert_eq!(entry["library"], "Shop");
        assert_eq!(entry["library_id"], "flat6");
        assert_eq!(entry["tool"]["number"], 2);
        assert_eq!(
            copied_text("library:flat6@Shop", &entry),
            "tool flat6 from the tool library as flat6-2"
        );
        // A job tool is left alone; a library tool gone is an error.
        let own = json!({ "tool": "flat6" });
        assert_eq!(with_library_tool(&job, &library, &own), Ok(None));
        let gone = json!({ "tool": "library:nope@Shop" });
        assert_eq!(
            with_library_tool(&job, &library, &gone).unwrap_err(),
            "the tool library Shop has no tool nope (any more): choose another tool"
        );
        let unoffered = json!({ "tool": "library:flat6@Bench" });
        assert_eq!(
            with_library_tool(&job, &library, &unoffered).unwrap_err(),
            "the tool library Bench is no longer offered to this job, so its tool flat6 \
             cannot be copied: choose another tool"
        );
        assert_eq!(
            chosen_tool(&job, &library, "library:flat6@Shop").map(|t| t["id"].clone()),
            Some(json!("flat6-2"))
        );
        // A tool that names no library (a list not from the shell) gives a copy of the job's
        // own.
        let bare = [json!({ "id": "x", "tool": { "cutter": { "kind": "flat", "d": 3.0 } } })];
        let op = json!({ "tool": "library:x" });
        let (_, entry) = with_library_tool(&job, &bare, &op).unwrap().unwrap();
        assert!(entry.get("library").is_none());
    }

    /// An operation is offered only the tools it plans with, and the one already chosen.
    #[test]
    fn only_the_tools_the_operation_takes_are_offered() {
        let library = [
            lib_tool("Shop", "flat3", 3.0, false),
            lib_tool("Shop", "ball6", 6.0, false),
        ];
        let mut ball = lib_tool("", "ball-job", 6.0, false);
        ball["tool"]["cutter"] = json!({ "kind": "ball", "d": 6.0 });
        let mut lib_ball = library[1].clone();
        lib_ball["tool"]["cutter"] = json!({ "kind": "ball", "d": 6.0 });
        let library = [library[0].clone(), lib_ball];
        let job = json!({ "tools": [
            { "id": "flat6", "tool": { "number": 1, "cutter": { "kind": "flat", "d": 6.0 } } },
            ball,
        ] });
        let drill = json!({ "drill": {} });
        let (values, _) = tool_choices(&job, &library, &drill, "");
        assert_eq!(values, ["flat6", "library:flat3@Shop"]);
        // A 3D finish takes the ball end mills.
        let raster = json!({ "dropcutter": {} });
        let (values, _) = tool_choices(&job, &library, &raster, "");
        assert_eq!(
            values,
            [
                "flat6",
                "ball-job",
                "library:flat3@Shop",
                "library:ball6@Shop"
            ]
        );
        // Z-level roughing with adaptive passes takes flat end mills only, without them the ball
        // too: both are offered, the form's switch decides.
        let adaptive = json!({ "zlevel": { "adaptive": {} } });
        let (values, _) = tool_choices(&job, &library, &adaptive, "");
        assert!(values.contains(&"ball-job".to_owned()), "{values:?}");
        // The chosen tool stays, though the drill refuses it.
        let (values, _) = tool_choices(&job, &library, &drill, "ball-job");
        assert_eq!(values, ["flat6", "ball-job", "library:flat3@Shop"]);
    }
}
