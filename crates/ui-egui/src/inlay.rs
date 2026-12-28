//! Inlays in the app (M5.40, D79): the *Make an inlay plug…* action on a V-carving and what it
//! adds to the job. The job format links the plug to its pocket (`vcarve.inlay.of`) and derives
//! the rest (M5.39, `pathcraft_engine::inlay`); this module only writes that link and what it
//! needs, never a derived value.
//!
//! A V-carving can be an inlay's pocket when the format lets it be one: enabled, flat-bottom
//! (with its Bottom), carved from its stock top (no start depth), on a part placed once (no
//! nested instances), on stock of a box, and not the pocket of a plug already; machined with the
//! tool axis +Z, in an unturned workpiece frame and on the table (rule 7: the plug's setup
//! copies them, and a mirror of a turned frame is not this action's to work out). Otherwise the
//! button is disabled with the reason ([`can_be_pocket`]).
//!
//! The action asks for the three values the format keeps on the plug, the glue gap, the plug's
//! floor depth and the margin round the design, with no defaults: each is the user's choice
//! (and a default would be a number the owner decides). One `job.edit` then adds, as one undo
//! step ([`plan`]):
//!
//! * the pocket's part placed mirrored, a part of its own with the same source
//!   (`<part>-mirrored`): its placement, then a mirror about the pocket stock's middle across x,
//!   so on a board of the same size the plug lands where the pocket is. The mirrored part keeps
//!   that placement: a plug board made another size later does not move it;
//! * the plug's setup (`<setup>-plug`): the pocket's setup with its stock, origin, workholding
//!   and clearance (not its nesting or its finished part, `verify_part`), and as operations a
//!   copy of each pocket that clears the carving's floor
//!   (`pocket.clears`), clearing the plug's instead, then the plug: a `vcarve` with the pocket's
//!   V-bit, feeds and step down, `inlay: { of, glue_gap, depth, margin }`, on the mirrored part.
//!   What the format derives (the plug's start depth, floor and drawing, the clearing pockets'
//!   part, regions, floor and allowance) is not written. A carving without a clearing pocket
//!   gets a plug without one: the engine says when the plug's floor stands uncleared, and the
//!   plug's editor adds its pockets as a carving's does (`editors::floor_clearing`).
//!
//!   An origin at a point of its own (`explicit`, or a `part_point` of the pocket's part, which
//!   becomes the mirrored part's) is mirrored with the part; a `part_point` of another part is
//!   refused, as the plug's board has no such part.
//!
//! New ids are the base name, or with `-2`, `-3`, … when it is taken, at most 64 characters
//! ([`new_id`]).

use crate::form::Field;
use crate::form::FormButton;
use crate::form::Kind;
use crate::icons::Icon;
use crate::tool_library::free_id;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;

/// The pocket's row in its carving's editor, and its button.
pub(crate) const POCKET_ROW: &str = "Inlay";
pub(crate) const MAKE_PLUG: &str = "Make an inlay plug…";
/// The pointers to the `tool` of each plug of the pocket `pocket` in `job`.
pub(crate) fn plug_tools(job: &Value, pocket: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (s, setup) in job["setups"].as_array().into_iter().flatten().enumerate() {
        for (o, op) in setup["operations"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            if op["kind"]["vcarve"]["inlay"]["of"] == pocket {
                out.push(format!("/setups/{s}/operations/{o}/tool"));
            }
        }
    }
    out
}

/// The plug's row in its editor: what it shares with the pocket, and the button that shows
/// the pocket.
pub(crate) const PLUG_ROW: &str = "Shared with the pocket";
pub(crate) const SHOW_POCKET: &str = "Show the pocket";

/// The values the action asks for, mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Values {
    pub glue_gap: f64,
    pub depth: f64,
    pub margin: f64,
}

/// What the action adds: the patch, and where the plug lands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Planned {
    pub patch: Vec<Value>,
    pub part: String,
    pub setup: String,
    pub plug: String,
    /// The plug's place in the job after the patch: its setup's index and its own.
    pub at: (usize, usize),
}

/// The operation `id` of `job`: its setup's index, its index and itself.
fn find(job: &Value, id: &str) -> Option<(usize, usize, Value)> {
    job["setups"]
        .as_array()?
        .iter()
        .enumerate()
        .find_map(|(s, setup)| {
            let ops = setup["operations"].as_array()?;
            ops.iter()
                .position(|o| o["id"] == id)
                .and_then(|o| Some((s, o, ops.get(o)?.clone())))
        })
}

/// Every operation of `job`.
fn all_ops(job: &Value) -> impl Iterator<Item = &Value> {
    job["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["operations"].as_array().into_iter().flatten())
}

/// Why the operation `id` of `job` cannot be an inlay's pocket; `Ok` when it can.
pub(crate) fn can_be_pocket(job: &Value, id: &str) -> Result<(), String> {
    let Some((s, _, op)) = find(job, id) else {
        return Err(format!("No operation {id} in the job"));
    };
    let v = &op["kind"]["vcarve"];
    if !v.is_object() {
        return Err("An inlay's pocket is a V-carving".to_owned());
    }
    if v["inlay"].is_object() {
        return Err("This carving is a plug itself; make the inlay from its pocket".to_owned());
    }
    if op["enabled"] == false {
        return Err("Switch the carving on first: the plug takes its values from it".to_owned());
    }
    if v["flat_bottom"] != true || !op["heights"]["bottom"].is_number() {
        return Err(
            "Turn on Flat bottom, give the floor's Bottom and apply them first: the plug sits on \
             the pocket's floor"
                .to_owned(),
        );
    }
    if v["start_depth"].as_f64().is_some_and(|d| d != 0.0) {
        return Err(
            "Remove the start depth first: an inlay's pocket is carved from its stock top"
                .to_owned(),
        );
    }
    if let Some(plug) = all_ops(job).find(|o| o["kind"]["vcarve"]["inlay"]["of"] == id) {
        return Err(format!(
            "This carving has a plug already: {}",
            plug["id"].as_str().unwrap_or_default()
        ));
    }
    let setup = &job["setups"][s];
    let axis = op.get("tool_axis");
    if axis.is_some_and(|a| flat(&a["fixed"]) != Some(vec![0.0, 0.0, 1.0])) {
        return Err(
            "The carving's tool axis is not +Z: inlays are made with the tool axis +Z only"
                .to_owned(),
        );
    }
    let turned = setup["wcs"]
        .get("orientation")
        .is_some_and(|r| flat(r) != Some(ROT_IDENTITY.concat()));
    if turned {
        return Err(
            "The setup's workpiece frame is turned (WCS orientation): inlays are made in an \
             unturned frame only"
                .to_owned(),
        );
    }
    if setup["workholding"].get("rotary").is_some() {
        return Err(
            "The setup holds the part on a rotary axis: inlays are made on the table only"
                .to_owned(),
        );
    }
    if stock_x(setup).is_none() {
        return Err(
            "The plug's board copies the pocket's stock box; this setup's stock is no box"
                .to_owned(),
        );
    }
    let part = op["geometry"]["part"]
        .as_str()
        .or_else(|| only_part(job))
        .ok_or_else(|| "Choose the carving's geometry part first".to_owned())?;
    let nested = setup["nesting"]["instances"]
        .as_array()
        .is_some_and(|i| i.iter().any(|x| x["part"] == part));
    if nested {
        return Err(
            "The carving's part has nested instances; an inlay pairs one placement".to_owned(),
        );
    }
    if !ids(job, "parts").contains(part) {
        return Err(format!("No part {part} in the job"));
    }
    // The plug's start depth and the form's bounds are worked out from it.
    if floor_depth(job, id).is_none() {
        return Err(
            "The pocket's floor depth does not follow from the job: give the stock box's top \
             and the origin's height as numbers first"
                .to_owned(),
        );
    }
    let point_of = setup["wcs"]["origin"]["part_point"]["part"].as_str();
    if let Some(other) = point_of.filter(|p| *p != part) {
        return Err(format!(
            "The setup's origin is a point of the part {other}, which the plug's board does not \
             have: give the origin by the stock or by coordinates first"
        ));
    }
    Ok(())
}

/// The numbers of `v`, a number or a list of them nested, in order; `None` for anything else.
fn flat(v: &Value) -> Option<Vec<f64>> {
    match v {
        Value::Number(n) => Some(vec![n.as_f64()?]),
        Value::Array(a) => a.iter().try_fold(Vec::new(), |mut all, x| {
            all.extend(flat(x)?);
            Some(all)
        }),
        _ => None,
    }
}

/// The job's only part, the one an operation without a part works on.
fn only_part(job: &Value) -> Option<&str> {
    match job["parts"].as_array()?.as_slice() {
        [one] => one["id"].as_str(),
        _ => None,
    }
}

/// The x range of a setup's stock box, `None` for another shape.
fn stock_x(setup: &Value) -> Option<(f64, f64)> {
    let b = &setup["stock"]["shape"]["box"];
    let (lo, hi) = (b["min"][0].as_f64()?, b["max"][0].as_f64()?);
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

/// The most characters of an id (the job format's, `pathcraft_job::check_id`).
const MAX_ID_CHARS: usize = 64;

/// A new id `<stem><suffix>`, the stem cut to keep it within [`MAX_ID_CHARS`], numbered when
/// `taken` has it ([`free_id`]).
fn new_id(stem: &str, suffix: &str, taken: &BTreeSet<String>) -> String {
    let keep = MAX_ID_CHARS.saturating_sub(suffix.chars().count());
    let base: String = stem.chars().take(keep).chain(suffix.chars()).collect();
    free_id(&base, taken)
}

/// The stock top of `setup` in its workpiece frame, from the job alone: a box's top less the
/// origin's height (a `part_point`'s point is in the job frame, as the stock), in an unturned
/// frame (`pathcraft_job::Setup::stock_top_in_workpiece`, which
/// this crate's tests check it against); `None` otherwise.
pub(crate) fn stock_top(setup: &Value) -> Option<f64> {
    if setup["wcs"]
        .get("orientation")
        .is_some_and(|r| flat(r) != Some(ROT_IDENTITY.concat()))
    {
        return None;
    }
    let b = &setup["stock"]["shape"]["box"];
    let (lo, hi) = (b["min"][2].as_f64()?, b["max"][2].as_f64()?);
    let o = &setup["wcs"]["origin"];
    let origin = if o == "stock_top_center" {
        hi
    } else if let Some(c) = o.get("stock_corner") {
        match c["z"].as_str()? {
            "top" => hi,
            "bottom" => lo,
            _ => return None,
        }
    } else {
        let p = o.get("explicit").or_else(|| o["part_point"].get("point"))?;
        p[2].as_f64()?
    };
    let top = hi - origin;
    top.is_finite().then_some(top)
}

/// The floor depth of the inlay pocket `pocket` of `job`, below its stock top (the format's
/// `Df`); `None` where the job alone does not give it.
pub(crate) fn floor_depth(job: &Value, pocket: &str) -> Option<f64> {
    let (s, _, op) = find(job, pocket)?;
    let df = stock_top(&job["setups"][s])? - op["heights"]["bottom"].as_f64()?;
    df.is_finite().then_some(df)
}

/// The ids of the items of `list` in `job`.
fn ids(job: &Value, list: &str) -> BTreeSet<String> {
    job[list]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["id"].as_str().map(str::to_owned))
        .collect()
}

/// The format's identity placement (`pathcraft_job::IDENTITY`; the job model is a test
/// dependency of this crate only, its tests check the two agree).
pub(crate) const IDENTITY: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// The format's identity WCS orientation (`pathcraft_job::ROT_IDENTITY`, likewise).
pub(crate) const ROT_IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A part's placement (`transform`, rows of a 3 × 4 affine map) as rows; the identity when it
/// has none, `None` when it does not read.
fn placement(part: &Value) -> Option<[[f64; 4]; 3]> {
    let Some(t) = part.get("transform") else {
        return Some(IDENTITY);
    };
    let rows = t.as_array()?;
    let row = |i: usize| -> Option<[f64; 4]> {
        let r = rows.get(i)?.as_array()?;
        let v = |j: usize| r.get(j)?.as_f64().filter(|x| x.is_finite());
        Some([v(0)?, v(1)?, v(2)?, v(3)?])
    };
    (rows.len() == 3).then_some([row(0)?, row(1)?, row(2)?])
}

/// The placement `t` followed by the mirror x ↦ c − x (c the sum of the stock's x bounds).
fn mirrored(t: [[f64; 4]; 3], c: f64) -> [[f64; 4]; 3] {
    let [a, b, d] = t;
    [[-a[0], -a[1], -a[2], c - a[3]], b, d]
}

/// A point `[x, y, z]` mirrored x ↦ c − x.
fn mirror_x(p: &mut Value, c: f64) {
    if let Some(x) = p.get(0).and_then(Value::as_f64) {
        p[0] = json!(c - x);
    }
}

/// What the action adds to `job` for the pocket `pocket` with the values `v` (module docs), or
/// why it cannot.
pub(crate) fn plan(job: &Value, pocket: &str, v: &Values) -> Result<Planned, String> {
    can_be_pocket(job, pocket)?;
    let (s, _, op) = find(job, pocket).ok_or_else(|| format!("No operation {pocket}"))?;
    let setup = &job["setups"][s];
    let part_id = op["geometry"]["part"]
        .as_str()
        .or_else(|| only_part(job))
        .ok_or_else(|| "Choose the carving's geometry part first".to_owned())?
        .to_owned();
    let part = job["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == part_id.as_str())
        .ok_or_else(|| format!("No part {part_id} in the job"))?;
    let (lo, hi) = stock_x(setup).ok_or_else(|| "The stock is no box".to_owned())?;
    let t = placement(part).ok_or_else(|| format!("The placement of {part_id} does not read"))?;
    let new_part_id = new_id(&part_id, "-mirrored", &ids(job, "parts"));
    let mut new_part = part.clone();
    new_part["id"] = json!(new_part_id);
    let rows = mirrored(t, lo + hi);
    // Shortest text: -0 is 0.
    let clean = |x: f64| json!(if x == 0.0 { 0.0 } else { x });
    new_part["transform"] = Value::Array(
        rows.iter()
            .map(|r| Value::Array(r.iter().map(|&x| clean(x)).collect()))
            .collect(),
    );
    // A nesting of the pocket's setup is not carried: the plug's board has its own.
    let setup_id = setup["id"].as_str().unwrap_or("setup");
    let new_setup_id = new_id(setup_id, "-plug", &ids(job, "setups"));
    let mut taken: BTreeSet<String> = all_ops(job)
        .filter_map(|o| o["id"].as_str().map(str::to_owned))
        .collect();
    let plug_id = new_id(pocket, "-plug", &taken);
    taken.insert(plug_id.clone());
    let mut ops = Vec::new();
    for c in setup["operations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["kind"]["pocket"]["clears"] == pocket)
    {
        let id = new_id(c["id"].as_str().unwrap_or("clear"), "-plug", &taken);
        taken.insert(id.clone());
        let mut copy = c.clone();
        copy["id"] = json!(id);
        copy["kind"]["pocket"]["clears"] = json!(plug_id);
        ops.push(copy);
    }
    let mut heights = json!({});
    if let Some(step) = op["heights"].get("step_down") {
        heights["step_down"] = step.clone();
    }
    let mut plug = json!({
        "id": plug_id,
        "tool": op["tool"],
        "kind": { "vcarve": { "inlay": {
            "of": pocket, "glue_gap": v.glue_gap, "depth": v.depth, "margin": v.margin
        } } },
        "geometry": { "part": new_part_id },
        "feeds": op["feeds"],
    });
    if heights.as_object().is_some_and(|h| !h.is_empty()) {
        plug["heights"] = heights;
    }
    ops.push(plug);
    let mut new_setup = setup.clone();
    // The pocket board's nesting and finished part are its own: the plug's board has neither.
    if let Some(o) = new_setup.as_object_mut() {
        o.remove("nesting");
        o.remove("verify_part");
    }
    new_setup["id"] = json!(new_setup_id);
    // An origin at a point of its own goes with the mirrored part (module docs).
    let origin = &mut new_setup["wcs"]["origin"];
    if let Some(p) = origin.get_mut("explicit") {
        mirror_x(p, lo + hi);
    } else if let Some(pp) = origin.get_mut("part_point") {
        pp["part"] = json!(new_part_id);
        mirror_x(&mut pp["point"], lo + hi);
    }
    let at = (
        job["setups"].as_array().map_or(0, Vec::len),
        ops.len().saturating_sub(1),
    );
    new_setup["operations"] = Value::Array(ops);
    let patch = vec![
        json!({ "op": "add", "path": "/parts/-", "value": new_part }),
        json!({ "op": "add", "path": "/setups/-", "value": new_setup }),
    ];
    Ok(Planned {
        patch,
        part: new_part_id,
        setup: new_setup_id,
        plug: plug_id,
        at,
    })
}

/// The *Inlay* row of the carving `id`'s editor: its button, disabled with the reason while the
/// carving cannot be a pocket ([`can_be_pocket`]).
pub(crate) fn pocket_row(job: &Value, id: &str) -> Field {
    let button = FormButton {
        text: MAKE_PLUG.to_owned(),
        name: MAKE_PLUG.to_owned(),
        icon: Icon::Vcarve,
        tooltip: "Opens the inlay form: the plug's glue gap, depth and margin. Its Add puts the \
                  plug on a board of its own (a copy of this setup's stock), the design \
                  mirrored, with copies of the pockets clearing this carving's floor, in one \
                  undo step."
            .to_owned(),
        why_not: can_be_pocket(job, id).err(),
    };
    Field::new(POCKET_ROW, "", Kind::Buttons(vec![button]))
        .hint("A plug of this carving, to be glued into it")
        .tooltip(
            "An inlay (D79): this carving is the pocket, and the plug, carved mirrored on \
             another board, is turned over and glued into it",
        )
}

/// The pocket of the plug `plug` (an operation's value) and what the plug shares with it; `None`
/// for an operation that is no plug.
pub(crate) fn plug_of(job: &Value, plug: &Value) -> Option<(String, Value)> {
    let of = plug["kind"]["vcarve"]["inlay"]["of"].as_str()?.to_owned();
    let pocket = find(job, &of).map(|(_, _, op)| op).unwrap_or(Value::Null);
    Some((of, pocket))
}

/// The plug's row in its editor: the values it takes from its pocket, read here and set there,
/// and the button that shows the pocket. `depths` is the pocket's floor depth and the plug's
/// start depth, as text, where the job gives them ([`floor_depth`]).
pub(crate) fn plug_row(of: &str, pocket: &Value, depths: Option<(String, String)>) -> Field {
    let bit = pocket["tool"].as_str().unwrap_or("?");
    let button = FormButton {
        text: SHOW_POCKET.to_owned(),
        name: SHOW_POCKET.to_owned(),
        icon: Icon::Vcarve,
        tooltip: format!("Selects the pocket {of}, whose editor sets these values"),
        why_not: pocket
            .is_null()
            .then(|| format!("No operation {of} in the job")),
    };
    let note = match depths {
        Some((df, start)) => format!(
            "The V-bit {bit}, the start depth {start} (the pocket's floor depth {df} less the \
             glue gap) and the design, mirrored: set on the pocket {of}"
        ),
        None => format!(
            "The V-bit {bit}, the start depth (the pocket's floor depth less the glue gap) and \
             the design, mirrored: set on the pocket {of}"
        ),
    };
    Field::new(PLUG_ROW, "", Kind::Buttons(vec![button]))
        .hint(&format!("Set on the pocket {of}"))
        .note(&note)
        .tooltip(
            "A plug takes these from its pocket (D79): change them there, and the plug \
             follows when it is calculated",
        )
}

/// The plug's own values, at its `inlay` (the operation's kind pointer `k`).
pub(crate) fn plug_fields(k: &str) -> Vec<Field> {
    let at = |f: &str| format!("{k}/inlay/{f}");
    vec![
        Field::req("Glue gap (mm)", &at("glue_gap"))
            .hint("Room for glue between the plug's face and the pocket's floor")
            .tooltip("Above 0 and below the pocket's floor depth"),
        Field::req("Plug depth (mm)", &at("depth"))
            .hint("The plug's flat floor below its board's top")
            .tooltip("At least the glue gap deeper than the start depth"),
        Field::req("Margin (mm)", &at("margin"))
            .hint("How far round the design the plug's background is carved")
            .tooltip("Above 0: the plug's regions are the design grown by this, less the design"),
    ]
}

#[cfg(test)]
mod tests;
