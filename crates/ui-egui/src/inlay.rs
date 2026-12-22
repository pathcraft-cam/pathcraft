//! Inlays in the app (M5.40, D79): the *Make an inlay plug…* action on a V-carving and what it
//! adds to the job. The job format links the plug to its pocket (`vcarve.inlay.of`) and derives
//! the rest (M5.39, `pathcraft_engine::inlay`); this module only writes that link and what it
//! needs, never a derived value.
//!
//! A V-carving can be an inlay's pocket when the format lets it be one: enabled, flat-bottom
//! (with its Bottom), carved from its stock top (no start depth), on a part placed once (no
//! nested instances), on stock of a box, and not the pocket of a plug already. Otherwise the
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
//!   and clearance, and as operations a copy of each pocket that clears the carving's floor
//!   (`pocket.clears`), clearing the plug's instead, then the plug: a `vcarve` with the pocket's
//!   V-bit, feeds and step down, `inlay: { of, glue_gap, depth, margin }`, on the mirrored part.
//!   What the format derives (the plug's start depth, floor and drawing, the clearing pockets'
//!   part, regions, floor and allowance) is not written. A carving without a clearing pocket
//!   gets a plug without one: the engine says when the plug's floor stands uncleared.
//!
//! New ids are the base name, or with `-2`, `-3`, … when it is taken.

use serde_json::Value;
use serde_json::json;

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
    Ok(())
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

/// `base`, or `base-2`, `base-3`, … whichever `taken` has not.
fn unique(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == base) {
        return base.to_owned();
    }
    (2..)
        .map(|n: usize| format!("{base}-{n}"))
        .find(|c| !taken.contains(c))
        .unwrap_or_else(|| base.to_owned())
}

/// The ids of the items of `list` in `job`.
fn ids(job: &Value, list: &str) -> Vec<String> {
    job[list]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["id"].as_str().map(str::to_owned))
        .collect()
}

/// A part's placement (`transform`, rows of a 3 × 4 affine map) as rows; the identity when it
/// has none, `None` when it does not read.
fn placement(part: &Value) -> Option<[[f64; 4]; 3]> {
    let Some(t) = part.get("transform") else {
        return Some([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]);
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
    let new_part_id = unique(&format!("{part_id}-mirrored"), &ids(job, "parts"));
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
    let new_setup_id = unique(&format!("{setup_id}-plug"), &ids(job, "setups"));
    let mut taken: Vec<String> = all_ops(job)
        .filter_map(|o| o["id"].as_str().map(str::to_owned))
        .collect();
    let plug_id = unique(&format!("{pocket}-plug"), &taken);
    taken.push(plug_id.clone());
    let mut ops = Vec::new();
    for c in setup["operations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["kind"]["pocket"]["clears"] == pocket)
    {
        let id = unique(
            &format!("{}-plug", c["id"].as_str().unwrap_or("clear")),
            &taken,
        );
        taken.push(id.clone());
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
    if let Some(o) = new_setup.as_object_mut() {
        o.remove("nesting");
    }
    new_setup["id"] = json!(new_setup_id);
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

#[cfg(test)]
mod tests;
