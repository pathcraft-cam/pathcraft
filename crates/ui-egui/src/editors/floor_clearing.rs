//! The flat-bottom V-carving's editor preset (M5.8). A carving with `vcarve.flat_bottom` cuts
//! only the walls: the floor is cleared by the setup's operations before it, end mills on the
//! same curves (architecture §3, the `vcarve` row). Those are a `pocket` down to the carving's
//! Bottom with the wall allowance `(F − S) · tan(angle / 2)` (`F` the floor's depth below the
//! stock top, `S` the carving's start depth, `angle` the V-bit's), which keeps the end mill off the sloped walls, and a `rest` pocket
//! with a smaller end mill for the corners the first cannot enter.
//!
//! The carving's editor works that allowance out from its bit and its floor, as saved, and
//! shows it in the *Floor clearing* row, whose two buttons open the editor of the new pocket
//! filled in: *Add clearing pocket* with the carving's part, curves, Bottom and that Allowance
//! XY; *Add corner pocket* the same with Rest machining on. The clearing pocket's tool is the
//! job's largest flat end mill for which `op.region` reports no region of the drawing narrower
//! than the tool plus the allowance (it does not see a narrow neck inside a region: what such a
//! neck leaves on the floor is the carving's `unreachable` warning when it is calculated). The
//! corner pocket's is the job's smallest, smaller than the clearing pocket's tool. Their feeds
//! come from that tool's preset as for any new operation ([`super::follow_tool`]); no feed or
//! depth is made up. Nothing is added until its *Add the operation*, which puts the clearing
//! pocket before the carving and the rest pockets right before it, the corner pocket right
//! before the carving (the carving reads what the pockets before it leave), in one `job.edit`,
//! one undo step.
//!
//! A button opens nothing when the job has no flat end mill (none smaller than the clearing
//! pocket's, for the corners), none leaves every region cut, or the carving moved: it is
//! disabled with that reason where it can be told beforehand, and the Messages tab says why
//! otherwise (`no_floor_tool`); an error of `op.region` is shown as itself.
//!
//! The allowance is rounded up to 0.001 mm, as the form shows a length: rounded down, the end
//! mill would cut into the wall by the difference (rule 1). The ring of at most 0.001 mm it
//! leaves at the wall's foot is under the bit's offset pass.
//!
//! The row says why its buttons cannot be used while the carving is not saved with Flat bottom
//! and a Bottom, its tool is no V-bit, the floor is not below the stock top, or the stock top is
//! not known (the 3D view shows the setup in its workpiece frame).

use crate::form::Field;
use crate::form::FormButton;
use crate::form::Kind;
use crate::icons::Icon;
use crate::units::Units;
use serde_json::Value;
use serde_json::json;

/// The row's label (its field's).
pub(crate) const ROW: &str = "Floor clearing";
/// The button that opens the clearing pocket's editor.
pub(crate) const CLEARING: &str = "Add clearing pocket";
/// The button that opens the corner (rest) pocket's editor.
pub(crate) const CORNERS: &str = "Add corner pocket";

/// The floor of a flat-bottom carving: its height, its depth below the stock top and the wall
/// allowance its clearing pockets keep, mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Floor {
    pub bottom: f64,
    pub depth: f64,
    pub allowance: f64,
}

/// A new operation whose editor a preset opened (M5.8): the value it starts from and the
/// operation it goes before.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NewOpPreset {
    pub kind: String,
    pub template: Value,
    pub before: String,
}

/// `depth · tan(angle / 2)` rounded up to 0.001 mm; `None` for a value that is not a length.
pub(crate) fn wall_allowance(depth: f64, angle_deg: f64) -> Option<f64> {
    if !(depth.is_finite() && depth > 0.0 && angle_deg.is_finite()) {
        return None;
    }
    if !(angle_deg > 0.0 && angle_deg < 180.0) {
        return None;
    }
    let exact = depth * pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(angle_deg / 2.0));
    // A rounding error of the tangent (tan 45° = 0.9999…) is no reason to add 0.001 mm.
    let up = (exact * 1000.0 - 1e-6).ceil() / 1000.0;
    up.is_finite().then_some(up.max(0.0))
}

/// The floor of the carving `op` of `job` as saved, with the stock top `stock_top` in the
/// workpiece frame; `Err` says why the pockets cannot be worked out.
pub(crate) fn floor_of(job: &Value, op: &Value, stock_top: Option<f64>) -> Result<Floor, String> {
    if op["kind"]["vcarve"]["flat_bottom"] != json!(true) {
        return Err("Turn on Flat bottom and apply it first".to_owned());
    }
    let Some(bottom) = op["heights"]["bottom"].as_f64().filter(|b| b.is_finite()) else {
        return Err("Give the floor's Bottom and apply it first".to_owned());
    };
    let tool = op["tool"].as_str().unwrap_or_default();
    let cutter = job["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["id"].as_str() == Some(tool))
        .map(|t| &t["tool"]["cutter"]);
    let angle = match cutter {
        Some(c) if c["kind"] == "vbit" => c["angle"].as_f64(),
        _ => None,
    };
    let Some(angle) = angle else {
        return Err(format!(
            "The operation's tool {tool} is not a V-bit of the job: choose one and apply it first"
        ));
    };
    let top = op["heights"]["top"].as_f64().or(stock_top);
    let Some(top) = top.filter(|t| t.is_finite()) else {
        return Err("The stock top is not known yet: show the setup in the 3D view".to_owned());
    };
    let depth = top - bottom;
    if depth <= 0.0 {
        return Err("The floor is not below the stock top".to_owned());
    }
    // A start depth moves the walls down, and the floor's edge out with them.
    let start = op["kind"]["vcarve"]["start_depth"].as_f64().unwrap_or(0.0);
    if !(start.is_finite() && start < depth) {
        return Err("The floor is not below the Start depth".to_owned());
    }
    let Some(allowance) = wall_allowance(depth - start, angle) else {
        return Err(format!(
            "The V-bit's angle {angle}° gives no wall allowance"
        ));
    };
    Ok(Floor {
        bottom,
        depth,
        allowance,
    })
}

/// The job's flat end mills, by id, from the largest diameter to the smallest (ids in order
/// where diameters are equal).
pub(crate) fn flat_tools(job: &Value) -> Vec<(String, f64)> {
    let mut tools: Vec<(String, f64)> = job["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["tool"]["cutter"]["kind"] == "flat")
        .filter_map(|t| {
            let d = t["tool"]["measured_d"]
                .as_f64()
                .or_else(|| t["tool"]["cutter"]["d"].as_f64())?;
            Some((t["id"].as_str()?.to_owned(), d))
        })
        .filter(|(_, d)| d.is_finite())
        .collect();
    tools.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    tools
}

/// The end mills the clearing pocket may take, largest first (the editor takes the first for
/// which `op.region` reports no region of the drawing narrower than the tool plus the
/// allowance, `Shell::floor_pocket`); `Err` says why there are none.
pub(crate) fn clearing_tools(job: &Value) -> Result<Vec<String>, String> {
    let flats = flat_tools(job);
    if flats.is_empty() {
        return Err("The job has no flat end mill to clear the floor: add one first".to_owned());
    }
    Ok(flats.into_iter().map(|(id, _)| id).collect())
}

/// The diameter of the clearing pocket's tool for the carving at index `carve` of `ops`: the
/// `pocket` without `rest` right before the rest pockets that directly precede the carving,
/// with a flat end mill of the job. `None` when there is none yet.
fn clearing_d(job: &Value, ops: &[Value], carve: usize) -> Option<f64> {
    let mut at = carve;
    while let Some(prev) = at.checked_sub(1).and_then(|i| ops.get(i)) {
        if prev["kind"]["pocket"]["rest"] == json!(true) {
            at -= 1;
        } else {
            break;
        }
    }
    let clear = ops.get(at.checked_sub(1)?)?;
    clear["kind"].get("pocket")?;
    let tool = clear["tool"].as_str()?;
    flat_tools(job)
        .into_iter()
        .find(|(id, _)| id == tool)
        .map(|(_, d)| d)
}

/// The warning of an `op.region` result `v` that a region of the drawing is left uncut (the
/// pocket's `unreachable`: narrower than the tool plus the allowance); other warnings, such as
/// the part's own import notes, say nothing about the tool.
pub(crate) fn uncut_region(v: &Value) -> Option<&str> {
    v["diagnostics"]
        .as_array()?
        .iter()
        .find(|d| d["severity"] == "warning" && d["code"] == "unreachable")
        .and_then(|d| d["message"].as_str())
}

/// The corner pocket's end mill for the carving at index `carve` of `ops`: the job's smallest
/// flat one, smaller than the clearing pocket's tool when there is a clearing pocket, else than
/// the job's largest (the one the clearing pocket would take at most); `Err` says why there is
/// none.
pub(crate) fn corner_tool(job: &Value, ops: &[Value], carve: usize) -> Result<String, String> {
    let flats = flat_tools(job);
    let Some((_, largest)) = flats.first() else {
        return Err("The job has no flat end mill to clear the floor: add one first".to_owned());
    };
    let (than, whose) = match clearing_d(job, ops, carve) {
        Some(d) => (d, "the clearing pocket's"),
        None => (*largest, "the job's largest"),
    };
    match flats.last() {
        Some((id, small)) if *small < than => Ok(id.clone()),
        _ => Err(format!(
            "The job has no flat end mill smaller than {whose} ({than} mm): the rest pocket for \
             the corners needs one"
        )),
    }
}

/// The operation of setup `ops` a floor pocket goes before, for the carving at index `carve`:
/// a corner pocket right before the carving, a clearing pocket before the `rest` pockets that
/// directly precede it, so that it always comes before the corner pocket whatever order they
/// are added in. `None` when the carving is not there.
pub(crate) fn place_before(ops: &[Value], carve: usize, rest: bool) -> Option<String> {
    let mut at = carve;
    if !rest {
        while let Some(prev) = at.checked_sub(1).and_then(|i| ops.get(i)) {
            if prev["kind"]["pocket"]["rest"] == json!(true) {
                at -= 1;
            } else {
                break;
            }
        }
    }
    ops.get(at)?["id"].as_str().map(str::to_owned)
}

/// The new pocket that clears the floor of carving `op` (`rest`: its corners) with tool `tool`,
/// before the operation `before`.
pub(crate) fn pocket_preset(
    op: &Value,
    floor: &Floor,
    tool: &str,
    rest: bool,
    before: String,
) -> NewOpPreset {
    let tool = json!(tool);
    let body = if rest {
        json!({ "rest": true })
    } else {
        json!({})
    };
    let mut heights = json!({ "bottom": floor.bottom, "allowance_xy": floor.allowance });
    if let Some(top) = op["heights"].get("top") {
        heights["top"] = top.clone();
    }
    let mut template = json!({
        "enabled": true,
        "tool": tool,
        "kind": { "pocket": body },
        "feeds": {},
        "heights": heights,
    });
    if let Some(g) = op.get("geometry") {
        template["geometry"] = g.clone();
    }
    NewOpPreset {
        kind: "pocket".to_owned(),
        template,
        before,
    }
}

/// The row of the carving's editor: what the floor's pockets are, and the two buttons, disabled
/// with the reason while `floor` cannot be worked out or `job` has no end mill for them.
pub(crate) fn row(
    job: &Value,
    setup: usize,
    carve: usize,
    floor: &Result<Floor, String>,
    units: Units,
) -> Field {
    let ops = job["setups"][setup]["operations"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let why = |tool: Result<(), String>| floor.as_ref().err().cloned().or(tool.err());
    let note = match floor {
        Ok(f) => format!(
            "Before this carving: a pocket on the same curves down to {} with Allowance XY \
             {} ({} × tan(angle / 2)), and a rest pocket with a smaller end mill",
            units.num(f.bottom),
            units.len(f.allowance),
            units.len(f.depth),
        ),
        Err(why) => format!("The floor's pockets: {why}"),
    };
    let button = |text: &str, tooltip: &str, why_not: Option<String>| FormButton {
        text: text.to_owned(),
        name: text.to_owned(),
        icon: Icon::Pocket,
        tooltip: tooltip.to_owned(),
        why_not,
    };
    let buttons = vec![
        button(
            CLEARING,
            "Opens the editor of a new pocket filled in to clear this carving's floor: its \
             curves, its Bottom and the wall allowance above, with the job's largest flat end \
             mill that leaves no region of the drawing uncut (a narrow neck inside a region is \
             the carving's warning when it is calculated). Its Add puts it before this carving \
             and its corner pockets.",
            why(clearing_tools(job).map(|_| ())),
        ),
        button(
            CORNERS,
            "Opens the editor of a new rest pocket for the floor's corners: as the clearing \
             pocket, with Rest machining and the job's smallest flat end mill. Its Add puts it \
             right before this carving.",
            why(corner_tool(job, &ops, carve).map(|_| ())),
        ),
    ];
    Field::new(ROW, "", Kind::Buttons(buttons))
        .hint("The end mills' pockets that clear the floor before the carving")
        .note(&note)
        .tooltip(
            "The end mills clear the floor before the V-bit cuts the walls; the carving warns \
             where the floor still stands",
        )
}

#[cfg(test)]
mod tests;
