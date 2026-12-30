//! The app and the file formats stay in step: every leaf of `pathcraft.job/1` and
//! `pathcraft.tools/1` is written by an editor's field table, by a named action, or is listed
//! as not in the app with its class and reason. A new format field without an editor fails
//! here, so the pull request that adds it either adds the field or a row below saying why not
//! (the gap the owner's ruler test found for `laser_line.onto` and the job's lasers).
//!
//! The test fails on: a leaf no table, action or list covers; a list entry that matches no leaf
//! (stale); a `NOT_IN_APP` entry an editor now covers (the list must shrink); a field of an
//! operation kind (`/kind/<k>/…`) missing from that kind's own editor; an action label that is
//! no longer an action; a shown default that differs from the format's constant.
//!
//! Leaves are JSON pointers with `*` for an array's items, `{key}` for a map's, and `=value`
//! for a unit variant or a tag value.

use crate::editors::fields::OpContext;
use crate::form::Field;
use crate::form::Kind;
use crate::rotary::RotaryAxes;
use crate::rotary::RotaryJoint;
use crate::stock_size::Around;
use crate::units::Units;
use serde_json::Value;
use std::collections::BTreeSet;

/// Why a leaf is not in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Absent or only shown, and wanted: the package that adds it, or `open (docs/roadmap.md
    /// Open)` while no package does (the item is on the roadmap's Open list).
    C,
    /// Deliberately absent: the decision or the format rule that says so.
    D,
}

/// Leaves of `pathcraft.job/1` that no field table writes but an action does: (pointer prefix,
/// the action's label).
const JOB_WRITTEN_BY_ACTIONS: &[(&str, &str)] = &[
    ("/machine/ref/id", "Machine"),
    // *Edit machine in the job* writes the library machine's definition into the job (M2n.1);
    // which axes it has is that definition's, and the axis buttons' (`machine_library`).
    (
        "/machine/inline/schema",
        crate::machine_library::EDIT_IN_JOB,
    ),
    (
        "/machine/inline/axes/*/kind",
        crate::machine_library::EDIT_IN_JOB,
    ),
    (
        "/machine/inline/axes/*/name",
        crate::machine_library::EDIT_IN_JOB,
    ),
    ("/meta/name", crate::editors::APPLY_JOB),
    ("/meta/notes", crate::editors::APPLY_JOB),
    // A library tool copied into the job names its library (D119, `library_link`).
    ("/libraries", "Add to job"),
    ("/tools/*/library", "Add to job"),
    ("/tools/*/library_id", "Add to job"),
    ("/tools/*/presets/*/demo", "Add to job"),
    ("/parts/*/anchor", crate::anchor::FILE_ZERO),
    // Set by Import part; *Replace file…* points a part at another file (M2n.3).
    ("/parts/*/source", crate::replace_file::REPLACE_FILE),
    ("/parts/*/nest_rotations", crate::nest::APPLY),
    ("/setups/*/nesting/gap", crate::nest::APPLY),
    ("/setups/*/nesting/instances", crate::nest::APPLY),
    // The nest editor's Keep-outs and Flaws sections, sent with *Nest* (M2n.6).
    ("/setups/*/nesting/keep_outs", crate::nest::APPLY),
    ("/setups/*/nesting/flaws", crate::nest::APPLY),
    (
        "/setups/*/operations/*/enabled",
        crate::job_tree::SWITCH_OFF_OP,
    ),
    (
        "/setups/*/operations/*/kind/vcarve/inlay/of",
        crate::editors::inlay_form::ADD,
    ),
    // A floor pocket is linked to its carving (M2n.5): the carving's *Floor clearing* buttons
    // open the new pocket's editor with the link, and its *Add* writes it.
    (
        "/setups/*/operations/*/kind/pocket/clears",
        "Add the operation",
    ),
];

/// Leaves of `pathcraft.job/1` that are not in the app: (pointer prefix, class, reason).
const JOB_NOT_IN_APP: &[(&str, Class, &str)] = &[
    (
        "/$schema",
        Class::D,
        "architecture §3: the format's identifier",
    ),
    (
        "/schema",
        Class::D,
        "architecture §3: the format's identifier",
    ),
    (
        "/machine/inline/$schema",
        Class::D,
        "architecture §3: a path to the schema beside a machine's own file; left out of a job",
    ),
    (
        "/machine/inline/controller/overrides",
        Class::D,
        "architecture §5: no override is defined yet",
    ),
    (
        "/setups/*/name",
        Class::D,
        "M2c.1: an item's id is its one name",
    ),
    (
        "/setups/*/operations/*/name",
        Class::D,
        "M2c.1: an item's id is its one name",
    ),
    (
        "/setups/*/operations/*/geometry/overlaps",
        Class::D,
        "D97: `join` is refused by every operation until the strategies read it",
    ),
    (
        "/setups/*/operations/*/geometry/text",
        Class::C,
        "M2n.2: engraved text (D78) in the engrave editor",
    ),
    (
        "/setups/*/operations/*/kind/engrave/onto",
        Class::C,
        "M2m.4: projection in the app",
    ),
    (
        "/setups/*/operations/*/kind/laser_line/onto",
        Class::C,
        "M2m.4: projection in the app",
    ),
    (
        "/setups/*/operations/*/kind/rotary_rough",
        Class::D,
        "M7.15, M7.17: the strategy refuses it until then",
    ),
    (
        "/setups/*/operations/*/kind/rotary_finish",
        Class::D,
        "M7.14, M7.17: the strategy refuses it until then",
    ),
    (
        "/setups/*/operations/*/tool_axis/fixed",
        Class::D,
        "architecture §3 multi-axis fields: only +Z, which is the default",
    ),
    (
        "/setups/*/operations/*/tool_axis/wrapped",
        Class::D,
        "M7.17: refused by this build until then",
    ),
    (
        "/setups/*/operations/*/tool_axis/simultaneous",
        Class::D,
        "M7.17: refused by this build until then",
    ),
    (
        "/setups/*/stock/shape/from_mesh",
        Class::D,
        "M4: the validator refuses it as not implemented",
    ),
    (
        "/setups/*/verify_ignore",
        Class::C,
        "open (docs/roadmap.md Open): a setup's declared regions (D141) in the setup editor",
    ),
    (
        "/setups/*/wcs/orientation",
        Class::D,
        "architecture §3 multi-axis fields: anything but the identity is refused",
    ),
    (
        "/tools/*/tool/holder",
        Class::C,
        "M2n.4: the holder's sections in the tool editor; drawn, not edited",
    ),
];

/// Leaves of `pathcraft.tools/1` that no field table of the library window writes but an
/// action does.
const TOOLS_WRITTEN_BY_ACTIONS: &[(&str, &str)] = &[
    ("/name", crate::prefs::groups::ADD_LIBRARY),
    // A demo tool or preset the user changes is the user's (`tool_library::edit`).
    ("/tools/*/demo", crate::tool_library::edit::APPLY),
    ("/tools/*/presets/*/demo", crate::tool_library::edit::APPLY),
];

/// Leaves of `pathcraft.tools/1` that are not in the library window.
const TOOLS_NOT_IN_APP: &[(&str, Class, &str)] = &[
    (
        "/$schema",
        Class::D,
        "architecture §3: the format's identifier",
    ),
    (
        "/schema",
        Class::D,
        "architecture §3: the format's identifier",
    ),
    (
        "/lasers",
        Class::C,
        "open (docs/roadmap.md Open): a library's lasers, left open by M2m.3",
    ),
    (
        "/tools/*/tool/holder",
        Class::C,
        "M2n.4: the holder's sections in the tool editor; drawn, not edited",
    ),
];

// ---------------------------------------------------------------------------------------------
// The format's leaves.

/// The leaves of a JSON Schema as schemars writes it.
fn leaves(schema: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk_schema(schema, schema, "", &mut Vec::new(), &mut out);
    out
}

fn resolve<'a>(root: &'a Value, n: &'a Value) -> (&'a Value, Option<String>) {
    match n.get("$ref").and_then(Value::as_str) {
        Some(r) => {
            let name = r.rsplit('/').next().unwrap_or_default().to_owned();
            let def = root
                .get("$defs")
                .and_then(|d| d.get(&name))
                .unwrap_or(&Value::Null);
            (def, Some(name))
        }
        None => (n, None),
    }
}

fn is_null(n: &Value) -> bool {
    n.get("type").and_then(Value::as_str) == Some("null")
}

fn walk_schema(
    root: &Value,
    n: &Value,
    path: &str,
    stack: &mut Vec<String>,
    out: &mut BTreeSet<String>,
) {
    let (n, name) = resolve(root, n);
    if let Some(name) = &name {
        assert!(
            !stack.contains(name) && stack.len() < 32,
            "the schema recurses at {path} ({name}): give this test a depth rule for it"
        );
        stack.push(name.clone());
    }
    walk_resolved(root, n, path, stack, out);
    if name.is_some() {
        stack.pop();
    }
}

fn walk_resolved(
    root: &Value,
    n: &Value,
    path: &str,
    stack: &mut Vec<String>,
    out: &mut BTreeSet<String>,
) {
    if let Some(alts) = n
        .get("oneOf")
        .or_else(|| n.get("anyOf"))
        .and_then(Value::as_array)
    {
        let real: Vec<&Value> = alts
            .iter()
            .filter(|a| !is_null(resolve(root, a).0))
            .collect();
        if let [only] = real.as_slice() {
            return walk_schema(root, only, path, stack, out);
        }
        for a in real {
            let (r, _) = resolve(root, a);
            let consts = string_values(r);
            if !consts.is_empty() {
                // A unit variant (or a value of a plain enum): `path=value`.
                for v in consts {
                    out.insert(format!("{path}={v}"));
                }
                continue;
            }
            let props = r.get("properties").and_then(Value::as_object);
            let required: Vec<&str> = r
                .get("required")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            match props {
                // Externally tagged: `{ "name": body }`.
                Some(p) if p.len() == 1 && required.len() == 1 && p.contains_key(required[0]) => {
                    let (k, v) = p.iter().next().expect("one member");
                    walk_schema(root, v, &format!("{path}/{k}"), stack, out);
                }
                // Internally tagged or untagged objects: their members at the same place.
                _ => walk_schema(root, a, path, stack, out),
            }
        }
        return;
    }
    if let Some(all) = n.get("allOf").and_then(Value::as_array) {
        for a in all {
            walk_schema(root, a, path, stack, out);
        }
    }
    let ty = match n.get("type") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).find(|t| *t != "null"),
        _ => None,
    };
    match ty {
        Some("object") if n.get("properties").is_some() => {
            for (k, v) in n["properties"].as_object().into_iter().flatten() {
                let (r, _) = resolve(root, v);
                match r.get("const").and_then(Value::as_str) {
                    Some(c) => {
                        out.insert(format!("{path}/{k}={c}"));
                    }
                    None => walk_schema(root, v, &format!("{path}/{k}"), stack, out),
                }
            }
        }
        Some("object") if n.get("additionalProperties").is_some_and(Value::is_object) => {
            walk_schema(
                root,
                &n["additionalProperties"],
                &format!("{path}/{{key}}"),
                stack,
                out,
            );
        }
        Some("array") if n.get("items").is_some_and(Value::is_object) => {
            walk_schema(root, &n["items"], &format!("{path}/*"), stack, out);
        }
        _ if n.get("allOf").is_some() => {}
        _ => {
            out.insert(path.to_owned());
        }
    }
}

/// The values of a string `const` or `enum` schema, else none.
fn string_values(n: &Value) -> Vec<String> {
    if let Some(c) = n.get("const").and_then(Value::as_str) {
        return vec![c.to_owned()];
    }
    if n.get("type").and_then(Value::as_str) == Some("string")
        && let Some(e) = n.get("enum").and_then(Value::as_array)
    {
        return e
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
    }
    Vec::new()
}

// ---------------------------------------------------------------------------------------------
// The editors' pointers.

/// The absolute pointers `fields` write under `base`, as `Form::build_field` writes them.
fn pointers(fields: &[Field], base: &str, out: &mut BTreeSet<String>) {
    pointers_in(fields, base, base, out);
}

/// [`pointers`], `root` the form's own pointer, where a kept value's `at` starts.
fn pointers_in(fields: &[Field], base: &str, root: &str, out: &mut BTreeSet<String>) {
    for f in fields {
        let here = format!("{base}{}", f.ptr);
        match &f.kind {
            Kind::Section { fields, .. } => pointers_in(fields, base, root, out),
            Kind::Group { fields, .. } => pointers_in(fields, &here, root, out),
            Kind::List { fields, .. } => pointers_in(fields, &format!("{here}/*"), root, out),
            Kind::Variant { variants, .. } => {
                for v in variants {
                    if v.fields.is_empty() {
                        out.insert(format!("{here}={}", v.name));
                    } else {
                        pointers_in(&v.fields, &format!("{here}/{}", v.name), root, out);
                    }
                }
            }
            Kind::Tagged { tag, variants } => {
                for v in variants {
                    out.insert(format!("{here}/{tag}={}", v.name));
                    pointers_in(&v.fields, &here, root, out);
                }
            }
            // Written at a pointer of the form's root, under the same base.
            Kind::Kept { at } => {
                out.insert(format!("{root}{at}"));
            }
            Kind::Request { .. } | Kind::Buttons(_) => {}
            // A choice writes its pointer and each value it offers, so a value of the format
            // that the choice does not offer is a leaf no editor writes.
            Kind::Choice(options) => {
                for o in options.iter().filter(|o| !o.is_empty()) {
                    out.insert(format!("{here}={o}"));
                }
                out.insert(here);
            }
            Kind::Nums { .. } | Kind::IntList { .. } | Kind::Strings { .. } => {
                out.insert(format!("{here}/*"));
            }
            // The bare word, or the object's members at the same place.
            Kind::WordOr { word, fields } => {
                out.insert(format!("{here}={word}"));
                pointers_in(fields, &here, root, out);
            }
            Kind::Matrix { .. }
            | Kind::SizedBox { .. }
            | Kind::SizedCylinder { .. }
            | Kind::CornerBox { .. }
            | Kind::Bool
            | Kind::Text { .. }
            | Kind::Num { .. }
            | Kind::Int { .. } => {
                out.insert(here);
            }
        }
    }
}

/// Whether the editors' `ptrs` write `leaf`.
fn covered(leaf: &str, ptrs: &BTreeSet<String>) -> bool {
    if ptrs.contains(leaf) {
        return true;
    }
    // A matrix writes its rows and columns.
    if let Some(m) = leaf.strip_suffix("/*/*")
        && ptrs.contains(m)
    {
        return true;
    }
    // A sized box writes its corners, a sized cylinder its members.
    for (shape, members) in [
        ("/box/", &["min/*", "max/*"][..]),
        (
            "/cylinder/",
            &["axis/*", "center/*", "radius", "length"][..],
        ),
    ] {
        if let Some((head, tail)) = leaf.rsplit_once(shape)
            && members.contains(&tail)
            && ptrs.contains(&format!("{head}{}", shape.trim_end_matches('/')))
        {
            return true;
        }
    }
    // A map's entries: any key the field writes.
    if let Some(head) = leaf.strip_suffix("/{key}") {
        let prefix = format!("{head}/");
        if ptrs.iter().any(|p| {
            p.strip_prefix(&prefix)
                .is_some_and(|rest| !rest.contains('/'))
        }) {
            return true;
        }
    }
    false
}

/// Whether list entry `pattern` names `leaf`.
fn matches(pattern: &str, leaf: &str) -> bool {
    leaf == pattern
        || leaf
            .strip_prefix(pattern)
            .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('='))
}

const OP: &str = "/setups/*/operations/*";

/// The operation kinds of the format, from its leaves.
fn op_kinds(leaves: &BTreeSet<String>) -> BTreeSet<String> {
    let prefix = format!("{OP}/kind/");
    leaves
        .iter()
        .filter_map(|l| l.strip_prefix(&prefix))
        .map(|rest| rest.split(['/', '=']).next().unwrap_or_default().to_owned())
        .collect()
}

/// An operation context that offers every choice: two parts, a tool, a laser, regions and,
/// with `index`, a rotary joint.
fn context(index: bool) -> OpContext {
    OpContext {
        tools: vec!["t1".into()],
        parts: vec!["p1".into(), "p2".into()],
        lasers: vec!["l1".into()],
        regions: true,
        tool_d: Some(6.0),
        index: index.then(rotary_joint),
        ..OpContext::default()
    }
}

fn rotary_joint() -> RotaryJoint {
    RotaryJoint {
        name: "A".into(),
        range_deg: None,
        continuous: true,
    }
}

/// The pointers an operation of `kind` writes, in every context its editor has.
fn op_pointers(kind: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for index in [false, true] {
        pointers(
            &crate::editors::op_fields(kind, &context(index)),
            OP,
            &mut out,
        );
    }
    // An inlay's plug edits its own values in place of the carving's (M5.40).
    if kind == "vcarve" {
        pointers(&crate::inlay::plug_fields("/kind/vcarve"), OP, &mut out);
    }
    out
}

fn job_pointers(kinds: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for kind in kinds {
        out.extend(op_pointers(kind));
    }
    let parts = ["p1".to_owned(), "p2".to_owned()];
    for axes in [
        RotaryAxes::default(),
        RotaryAxes {
            joints: vec![rotary_joint()],
            removable: true,
        },
    ] {
        let fields = crate::editors::setup_fields_in(&parts, &Around::NoPart, Units::Mm, &axes);
        pointers(&fields, "/setups/*", &mut out);
    }
    pointers(&crate::editors::part_fields(), "/parts/*", &mut out);
    pointers(
        &crate::editors::fields::tool_fields_in(Units::Mm),
        "/tools/*",
        &mut out,
    );
    out.extend(machine_pointers());
    // The job's lasers (M2m.3).
    pointers(
        &crate::editors::fields::laser_entry_fields(),
        "/lasers/*",
        &mut out,
    );
    out
}

/// The pointers the machine editor writes in a job's inline machine (M2n.1): its field table
/// for a machine with a linear axis and a rotary one, an axis's index written as the schema's
/// leaves name it.
fn machine_pointers() -> BTreeSet<String> {
    let machine = serde_json::json!({ "axes": [
        { "kind": "linear", "name": "X" },
        { "kind": "rotary", "name": "A" },
    ] });
    let fields = crate::editors::machine_fields::machine_fields(&machine, &[]);
    let mut raw = BTreeSet::new();
    pointers(&fields, "/machine/inline", &mut raw);
    raw.into_iter()
        .map(|p| {
            p.replace("/axes/0/", "/axes/*/")
                .replace("/axes/1/", "/axes/*/")
        })
        .collect()
}

fn tools_pointers() -> BTreeSet<String> {
    let (fields, presets) = crate::editors::library_tool_fields_in(Units::Mm);
    let mut out = BTreeSet::new();
    pointers(&fields, "/tools/*", &mut out);
    pointers(&[presets], "/tools/*", &mut out);
    out
}

/// Every action label the shell has.
fn action_labels() -> BTreeSet<&'static str> {
    crate::actions::ACTIONS
        .iter()
        .chain(crate::actions::ROWS)
        .chain(crate::actions::GESTURES)
        .map(|a| a.label)
        .collect()
}

/// The problems of one schema against its editors and lists.
fn problems(
    schema: &str,
    leaves: &BTreeSet<String>,
    ptrs: &BTreeSet<String>,
    actions: &[(&str, &str)],
    absent: &[(&str, Class, &str)],
) -> Vec<String> {
    let mut out = Vec::new();
    let labels = action_labels();
    let reason_names_a_source = |why: &str| {
        why.contains("open (docs/roadmap.md Open)")
            || why.contains('§')
            || why
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
                .any(|w| {
                    let w = w.trim_end_matches('.');
                    (w.starts_with('M') || w.starts_with('D'))
                        && w.len() > 1
                        && w[1..2].chars().all(|c| c.is_ascii_digit())
                })
    };
    for leaf in leaves {
        let listed = actions.iter().any(|(p, _)| matches(p, leaf))
            || absent.iter().any(|(p, _, _)| matches(p, leaf));
        if !covered(leaf, ptrs) && !listed {
            out.push(format!(
                "{schema} {leaf}: no editor writes it; add a field, or a row of the lists in \
                 format_parity.rs with its class and reason"
            ));
        }
    }
    for (p, label) in actions {
        if !leaves.iter().any(|l| matches(p, l)) {
            out.push(format!(
                "{schema} {p}: listed as written by an action, but no such leaf"
            ));
        }
        if !labels.contains(label) {
            out.push(format!(
                "{schema} {p}: action {label:?} is not an action of the shell"
            ));
        }
    }
    for (p, class, why) in absent {
        let named: Vec<&String> = leaves.iter().filter(|l| matches(p, l)).collect();
        if named.is_empty() {
            out.push(format!(
                "{schema} {p}: listed as not in the app, but no such leaf"
            ));
        }
        for l in named.iter().filter(|l| covered(l, ptrs)) {
            out.push(format!(
                "{schema} {l}: an editor writes it now; take {p} ({class:?}) off NOT_IN_APP"
            ));
        }
        if !reason_names_a_source(why) {
            out.push(format!(
                "{schema} {p}: the reason {why:?} names no package, decision or section"
            ));
        }
    }
    out
}

#[test]
fn every_job_field_is_in_an_editor_or_listed_with_its_reason() {
    let schema: Value =
        serde_json::from_str(&pathcraft_job::schema::job()).expect("the job schema reads");
    let leaves = leaves(&schema);
    assert!(
        leaves.len() > 300,
        "{} leaves of the job schema",
        leaves.len()
    );
    let kinds = op_kinds(&leaves);
    assert!(kinds.len() >= 16, "operation kinds: {kinds:?}");
    let ptrs = job_pointers(&kinds);
    let problems = problems(
        "pathcraft.job/1",
        &leaves,
        &ptrs,
        JOB_WRITTEN_BY_ACTIONS,
        JOB_NOT_IN_APP,
    );
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn every_tool_library_field_is_in_the_library_window_or_listed() {
    let schema: Value =
        serde_json::from_str(&pathcraft_job::schema::tools()).expect("the tools schema reads");
    let leaves = leaves(&schema);
    assert!(
        leaves.len() > 50,
        "{} leaves of the tools schema",
        leaves.len()
    );
    let problems = problems(
        "pathcraft.tools/1",
        &leaves,
        &tools_pointers(),
        TOOLS_WRITTEN_BY_ACTIONS,
        TOOLS_NOT_IN_APP,
    );
    assert!(problems.is_empty(), "{problems:#?}");
}

/// Each operation kind's own fields (`/kind/<k>/…`) are in that kind's editor, not only in
/// another kind's, unless listed.
#[test]
fn every_operation_kind_edits_its_own_fields() {
    let schema: Value =
        serde_json::from_str(&pathcraft_job::schema::job()).expect("the job schema reads");
    let leaves = leaves(&schema);
    let listed = |leaf: &str| {
        JOB_WRITTEN_BY_ACTIONS.iter().any(|(p, _)| matches(p, leaf))
            || JOB_NOT_IN_APP.iter().any(|(p, _, _)| matches(p, leaf))
    };
    let mut problems = Vec::new();
    for kind in op_kinds(&leaves) {
        let ptrs = op_pointers(&kind);
        let own = format!("{OP}/kind/{kind}");
        for leaf in leaves.iter().filter(|l| matches(&own, l)) {
            if !covered(leaf, &ptrs) && !listed(leaf) {
                problems.push(format!("{leaf}: not in the {kind} editor"));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The defaults an empty field shows that are numbers of the format, by label: (kind, label,
/// the format's constant).
const SHOWN_DEFAULTS: &[(&str, &str, f64)] = &[
    (
        "adaptive",
        "Stepover (× Ø)",
        pathcraft_job::ADAPTIVE_STEPOVER,
    ),
    (
        "adaptive",
        "Engagement target (deg)",
        pathcraft_job::ADAPTIVE_TARGET_DEG,
    ),
];

#[test]
fn shown_defaults_are_the_formats_constants() {
    for (kind, label, value) in SHOWN_DEFAULTS {
        let fields = crate::editors::op_fields(kind, &context(false));
        let mut found = None;
        crate::form::walk(&fields, false, &mut |f, _| {
            if f.label == *label {
                found = f.placeholder.clone();
            }
        });
        assert_eq!(
            found.as_deref(),
            Some(&*value.to_string()),
            "{kind}: {label}"
        );
    }
}

/// A value of the format that a choice does not offer is not covered (the choice's pointer alone
/// does not cover its enum).
#[test]
fn a_choice_covers_only_the_values_it_offers() {
    let field = Field::choice("Pattern", "/pattern", &["offset", "zigzag"]);
    let mut ptrs = BTreeSet::new();
    pointers(&[field], "/kind/pocket", &mut ptrs);
    assert!(covered("/kind/pocket/pattern=offset", &ptrs));
    assert!(covered("/kind/pocket/pattern=zigzag", &ptrs));
    assert!(!covered("/kind/pocket/pattern=spiral", &ptrs));
}
