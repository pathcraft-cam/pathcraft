//! The flat-bottom V-carving's editor preset (M5.8). A carving with `vcarve.flat_bottom` cuts
//! only the walls: the floor is cleared by the setup's operations before it, end mills on the
//! same curves (architecture §3, the `vcarve` row). Those are a `pocket` down to the carving's
//! Bottom with the wall allowance `(F − S) · tan(angle / 2)` (`F` the floor's depth below the
//! stock top, `S` the carving's start depth, `angle` the V-bit's), which keeps the end mill off the sloped walls, and a `rest` pocket
//! with a smaller end mill for the corners the first cannot enter.
//!
//! The pockets do not copy those values: each is linked to its carving (`pocket.clears`, D79) and
//! takes its part, regions, floor and wall allowance from it when it is planned, so an edit of
//! the carving reaches its pockets (M2n.5). A pocket's own values are its tool, feeds, step
//! down, pattern and Rest machining.
//!
//! The carving's editor shows the floor and that allowance, from its bit and its floor as
//! saved, in the *Floor clearing* row, whose two buttons open the editor of the new pocket:
//! *Add clearing pocket*, and *Add corner pocket* the same with Rest machining on. An inlay's
//! plug (`vcarve.inlay`) has the row too: its floor and regions are derived from its pocket, so
//! the row names no number. The clearing pocket's tool is the job's largest flat end mill for
//! which `op.region` reports no region left uncut (narrower than the tool plus the allowance;
//! it does not see a narrow neck inside a region: what such a neck leaves on the floor is the
//! carving's `unreachable` warning when it is calculated). The corner pocket's is the job's
//! smallest, smaller than the clearing pocket's tool. Their feeds come from that tool's preset
//! as for any new operation ([`super::follow_tool`]); no feed or depth is made up. Nothing is
//! added until its *Add the operation*, which puts the clearing pocket before the carving and
//! the rest pockets right before it, the corner pocket right before the carving (the carving
//! reads what the pockets before it leave, and the format wants a clearing pocket before its
//! carving), in one `job.edit`, one undo step.
//!
//! A linked pocket's editor shows the [`FOLLOWS`] row in place of the geometry, the Bottom and
//! the Allowance XY, which the format refuses on it: what it takes from the carving, and the
//! button that shows the carving ([`follows_row`]).
//!
//! A button opens nothing when the job has no flat end mill (none smaller than the clearing
//! pocket's, for the corners), none leaves every region cut, or the carving moved: it is
//! disabled with that reason where it can be told beforehand, and the Messages tab says why
//! otherwise (`no_floor_tool`); an error of `op.region` is shown as itself.
//!
//! The allowance the row shows is rounded up to 0.001 mm, as the form shows a length; the
//! pocket's is the engine's own.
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
/// A linked pocket's row of what it takes from its carving, and its button.
pub(crate) const FOLLOWS: &str = "Follows the carving";
pub(crate) const SHOW_CARVING: &str = "Show the carving";

/// The floor a carving's pockets clear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Floor {
    /// A flat-bottom carving's own: its height, its depth below the stock top and the wall
    /// allowance its clearing pockets keep, mm.
    Own {
        bottom: f64,
        depth: f64,
        allowance: f64,
    },
    /// An inlay's plug's: derived from its pocket when it is planned (D79), with its regions.
    Plug,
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
    if op["kind"]["vcarve"]["inlay"].is_object() {
        return Ok(Floor::Plug);
    }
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
    Ok(Floor::Own {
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

/// The new pocket that clears the floor of the carving `carving` (`rest`: its corners) with
/// tool `tool`, before the operation `before`: linked to the carving, with none of the values
/// it takes from it.
pub(crate) fn pocket_preset(carving: &str, tool: &str, rest: bool, before: String) -> NewOpPreset {
    let mut body = json!({ "clears": carving });
    if rest {
        body["rest"] = json!(true);
    }
    NewOpPreset {
        kind: "pocket".to_owned(),
        template: json!({
            "enabled": true,
            "tool": tool,
            "kind": { "pocket": body },
            "feeds": {},
        }),
        before,
    }
}

/// The carving a pocket is linked to (`pocket.clears`); `None` for any other operation.
pub(crate) fn clears(op: &Value) -> Option<&str> {
    op["kind"]["pocket"]["clears"].as_str()
}

/// The row of a linked pocket's editor ([`FOLLOWS`]): what the pocket takes from the carving
/// `carving`, and, with `show`, the button that selects it (a new pocket's form has none).
pub(crate) fn follows_row(job: &Value, carving: &str, show: bool) -> Field {
    let there = job["setups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["operations"].as_array().into_iter().flatten())
        .any(|o| o["id"] == carving);
    let buttons = if show {
        vec![FormButton {
            text: SHOW_CARVING.to_owned(),
            name: SHOW_CARVING.to_owned(),
            icon: Icon::Vcarve,
            tooltip: format!("Selects the carving {carving}, whose editor sets these values"),
            why_not: (!there).then(|| format!("No operation {carving} in the job")),
        }]
    } else {
        Vec::new()
    };
    Field::new(FOLLOWS, "", Kind::Buttons(buttons))
        .hint(&format!("Clears the floor of {carving}"))
        .note(&format!(
            "The part, the regions, the Bottom and the Allowance XY (off the sloped walls) come \
             from the carving {carving} and follow its edits: set them there"
        ))
        .tooltip(
            "This pocket is linked to its carving (D79): it clears the carving's regions down \
             to its floor, keeping (floor depth − start depth) × tan(angle / 2) off the walls, \
             worked out when it is calculated. Its tool, feeds, step down, pattern and Rest \
             machining are its own.",
        )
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
        Ok(Floor::Own {
            bottom,
            depth,
            allowance,
        }) => format!(
            "Before this carving: a pocket that follows it, on its curves down to {} with \
             Allowance XY {} ({} × tan(angle / 2)), and a rest pocket with a smaller end mill",
            units.num(*bottom),
            units.len(*allowance),
            units.len(*depth),
        ),
        Ok(Floor::Plug) => "Before this plug: a pocket that follows it, on its regions down to \
                            its floor and off its walls, and a rest pocket with a smaller end \
                            mill"
            .to_owned(),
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
            "Opens the editor of a new pocket linked to this carving to clear its floor: it \
             takes the carving's curves, Bottom and wall allowance and follows their edits, \
             with the job's largest flat end mill that leaves no region of the drawing uncut (a narrow neck inside a region is \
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
