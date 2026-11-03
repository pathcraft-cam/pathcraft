//! An operation's Tool choice (M2b.18, the owner on #140): the job's tools, then the tools of
//! the user's tool library (M2b.25, the demo tools of a fresh installation among them), each
//! labelled as coming from the library. A tool is no step of its own before an operation.
//!
//! A library tool is chosen under a value no job tool id can have ([`library_choice`]: the job
//! format's ids have no `:`). Applying the operation copies the tool into the job as *Add to
//! job* does ([`crate::tool_library::entry_for_job`]: a free id and T number where the job
//! uses its own, never overwriting one; the choice says which id it gets) and adds or changes
//! the operation in the same `job.edit`, so the two are one undo step. A library tool the job
//! already holds as it is (the same id, cutter and presets) is offered once, as the job's.

use serde_json::Value;

/// The start of a library tool's choice value: `library:flat6.35`.
pub(crate) const FROM_LIBRARY: &str = "library:";

/// The choice value of library tool `id`.
pub(crate) fn library_choice(id: &str) -> String {
    format!("{FROM_LIBRARY}{id}")
}

/// The library tool a choice value names, if it names one.
pub(crate) fn library_id(choice: &str) -> Option<&str> {
    choice.strip_prefix(FROM_LIBRARY)
}

/// A tool's cutter without its T number, which a copy may change.
fn cutter(tool: &Value) -> Value {
    let mut t = tool["tool"].clone();
    if let Some(m) = t.as_object_mut() {
        m.remove("number");
    }
    t
}

/// Whether `job` holds the library tool `lib` as it is: its id, cutter and presets.
fn in_job(job: &Value, lib: &Value) -> bool {
    let presets = |t: &Value| t["presets"].as_array().cloned().unwrap_or_default();
    job["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["id"] == lib["id"] && cutter(t) == cutter(lib) && presets(t) == presets(lib))
}

/// The library tools offered beside the job's: those the job does not hold as they are.
fn offered<'a>(job: &'a Value, library: &'a [Value]) -> impl Iterator<Item = &'a Value> {
    library
        .iter()
        .filter(|t| t["id"].as_str().is_some() && !in_job(job, t))
}

/// The choices of the Tool field: the job's tool ids, then the offered library tools, each
/// with the words it shows: "flat6.35 (from your tool library, demo)", or, where the job uses
/// its id, "flat6 (from your tool library, added as flat6-2)". A job tool shows its id.
pub(crate) fn tool_choices(job: &Value, library: &[Value]) -> (Vec<String>, Vec<(String, String)>) {
    let mut values: Vec<String> = job["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect();
    let mut texts = Vec::new();
    for t in offered(job, library) {
        let id = t["id"].as_str().unwrap_or_default();
        let entry = crate::tool_library::entry_for_job(job, t);
        let mut notes = vec!["from your tool library".to_owned()];
        if crate::tool_library::is_demo(t) {
            notes.push("demo".to_owned());
        }
        match entry["id"].as_str() {
            Some(new) if new != id => notes.push(format!("added as {new}")),
            _ => {}
        }
        let value = library_choice(id);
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
        Some(id) => library
            .iter()
            .find(|t| t["id"] == id)
            .map(|t| crate::tool_library::entry_for_job(job, t)),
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
    let Some(id) = op["tool"].as_str().and_then(library_id) else {
        return Ok(None);
    };
    let Some(tool) = library.iter().find(|t| t["id"] == id) else {
        return Err(format!(
            "your tool library has no tool {id} (any more): choose another tool"
        ));
    };
    let entry = crate::tool_library::entry_for_job(job, tool);
    let mut op = op.clone();
    op["tool"] = entry["id"].clone();
    Ok(Some((op, entry)))
}

/// The words of the history and the Messages tab for the copy of library tool `op_tool`
/// (its choice value) as `entry`: "tool flat6.35 from the tool library", "tool flat6 from the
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

    fn lib_tool(id: &str, d: f64, demo: bool) -> Value {
        json!({
            "id": id,
            "tool": { "number": 1, "name": id, "cutter": { "kind": "flat", "d": d } },
            "demo": demo,
        })
    }

    /// The job's tools first, then the library's, labelled; a clash names the copy's id, and
    /// a tool the job holds as it is is offered once.
    #[test]
    fn the_choices_are_the_jobs_then_the_librarys() {
        let library = [
            lib_tool("flat3", 3.0, true),
            lib_tool("flat6", 6.0, false),
            lib_tool("ball6", 6.0, false),
        ];
        let job = json!({ "tools": [
            { "id": "flat6", "tool": { "number": 1, "name": "flat6",
              "cutter": { "kind": "flat", "d": 5.0 } } },
            { "id": "ball6", "tool": { "number": 7, "name": "ball6",
              "cutter": { "kind": "flat", "d": 6.0 } } },
        ] });
        let (values, texts) = tool_choices(&job, &library);
        assert_eq!(values, ["flat6", "ball6", "library:flat3", "library:flat6"]);
        assert_eq!(
            texts,
            [
                (
                    "library:flat3".to_owned(),
                    "flat3 (from your tool library, demo)".to_owned()
                ),
                (
                    "library:flat6".to_owned(),
                    "flat6 (from your tool library, added as flat6-2)".to_owned()
                ),
            ]
        );
        // No job tools: the library's alone.
        let (values, _) = tool_choices(&json!({ "tools": [] }), &library);
        assert_eq!(values, ["library:flat3", "library:flat6", "library:ball6"]);
    }

    /// An operation naming a library tool names its copy, which never takes a job tool's id.
    #[test]
    fn a_library_tool_is_copied_under_a_free_id() {
        let library = [lib_tool("flat6", 6.0, false)];
        let job = json!({ "tools": [
            { "id": "flat6", "tool": { "number": 1, "cutter": { "kind": "flat", "d": 5.0 } } },
        ] });
        let op = json!({ "tool": "library:flat6", "kind": { "pocket": {} } });
        let (op, entry) = with_library_tool(&job, &library, &op).unwrap().unwrap();
        assert_eq!(op["tool"], "flat6-2");
        assert_eq!(entry["id"], "flat6-2");
        assert_eq!(entry["tool"]["number"], 2);
        assert_eq!(
            copied_text("library:flat6", &entry),
            "tool flat6 from the tool library as flat6-2"
        );
        // A job tool is left alone; a library tool gone is an error.
        let own = json!({ "tool": "flat6" });
        assert_eq!(with_library_tool(&job, &library, &own), Ok(None));
        let gone = json!({ "tool": "library:nope" });
        assert!(with_library_tool(&job, &library, &gone).is_err());
        assert_eq!(
            chosen_tool(&job, &library, "library:flat6").map(|t| t["id"].clone()),
            Some(json!("flat6-2"))
        );
    }
}
