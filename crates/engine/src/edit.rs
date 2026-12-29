//! The job open in the session, its edits and their undo history (architecture §9).
//!
//! Source: RFC 6901 (JSON Pointer), RFC 6902 (JSON Patch) and RFC 7396 (JSON Merge Patch).
//!
//! Every edit command builds a candidate job as JSON, which goes through the job model's own
//! parser and validator (`Job::from_json`), so an edit is accepted only when the whole job is
//! valid, and a rejected edit leaves the job and the history untouched. An accepted edit is
//! stored as two patches computed from the canonical JSON before and after (`diff`): undo applies
//! the backward one, redo the forward one. Because the job is canonical (`to_value` of the typed
//! job) on both sides, undo returns exactly the earlier job, byte for byte in `Job::to_json`.

use pathcraft_job::Job;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;

/// Undo steps kept per job; the oldest step is dropped beyond it (with an `undo_trimmed` info
/// diagnostic), which caps the memory the history uses.
pub const MAX_HISTORY: usize = 1000;

/// One JSON Patch operation (RFC 6902). Paths are JSON pointers (RFC 6901) into the job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PatchOp {
    /// Insert into an array (before `index`, or `-` to append) or set an object member.
    Add {
        /// Where to add: a JSON pointer into the job (`/setups/0/fixtures/-`).
        path: String,
        /// The value to add, as in the job file.
        value: Value,
    },
    /// Remove an existing value (an array element or object member).
    Remove {
        /// The value to remove: a JSON pointer into the job.
        path: String,
    },
    /// Replace an existing value.
    Replace {
        /// The value to replace: a JSON pointer into the job.
        path: String,
        /// The new value, as in the job file.
        value: Value,
    },
    /// Remove the value at `from` and add it at `path`.
    Move {
        /// The value to move: a JSON pointer into the job.
        from: String,
        /// Where to put it: a JSON pointer into the job as it is after the removal.
        path: String,
    },
    /// Add a copy of the value at `from` at `path`.
    Copy {
        /// The value to copy: a JSON pointer into the job.
        from: String,
        /// Where to add the copy: a JSON pointer into the job.
        path: String,
    },
    /// Fail the whole patch unless the value at `path` equals `value` (numbers compare by value).
    Test {
        /// The value to compare: a JSON pointer into the job.
        path: String,
        /// The value it must equal.
        value: Value,
    },
}

impl PatchOp {
    pub fn path(&self) -> &str {
        match self {
            PatchOp::Add { path, .. }
            | PatchOp::Remove { path }
            | PatchOp::Replace { path, .. }
            | PatchOp::Move { path, .. }
            | PatchOp::Copy { path, .. }
            | PatchOp::Test { path, .. } => path,
        }
    }
}

/// Why a patch operation could not be applied; `field` is `path` or `from`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatchError {
    pub field: &'static str,
    pub message: String,
}

fn perr(field: &'static str, message: impl Into<String>) -> PatchError {
    PatchError {
        field,
        message: message.into(),
    }
}

/// The reference tokens of an RFC 6901 pointer (`""` is the whole document).
pub fn parse_pointer(p: &str) -> Result<Vec<String>, String> {
    if p.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = p.strip_prefix('/') else {
        return Err(format!(
            "`{p}` is not a JSON pointer: it must be empty or start with `/`"
        ));
    };
    rest.split('/')
        .map(|t| {
            // `~1` before `~0`, so `~01` becomes `~1` (RFC 6901 §4).
            let mut out = String::with_capacity(t.len());
            let mut chars = t.chars();
            while let Some(c) = chars.next() {
                if c == '~' {
                    match chars.next() {
                        Some('0') => out.push('~'),
                        Some('1') => out.push('/'),
                        _ => return Err(format!("`{p}`: `~` must be followed by 0 or 1")),
                    }
                } else {
                    out.push(c);
                }
            }
            Ok(out)
        })
        .collect()
}

/// Appends one reference token to a pointer, escaped.
pub fn push_token(base: &str, token: &str) -> String {
    format!("{base}/{}", token.replace('~', "~0").replace('/', "~1"))
}

/// An array index token: decimal digits without a leading zero (RFC 6901 §4).
fn index(token: &str, len: usize, append_ok: bool) -> Option<usize> {
    if append_ok && token == "-" {
        return Some(len);
    }
    let digits = !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit());
    if !digits || (token.len() > 1 && token.starts_with('0')) {
        return None;
    }
    let i: usize = token.parse().ok()?;
    let limit = if append_ok {
        len
    } else {
        len.saturating_sub(1)
    };
    (len > 0 || append_ok).then_some(i).filter(|i| *i <= limit)
}

fn get<'a>(doc: &'a Value, tokens: &[String]) -> Option<&'a Value> {
    tokens.iter().try_fold(doc, |v, t| match v {
        Value::Object(m) => m.get(t),
        Value::Array(a) => index(t, a.len(), false).and_then(|i| a.get(i)),
        _ => None,
    })
}

fn get_mut<'a>(doc: &'a mut Value, tokens: &[String]) -> Option<&'a mut Value> {
    tokens.iter().try_fold(doc, |v, t| match v {
        Value::Object(m) => m.get_mut(t),
        Value::Array(a) => {
            let i = index(t, a.len(), false)?;
            a.get_mut(i)
        }
        _ => None,
    })
}

/// The value at `pointer`, if there is one.
pub fn lookup<'a>(doc: &'a Value, pointer: &str) -> Option<&'a Value> {
    get(doc, &parse_pointer(pointer).ok()?)
}

fn add(
    doc: &mut Value,
    tokens: &[String],
    value: Value,
    field: &'static str,
) -> Result<(), PatchError> {
    let Some((last, parent)) = tokens.split_last() else {
        *doc = value;
        return Ok(());
    };
    match get_mut(doc, parent) {
        Some(Value::Object(m)) => {
            m.insert(last.clone(), value);
            Ok(())
        }
        Some(Value::Array(a)) => {
            let i = index(last, a.len(), true).ok_or_else(|| {
                perr(
                    field,
                    format!("`{last}` is not an index from 0 to {} or `-`", a.len()),
                )
            })?;
            a.insert(i, value);
            Ok(())
        }
        Some(_) => Err(perr(field, "the parent is neither an object nor an array")),
        None => Err(perr(field, "the parent does not exist")),
    }
}

fn remove(doc: &mut Value, tokens: &[String], field: &'static str) -> Result<Value, PatchError> {
    let Some((last, parent)) = tokens.split_last() else {
        return Err(perr(field, "the whole job cannot be removed"));
    };
    match get_mut(doc, parent) {
        Some(Value::Object(m)) => m
            .remove(last)
            .ok_or_else(|| perr(field, format!("no member `{last}`"))),
        Some(Value::Array(a)) => {
            let i = index(last, a.len(), false).ok_or_else(|| {
                perr(
                    field,
                    format!("`{last}` is not an index of an array of {}", a.len()),
                )
            })?;
            Ok(a.remove(i))
        }
        _ => Err(perr(field, "the parent does not exist")),
    }
}

fn tokens(p: &str, field: &'static str) -> Result<Vec<String>, PatchError> {
    parse_pointer(p).map_err(|m| perr(field, m))
}

/// JSON equality with numbers compared by value (`1` equals `1.0`, RFC 6902 §4.6).
pub fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

/// Applies one operation; on an error `doc` may be partly changed, so callers work on a copy.
pub fn apply_op(doc: &mut Value, op: &PatchOp) -> Result<(), PatchError> {
    match op {
        PatchOp::Add { path, value } => add(doc, &tokens(path, "path")?, value.clone(), "path"),
        PatchOp::Remove { path } => remove(doc, &tokens(path, "path")?, "path").map(|_| ()),
        PatchOp::Replace { path, value } => {
            let t = tokens(path, "path")?;
            let slot = get_mut(doc, &t).ok_or_else(|| perr("path", "no value to replace"))?;
            *slot = value.clone();
            Ok(())
        }
        PatchOp::Move { from, path } => {
            let f = tokens(from, "from")?;
            let t = tokens(path, "path")?;
            if t.len() > f.len() && t.starts_with(&f) {
                return Err(perr("path", "a value cannot move into itself"));
            }
            let v = remove(doc, &f, "from")?;
            add(doc, &t, v, "path")
        }
        PatchOp::Copy { from, path } => {
            let v = get(doc, &tokens(from, "from")?)
                .cloned()
                .ok_or_else(|| perr("from", "no value to copy"))?;
            add(doc, &tokens(path, "path")?, v, "path")
        }
        PatchOp::Test { path, value } => match get(doc, &tokens(path, "path")?) {
            Some(v) if json_eq(v, value) => Ok(()),
            Some(v) => Err(perr("path", format!("test failed: the value is {v}"))),
            None => Err(perr("path", "test failed: no value")),
        },
    }
}

/// Applies a JSON Merge Patch (RFC 7396): objects merge member by member, `null` removes a
/// member (so an optional field goes back to its default), anything else replaces.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    if let Value::Object(t) = target {
        for (k, v) in p {
            if v.is_null() {
                t.remove(k);
            } else {
                merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    }
}

/// A patch that turns `a` into `b`: objects member by member, arrays of equal length element by
/// element, anything else (including arrays whose length changed) replaced whole. Applying it to
/// a value equal to `a` gives a value equal to `b`.
pub fn diff(a: &Value, b: &Value) -> Vec<PatchOp> {
    let mut out = Vec::new();
    diff_into(a, b, "", &mut out);
    out
}

fn diff_into(a: &Value, b: &Value, at: &str, out: &mut Vec<PatchOp>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().filter(|k| !y.contains_key(*k)) {
                out.push(PatchOp::Remove {
                    path: push_token(at, k),
                });
            }
            for (k, w) in y {
                let p = push_token(at, k);
                match x.get(k) {
                    Some(v) => diff_into(v, w, &p, out),
                    None => out.push(PatchOp::Add {
                        path: p,
                        value: w.clone(),
                    }),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                diff_into(v, w, &format!("{at}/{i}"), out);
            }
        }
        _ => out.push(PatchOp::Replace {
            path: at.to_owned(),
            value: b.clone(),
        }),
    }
}

/// A step not yet taken: the job after it, the changed pointers, and the step's entry.
pub type Peeked = (Value, Vec<String>, HistoryEntry);

/// One entry of the history, as `job.get` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryEntry {
    /// The command that made the edit, such as `op.update`.
    pub command: String,
    /// What it changed, in a few words.
    pub summary: String,
}

#[derive(Debug, Clone)]
struct Step {
    entry: HistoryEntry,
    forward: Vec<PatchOp>,
    backward: Vec<PatchOp>,
    before: u64,
    after: u64,
}

/// The job open in the session with its undo and redo stacks.
#[derive(Debug, Clone)]
pub struct JobDoc {
    job: Job,
    /// The job file, when the job was opened from or saved to one; part paths are relative to it.
    pub path: Option<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Every state the job has been in gets a number, so `modified` survives undo and redo.
    state: u64,
    next_state: u64,
    saved: Option<u64>,
}

impl JobDoc {
    /// A freshly opened job; `saved` when it is the content of `path`.
    pub fn new(job: Job, path: Option<String>, saved: bool) -> Self {
        JobDoc {
            job,
            path,
            undo: Vec::new(),
            redo: Vec::new(),
            state: 0,
            next_state: 1,
            saved: saved.then_some(0),
        }
    }

    pub fn job(&self) -> &Job {
        &self.job
    }

    /// The canonical JSON of the job, which every edit patches.
    pub fn value(&self) -> Value {
        serde_json::to_value(&self.job).unwrap_or(Value::Null)
    }

    /// True when the job differs from the file it was last opened from or saved to.
    pub fn modified(&self) -> bool {
        self.saved != Some(self.state)
    }

    /// Takes `paths` (one per part, in order) as the parts' source paths, with no undo step:
    /// `job.save` names the same files relative to the job's new file (M2m.15), and rebases
    /// the steps with [`JobDoc::rebase_history`].
    pub fn set_part_paths(&mut self, paths: &[String]) {
        for (part, p) in self.job.parts.iter_mut().zip(paths) {
            p.clone_into(&mut part.source.path);
        }
    }

    /// Rewrites every part path the undo and redo steps record with `f` (M2m.15: `job.save`
    /// names the files relative to the job's new file), wherever a step's value holds one: the
    /// whole job, the parts, a part, its source, or the path itself.
    pub fn rebase_history(&mut self, f: impl Fn(&str) -> String) {
        for step in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            for op in step.forward.iter_mut().chain(step.backward.iter_mut()) {
                if let PatchOp::Add { path, value }
                | PatchOp::Replace { path, value }
                | PatchOp::Test { path, value } = op
                {
                    rebase_value(path, value, &f);
                }
            }
        }
    }

    pub fn mark_saved(&mut self, path: String) {
        self.path = Some(path);
        self.saved = Some(self.state);
    }

    pub fn undo_entries(&self) -> Vec<HistoryEntry> {
        self.undo.iter().rev().map(|s| s.entry.clone()).collect()
    }

    pub fn redo_entries(&self) -> Vec<HistoryEntry> {
        self.redo.iter().rev().map(|s| s.entry.clone()).collect()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Records an accepted edit from the current job to `new` and returns the pointers it
    /// changed. Returns `None` (and records nothing) when `new` equals the current job. The
    /// second value is true when the oldest step was dropped (`MAX_HISTORY`).
    pub fn commit(&mut self, new: Job, entry: HistoryEntry) -> Option<(Vec<String>, bool)> {
        if new.to_json() == self.job.to_json() {
            return None;
        }
        let a = self.value();
        let b = serde_json::to_value(&new).unwrap_or(Value::Null);
        let forward = diff(&a, &b);
        let backward = diff(&b, &a);
        let changed = forward.iter().map(|o| o.path().to_owned()).collect();
        let after = self.next_state;
        self.next_state = self.next_state.saturating_add(1);
        self.undo.push(Step {
            entry,
            forward,
            backward,
            before: self.state,
            after,
        });
        let trimmed = self.undo.len() > MAX_HISTORY;
        if trimmed {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.job = new;
        self.state = after;
        Some((changed, trimmed))
    }

    /// The job one step back or forward, not yet applied: the candidate value, the changed
    /// pointers and the step's entry. `None` when there is no such step.
    pub fn peek(&self, back: bool) -> Option<Result<Peeked, PatchError>> {
        let step = if back {
            self.undo.last()
        } else {
            self.redo.last()
        }?;
        let ops = if back { &step.backward } else { &step.forward };
        let mut v = self.value();
        for op in ops {
            if let Err(e) = apply_op(&mut v, op) {
                return Some(Err(e));
            }
        }
        let changed = ops.iter().map(|o| o.path().to_owned()).collect();
        Some(Ok((v, changed, step.entry.clone())))
    }

    /// Moves one step back or forward to `job` (from `peek`, validated by the caller).
    pub fn step(&mut self, back: bool, job: Job) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(s) = from.pop() {
            self.state = if back { s.before } else { s.after };
            to.push(s);
            self.job = job;
        }
    }
}

/// The part paths in `value`, the value at pointer `at` of a job, rewritten with `f`.
fn rebase_value(at: &str, value: &mut Value, f: &impl Fn(&str) -> String) {
    let Ok(toks) = parse_pointer(at) else {
        return;
    };
    let toks: Vec<&str> = toks.iter().map(String::as_str).collect();
    let mut one = |part: &mut Value| {
        if let Some(p) = part.pointer_mut("/source/path")
            && let Some(s) = p.as_str()
        {
            *p = Value::String(f(s));
        }
    };
    match toks.as_slice() {
        [] => {
            if let Some(parts) = value.get_mut("parts").and_then(Value::as_array_mut) {
                parts.iter_mut().for_each(&mut one);
            }
        }
        ["parts"] => {
            if let Some(parts) = value.as_array_mut() {
                parts.iter_mut().for_each(&mut one);
            }
        }
        ["parts", _] => one(value),
        ["parts", _, "source"] => {
            if let Some(p) = value.get_mut("path")
                && let Some(s) = p.as_str()
            {
                *p = Value::String(f(s));
            }
        }
        ["parts", _, "source", "path"] => {
            if let Some(s) = value.as_str() {
                *value = Value::String(f(s));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn patch(doc: &Value, ops: Value) -> Result<Value, PatchError> {
        let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
        let mut d = doc.clone();
        for op in &ops {
            apply_op(&mut d, op)?;
        }
        Ok(d)
    }

    #[test]
    fn pointers_follow_rfc_6901() {
        assert_eq!(parse_pointer("").unwrap(), Vec::<String>::new());
        assert_eq!(
            parse_pointer("/a~1b/m~0n/~01").unwrap(),
            ["a/b", "m~n", "~1"]
        );
        assert_eq!(parse_pointer("/").unwrap(), [""]);
        assert!(parse_pointer("a").is_err());
        assert!(parse_pointer("/a~2").is_err());
        assert_eq!(push_token("/x", "a/b~"), "/x/a~1b~0");
        let doc = json!({ "a": [1, 2], "": 3 });
        assert_eq!(lookup(&doc, "/a/1"), Some(&json!(2)));
        assert_eq!(lookup(&doc, "/"), Some(&json!(3)));
        assert_eq!(lookup(&doc, "/a/01"), None);
        assert_eq!(lookup(&doc, "/a/2"), None);
        assert_eq!(lookup(&doc, "/a/-"), None);
        assert_eq!(lookup(&doc, "/a/18446744073709551616"), None);
    }

    /// Examples of RFC 6902 appendix A.
    #[test]
    fn patches_follow_rfc_6902() {
        let d = json!({ "foo": ["bar", "baz"] });
        assert_eq!(
            patch(
                &d,
                json!([{ "op": "add", "path": "/foo/1", "value": "qux" }])
            )
            .unwrap(),
            json!({ "foo": ["bar", "qux", "baz"] })
        );
        assert_eq!(
            patch(&d, json!([{ "op": "add", "path": "/foo/-", "value": "q" }])).unwrap(),
            json!({ "foo": ["bar", "baz", "q"] })
        );
        assert_eq!(
            patch(&d, json!([{ "op": "remove", "path": "/foo/0" }])).unwrap(),
            json!({ "foo": ["baz"] })
        );
        let d = json!({ "foo": { "bar": "baz", "waldo": "fred" }, "qux": { "corge": "grault" } });
        assert_eq!(
            patch(
                &d,
                json!([{ "op": "move", "from": "/foo/waldo", "path": "/qux/thud" }])
            )
            .unwrap(),
            json!({ "foo": { "bar": "baz" }, "qux": { "corge": "grault", "thud": "fred" } })
        );
        let d = json!({ "foo": ["all", "grass", "cows", "eat"] });
        assert_eq!(
            patch(
                &d,
                json!([{ "op": "move", "from": "/foo/1", "path": "/foo/3" }])
            )
            .unwrap(),
            json!({ "foo": ["all", "cows", "eat", "grass"] })
        );
        let d = json!({ "baz": "qux", "foo": "bar" });
        assert!(
            patch(
                &d,
                json!([{ "op": "test", "path": "/baz", "value": "bar" }])
            )
            .is_err()
        );
        assert!(
            patch(
                &json!({ "n": 1.0 }),
                json!([{ "op": "test", "path": "/n", "value": 1 }])
            )
            .is_ok()
        );
        assert!(patch(&d, json!([{ "op": "add", "path": "/baz/bat", "value": 1 }])).is_err());
        assert!(
            patch(
                &d,
                json!([{ "op": "replace", "path": "/nope", "value": 1 }])
            )
            .is_err()
        );
        assert!(patch(&d, json!([{ "op": "remove", "path": "" }])).is_err());
        let d = json!({ "a": { "b": 1 } });
        assert!(patch(&d, json!([{ "op": "move", "from": "/a", "path": "/a/c" }])).is_err());
        assert_eq!(
            patch(&d, json!([{ "op": "copy", "from": "/a", "path": "/c" }])).unwrap(),
            json!({ "a": { "b": 1 }, "c": { "b": 1 } })
        );
        assert_eq!(
            patch(&d, json!([{ "op": "replace", "path": "", "value": [] }])).unwrap(),
            json!([])
        );
        let a = json!({ "x": [1] });
        assert!(patch(&a, json!([{ "op": "add", "path": "/x/2", "value": 0 }])).is_err());
        assert!(patch(&a, json!([{ "op": "add", "path": "/x/01", "value": 0 }])).is_err());
    }

    /// RFC 7396 appendix A, a few rows.
    #[test]
    fn merge_patches_follow_rfc_7396() {
        let cases = [
            (
                json!({ "a": "b" }),
                json!({ "a": "c" }),
                json!({ "a": "c" }),
            ),
            (
                json!({ "a": "b" }),
                json!({ "b": "c" }),
                json!({ "a": "b", "b": "c" }),
            ),
            (json!({ "a": "b" }), json!({ "a": null }), json!({})),
            (
                json!({ "a": [{ "b": "c" }] }),
                json!({ "a": [1] }),
                json!({ "a": [1] }),
            ),
            (
                json!({ "e": null }),
                json!({ "a": 1 }),
                json!({ "e": null, "a": 1 }),
            ),
            (
                json!([1, 2]),
                json!({ "a": "b", "c": null }),
                json!({ "a": "b" }),
            ),
            (
                json!({}),
                json!({ "a": { "bb": { "ccc": null } } }),
                json!({ "a": { "bb": {} } }),
            ),
        ];
        for (mut t, p, want) in cases {
            merge_patch(&mut t, &p);
            assert_eq!(t, want);
        }
    }

    #[test]
    fn diff_round_trips() {
        let a = json!({ "k": [1, { "x": 2, "y": [3] }], "gone": true, "s": "t", "a/b": 1 });
        let b = json!({ "k": [1, { "x": 5, "y": [3, 4] }], "new": null, "s": "t", "a/b": 2 });
        for (from, to) in [(&a, &b), (&b, &a), (&a, &a)] {
            let mut v = from.clone();
            for op in diff(from, to) {
                apply_op(&mut v, &op).unwrap();
            }
            assert_eq!(&v, to);
        }
        assert!(diff(&a, &a).is_empty());
    }
}
