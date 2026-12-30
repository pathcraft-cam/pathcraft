//! M2b.4: the editors show their essential fields first and the rest under a collapsed
//! Advanced section that opens on an error inside; every field has its unit, a hint and a
//! tooltip; defaults come from the tool, stock and material and are absent without a source;
//! invalid values are marked beside their fields before anything is sent, exactly as the job
//! validator judges them.

use super::*;
use crate::form::Absent;
use crate::form::Kind;
use crate::form::walk;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::harness_sized;
use crate::harness::library;
use crate::harness::shell_with;
use pathcraft_job::Job;

mod changed;
mod close;
mod ergonomics;
mod footer;
mod format_parity;
mod holder;
mod lasers;
mod names;
mod projection;
mod slopes;
mod stock;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const KINDS: [&str; 14] = [
    "facing",
    "profile",
    "pocket",
    "adaptive",
    "chamfer",
    "drill",
    "thread",
    "engrave",
    "vcarve",
    "zlevel",
    "dropcutter",
    "waterline",
    "laser_line",
    "laser_fill",
];

fn files() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host
}

/// The shell with the corpus 07 pocket job built through the editors.
fn pocket_job() -> Harness<'static, Shell> {
    let mut h = harness_sized(shell_with(files()), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART_PATH).unwrap();
    h
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn type_into(h: &mut Harness<'_, Shell>, label: &str, text: &str) {
    Script::new(h).type_into(label, text);
}

fn choose(h: &mut Harness<'_, Shell>, label: &str, option: &str) {
    Script::new(h).choose(label, option);
}

fn shown(h: &Harness<'_, Shell>, label: &str) -> bool {
    h.query_by_label(label).is_some()
}

/// The mark a changed editor's heading had before M2d.5.
const OLD_MARK: &str = "● unsaved";

/// The accessibility labels of the fields marked as changed (M2d.5: their description is
/// the "Changed: was …" note), in the order drawn.
fn changed_fields(h: &Harness<'_, Shell>) -> Vec<String> {
    changed_notes(h).into_iter().map(|(l, _)| l).collect()
}

/// The fields marked as changed with their notes: (label, "Changed: was …"), the first
/// paragraph of their descriptions.
fn changed_notes(h: &Harness<'_, Shell>) -> Vec<(String, String)> {
    use crate::harness::NodeT;
    use crate::harness::egui_kittest::kittest::by;
    h.query_all(by().predicate(|n| {
        n.description()
            .is_some_and(|d| d.starts_with(crate::form::CHANGED))
    }))
    .map(|n| {
        let n = n.accesskit_node();
        // A label's text is its value (a list's name).
        let label = n.label().filter(|l| !l.is_empty()).or_else(|| n.value());
        // The note is the description's first paragraph; what the field is for follows it
        // (M2d.3).
        let d = n.description().unwrap_or_default();
        let note = d.split("\n\n").next().unwrap_or_default().to_owned();
        (label.unwrap_or_default(), note)
    })
    .collect()
}

/// The commands that change the job, as many as the shell sent.
fn edits_sent(h: &Harness<'_, Shell>) -> usize {
    let edits = ["job.edit", "op.update", "op.add"];
    h.state()
        .log()
        .iter()
        .filter(|r| edits.contains(&r.id.as_str()))
        .count()
}

/// Every editor's fields, by name: every operation kind, a new and an existing setup, a part
/// and a tool.
fn every_editor() -> Vec<(String, Vec<Field>)> {
    // Every kind the Toolpaths tab adds.
    let added: Vec<&str> = crate::ribbon::OP_KINDS.iter().map(|(k, _)| *k).collect();
    assert_eq!(added, KINDS);
    let ctx = OpContext {
        tools: vec!["flat6".into()],
        tool_texts: vec![],
        lasers: vec!["diode".into()],
        parts: vec!["plate".into()],
        tool_d: Some(6.0),
        stock_top: Some(0.0),
        // A job file's regions: their field is shown too.
        regions: true,
        // A flat-bottom carving's floor pockets (M5.8).
        floor_clearing: Some(super::floor_clearing::row(
            &serde_json::Value::Null,
            0,
            0,
            &Err("Turn on Flat bottom and apply it first".to_owned()),
            crate::units::Units::Mm,
        )),
        ..OpContext::default()
    };
    let parts = ["plate".to_owned()];
    let mut out: Vec<(String, Vec<Field>)> = KINDS
        .iter()
        .map(|k| (format!("{k} operation"), op_fields(k, &ctx)))
        .collect();
    let around = crate::stock_size::Around::NoPart;
    out.push(("new setup".into(), setup_fields(&parts, &around)));
    out.push(("setup".into(), setup_fields(&parts, &around)));
    out.push(("part".into(), part_fields()));
    out.push(("tool".into(), tool_fields()));
    out.push(("laser".into(), super::fields::laser_entry_fields()));
    out
}

/// Whether a field must be filled in (or chosen) when it is shown.
fn required(f: &Field) -> bool {
    match &f.kind {
        Kind::Num { required } | Kind::Int { required } | Kind::Text { required } => *required,
        Kind::Nums { required, .. } => *required,
        Kind::Choice(options) => !options.iter().any(String::is_empty),
        Kind::Variant { absent, .. } => *absent == Absent::Ask,
        // A matrix is never empty: it is the identity until it is changed.
        Kind::Tagged { .. } => true,
        _ => false,
    }
}

/// Every field of every editor has a one-line hint and a tooltip; every quantity names its unit
/// (a count names none); the format's required fields are never hidden under Advanced, except
/// inside a choice or switch the user makes there.
#[test]
fn every_field_has_its_unit_a_hint_and_a_tooltip() {
    let mut problems = Vec::new();
    let mut count = 0;
    for (editor, fields) in every_editor() {
        walk(&fields, false, &mut |f, _| {
            if matches!(f.kind, Kind::Section { .. }) {
                return;
            }
            count += 1;
            let name = format!("{editor}: {}", f.label);
            match f.hint.as_deref() {
                Some(h) if !h.is_empty() && !h.contains('\n') && h.len() <= 100 => {}
                other => problems.push(format!("{name}: hint {other:?}")),
            }
            if f.tooltip.as_deref().is_none_or(str::is_empty) {
                problems.push(format!("{name}: no tooltip"));
            }
            // A literal whose line continuations were lost shows runs of spaces.
            for text in [&f.hint, &f.tooltip, &f.note, &f.placeholder]
                .into_iter()
                .flatten()
            {
                if text.contains("  ") {
                    problems.push(format!("{name}: a run of spaces in {text:?}"));
                }
            }
            let unit = crate::theme::split_unit(&f.label).1;
            match &f.kind {
                Kind::Num { .. } if unit.is_none() => {
                    problems.push(format!("{name}: no unit"));
                }
                // A direction says so in its hint (M2c.5: no length to show in inches).
                Kind::Nums { .. }
                    if unit.is_none()
                        && !f.hint.as_deref().is_some_and(|h| h.contains("no unit")) =>
                {
                    problems.push(format!("{name}: no unit"));
                }
                Kind::Matrix { cols, .. } if cols.len() == 1 && unit.is_none() => {
                    problems.push(format!("{name}: no unit"));
                }
                // A matrix of factors says so in its hint.
                Kind::Matrix { cols, .. }
                    if cols.len() > 1
                        && !f.hint.as_deref().is_some_and(|h| h.contains("no unit")) =>
                {
                    problems.push(format!("{name}: its hint does not say it has no unit"));
                }
                Kind::Int { .. } if unit.is_some() => {
                    problems.push(format!("{name}: a count with a unit"));
                }
                _ => {}
            }
        });
        // Required fields at the top level of an Advanced section (not inside a choice).
        fn hidden(fields: &[Field], advanced: bool, out: &mut Vec<String>) {
            for f in fields {
                match &f.kind {
                    Kind::Section {
                        fields,
                        advanced: a,
                        ..
                    } => hidden(fields, advanced || *a, out),
                    // The work offset: required by the format, but a new setup starts with
                    // G54 in it, so it is never empty (M2c.3, the owner's review 2, point 4).
                    _ if f.label == "Work offset" => {}
                    _ if advanced && required(f) => out.push(f.label.clone()),
                    _ => {}
                }
            }
        }
        let mut under = Vec::new();
        hidden(&fields, false, &mut under);
        for l in under {
            problems.push(format!("{editor}: required {l} is under Advanced"));
        }
        assert!(
            fields
                .last()
                .is_some_and(|f| matches!(f.kind, Kind::Section { advanced: true, .. })),
            "{editor}: Advanced comes last"
        );
    }
    assert!(count > 100, "{count} fields");
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The defaults an empty field shows come from the tool and the stock, by the format's rules,
/// and name no number without a source.
#[test]
fn shown_defaults_come_from_the_tool_and_the_stock() {
    // The format's rules, as the strategies apply them.
    assert_eq!(
        STEP_DOWN_OF_D,
        pathcraft_strategy::facing::DEFAULT_STEP_DOWN
    );
    assert_eq!(
        OVERRUN_PAST_RADIUS,
        pathcraft_strategy::facing::OVERRUN_CLEARANCE
    );
    let placeholder = |fields: &[Field], label: &str| -> Option<String> {
        let mut found = None;
        walk(fields, false, &mut |f, _| {
            if f.label == label {
                found = f.placeholder.clone();
            }
        });
        found
    };
    let with = OpContext {
        tools: vec!["flat6".into()],
        tool_texts: vec![],
        parts: vec![],
        tool_d: Some(6.0),
        stock_top: Some(0.0),
        ..OpContext::default()
    };
    let without = OpContext::default();
    let facing = op_fields("facing", &with);
    assert_eq!(
        placeholder(&facing, "Step down (mm)").as_deref(),
        Some("¼ × tool Ø = 1.5")
    );
    assert_eq!(
        placeholder(&facing, "Overrun (mm)").as_deref(),
        Some("tool radius + 1 = 4")
    );
    assert_eq!(
        placeholder(&facing, "Top (mm)").as_deref(),
        Some("stock top = 0")
    );
    assert_eq!(
        placeholder(&facing, "Stepover (× Ø)").as_deref(),
        Some(&*pathcraft_job::FACING_STEPOVER.to_string())
    );
    let pocket = op_fields("pocket", &with);
    assert_eq!(
        placeholder(&pocket, "Stepover (× Ø)").as_deref(),
        Some(&*pathcraft_job::POCKET_STEPOVER.to_string())
    );
    let drill = op_fields("drill", &with);
    assert_eq!(
        placeholder(&drill, "R plane above top (mm)").as_deref(),
        Some(&*pathcraft_job::DRILL_CLEARANCE.to_string())
    );
    // Without a tool or a scene of the stock, the rule alone, no number.
    let facing = op_fields("facing", &without);
    assert_eq!(
        placeholder(&facing, "Step down (mm)").as_deref(),
        Some("¼ × tool Ø")
    );
    assert_eq!(
        placeholder(&facing, "Overrun (mm)").as_deref(),
        Some("tool radius + 1")
    );
    assert_eq!(
        placeholder(&facing, "Top (mm)").as_deref(),
        Some("stock top")
    );
    // The 3D operations (M3.10): Z-level roughing's stepover a fraction as for pockets, with
    // the strategy's own default; a raster's in mm and required (the format gives none); the
    // step down's rule as the strategies apply it.
    assert_eq!(
        pathcraft_strategy::zlevel::DEFAULT_STEPOVER,
        pathcraft_job::POCKET_STEPOVER
    );
    let zlevel = op_fields("zlevel", &with);
    assert_eq!(
        placeholder(&zlevel, "Stepover (× Ø)").as_deref(),
        Some(&*pathcraft_strategy::zlevel::DEFAULT_STEPOVER.to_string())
    );
    assert_eq!(
        placeholder(&zlevel, "Step down (mm)").as_deref(),
        Some("¼ × tool Ø = 1.5")
    );
    assert_eq!(
        placeholder(&zlevel, "Top (mm)").as_deref(),
        Some("stock top = 0")
    );
    let waterline = op_fields("waterline", &with);
    assert_eq!(
        placeholder(&waterline, "Step down (mm)").as_deref(),
        Some("¼ × tool Ø = 1.5")
    );
    // A waterline starts below the part's top, not the stock's.
    assert_eq!(
        placeholder(&waterline, "Top (mm)").as_deref(),
        Some("part top")
    );
    let raster = op_fields("dropcutter", &with);
    let mut stepover = None;
    walk(&raster, false, &mut |f, adv| {
        if f.ptr == "/kind/dropcutter/stepover" {
            stepover = Some((f.label.clone(), required(f), adv, f.placeholder.clone()));
        }
    });
    assert_eq!(
        stepover,
        Some(("Stepover (mm)".to_owned(), true, false, None))
    );
    assert_eq!(
        placeholder(&raster, "Bottom (mm)").as_deref(),
        Some("stock bottom")
    );
    for (kind, fields) in [("waterline", &waterline), ("dropcutter", &raster)] {
        assert_eq!(
            placeholder(fields, "Least slope (deg)").as_deref(),
            Some("0"),
            "{kind}"
        );
        assert_eq!(
            placeholder(fields, "Greatest slope (deg)").as_deref(),
            Some("90"),
            "{kind}"
        );
    }
    assert_eq!(pathcraft_job::Slope::default().range(), (0.0, 90.0));
    // A drawing's bottom has no source at all: required, empty.
    for kind in ["profile", "pocket", "adaptive", "drill"] {
        assert!(is_planar(kind));
        let mut bottom = None;
        walk(&op_fields(kind, &with), false, &mut |f, adv| {
            if f.label == "Bottom (mm)" {
                bottom = Some((required(f), adv));
            }
        });
        assert_eq!(bottom, Some((true, false)), "{kind}");
    }
}

/// Each operation's editor shows exactly the shared fields its strategy reads (architecture
/// §3), and each essential one above Advanced: a drill no levels, allowances, entry or leads;
/// facing no wall allowance or leads; the 3D operations both allowances and no leads but a
/// waterline's lead-in; a raster no top or step down, which the validator refuses for it.
#[test]
fn each_operation_shows_the_shared_fields_its_strategy_reads() {
    const SHARED: [&str; 14] = [
        "/geometry/part",
        "/geometry/select",
        "/heights/top",
        "/heights/bottom",
        "/heights/step_down",
        "/heights/allowance_xy",
        "/heights/allowance_z",
        "/feeds/ramp",
        "/feeds/lead",
        "/linking/entry",
        "/linking/lead_in",
        "/linking/lead_out",
        "/linking/retract",
        "/feeds/rpm",
    ];
    // (kind, essential, advanced), each in the order of SHARED.
    let table: [(&str, &[&str], &[&str]); 9] = [
        (
            "facing",
            &["/heights/bottom", "/heights/step_down", "/feeds/rpm"],
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/top",
                "/heights/allowance_z",
                "/feeds/ramp",
                "/linking/entry",
                "/linking/retract",
            ],
        ),
        (
            "profile",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/heights/step_down",
                "/linking/entry",
                "/feeds/rpm",
            ],
            &[
                "/heights/top",
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/feeds/ramp",
                "/feeds/lead",
                "/linking/lead_in",
                "/linking/lead_out",
                "/linking/retract",
            ],
        ),
        (
            "pocket",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/heights/step_down",
                "/linking/entry",
                "/feeds/rpm",
            ],
            &[
                "/heights/top",
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/feeds/ramp",
                "/feeds/lead",
                "/linking/lead_in",
                "/linking/lead_out",
                "/linking/retract",
            ],
        ),
        // Adaptive clearing makes its own entries and has no leads (M4.11): its tool's note
        // says so.
        (
            "adaptive",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/heights/step_down",
                "/feeds/rpm",
            ],
            &[
                "/heights/top",
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/linking/retract",
            ],
        ),
        // A chamfer runs along walls as a profile does, but leaves the cut straight up: no lead-out.
        (
            "chamfer",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/heights/step_down",
                "/linking/entry",
                "/feeds/rpm",
            ],
            &[
                "/heights/top",
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/feeds/ramp",
                "/feeds/lead",
                "/linking/lead_in",
                "/linking/retract",
            ],
        ),
        (
            "drill",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/feeds/rpm",
            ],
            &["/heights/top", "/linking/retract"],
        ),
        (
            // Its allowances with its depth (M2l.16).
            "zlevel",
            &[
                "/geometry/part",
                "/heights/bottom",
                "/heights/step_down",
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/linking/entry",
                "/feeds/rpm",
            ],
            &[
                "/geometry/select",
                "/heights/top",
                "/feeds/ramp",
                "/linking/retract",
            ],
        ),
        (
            // Its faces are chosen in the 3D view (M2m.5): the Selection is essential.
            "dropcutter",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/feeds/rpm",
            ],
            &[
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/feeds/ramp",
                "/linking/entry",
                "/linking/retract",
            ],
        ),
        (
            // Its faces are chosen in the 3D view (M2h.11): the Selection is essential.
            "waterline",
            &[
                "/geometry/part",
                "/geometry/select",
                "/heights/bottom",
                "/heights/step_down",
                "/feeds/rpm",
            ],
            &[
                "/heights/top",
                "/heights/allowance_xy",
                "/heights/allowance_z",
                "/feeds/ramp",
                "/feeds/lead",
                "/linking/entry",
                "/linking/lead_in",
                "/linking/retract",
            ],
        ),
    ];
    let ctx = OpContext::default();
    for (kind, essential, advanced) in table {
        let mut shown: (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
        walk(&op_fields(kind, &ctx), false, &mut |f, adv| {
            if let Some(p) = SHARED.iter().find(|p| **p == f.ptr) {
                if adv {
                    shown.1.push(*p);
                } else {
                    shown.0.push(*p);
                }
            }
        });
        let order = |v: &mut Vec<&str>| v.sort_by_key(|p| SHARED.iter().position(|s| s == p));
        order(&mut shown.0);
        order(&mut shown.1);
        assert_eq!(shown, (essential.to_vec(), advanced.to_vec()), "{kind}");
    }
    // A raster's top and step down are the validator's errors: never offered.
    let job = |heights: Value| {
        json!({
            "schema": "pathcraft.job/1",
            "meta": { "name": "r" },
            "machine": { "ref": { "id": "generic-grbl-300x300" } },
            "tools": [{ "id": "ball6", "tool": {
                "number": 1, "name": "ball", "cutter": { "kind": "ball", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true } }],
            "parts": [{ "id": "block", "source": { "path": crate::abs!("/w/part.stl"),
                "sha256": "0".repeat(64), "format": "stl" } }],
            "setups": [{
                "id": "top",
                "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                           "material": "aluminium" },
                "wcs": { "register": "G54", "origin": { "stock_corner":
                    { "x": "min", "y": "min", "z": "top" } } },
                "operations": [{ "id": "r", "tool": "ball6",
                    "kind": { "dropcutter": { "stepover": 1 } },
                    "feeds": { "rpm": 18000, "cut": 1500, "plunge": 300 },
                    "heights": heights }]
            }]
        })
        .to_string()
    };
    let machines = library();
    assert!(Job::from_json(&job(json!({})), &machines).is_ok());
    for field in ["top", "step_down"] {
        let errs = Job::from_json(&job(json!({ field: 1 })), &machines).unwrap_err();
        assert!(
            errs.iter().any(|e| e.location
                == pathcraft_job::Location::Pointer(format!(
                    "/setups/0/operations/0/heights/{field}"
                ))),
            "{field}: {errs:?}"
        );
    }
}

/// The feeds, step down and stepover of a new operation come from its tool's preset for the
/// stock's material; without one they stay empty and required, and the editor says why.
#[test]
fn preset_defaults_come_from_the_tool_for_the_material() {
    let job = json!({
        "tools": [
            { "id": "flat6", "tool": { "cutter": { "kind": "flat", "d": 6 }, "measured_d": 5 },
              "presets": [
                { "material": { "wood": { "kind": "oak" } }, "rpm": 16000, "cut": 1500,
                  "plunge": 400, "step_down": 3, "step_over": 2.5 },
                { "material": "aluminium", "rpm": 18000, "cut": 1000, "plunge": 300,
                  "step_down": 1, "step_over": 2 }
              ] },
            { "id": "bare", "tool": { "cutter": { "kind": "flat", "d": 3 } } }
        ],
        "setups": [{ "stock": { "material": "aluminium" } }]
    });
    let d = preset_defaults(&job, 0, "pocket", "flat6");
    assert_eq!(d.source, "from flat6's preset for aluminium");
    assert_eq!(d.missing, None);
    let v = |k: &str| d.values.get(k).map(String::as_str);
    assert_eq!(v("/feeds/rpm"), Some("18000"));
    assert_eq!(v("/feeds/cut"), Some("1000"));
    assert_eq!(v("/feeds/plunge"), Some("300"));
    assert_eq!(v("/heights/step_down"), Some("1"));
    // 2 mm of the measured 5 mm diameter.
    assert_eq!(v("/kind/pocket/stepover"), Some("0.4"));
    // A drill has no levels and no stepover; a profile no stepover.
    let drill = preset_defaults(&job, 0, "drill", "flat6");
    assert_eq!(
        drill.values.keys().collect::<Vec<_>>(),
        ["/feeds/cut", "/feeds/plunge", "/feeds/rpm"]
    );
    assert!(
        !preset_defaults(&job, 0, "profile", "flat6")
            .values
            .keys()
            .any(|k| k.contains("stepover"))
    );
    // Z-level roughing clears like a pocket: the preset's step down, and its stepover as a
    // fraction. The finishing operations choose their stepover and step down for the scallop
    // they leave, which a preset does not give: only its speed and feeds; a raster has no step
    // down at all.
    let zlevel = preset_defaults(&job, 0, "zlevel", "flat6");
    assert_eq!(
        zlevel.values.keys().collect::<Vec<_>>(),
        [
            "/feeds/cut",
            "/feeds/plunge",
            "/feeds/rpm",
            "/heights/step_down",
            "/kind/zlevel/stepover"
        ]
    );
    assert_eq!(zlevel.values["/kind/zlevel/stepover"], "0.4");
    for kind in ["dropcutter", "waterline"] {
        assert_eq!(
            preset_defaults(&job, 0, kind, "flat6")
                .values
                .keys()
                .collect::<Vec<_>>(),
            ["/feeds/cut", "/feeds/plunge", "/feeds/rpm"],
            "{kind}"
        );
    }
    // Another material picks its own preset.
    let mut oak = job.clone();
    oak["setups"][0]["stock"]["material"] = json!({ "wood": { "kind": "oak" } });
    let d = preset_defaults(&oak, 0, "facing", "flat6");
    assert_eq!(d.source, "from flat6's preset for wood (oak)");
    assert_eq!(d.values["/kind/facing/stepover"], "0.5");
    // No preset for the material, or none at all: nothing, and why.
    let mut pcb = job.clone();
    pcb["setups"][0]["stock"]["material"] = json!("pcb");
    let d = preset_defaults(&pcb, 0, "pocket", "flat6");
    assert!(d.values.is_empty());
    assert!(
        d.missing
            .unwrap()
            .starts_with("Tool flat6 has no feed preset for pcb")
    );
    let d = preset_defaults(&job, 0, "pocket", "bare");
    assert!(d.values.is_empty() && d.missing.is_some());
    // An unknown tool: nothing to say.
    assert_eq!(
        preset_defaults(&job, 0, "pocket", "nope"),
        Defaults::default()
    );
}

/// In the editor: a new pocket takes the preset of its tool, follows the tool chosen, keeps
/// what the user typed, and stays empty and required without a preset.
#[test]
fn a_new_operation_takes_its_feeds_from_the_tool_preset() {
    let mut h = pocket_job();
    // The corpus tool has no preset: the feeds stay empty, the editor says why.
    click(&mut h, "Add pocket");
    h.get_by_label_contains("Tool flat6 has no feed preset for aluminium");
    let value = |h: &Harness<'_, Shell>, label: &str| h.get_by_label(label).value();
    assert_eq!(value(&h, "Spindle (rpm)").as_deref(), Some(""));
    assert_eq!(value(&h, "Step down (mm)").as_deref(), Some(""));
    click(&mut h, "Close new operation");

    // A preset for aluminium, added to the job's tool (its node in the job tree).
    click(&mut h, "Job");
    click(&mut h, "Tool flat6");
    click(&mut h, "Advanced tool fields");
    click(&mut h, "Add preset");
    choose(&mut h, "Preset material", "Aluminium");
    for (label, text) in [
        ("Preset spindle (rpm)", "18000"),
        ("Preset cut feed (mm/min)", "1000"),
        ("Preset plunge feed (mm/min)", "300"),
        ("Preset step down (mm)", "2"),
        ("Preset stepover (mm)", "2.4"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, "Apply tool");
    assert_eq!(
        h.state().job().unwrap()["tools"][0]["presets"],
        json!([{ "material": "aluminium", "rpm": 18000.0, "cut": 1000.0, "plunge": 300.0,
                 "step_down": 2.0, "step_over": 2.4 }]),
        "{:?}",
        h.state().problem_lines()
    );
    // A second tool without one.
    click(&mut h, "Add tool");
    for (label, text) in [
        ("Tool name", "spare"),
        ("Tool description", "3 mm flat"),
        ("Cutter diameter (mm)", "3"),
        ("Flute length (mm)", "12"),
        ("Shank diameter (mm)", "3"),
        ("Stickout (mm)", "20"),
        ("Gauge length (mm)", "60"),
        ("Flutes", "2"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, "Add the tool");

    click(&mut h, "Toolpaths");
    click(&mut h, "Add pocket");
    assert_eq!(value(&h, "Spindle (rpm)").as_deref(), Some("18000"));
    assert_eq!(value(&h, "Cut feed (mm/min)").as_deref(), Some("1000"));
    assert_eq!(value(&h, "Plunge feed (mm/min)").as_deref(), Some("300"));
    assert_eq!(value(&h, "Step down (mm)").as_deref(), Some("2"));
    assert_eq!(value(&h, "Stepover (× Ø)").as_deref(), Some("0.4"));
    assert!(
        h.get_all_by_label_contains("from flat6's preset for aluminium")
            .count()
            >= 5
    );
    // The user's own cut feed stays when the tool changes; the rest follows the tool.
    type_into(&mut h, "Cut feed (mm/min)", "900");
    choose(&mut h, "Tool", "spare");
    assert_eq!(value(&h, "Spindle (rpm)").as_deref(), Some(""));
    assert_eq!(value(&h, "Step down (mm)").as_deref(), Some(""));
    assert_eq!(value(&h, "Cut feed (mm/min)").as_deref(), Some("900"));
    h.get_by_label_contains("Tool spare has no feed preset for aluminium");
    choose(&mut h, "Tool", "flat6");
    assert_eq!(value(&h, "Spindle (rpm)").as_deref(), Some("18000"));
    assert_eq!(value(&h, "Cut feed (mm/min)").as_deref(), Some("900"));

    // Added as shown: the preset's values are written into the operation.
    type_into(&mut h, "Operation name", "second");
    type_into(&mut h, "Bottom (mm)", "-2");
    click(&mut h, "Add the operation");
    let op = &h.state().job().unwrap()["setups"][0]["operations"][1];
    assert_eq!(op["id"], "second", "{:?}", h.state().problem_lines());
    assert_eq!(
        op["feeds"],
        json!({ "rpm": 18000.0, "cut": 900.0, "plunge": 300.0 })
    );
    assert_eq!(op["heights"]["step_down"], json!(2.0));
    assert_eq!(op["kind"]["pocket"]["stepover"], json!(0.4));
}

/// A new setup asks for what the format gives no default: the material and the origin.
#[test]
fn a_new_setup_asks_for_its_material_and_origin() {
    // A new job's first setup has nothing to start from.
    let mut h = harness_sized(shell_with(files()), TALL);
    click(&mut h, "New job");
    let sent = edits_sent(&h);
    click(&mut h, "Add setup");
    for axis in ["x", "y", "z"] {
        type_into(&mut h, &format!("Stock size (mm) {axis}"), "10");
    }
    click(&mut h, crate::editors::ADD_PROPERTIES);
    assert_eq!(edits_sent(&h), sent, "nothing was sent");
    assert_eq!(h.get_all_by_label("⚠ required: choose one").count(), 2);
    let m = h.state().problem_lines();
    for field in ["Material", "Coordinate origin"] {
        let line = format!(
            "required_field: {field}: required: choose one; nothing was sent (see the marked \
             field)"
        );
        assert!(m.contains(&line), "{line} not in {m:?}");
    }
}

/// Opens the editor of a new operation by its Add button; a 3D operation's editor, whose button
/// is greyed in a job without a 3D part (M2l.16), the way the button would.
fn add(h: &mut Harness<'_, Shell>, button: &str) {
    let kind = crate::ribbon::OP_KINDS
        .iter()
        .find(|(_, b)| *b == button)
        .map(|(k, _)| *k);
    match kind.filter(|k| h.state().kind_unusable(k).is_some()) {
        Some(k) => {
            h.state_mut().select(Selection::NewOp(k.to_owned()));
            h.run();
        }
        None => click(h, button),
    }
}

/// Opens each editor of the pocket job and checks its essential fields are shown above its
/// collapsed Advanced section, whose fields are not.
#[test]
fn essential_fields_come_first_and_advanced_is_collapsed() {
    let mut h = pocket_job();
    let check = |h: &Harness<'_, Shell>,
                 editor: &str,
                 advanced: &str,
                 essential: &[&str],
                 hidden: &[&str]| {
        let header = h.get_by_label(advanced).rect();
        for l in essential {
            let r = h.get_by_label(l).rect();
            assert!(
                r.top() < header.top(),
                "{editor}: {l} is not above Advanced"
            );
        }
        for l in hidden {
            assert!(
                !shown(h, l),
                "{editor}: {l} is shown while Advanced is collapsed"
            );
        }
    };
    let op = "Advanced operation fields";
    // The pocket, as the inspector shows it.
    check(
        &h,
        "pocket",
        op,
        &[
            "Tool",
            "Selection",
            "Stepover (× Ø)",
            "Pattern",
            "Rest machining",
            "Bottom (mm)",
            "Step down (mm)",
            "Entry",
            "Spindle (rpm)",
            "Cut feed (mm/min)",
            "Plunge feed (mm/min)",
        ],
        &[
            "Top (mm)",
            "Allowance XY (mm)",
            "Pattern angle (deg)",
            "Direction",
            "Feed modulation",
            "Lead-in",
            "Retract",
            "Ramp feed (mm/min)",
        ],
    );
    // Opened, its fields show; closed again, they go.
    click(&mut h, op);
    assert!(shown(&h, "Allowance XY (mm)"));
    click(&mut h, op);
    assert!(!shown(&h, "Allowance XY (mm)"));

    // The new operations of the other kinds.
    click(&mut h, "Toolpaths");
    let base = ["Tool", "Bottom (mm)", "Spindle (rpm)", "Cut feed (mm/min)"];
    for (button, essential, hidden) in [
        (
            "Add facing",
            vec!["Stepover (× Ø)", "Step down (mm)"],
            vec!["Pattern", "Overrun (mm)", "Selection", "Top (mm)", "Entry"],
        ),
        (
            "Add profile",
            vec!["Side", "Tabs", "Entry", "Step down (mm)", "Selection"],
            vec!["Direction", "Lead-in", "Allowance XY (mm)"],
        ),
        (
            "Add adaptive clearing",
            vec![
                "Selection",
                "Engagement target (deg)",
                "Stepover (× Ø)",
                "Step down (mm)",
            ],
            vec![
                "Feed modulation",
                "Smoothing radius (mm)",
                "Corner radius (mm)",
                "Loop radius (mm)",
                "Direction",
                "Allowance XY (mm)",
                "Retract",
            ],
        ),
        (
            "Add drill",
            // The holes' diameters are a drill's first question (M2l.7).
            vec!["Cycle", "Hole diameters (mm) min", "Selection"],
            vec!["R plane above top (mm)", "Top (mm)"],
        ),
        // The 3D operations (M3.10).
        // Its allowances with its depth (M2l.16).
        (
            "Add Z-level roughing",
            vec![
                "Geometry part",
                "Stepover (× Ø)",
                "Pattern",
                "Rest machining",
                "Adaptive passes",
                "Step down (mm)",
                "Entry",
                "Allowance XY (mm)",
                "Allowance Z (mm)",
            ],
            vec![
                "Selection",
                "Pattern angle (deg)",
                "Direction",
                "Top (mm)",
                "Ramp feed (mm/min)",
                "Retract",
            ],
        ),
        (
            "Add raster finishing",
            vec![
                "Geometry part",
                "Selection",
                "Stepover (mm)",
                "Slope limit",
                "Rest machining",
            ],
            vec![
                "Pattern",
                "Pass angle (deg)",
                "Allowance XY (mm)",
                "Allowance Z (mm)",
                "Entry",
                "Retract",
            ],
        ),
        (
            "Add waterline",
            vec![
                "Geometry part",
                "Selection",
                "Slope limit",
                "Step down (mm)",
            ],
            vec![
                "Direction",
                "Flat-area levels",
                "Top (mm)",
                "Allowance XY (mm)",
                "Entry",
                "Lead-in",
                "Lead feed (mm/min)",
            ],
        ),
    ] {
        add(&mut h, button);
        // A drill has no cut feed (M2l.7): its plunge feed is the one it drills at.
        let mut all: Vec<&str> = base
            .iter()
            .copied()
            .filter(|l| button != "Add drill" || *l != "Cut feed (mm/min)")
            .collect();
        all.extend(essential);
        check(&h, button, op, &all, &hidden);
        click(&mut h, "Close new operation");
    }
    // A drill and the 3D operations show no field their strategies do not read, Advanced
    // opened.
    for (button, unread) in [
        (
            "Add drill",
            &["Step down (mm)", "Allowance XY (mm)", "Lead-in", "Entry"][..],
        ),
        (
            "Add raster finishing",
            &[
                "Top (mm)",
                "Step down (mm)",
                "Lead-in",
                "Lead-out",
                "Lead feed (mm/min)",
            ][..],
        ),
        ("Add Z-level roughing", &["Lead-in", "Lead-out"][..]),
        // Adaptive clearing's entries are its own (M4.11).
        (
            "Add adaptive clearing",
            &[
                "Entry",
                "Lead-in",
                "Lead-out",
                "Ramp feed (mm/min)",
                "Lead feed (mm/min)",
            ][..],
        ),
        ("Add waterline", &["Lead-out"][..]),
    ] {
        add(&mut h, button);
        click(&mut h, op);
        for l in unread {
            assert!(!shown(&h, l), "{button}: {l}");
        }
        click(&mut h, op);
        click(&mut h, "Close new operation");
    }
    // Raster finishing, waterline and profile start keeping down (M2g.1, D77); the others start
    // from the format's default, a full retract.
    for (button, retract) in [
        ("Add raster finishing", "Keep down"),
        ("Add waterline", "Keep down"),
        ("Add profile", "Keep down"),
        (
            "Add Z-level roughing",
            "default (Full (to the safe height))",
        ),
        ("Add pocket", "default (Full (to the safe height))"),
    ] {
        add(&mut h, button);
        click(&mut h, op);
        assert_eq!(
            h.get_by_label("Retract").value().as_deref(),
            Some(retract),
            "{button}"
        );
        click(&mut h, op);
        click(&mut h, "Close new operation");
    }

    // The setup: the job's one, quiet (M2c.10), without its name.
    click(&mut h, "Properties of top");
    check(
        &h,
        "setup",
        "Advanced setup fields",
        &[
            "Stock size (mm) x",
            "Part in stock Z",
            "Material",
            "Coordinate origin",
            "Origin: top front left corner",
            "Advanced origin fields",
        ],
        // The work offset under the origin's own Advanced (M2c.3).
        &[
            "Workholding",
            "Safe Z (mm)",
            "Verify against part",
            "Work offset",
        ],
    );
    // The part.
    click(&mut h, "Part plate");
    check(
        &h,
        "part",
        "Advanced part fields",
        &["Units in file", "Position (mm) x", "Position (mm) z"],
        &["Rotate, scale, mirror row 1 column 1"],
    );
    // The tool.
    click(&mut h, "Tool flat6");
    check(
        &h,
        "tool",
        "Advanced tool fields",
        &[
            "Tool name",
            "Cutter",
            "Cutter diameter (mm)",
            "Flute length (mm)",
            "Stickout (mm)",
            "Gauge length (mm)",
            "Flutes",
            "Centre cutting",
        ],
        &[
            "Measured diameter (mm)",
            "Max ramp angle (deg)",
            "Add preset",
        ],
    );
}

/// Advanced opens by itself when the validator finds a problem in one of its fields, in every
/// editor, and nothing is sent.
#[test]
fn advanced_opens_on_an_error_inside() {
    let mut h = pocket_job();
    // An operation: a negative wall allowance.
    click(&mut h, "Advanced operation fields");
    type_into(&mut h, "Allowance XY (mm)", "-1");
    click(&mut h, "Advanced operation fields");
    assert!(!shown(&h, "Allowance XY (mm)"));
    let sent = edits_sent(&h);
    click(&mut h, "Apply operation");
    assert_eq!(edits_sent(&h), sent);
    assert!(shown(&h, "Allowance XY (mm)"));
    h.get_by_label("⚠ must not be negative, is -1");

    // The setup: rotary workholding on an axis this 3-axis machine does not have.
    click(&mut h, "Properties of top");
    click(&mut h, "Advanced setup fields");
    choose(&mut h, "Workholding", "On a rotary axis");
    type_into(&mut h, "Rotary joint", "A");
    click(&mut h, "Advanced setup fields");
    assert!(!shown(&h, "Workholding"));
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    assert_eq!(edits_sent(&h), sent);
    assert!(shown(&h, "Workholding"));
    h.get_by_label_contains("the machine has no axis A");

    // The part: a transform that flattens it.
    click(&mut h, "Part plate");
    click(&mut h, "Advanced part fields");
    type_into(&mut h, "Rotate, scale, mirror row 3 column 3", "0");
    click(&mut h, "Advanced part fields");
    click(&mut h, "Apply part");
    assert_eq!(edits_sent(&h), sent);
    assert!(shown(&h, "Rotate, scale, mirror row 3 column 3"));
    h.get_by_label_contains("⚠ the linear part must be invertible");

    // The tool: a ramp angle beyond 90 degrees.
    click(&mut h, "Tool flat6");
    click(&mut h, "Advanced tool fields");
    type_into(&mut h, "Max ramp angle (deg)", "95");
    click(&mut h, "Advanced tool fields");
    click(&mut h, "Apply tool");
    assert_eq!(edits_sent(&h), sent);
    assert!(shown(&h, "Max ramp angle (deg)"));
    h.get_by_label("⚠ must be 0 to 90 degrees, is 95");
}

/// One case of the verdict table: which editor, what the user does there, and the value the
/// edit puts at a pointer of the value the editor edits.
struct Case {
    /// The form's key.
    form: &'static str,
    /// Where the edited value lies in the job.
    base: &'static str,
    /// The field and the text typed into it.
    label: &'static str,
    text: &'static str,
    /// What that puts into the edited value.
    pointer: &'static str,
    value: Value,
    apply: &'static str,
}

const OP: &str = "/setups/0/operations/0";

fn cases() -> Vec<Case> {
    let op = |label, text, pointer, value| Case {
        form: "op:pocket",
        base: OP,
        label,
        text,
        pointer,
        value,
        apply: "Apply operation",
    };
    let tool = |label, text, pointer, value| Case {
        form: "tool:flat6",
        base: "/tools/0",
        label,
        text,
        pointer,
        value,
        apply: "Apply tool",
    };
    vec![
        op("Stepover (× Ø)", "1.5", "/kind/pocket/stepover", json!(1.5)),
        op("Stepover (× Ø)", "0", "/kind/pocket/stepover", json!(0.0)),
        op("Stepover (× Ø)", "1", "/kind/pocket/stepover", json!(1.0)),
        op("Step down (mm)", "-1", "/heights/step_down", json!(-1.0)),
        op("Step down (mm)", "1", "/heights/step_down", json!(1.0)),
        op("Spindle (rpm)", "100", "/feeds/rpm", json!(100.0)),
        op("Spindle (rpm)", "30000", "/feeds/rpm", json!(30000.0)),
        op("Cut feed (mm/min)", "5000", "/feeds/cut", json!(5000.0)),
        op("Cut feed (mm/min)", "0", "/feeds/cut", json!(0.0)),
        op("Plunge feed (mm/min)", "900", "/feeds/plunge", json!(900.0)),
        op("Bottom (mm)", "-2", "/heights/bottom", json!(-2.0)),
        // The bottom is checked against the top: the problem lies at the bottom.
        op("Top (mm)", "-10", "/heights/top", json!(-10.0)),
        op(
            "Allowance Z (mm)",
            "-0.5",
            "/heights/allowance_z",
            json!(-0.5),
        ),
        op("Ramp feed (mm/min)", "0", "/feeds/ramp", json!(0.0)),
        op("Lead feed (mm/min)", "4500", "/feeds/lead", json!(4500.0)),
        op(
            "Helix angle (deg)",
            "120",
            "/linking/entry/helix/angle",
            json!(120.0),
        ),
        op(
            "Helix radius (mm)",
            "-2",
            "/linking/entry/helix/r",
            json!(-2.0),
        ),
        // The stock's sizes change both corners of the box, and their marks are said as
        // sizes: `stock_editor_tests::the_validators_marks_land_on_the_size_fields`.
        tool("Cutter diameter (mm)", "-6", "/tool/cutter/d", json!(-6.0)),
        tool("Stickout (mm)", "10", "/tool/stickout", json!(10.0)),
        tool("Gauge length (mm)", "25", "/tool/gauge_length", json!(25.0)),
        tool("Flutes", "0", "/tool/flutes", json!(0)),
        tool("Tool number (T)", "0", "/tool/number", json!(0)),
        tool(
            "Measured diameter (mm)",
            "0",
            "/tool/measured_d",
            json!(0.0),
        ),
        tool("Flute length (mm)", "25", "/tool/flute_length", json!(25.0)),
        // A Name that is no id: the operation's tool follows it, so only the Name is wrong.
        tool("Tool name", "a b", "/id", json!("a b")),
        Case {
            form: "part:plate",
            base: "/parts/0",
            label: "Rotate, scale, mirror row 1 column 1",
            text: "0",
            pointer: "/transform/0/0",
            value: json!(0.0),
            apply: "Apply part",
        },
    ]
}

/// The editor's verdict on each case of a table is the job validator's, field by field and
/// word for word: every problem marked beside the field its pointer names, none invented, and
/// nothing sent while there is one; a value the validator accepts is sent.
#[test]
fn invalid_values_are_marked_as_the_validator_judges_them() {
    let mut h = pocket_job();
    let cases = cases();
    assert_eq!(cases.len(), 26);
    judge(&mut h, cases, &[(OP, "Operation pocket")]);
}

/// Runs each case of a verdict table in `h`; `ops` names the list item that opens the editor
/// of the operation at each base.
fn judge(h: &mut Harness<'_, Shell>, cases: Vec<Case>, ops: &[(&str, &str)]) {
    let machines = library();
    for case in cases {
        // The forms load again from the job, so one case's text does not stay for the next.
        h.state_mut().ws.forms.clear();
        h.state_mut().clear_messages();
        h.run();
        let job = h.state().job().cloned().unwrap();
        // The validator's verdict on the job as the edit would leave it.
        let mut candidate = job.clone();
        let at = format!("{}{}", case.base, case.pointer);
        // Into its object, which holds it already or gets it.
        let (parent, name) = at.rsplit_once('/').unwrap();
        match candidate.pointer_mut(parent).unwrap() {
            Value::Object(m) => {
                m.insert(name.to_owned(), case.value.clone());
            }
            Value::Array(a) => a[name.parse::<usize>().unwrap()] = case.value.clone(),
            other => panic!("{at}: {other}"),
        }
        // A new Name renames the item wherever the job names it, as the edit does (M2c.1).
        if case.pointer == "/id" {
            let typed: Job = serde_json::from_value(job.clone()).unwrap();
            let kind = match case.base.split('/').nth(1) {
                Some("tools") => pathcraft_job::ItemKind::Tool,
                Some("parts") => pathcraft_job::ItemKind::Part,
                Some("setups") if case.base.contains("operations") => {
                    pathcraft_job::ItemKind::Operation
                }
                _ => pathcraft_job::ItemKind::Setup,
            };
            let old = job.pointer(&at).and_then(Value::as_str).unwrap();
            for p in typed.references(kind, old) {
                *candidate.pointer_mut(&p).unwrap() = case.value.clone();
            }
        }
        // (pointer, message) of every problem, inside the edited value or elsewhere.
        let mut expected: Vec<(String, String)> = Vec::new();
        let mut elsewhere: Vec<String> = Vec::new();
        if let Err(errs) = Job::from_json(&candidate.to_string(), &machines) {
            for e in errs {
                let pathcraft_job::Location::Pointer(p) = &e.location else {
                    panic!("{:?}", e.location);
                };
                let m = if e.code == pathcraft_engine::code::INVALID_VALUE {
                    e.message.clone()
                } else {
                    format!("{}: {}", e.code, e.message)
                };
                match p.strip_prefix(case.base).filter(|r| r.starts_with('/')) {
                    Some(rel) => expected.push((rel.to_owned(), m)),
                    None => elsewhere.push(format!("{}: {} (at job {p})", e.code, e.message)),
                }
            }
        }

        let op_item = ops.iter().find(|(b, _)| *b == case.base).map(|(_, i)| *i);
        match case.base {
            _ if op_item.is_some() => {}
            "/setups/0" => click(h, "Properties of top"),
            "/parts/0" => click(h, "Part plate"),
            _ => click(h, "Tool flat6"),
        }
        if let Some(item) = op_item {
            click(h, item);
        }
        for adv in [
            "Advanced operation fields",
            "Advanced setup fields",
            "Advanced part fields",
            "Advanced tool fields",
        ] {
            if !shown(h, case.label) && shown(h, adv) {
                click(h, adv);
            }
        }
        let sent = edits_sent(h);
        type_into(h, case.label, case.text);
        click(h, case.apply);
        let form = h.state().ws.forms.get(case.form).unwrap();
        let mut want: BTreeMap<String, String> = BTreeMap::new();
        for (rel, m) in &expected {
            let key = form
                .field_key(rel)
                .unwrap_or_else(|| panic!("{}: no field shows {rel}", case.label));
            want.entry(key)
                .and_modify(|e| *e = format!("{e}; {m}"))
                .or_insert_with(|| m.clone());
        }
        assert_eq!(form.errors, want, "{} = {}", case.label, case.text);
        // The Messages tab lists the same problems: each marked one linked to its field, so
        // that locating it goes to the mark; the others with their place in the job.
        let listed: Vec<_> = h
            .state()
            .messages()
            .current()
            .iter()
            .filter(|m| m.part_of.is_some())
            .cloned()
            .collect();
        let linked: Vec<(String, String)> = listed.iter().filter_map(|m| m.field.clone()).collect();
        let to_fields: Vec<(String, String)> = expected
            .iter()
            .map(|(rel, _)| (case.form.to_owned(), rel.clone()))
            .collect();
        assert_eq!(linked, to_fields, "{} = {}", case.label, case.text);
        let lines = h.state().problem_lines();
        for l in &elsewhere {
            assert!(lines.contains(l), "{}: {l} not in {lines:?}", case.label);
        }
        if expected.is_empty() && elsewhere.is_empty() {
            assert_eq!(edits_sent(h), sent + 1, "{}: the edit is sent", case.label);
            let now = h.state().job().unwrap();
            assert_eq!(now.pointer(&at), Some(&case.value), "{}", case.label);
        } else {
            assert_eq!(edits_sent(h), sent, "{}: nothing is sent", case.label);
            assert_eq!(h.state().job(), Some(&job));
            // Shown beside the field.
            for m in want.values() {
                h.get_by_label(&format!("⚠ {m}"));
            }
        }
    }
}

const BLOCK_STL: &[u8] = include_bytes!("../../../../corpus/01-block/part.stl");

/// The shell with a job on the corpus 01 block mesh: a Z-level roughing, a raster up to 45°
/// and a waterline from 45° (D53), each with a 6 mm ball.
fn solid_job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files
        .insert(crate::abs!("/w/part.stl").to_owned(), BLOCK_STL.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    let op = |id: &str, kind: Value, heights: Value| {
        json!({ "id": id, "tool": "ball6", "kind": kind,
                "feeds": { "rpm": 18000, "cut": 1500, "plunge": 300 }, "heights": heights })
    };
    let job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "ref": { "id": "generic-grbl-300x300" } },
        "tools": [{
            "id": "ball6",
            "tool": {
                "number": 1, "name": "6 mm ball", "cutter": { "kind": "ball", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": {
                "path": crate::abs!("/w/part.stl"),
                "sha256": pathcraft_engine::sha256::hex(BLOCK_STL),
                "format": "stl"
            }
        }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } },
                       "material": "aluminium" },
            "wcs": { "register": "G54",
                     "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [
                op("rough", json!({ "zlevel": { "stepover": 0.3 } }),
                   json!({ "allowance_xy": 0.3, "allowance_z": 0.3 })),
                op("shallow", json!({ "dropcutter": { "stepover": 1, "slope": { "max_deg": 45 } } }),
                   json!({})),
                op("steep", json!({ "waterline": { "slope": { "min_deg": 45 } } }),
                   json!({ "step_down": 1 })),
            ]
        }]
    });
    assert!(
        h.state_mut()
            .edit("job.open", json!({ "job": job }))
            .is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    h.run();
    h
}

/// The verdict table of the 3D operations (M3.10): each one's own fields, its slope limit and
/// the shared fields it reads, judged in its editor exactly as the validator judges them.
fn solid_cases() -> Vec<Case> {
    let case = |form, base, label, text, pointer, value| Case {
        form,
        base,
        label,
        text,
        pointer,
        value,
        apply: "Apply operation",
    };
    let rough = |label, text, pointer, value| case("op:rough", ROUGH, label, text, pointer, value);
    let shallow =
        |label, text, pointer, value| case("op:shallow", SHALLOW, label, text, pointer, value);
    let steep = |label, text, pointer, value| case("op:steep", STEEP, label, text, pointer, value);
    vec![
        // Z-level roughing: a fraction of the diameter, at most 0.5.
        rough("Stepover (× Ø)", "0.6", "/kind/zlevel/stepover", json!(0.6)),
        rough("Stepover (× Ø)", "0.5", "/kind/zlevel/stepover", json!(0.5)),
        rough(
            "Allowance XY (mm)",
            "-1",
            "/heights/allowance_xy",
            json!(-1.0),
        ),
        rough("Step down (mm)", "2", "/heights/step_down", json!(2.0)),
        // A raster's stepover is in mm, at most the 6 mm tool's diameter.
        shallow(
            "Stepover (mm)",
            "10",
            "/kind/dropcutter/stepover",
            json!(10.0),
        ),
        shallow(
            "Stepover (mm)",
            "0",
            "/kind/dropcutter/stepover",
            json!(0.0),
        ),
        shallow(
            "Stepover (mm)",
            "1.5",
            "/kind/dropcutter/stepover",
            json!(1.5),
        ),
        shallow(
            "Greatest slope (deg)",
            "95",
            "/kind/dropcutter/slope/max_deg",
            json!(95.0),
        ),
        shallow(
            "Allowance Z (mm)",
            "-0.5",
            "/heights/allowance_z",
            json!(-0.5),
        ),
        // A waterline's slope range: the greatest below the least.
        steep(
            "Greatest slope (deg)",
            "30",
            "/kind/waterline/slope/max_deg",
            json!(30.0),
        ),
        steep(
            "Least slope (deg)",
            "60",
            "/kind/waterline/slope/min_deg",
            json!(60.0),
        ),
        steep("Step down (mm)", "-1", "/heights/step_down", json!(-1.0)),
    ]
}

const ROUGH: &str = "/setups/0/operations/0";
const SHALLOW: &str = "/setups/0/operations/1";
const STEEP: &str = "/setups/0/operations/2";

/// The 3D operations' editors judge their values as the validator does, as the 2D ones do.
#[test]
fn invalid_3d_values_are_marked_as_the_validator_judges_them() {
    let mut h = solid_job();
    judge(
        &mut h,
        solid_cases(),
        &[
            (ROUGH, "Operation rough"),
            (SHALLOW, "Operation shallow"),
            (STEEP, "Operation steep"),
        ],
    );
}

/// A validator problem in an Advanced field goes to the Messages tab linked to its field, and
/// *Locate* opens the collapsed Advanced section that holds it, by the rule that opens it for
/// the validator's own mark, focuses the field and marks it with the message (M2b.3 with the
/// M2b.4 layout).
#[test]
fn locating_a_message_opens_the_advanced_section_of_its_field() {
    let mut h = pocket_job();
    let before = h.state().job().cloned();
    click(&mut h, "Advanced operation fields");
    type_into(&mut h, "Allowance XY (mm)", "-1");
    click(&mut h, "Apply operation");
    assert_eq!(h.state().job().cloned(), before, "nothing was sent");
    let current = h.state().messages().current().to_vec();
    let summary = current
        .iter()
        .find(|m| m.part_of.is_none())
        .unwrap_or_else(|| panic!("{current:?}"));
    assert_eq!(summary.code, pathcraft_engine::code::INVALID_JOB);
    assert!(
        summary
            .text
            .starts_with("The job's validator found 1 problem"),
        "{summary:?}"
    );
    let problem = current
        .iter()
        .find(|m| m.part_of == Some(summary.seq))
        .cloned()
        .unwrap_or_else(|| panic!("{current:?}"));
    assert_eq!(
        problem.field,
        Some(("op:pocket".into(), "/heights/allowance_xy".into()))
    );
    assert_eq!(
        problem.location,
        Some(pathcraft_engine::Location::Job {
            pointer: format!("{OP}/heights/allowance_xy"),
            at: None,
        })
    );

    // The form loads again from the job (as after an undo), and the user collapses Advanced.
    h.state_mut().ws.forms.clear();
    h.run();
    if shown(&h, "Allowance XY (mm)") {
        click(&mut h, "Advanced operation fields");
    }
    assert!(!shown(&h, "Allowance XY (mm)"));
    assert!(h.state_mut().locate_message(problem.seq));
    h.run();
    assert!(h.get_by_label("Allowance XY (mm)").is_focused());
    // Marked with the message in plain words (M2b.11).
    h.get_by_label(&format!("⚠ {}", problem.cause()));
    // The summary points nowhere itself: its problems do.
    assert!(!h.state_mut().locate_message(summary.seq));
}

/// M2b.15: every choice of every editor shows words from a label table that names each of its
/// values, so no editor shows a format value such as `stock_corner` or `one_way`. The choices
/// of the job's own ids (tools and parts) are names the user gave and are shown as they are.
#[test]
fn every_choice_of_every_editor_shows_words() {
    const IDS: [&str; 7] = [
        "Tool",
        "Laser",
        "Geometry part",
        "Surface part",
        "Stock part",
        "Origin part",
        "Verify against part",
    ];
    let mut problems = Vec::new();
    let mut count = 0;
    for (editor, fields) in every_editor() {
        walk(&fields, false, &mut |f, _| {
            let values: Vec<String> = match &f.kind {
                Kind::Choice(options) if !IDS.contains(&f.label.as_str()) => {
                    options.iter().filter(|o| !o.is_empty()).cloned().collect()
                }
                Kind::Variant { variants, .. } | Kind::Tagged { variants, .. } => {
                    variants.iter().map(|v| v.name.clone()).collect()
                }
                _ => return,
            };
            count += 1;
            let Some(table) = f.labels else {
                problems.push(format!("{editor}: {} has no words", f.label));
                return;
            };
            for v in values {
                if table.get(&v).is_none() {
                    problems.push(format!("{editor}: {} shows {v} raw", f.label));
                }
            }
        });
    }
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(count > 30, "only {count} choices");
}

/// The laser fill's overscan default as the editor shows it is the format's.
#[test]
fn the_laser_overscan_default_is_the_formats() {
    assert_eq!(super::fields::LASER_OVERSCAN, pathcraft_job::LASER_OVERSCAN);
}

#[test]
fn keep_down_is_a_default_for_new_operations_only() {
    // The UI's new drop-cutter, waterline and profile operations start with keep_down (D77);
    // the format's default stays `full`, so a job (or an `op.add`) that states no retract keeps
    // a full retract.
    for kind in ["dropcutter", "waterline", "profile"] {
        assert_eq!(
            super::new_linking(kind),
            Some(serde_json::json!({ "retract": "keep_down" })),
            "{kind}"
        );
    }
    for kind in KINDS
        .iter()
        .filter(|k| !matches!(**k, "dropcutter" | "waterline" | "profile"))
    {
        assert_eq!(super::new_linking(kind), None, "{kind}");
    }
    assert_eq!(
        pathcraft_job::Linking::default().retract,
        pathcraft_job::Retract::Full
    );
}

/// M2h.1: a wood or plastic without a kind reads as its class, and a feed preset without a
/// material (the tool's default) is named as such wherever presets are listed.
#[test]
fn materials_without_a_kind_and_default_presets_read_in_a_sentence() {
    use serde_json::json;
    assert_eq!(material_text(&json!({ "wood": {} })), "wood");
    assert_eq!(
        material_text(&json!({ "plastic": { "kind": "PMMA" } })),
        "plastic (PMMA)"
    );
    assert_eq!(material_text(&json!("aluminium")), "aluminium");
    assert_eq!(
        material_text(&serde_json::Value::Null),
        "default (any material)"
    );
}

/// M2h.2: the closest material, step by step. A tool whose presets are, in this order, a wood
/// of another kind (birch), a wood without a kind, a wood of the stock's kind (oak), a plastic
/// and the tool's default (no material).
fn closest_tool(presets: &[Value]) -> Value {
    serde_json::json!({ "id": "flat6", "presets": presets })
}

fn p(material: Value) -> Value {
    serde_json::json!({ "material": material, "rpm": 1, "cut": 1, "plunge": 1,
                        "step_down": 1, "step_over": 1 })
}

#[test]
fn a_preset_is_found_by_the_closest_material_in_order() {
    use serde_json::json;
    let birch = json!({ "wood": { "kind": "birch" } });
    let any_wood = json!({ "wood": {} });
    let oak = json!({ "wood": { "kind": "oak" } });
    let pmma = json!({ "plastic": { "kind": "PMMA" } });
    let default = json!({ "rpm": 1, "cut": 1, "plunge": 1, "step_down": 1, "step_over": 1 });
    let all = closest_tool(&[
        p(birch.clone()),
        p(any_wood.clone()),
        p(oak.clone()),
        p(pmma.clone()),
        default.clone(),
    ]);
    let found = |tool: &Value, m: &Value| {
        preset_for_material(tool, m).map(|(p, how)| (p["material"].clone(), how))
    };
    // 1. The stock's own kind first, wherever it stands.
    assert_eq!(found(&all, &oak), Some((oak.clone(), MaterialMatch::Exact)));
    // 2. Else the class without a kind, ahead of an earlier preset of another kind.
    let maple = json!({ "wood": { "kind": "maple" } });
    assert_eq!(
        found(&all, &maple),
        Some((any_wood.clone(), MaterialMatch::AnyKind))
    );
    // 3. Else the first of the class with any kind.
    let no_any = closest_tool(&[p(pmma.clone()), p(birch.clone()), p(oak.clone())]);
    assert_eq!(
        found(&no_any, &maple),
        Some((birch.clone(), MaterialMatch::OtherKind))
    );
    // A stock without a kind: a preset without one is its own; else any kind.
    assert_eq!(
        found(&all, &any_wood),
        Some((any_wood.clone(), MaterialMatch::Exact))
    );
    assert_eq!(
        found(&no_any, &any_wood),
        Some((birch, MaterialMatch::OtherKind))
    );
    // Never one of another class, and never the tool's default (M2h.3's).
    let pom = json!({ "plastic": { "kind": "POM" } });
    let woods = closest_tool(&[p(oak.clone()), default]);
    assert_eq!(found(&woods, &pom), None);
    assert_eq!(found(&woods, &json!("aluminium")), None);
    // Aluminium, PCB and another named material are found only by themselves.
    let brass = json!({ "other": "brass" });
    let others = closest_tool(&[p(json!({ "other": "bronze" })), p(json!("pcb"))]);
    assert_eq!(found(&others, &brass), None);
    assert_eq!(
        found(&others, &json!("pcb")),
        Some((json!("pcb"), MaterialMatch::Exact))
    );
}

/// The new operation's defaults by the closest material: the source names the preset taken,
/// and only a preset of another kind adds the info; another class leaves the fields empty.
#[test]
fn new_operation_defaults_take_the_closest_preset_and_say_which() {
    use serde_json::json;
    let job = |stock: Value, presets: Vec<Value>| {
        json!({
            "tools": [{ "id": "flat6", "tool": { "cutter": { "kind": "flat", "d": 6 } },
                        "presets": presets }],
            "setups": [{ "stock": { "material": stock } }]
        })
    };
    let oak = json!({ "wood": { "kind": "oak" } });
    let birch = json!({ "wood": { "kind": "birch" } });
    // Exact.
    let d = preset_defaults(
        &job(oak.clone(), vec![p(birch.clone()), p(oak.clone())]),
        0,
        "pocket",
        "flat6",
    );
    assert_eq!(d.source, "from flat6's preset for wood (oak)");
    assert_eq!((d.missing.clone(), d.info.clone()), (None, None));
    // The class without a kind: named as the source, no info.
    let d = preset_defaults(
        &job(
            oak.clone(),
            vec![p(birch.clone()), p(json!({ "wood": {} }))],
        ),
        0,
        "pocket",
        "flat6",
    );
    assert_eq!(d.source, "from flat6's preset for wood");
    assert_eq!(d.info, None);
    assert_eq!(d.values.get("/feeds/rpm").map(String::as_str), Some("1"));
    // Another kind: taken, with the info naming it.
    let d = preset_defaults(
        &job(oak.clone(), vec![p(birch.clone())]),
        0,
        "pocket",
        "flat6",
    );
    assert_eq!(d.source, "from flat6's preset for wood (birch)");
    let info = d.info.expect("info");
    assert!(
        info.starts_with("Tool flat6 has no feed preset for wood (oak) nor for wood of any kind: its preset for wood (birch) is taken"),
        "{info}"
    );
    // A stock without a kind and only a kind among the presets.
    let d = preset_defaults(
        &job(json!({ "wood": {} }), vec![p(birch)]),
        0,
        "pocket",
        "flat6",
    );
    assert!(
        d.info
            .unwrap()
            .starts_with("Tool flat6 has no feed preset for wood of any kind:")
    );
    // Another class: nothing taken, the fields stay empty with the note of today.
    let d = preset_defaults(
        &job(json!({ "plastic": { "kind": "PMMA" } }), vec![p(oak)]),
        0,
        "pocket",
        "flat6",
    );
    assert!(d.values.is_empty() && d.info.is_none());
    assert!(
        d.missing
            .unwrap()
            .contains("has no feed preset for plastic (PMMA)")
    );
}

/// The stock's and the preset's *Wood kind* and *Plastic kind* are optional (M2h.2): left
/// empty, the material is written without a kind.
#[test]
fn a_material_kind_left_empty_is_written_without_one() {
    use crate::form::Form;
    let fields = [fields::stock_material_field()];
    for class in ["wood", "plastic"] {
        let mut form = Form::load(
            &fields,
            &serde_json::json!({ "material": { class: { "kind": "oak" } } }),
        );
        form.values
            .insert(format!("/material/{class}/kind"), String::new());
        let built = form.build(&fields).expect("builds");
        assert_eq!(
            built["material"],
            serde_json::json!({ class: {} }),
            "{class}"
        );
        // A kind typed is written as before.
        form.values
            .insert(format!("/material/{class}/kind"), "MDF".to_owned());
        let built = form.build(&fields).expect("builds");
        assert_eq!(
            built["material"],
            serde_json::json!({ class: { "kind": "MDF" } })
        );
    }
}

/// The lead's N1 on M2h.2: materials compare as read, not as JSON text: a hand-written `null`
/// kind is the same as an absent one, on the stock's side and on the preset's.
#[test]
fn a_null_kind_is_the_same_material_as_none() {
    use serde_json::json;
    let null_kind = json!({ "plastic": { "kind": null } });
    let none = json!({ "plastic": {} });
    assert!(same_material(&null_kind, &none) && same_material(&none, &null_kind));
    assert!(!same_material(
        &none,
        &json!({ "plastic": { "kind": "PMMA" } })
    ));
    assert!(!same_material(&none, &json!({ "wood": {} })));
    assert!(same_material(&json!("aluminium"), &json!("aluminium")));
    // An empty kind from an older file is no kind either.
    assert!(same_material(&json!({ "plastic": { "kind": "" } }), &none));
    assert!(same_material(
        &json!({ "wood": { "kind": " " } }),
        &json!({ "wood": {} })
    ));
    // Exact, not a class match, whichever side has the null.
    let t = closest_tool(&[
        p(json!({ "plastic": { "kind": "PMMA" } })),
        p(null_kind.clone()),
    ]);
    assert_eq!(
        preset_for_material(&t, &none).map(|(_, h)| h),
        Some(MaterialMatch::Exact)
    );
    let t = closest_tool(&[p(json!({ "plastic": { "kind": "PMMA" } })), p(none.clone())]);
    assert_eq!(
        preset_for_material(&t, &null_kind).map(|(_, h)| h),
        Some(MaterialMatch::Exact)
    );
    // Save to library replaces the null-kind preset rather than adding one beside it.
    let lib = [serde_json::json!({ "id": "flat6", "presets": [p(null_kind)] })];
    let mut saved = p(none);
    saved["rpm"] = json!(2);
    let out = crate::tool_library::with_library_preset(&lib, "flat6", &saved).expect("changed");
    assert_eq!(out[0]["presets"].as_array().map(Vec::len), Some(1));
}

/// M2h.3: with no preset for the stock's material nor a close one, a new operation's feeds and
/// steps come from the tool's default preset (one without a material), its source named as
/// "from flat6's default"; any material match comes first; a tool with neither keeps the
/// fields empty with the note of before.
#[test]
fn new_operation_feeds_fall_back_to_the_tools_default() {
    use serde_json::json;
    let job = |stock: Value, presets: Vec<Value>| {
        json!({
            "tools": [{ "id": "flat6", "tool": { "cutter": { "kind": "flat", "d": 6 } },
                        "presets": presets }],
            "setups": [{ "stock": { "material": stock } }]
        })
    };
    let default = json!({ "rpm": 9000, "cut": 900, "plunge": 300, "step_down": 1.2,
                          "step_over": 3 });
    let oak = json!({ "wood": { "kind": "oak" } });
    // Only the default: taken for aluminium, with its steps.
    let d = preset_defaults(
        &job(json!("aluminium"), vec![p(oak.clone()), default.clone()]),
        0,
        "pocket",
        "flat6",
    );
    assert_eq!(d.source, "from flat6's default");
    assert_eq!((d.missing.clone(), d.info.clone()), (None, None));
    let v = |k: &str| d.values.get(k).cloned();
    assert_eq!(v("/feeds/rpm").as_deref(), Some("9000"));
    assert_eq!(v("/heights/step_down").as_deref(), Some("1.2"));
    assert_eq!(v("/kind/pocket/stepover").as_deref(), Some("0.5"));
    // A material match, even one of another kind, comes before the default.
    let birch = json!({ "wood": { "kind": "birch" } });
    let d = preset_defaults(
        &job(oak.clone(), vec![default.clone(), p(birch)]),
        0,
        "pocket",
        "flat6",
    );
    assert_eq!(d.source, "from flat6's preset for wood (birch)");
    let d = preset_defaults(
        &job(oak.clone(), vec![default, p(oak.clone())]),
        0,
        "pocket",
        "flat6",
    );
    assert_eq!(d.source, "from flat6's preset for wood (oak)");
    // Neither: empty, with the note of before.
    let d = preset_defaults(&job(json!("aluminium"), vec![p(oak)]), 0, "pocket", "flat6");
    assert!(d.values.is_empty());
    assert_eq!(
        d.missing.as_deref(),
        Some(
            "Tool flat6 has no feed preset for aluminium: type the feeds, or add a preset to \
             the tool (tool library, Advanced) to have them filled in"
        )
    );
}

/// M2h.3: a preset's material may be the tool's default: the choice shows it as "default (any
/// material)" and writes the preset without a material; a material chosen is written as before.
#[test]
fn a_preset_without_a_material_is_edited_as_the_default() {
    use crate::form::Form;
    use serde_json::json;
    let fields = [fields::preset_material_field()];
    // A default read and written back stays without a material.
    let mut form = Form::load(&fields, &json!({ "rpm": 1 }));
    assert_eq!(
        form.values
            .get("/material#")
            .map(String::as_str)
            .unwrap_or(""),
        ""
    );
    let built = form.build(&fields).expect("builds");
    assert_eq!(built, json!({ "rpm": 1 }));
    // A material chosen; then the default again (Remove a default: choose a material; add
    // one: choose the default).
    form.values
        .insert("/material#".to_owned(), "aluminium".to_owned());
    assert_eq!(
        form.build(&fields).expect("builds")["material"],
        json!("aluminium")
    );
    form.values.insert("/material#".to_owned(), String::new());
    assert!(
        form.build(&fields)
            .expect("builds")
            .get("material")
            .is_none()
    );
    assert_eq!(
        fields[0].placeholder.as_deref(),
        Some(fields::DEFAULT_PRESET)
    );
}

/// M2m.15: a setup added beside another starts from the current setup: its stock, material,
/// work offset and origin, workholding and clearance are filled in, and its name is all a user has to give.
#[test]
fn a_new_setup_starts_from_the_current_one() {
    let mut h = pocket_job();
    // A clearance of its own on the current setup, to be copied with the rest.
    let clearance = json!({ "plane": { "clearance_z": 25.0, "safe_z": 30.0 } });
    let p =
        json!({ "patch": [{ "op": "add", "path": "/setups/0/clearance", "value": clearance }] });
    assert!(
        h.state_mut().edit("job.edit", p).is_some(),
        "{:?}",
        h.state().problem_lines()
    );
    h.run();
    click(&mut h, "Job");
    let sent = edits_sent(&h);
    click(&mut h, "Add setup");
    type_into(&mut h, "Setup name", "second");
    click(&mut h, "Add the setup");
    assert_eq!(edits_sent(&h), sent + 1, "{:?}", h.state().problem_lines());
    let job = h.state().job().unwrap();
    let (top, second) = (&job["setups"][0], &job["setups"][1]);
    assert_eq!(second["id"], "second");
    for key in ["stock", "wcs", "workholding", "clearance"] {
        assert_eq!(second[key], top[key], "{key}");
    }
    assert_eq!(second["clearance"], clearance);
    assert_eq!(second["operations"], json!([]));
}

/// M2m.15: the Geometry part choice says what the empty choice means. With one part it is
/// "default (the only part)"; with several, "none: choose a part", required wherever the
/// validator needs a part (every kind but facing, and not for engraved text or a clearing
/// pocket, which read none).
#[test]
fn the_part_choice_says_what_empty_means() {
    let part = |kind: &str, parts: &[&str], reads_no_part: bool| {
        let ctx = OpContext {
            parts: parts.iter().map(|p| (*p).to_owned()).collect(),
            reads_no_part,
            ..OpContext::default()
        };
        let mut out = None;
        walk(&op_fields(kind, &ctx), false, &mut |f, _| {
            if f.ptr == "/geometry/part" {
                out = Some((required(f), f.placeholder.clone().unwrap_or_default()));
            }
        });
        out
    };
    let only = Some((false, "default (the only part)".to_owned()));
    let choose = |required| Some((required, "none: choose a part".to_owned()));
    assert_eq!(part("profile", &["plate"], false), only);
    assert_eq!(part("profile", &["plate", "ruler"], false), choose(true));
    assert_eq!(part("dropcutter", &["plate", "ruler"], false), choose(true));
    assert_eq!(part("engrave", &["plate", "ruler"], true), choose(false));
    assert_eq!(part("pocket", &["plate", "ruler"], true), choose(false));
    let facing = part("facing", &["plate", "ruler"], false);
    assert!(facing.is_none() || facing == choose(false), "{facing:?}");
}

/// M2m.2: a profile's or a pocket's bottom on a 3D part is optional, the part's bottom by
/// default as the job format has it; on a drawing it is required.
#[test]
fn the_bottom_on_a_3d_part_defaults_to_the_parts() {
    for kind in ["profile", "pocket"] {
        for solid in [false, true] {
            let ctx = OpContext {
                solid,
                ..OpContext::default()
            };
            let mut bottom = None;
            walk(&op_fields(kind, &ctx), false, &mut |f, _| {
                if f.ptr == "/heights/bottom" {
                    bottom = Some((required(f), f.placeholder.clone()));
                }
            });
            let want = if solid {
                (false, Some("part bottom".to_owned()))
            } else {
                (true, None)
            };
            assert_eq!(bottom, Some(want), "{kind} solid {solid}");
        }
    }
    // The editors know the part: the block job's only part is an STL, the pocket job's a DXF;
    // a part named by the operation is that one.
    let new = json!({});
    assert!(solid_job().state().op_part_is_solid("new-op", &new));
    assert!(!pocket_job().state().op_part_is_solid("new-op", &new));
    let named = json!({ "geometry": { "part": "block" } });
    assert!(solid_job().state().op_part_is_solid("new-op", &named));
    let other = json!({ "geometry": { "part": "elsewhere" } });
    assert!(!solid_job().state().op_part_is_solid("new-op", &other));
}

/// D165: no operation editor offers a shared field its kind ignores
/// (`pathcraft_job::OpKind::ignored_fields`), so the app never writes one the validator
/// refuses; with or without a tool and a stock top known.
#[test]
fn no_editor_offers_a_field_its_kind_ignores() {
    let with = OpContext {
        tools: vec!["flat6".into()],
        tool_d: Some(6.0),
        stock_top: Some(0.0),
        ..OpContext::default()
    };
    for kind in KINDS {
        let body = match kind {
            "dropcutter" => json!({ "stepover": 1 }),
            "chamfer" => json!({ "width": 1 }),
            "thread" => json!({ "major_d": 6, "pitch": 1 }),
            "laser_line" | "laser_fill" => continue,
            _ => json!({}),
        };
        let k: pathcraft_job::OpKind = serde_json::from_value(json!({ kind: body })).unwrap();
        for ctx in [&with, &OpContext::default()] {
            let mut offered = Vec::new();
            walk(&op_fields(kind, ctx), false, &mut |f, _| {
                offered.push(f.ptr.clone())
            });
            for field in k.ignored_fields() {
                assert!(
                    !offered.iter().any(|p| p == field.pointer()),
                    "the {kind} editor offers {}, which its kind ignores",
                    field.name()
                );
            }
        }
    }
}
