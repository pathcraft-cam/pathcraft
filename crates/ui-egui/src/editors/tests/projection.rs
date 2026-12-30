//! M2m.4, projection in the app: a laser line's and an engraving's *Project onto* (a 3D part
//! of the job) with the laser line's focus tolerance and the engraving's depth below the
//! surface; a projected laser line has no focus height, and a focus height it had before goes
//! with the projection. A projected laser job is built in the app alone and verified.

use super::*;
use crate::job_tree::ProgramState;

const DOME_STL: &[u8] = include_bytes!("../../../../../corpus/37-laser-dome/dome.stl");
const DOME_DXF: &[u8] = include_bytes!("../../../../../corpus/37-laser-dome/part.dxf");
const DOME_PATH: &str = crate::abs!("/w/dome.stl");
const DRAWING_PATH: &str = crate::abs!("/w/drawing.dxf");
const LASER_MACHINE: &str =
    include_str!("../../../../../machines/generic-grbl-dc-laser-400x400.json");

/// The shell with the dome and its drawing (corpus 37) among its files, and the repository's
/// machine library with the GRBL router that has a laser module.
fn dome_shell() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(DOME_PATH.to_owned(), DOME_STL.to_vec());
    host.files
        .insert(DRAWING_PATH.to_owned(), DOME_DXF.to_vec());
    let mut machines = library();
    let m = pathcraft_job::Machine::from_json(LASER_MACHINE).unwrap();
    machines.insert(m.id.clone(), m);
    let dispatch = crate::harness::EngineDispatch::over(Box::new(host), machines);
    harness_sized(Shell::new(Box::new(dispatch)), TALL)
}

fn op(h: &Harness<'_, Shell>, i: usize) -> Value {
    h.state().job().unwrap()["setups"][0]["operations"][i].clone()
}

/// Corpus 37's laser job, built in the app alone: a new job on the laser machine, the dome and
/// its drawing imported, the stock around them, the laser added under Tools (M2m.3), and a laser
/// line over the drawing projected onto the dome with its focus tolerance, without a focus
/// height. Calculated, the oracle passes it with no warning.
#[test]
fn a_projected_laser_job_is_built_in_the_app_and_verified() {
    let mut h = dome_shell();
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click(crate::job_tree::MACHINE);
    s.choose("Machine", "generic-grbl-dc-laser-400x400");
    s.click("Geometry");
    s.pick_file("Import part…", DOME_PATH);
    s.pick_file("Import part…", DRAWING_PATH);
    // The drawing on the block's top, as the corpus job has it.
    s.click("Part drawing");
    s.type_into("Position (mm) z", "10");
    s.click("Apply part");
    s.click("Job");
    s.click("Add setup");
    fill_setup_around(&mut s);
    s.click(crate::editors::ADD_PROPERTIES);
    assert_eq!(
        s.shell().selected_setup(),
        Some("top"),
        "{:?}",
        s.shell().problem_lines()
    );

    s.click("Add tool");
    s.click(crate::editors::lasers::ADD_LASER);
    for (label, text) in [
        ("Laser name", "diode"),
        ("Laser description", "5 W diode"),
        ("Spot diameter (mm)", "0.2"),
        ("Focus distance (mm)", "20"),
    ] {
        s.type_into(label, text);
    }
    s.click(crate::editors::lasers::ADD_THE_LASER);
    assert_eq!(s.shell().selection(), &Selection::Laser("diode".into()));

    s.click("Toolpaths");
    s.click("Add laser line");
    for (label, text) in [
        ("Operation name", "burn"),
        ("Power (× full)", "0.4"),
        ("Burn feed (mm/min)", "1500"),
        ("Focus feed (mm/min)", "300"),
    ] {
        s.type_into(label, text);
    }
    s.choose("Geometry part", "drawing");
    // Projected onto the dome: its part and focus tolerance, and no focus height.
    assert!(s.h.query_by_label("Surface part").is_none());
    s.click("Project onto");
    s.choose("Surface part", "dome");
    s.type_into("Focus tolerance (mm)", "0.3");
    assert!(s.h.query_by_label("Focus height (mm)").is_none());
    assert!(s.h.query_by_label("Advanced operation fields").is_none());
    s.click("Add the operation");
    assert_eq!(
        s.shell().selection(),
        &Selection::Op("burn".into()),
        "{:?}",
        s.shell().problem_lines()
    );
    let burn = op(s.h, 0);
    assert_eq!(burn["tool"], "diode");
    assert_eq!(
        burn["kind"],
        json!({ "laser_line": { "power": 0.4, "passes": 1,
                                "onto": { "part": "dome", "focus_tolerance": 0.3 } } })
    );
    assert!(burn["heights"]["top"].is_null(), "{burn}");

    s.click("Calculate all");
    assert_eq!(
        s.shell().program_state("top"),
        ProgramState::Judged(crate::findings::Verdict::Passed),
        "{:?}",
        s.shell().problem_lines()
    );
}

/// The stock around the parts (the dome's box, 60 × 40 × 10 mm), wood, origin at its top
/// front left corner.
fn fill_setup_around(s: &mut Script<'_, '_>) {
    if s.h.query_by_label("Setup name").is_some() {
        s.type_into("Setup name", "top");
    }
    s.type_into("Fit margin (mm)", "0");
    s.click("Fit to part");
    s.choose("Material", "Aluminium");
    s.click("Origin: top front left corner");
}

/// A laser line with a focus height, projected in its editor: the focus height is hidden while
/// *Project onto* is on, a note under the switch says the edit removes it, and the edit leaves
/// it out; switched off again, it is back.
#[test]
fn projecting_a_laser_line_drops_its_focus_height() {
    let mut h = dome_shell();
    let mut job: Value =
        serde_json::from_str(include_str!("../../../../../corpus/37-laser-dome/job.json")).unwrap();
    job["machine"] = json!({ "inline": serde_json::from_str::<Value>(LASER_MACHINE).unwrap() });
    job["parts"][0]["source"]["path"] = json!(DRAWING_PATH);
    job["parts"][1]["source"]["path"] = json!(DOME_PATH);
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.truncate(1);
    let wave = &mut ops[0];
    wave["kind"]["laser_line"]
        .as_object_mut()
        .unwrap()
        .remove("onto");
    wave["heights"] = json!({ "top": 0 });
    let opened = h.state_mut().edit("job.open", json!({ "job": job }));
    assert!(opened.is_some(), "{:?}", h.state().problem_lines());
    h.run();
    click(&mut h, "Operation wave");
    if !shown(&h, "Focus height (mm)") {
        click(&mut h, "Advanced operation fields");
    }
    assert!(shown(&h, "Focus height (mm)"));
    click(&mut h, "Project onto");
    assert!(!shown(&h, "Focus height (mm)"));
    // Said, not dropped silently: the note under the switch names the focus height.
    h.get_by_label_contains(crate::editors::fields::FOCUS_HEIGHT_REPLACED);
    choose(&mut h, "Surface part", "dome");
    type_into(&mut h, "Focus tolerance (mm)", "0.3");
    click(&mut h, "Apply operation");
    let wave = op(&h, 0);
    assert_eq!(
        wave["kind"]["laser_line"]["onto"],
        json!({ "part": "dome", "focus_tolerance": 0.3 }),
        "{:?}",
        h.state().problem_lines()
    );
    assert!(wave["heights"]["top"].is_null(), "{wave}");
    // A job file's projection is shown as it is, the focus height hidden.
    h.state_mut().ws.forms.clear();
    h.run();
    assert!(!shown(&h, "Focus height (mm)"));
    assert!(shown(&h, "Focus tolerance (mm)"));
    // Off again: the focus height is back.
    click(&mut h, "Project onto");
    if !shown(&h, "Focus height (mm)") {
        click(&mut h, "Advanced operation fields");
    }
    assert!(shown(&h, "Focus height (mm)"));
}

/// An engraving projected in its editor: *Project onto* with the depth below the surface, and
/// its bottom optional (the stock bottom) while it is on.
#[test]
fn an_engraving_is_projected_with_its_depth() {
    let mut h = dome_shell();
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click("Geometry");
    s.pick_file("Import part…", DOME_PATH);
    s.pick_file("Import part…", DRAWING_PATH);
    s.click("Job");
    s.click("Add setup");
    fill_setup_around(&mut s);
    s.click(crate::editors::ADD_PROPERTIES);
    s.click("Add tool");
    for (label, text) in [
        ("Tool name", "flat1"),
        ("Cutter diameter (mm)", "1"),
        ("Flute length (mm)", "3"),
        ("Shank diameter (mm)", "3"),
        ("Stickout (mm)", "15"),
        ("Gauge length (mm)", "50"),
        ("Flutes", "2"),
    ] {
        s.type_into(label, text);
    }
    s.click("Centre cutting");
    s.click("Add the tool");
    s.click("Toolpaths");
    s.click("Add engraving");
    for (label, text) in [
        ("Operation name", "mark"),
        ("Spindle (rpm)", "18000"),
        ("Cut feed (mm/min)", "500"),
        ("Plunge feed (mm/min)", "200"),
    ] {
        s.type_into(label, text);
    }
    s.choose("Geometry part", "drawing");
    s.click("Project onto");
    s.choose("Surface part", "dome");
    s.type_into("Depth below surface (mm)", "0.2");
    s.click("Add the operation");
    let mark = op(s.h, 0);
    assert_eq!(
        mark["kind"],
        json!({ "engrave": { "onto": { "part": "dome", "depth": 0.2 } } }),
        "{:?}",
        s.shell().problem_lines()
    );
    assert!(mark["heights"]["bottom"].is_null(), "{mark}");
}
