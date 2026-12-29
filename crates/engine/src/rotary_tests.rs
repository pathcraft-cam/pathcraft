//! `job.run` and `gcode.verify` on rotary setups (M6.14, architecture §12.1): the program of an
//! indexed job is posted with its rotary words and judged by the oracle with the machine's
//! chain, its own forward kinematics, the clearance cylinder and the fixtures of both frames, on
//! the tri-dexel stock, with the coverage per face of the verified part; the cycle time counts
//! the index rotations as rotary rapids. The round trip IR pose → post → reader → `oracle::fk`
//! holds on every move. The machine is the library's 4-axis LinuxCNC mill.

use super::*;
use crate::load;
use crate::pipeline;
use crate::tests::MemHost;
use crate::tests::box_stl;
use pathcraft_gcode::EventKind;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec3;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use serde_json::json;

const MACHINE: &str = include_str!("../../../machines/generic-linuxcnc-4axis-400x300.json");

/// A context with the 4-axis LinuxCNC mill of the library.
pub(crate) fn ctx(files: &[(&str, Vec<u8>)]) -> (Ctx, MemHost) {
    let host = MemHost::default();
    for (p, b) in files {
        host.0.borrow_mut().insert((*p).to_owned(), b.clone());
    }
    let m = Machine::from_json(MACHINE).unwrap();
    (
        Ctx::new(Box::new(host.clone()), BTreeMap::from([(m.id.clone(), m)])),
        host,
    )
}

/// A 30 × 30 bar 20 mm long on the A axis (the WCS origin on the axis at its left end), faced
/// to a 24 × 24 square bar from four sides: A = 0, 90, 180 and 270. `edit` changes the job.
pub(crate) fn square_bar(edit: impl Fn(&mut Value)) -> Vec<(&'static str, Vec<u8>)> {
    let stl = box_stl(Vec3::new(0.0, -12.0, -12.0), Vec3::new(20.0, 12.0, 12.0));
    let feeds = json!({ "rpm": 18000, "cut": 1000, "plunge": 300 });
    let face = |id: &str, a: f64| {
        json!({ "id": id, "tool": "t", "kind": { "facing": {} }, "feeds": feeds,
                "tool_axis": { "indexed": { "joints": { "A": a } } },
                "heights": { "bottom": 12 } })
    };
    let mut job = json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "square bar" },
        "machine": { "ref": { "id": "generic-linuxcnc-4axis-400x300" } },
        "tools": [{ "id": "t", "tool": {
            "number": 1, "name": "flat", "cutter": { "kind": "flat", "d": 6 }, "flute_length": 20,
            "shank_d": 6, "stickout": 30, "gauge_length": 60, "flutes": 2, "center_cutting": true } }],
        "parts": [{ "id": "p", "source": { "path": "bar.stl", "sha256": sha256::hex(&stl), "format": "stl" } }],
        "setups": [{
            "id": "bar",
            "stock": { "shape": { "box": { "min": [0, -15, -15], "max": [20, 15, 15] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "explicit": [0, 0, 0] } },
            "workholding": { "rotary": { "joint": "A" } },
            "clearance": { "cylinder": {} },
            "verify_part": "p",
            "operations": [face("a0", 0.0), face("a90", 90.0), face("a180", 180.0), face("a270", 270.0)]
        }]
    });
    edit(&mut job);
    vec![
        ("w/bar.stl", stl),
        ("w/job.json", serde_json::to_vec_pretty(&job).unwrap()),
    ]
}

fn run(files: &[(&'static str, Vec<u8>)]) -> (Result<Value, CommandError>, MemHost) {
    let (mut c, host) = ctx(files);
    let r = Registry::new().invoke(
        &mut c,
        "job.run",
        json!({ "path": "w/job.json", "output": "w/bar.ngc" }),
    );
    (r, host)
}

#[test]
fn a_square_bar_faced_from_four_sides_is_posted_and_verified() {
    let (out, host) = run(&square_bar(|_| {}));
    let out = out.unwrap();
    let v = &out["value"];
    let report = &v["report"];
    assert_eq!(report["pass"], true, "{report:#}");
    // Judged on the tri-dexel stock, by the oracle's kinematics, with the coverage of every
    // planar face of the part: the four long sides are faced.
    assert_eq!(report["metrics"]["tri_dexel"], true);
    assert!(report["metrics"]["fk_subdivision_mm"].as_f64().is_some());
    let faces = report["metrics"]["coverage_by_face"].as_array().unwrap();
    assert_eq!(faces.len(), 6, "{faces:#?}");
    let full = faces
        .iter()
        .filter(|f| f["coverage_pct"].as_f64() == Some(100.0))
        .count();
    assert!(full >= 4, "{faces:#?}");
    assert!(report.get("engagement").is_none());
    let codes: Vec<&str> = out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    // No operation here declares an engagement target, so nothing is said about it.
    assert!(!codes.contains(&code::ENGAGEMENT_NOT_MEASURED), "{codes:?}");

    // The program turns A alone on G0 lines, once per index position, to exact angles.
    let text = String::from_utf8(host.0.borrow()["w/bar.ngc"].clone()).unwrap();
    let turns: Vec<&str> = text.lines().filter(|l| l.contains('A')).collect();
    assert_eq!(
        turns,
        [
            "(Origin on the A axis: zero Y and Z on its centreline)",
            "(Controller config: [AXIS_A] WRAPPED_ROTARY = 0)",
            "G0 A0",
            "G0 A90",
            "G0 A180",
            "G0 A270"
        ]
    );

    // The cycle time counts the three index rotations of 90° as rapids of A (120 deg/s,
    // 1440 deg/s²) and the first G0 A0 as none.
    let t = &v["cycle_time"];
    let rapid = t["rapid_s"].as_f64().unwrap();
    let turn = 90.0 / 120.0 + 120.0 / 1440.0;
    assert!(rapid > 3.0 * turn, "{t:#}");
    let ops: Vec<&str> = t["ops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["op"].as_str().unwrap())
        .collect();
    assert_eq!(ops, ["a0", "a90", "a180", "a270"]);
}

/// Loads the job of `files` from `w/job.json`.
fn loaded(c: &Ctx) -> load::Loaded {
    load::load_job(
        c,
        &load::JobSource {
            path: Some("w/job.json".to_owned()),
            job: None,
            session: false,
        },
    )
    .unwrap()
}

/// The round trip of architecture §12.1: every pose of the IR is posted (the post's `ik`), read
/// back by the oracle's reader and turned into a pose by the oracle's own forward kinematics.
/// `kin::fk` of the joint values as written and `oracle::fk` of those the reader returns agree
/// within 1e-6 mm, and the IR's pose differs from them by the rounding of the written words
/// only (0.001 mm per linear word; index angles are exact). Each move is read back as what it
/// is: a rapid as `G0`, a feed as `G1`, `G2` or `G3` at its feed as the post rounds it, a
/// reorientation as `G0`. Every IR move and reorientation is matched, or wrote no line (a move
/// that rounds to no change). Returns the number matched.
pub(crate) fn round_trip(files: &[(&'static str, Vec<u8>)]) -> usize {
    let (c, _) = ctx(files);
    let loaded = loaded(&c);
    let g = pipeline::generate(&c, &loaded, None).unwrap();
    let machine = pipeline::machine(&c, &loaded).unwrap();
    let (posted, dialect) = pipeline::post_mapped(&loaded, machine, &g).unwrap();
    let feed_dec = dialect.decimals.feed_mm;
    let (input, _) = pipeline::verify_input(
        &loaded,
        machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap();
    let chain = &input.kinematics;
    let reader = crate::sim::reader_machine(&input);
    // The pose each line's move ends at, whether it is a rapid, and its feed, by file and line.
    let mut at: BTreeMap<(usize, usize), (Pose, bool, f64)> = BTreeMap::new();
    for (fi, f) in posted.files.iter().enumerate() {
        let program = pathcraft_gcode::read(
            f.text.as_bytes(),
            &input.dialect,
            &reader,
            &pathcraft_gcode::Limits::default(),
        )
        .unwrap();
        for ev in &program.events {
            let (to, rapid, feed) = match &ev.kind {
                EventKind::Rapid { to, .. } => (to, true, 0.0),
                EventKind::Linear { to, f, .. } | EventKind::Arc { to, f, .. } => (to, false, *f),
                _ => continue,
            };
            // `kin` takes rotary values in radians, the G-code words are degrees.
            let values = pathcraft_oracle::fk::values(chain, to)
                .unwrap()
                .into_iter()
                .zip(chain.joints())
                .map(|(v, j)| match j.kind {
                    pathcraft_kin::JointKind::Rotary { .. } => v.to_radians(),
                    pathcraft_kin::JointKind::Linear { .. } => v,
                })
                .collect();
            let oracle = pathcraft_oracle::fk::pose_of(chain, to).unwrap();
            let kin = pathcraft_kin::fk(chain, &pathcraft_kin::Joints(values)).unwrap();
            assert!(
                (oracle.p - kin.p).length() <= 1e-6,
                "line {}: oracle {oracle:?}, kin {kin:?}",
                ev.line
            );
            assert!((oracle.axis.get() - kin.axis.get()).length() <= 1e-9);
            at.insert((fi, ev.line), (kin, rapid, feed));
        }
    }
    // Each IR move and reorientation against the pose of the last line it wrote.
    let rounding = 0.0005 * 3.0_f64.sqrt() + 1e-9;
    let mut checked = 0;
    let mut unwritten = 0;
    for l in &posted.lines {
        let Some(item) = g
            .program
            .blocks
            .get(l.block)
            .and_then(|b| b.items.get(l.item))
        else {
            continue;
        };
        let (want, feed) = match item {
            Item::Move(m) => (
                m.to,
                match m.kind {
                    MoveKind::Rapid => None,
                    MoveKind::Feed { f, .. } | MoveKind::Beam { f, .. } => Some(f),
                },
            ),
            Item::Reorient { axis, to, .. } => (Pose::new(*to, *axis), None),
            _ => continue,
        };
        // A move that rounds to no change writes no line.
        if l.count == 0 {
            unwritten += 1;
            continue;
        }
        let &(got, rapid, f) = (l.first..l.first + l.count)
            .rev()
            .find_map(|line| at.get(&(l.file, line)))
            .unwrap_or_else(|| {
                panic!(
                    "block {} item {}: lines {}..{} of file {} read back no move",
                    l.block,
                    l.item,
                    l.first,
                    l.first + l.count,
                    l.file
                )
            });
        match feed {
            None => assert!(
                rapid,
                "block {} item {}: read back as a feed",
                l.block, l.item
            ),
            Some(fi) => {
                assert!(
                    !rapid,
                    "block {} item {}: read back as a rapid",
                    l.block, l.item
                );
                let fw = pathcraft_post::rounded(fi, feed_dec).unwrap();
                assert!(
                    (f - fw).abs() <= 1e-6 * fw.max(1.0),
                    "block {} item {}: feed {f} read back, {fw} intended",
                    l.block,
                    l.item
                );
            }
        }
        assert!(
            (got.p - want.p).length() <= rounding,
            "block {} item {}: IR {want:?}, read back {got:?}",
            l.block,
            l.item
        );
        assert!(
            (got.axis.get() - want.axis.get()).length() <= 1e-9,
            "block {} item {}: IR {want:?}, read back {got:?}",
            l.block,
            l.item
        );
        checked += 1;
    }
    // Every move and reorientation of the IR is matched or wrote nothing: one the post maps to
    // no line at all goes nowhere (to where the item before it left the tool, as the move onto
    // the clearance surface after a turn does), within the rounding.
    let mapped: std::collections::BTreeSet<(usize, usize)> =
        posted.lines.iter().map(|l| (l.block, l.item)).collect();
    let mut last: Option<Pose> = None;
    let mut items = 0;
    for (b, block) in g.program.blocks.iter().enumerate() {
        for (i, item) in block.items.iter().enumerate() {
            let pose = match item {
                Item::Move(m) => m.to,
                Item::Reorient { axis, to, .. } => Pose::new(*to, *axis),
                _ => continue,
            };
            items += 1;
            if !mapped.contains(&(b, i)) {
                let at = last.unwrap_or_else(|| panic!("{b}/{i}: unmapped first move {item:?}"));
                assert!(
                    (at.p - pose.p).length() <= rounding
                        && (at.axis.get() - pose.axis.get()).length() <= 1e-9,
                    "{b}/{i}: {item:?} wrote no line but moves from {at:?}"
                );
                unwritten += 1;
            }
            last = Some(pose);
        }
    }
    assert_eq!(checked + unwritten, items, "{unwritten} unwritten");
    checked
}

#[test]
fn every_pose_survives_the_round_trip_through_post_reader_and_oracle_fk() {
    // The square bar: four index positions.
    let n = round_trip(&square_bar(|_| {}));
    assert!(n > 100, "{n} moves checked");
    // Angles that turn the tool axis off the coordinate axes, past a full turn and backwards.
    let n = round_trip(&square_bar(|job| {
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        for (op, a) in ops.iter_mut().zip([30.0, 135.0, 400.0, -60.0]) {
            op["tool_axis"]["indexed"]["joints"]["A"] = json!(a);
            op["heights"]["bottom"] = json!(17.5);
        }
    }));
    assert!(n > 50, "{n} moves checked");
}

#[test]
fn a_rotary_setup_of_drawings_alone_has_no_part_to_verify_against() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="14mm" viewBox="0 0 20 14"><rect x="2" y="2" width="16" height="10"/></svg>"#.to_vec();
    let mut f = square_bar(|job| {
        job["parts"] = json!([{ "id": "d", "source": { "path": "d.svg",
            "sha256": sha256::hex(br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="14mm" viewBox="0 0 20 14"><rect x="2" y="2" width="16" height="10"/></svg>"#),
            "format": "svg" } }]);
        let s = &mut job["setups"][0];
        s.as_object_mut().unwrap().remove("verify_part");
        s["operations"] = json!([{ "id": "pocket", "tool": "t", "kind": { "pocket": { "stepover": 0.4 } },
            "geometry": { "part": "d" }, "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
            "tool_axis": { "indexed": { "joints": { "A": 90 } } },
            "heights": { "top": 15, "bottom": 13 } }]);
    });
    f.push(("w/d.svg", svg));
    let (r, host) = run(&f);
    let e = r.unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(
        e.message
            .contains("no part to verify against can be derived for a rotary setup;"),
        "{}",
        e.message
    );
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. }) if p == "/setups/0/verify_part"),
        "{:?}",
        e.location
    );
    assert!(!host.0.borrow().contains_key("w/bar.ngc"));
}

#[test]
fn gcode_verify_judges_a_rotary_program_and_estimates_it() {
    let (out, host) = run(&square_bar(|_| {}));
    out.unwrap();
    let text = host.0.borrow()["w/bar.ngc"].clone();
    let mut f = square_bar(|_| {});
    f.push(("w/bar.ngc", text.clone()));
    // A turn while the tool is still in the material: the rapid rule on the cylinder blocks it
    // at its line.
    let bad = String::from_utf8(text)
        .unwrap()
        .replacen("G1 X-4\nG0 Z", "G1 X-4\nG0 A45\nG0 Z", 1);
    f.push(("w/bad.ngc", bad.clone().into_bytes()));
    let (mut c, _) = ctx(&f);
    let r = Registry::new();
    let good = r
        .invoke(
            &mut c,
            "gcode.verify",
            json!({ "path": "w/job.json", "gcode": ["w/bar.ngc"] }),
        )
        .unwrap();
    assert_eq!(good["value"]["pass"], true, "{:#}", good["value"]);
    assert!(good["value"]["cycle_time"]["total_s"].as_f64().unwrap() > 0.0);
    // The files are the job's program: their lines name its operations.
    assert_eq!(
        good["value"]["cycle_time"]["ops"].as_array().unwrap().len(),
        4
    );

    let worse = r
        .invoke(
            &mut c,
            "gcode.verify",
            json!({ "path": "w/job.json", "gcode": ["w/bad.ngc"] }),
        )
        .unwrap();
    assert_eq!(worse["value"]["pass"], false);
    let line = bad.lines().position(|l| l == "G0 A45").unwrap() + 1;
    let diags = worse["diagnostics"].as_array().unwrap();
    assert!(
        diags
            .iter()
            .any(|d| d["severity"] == "error" && d["location"]["line"] == json!(line)),
        "line {line}: {diags:#?}"
    );
}

/// A program whose first operation is at an index other than 0 changes the tool first and then
/// turns the part (`ir::validate` refused a turn before the first tool change).
#[test]
fn the_first_turn_follows_the_tool_change() {
    let f = square_bar(|job| {
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        ops.remove(0);
    });
    let (c, _) = ctx(&f);
    let g = pipeline::generate(&c, &loaded(&c), None).unwrap();
    let first: Vec<&Item> = g.program.blocks[0].items.iter().take(3).collect();
    assert!(
        matches!(
            first.as_slice(),
            [Item::ToolChange { .. }, Item::Reorient { hint, .. }, Item::Spindle { .. }]
                if hint.first().is_some_and(|h| h.joint == "A" && h.deg == 90.0)
        ),
        "{first:?}"
    );
}

/// The oracle measures no engagement on a rotary setup: the spans are withheld, and each
/// operation that declares an engagement target gets the warning, naming it; one without a
/// target gets nothing. A table setup keeps its spans.
#[test]
fn an_engagement_target_on_a_rotary_setup_is_a_warning_at_its_operation() {
    let f = square_bar(|job| {
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        ops[1]["id"] = json!("rough");
        ops[1]["kind"] = json!({ "zlevel": { "adaptive": {} } });
        ops[1]["geometry"] = json!({ "part": "p" });
        ops[1]["heights"] = json!({ "step_down": 2 });
    });
    let (c, _) = ctx(&f);
    let job = loaded(&c);
    let spans = [pathcraft_oracle::OpSpan {
        name: "rough".into(),
        file: 0,
        first_line: 1,
        last_line: 2,
        target_deg: Some(90.0),
    }];
    let mut d = Vec::new();
    let got = pipeline::engagement_spans(&job, 0, &spans, &[], &mut d).unwrap();
    assert!(got.is_none());
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].severity, Severity::Warning);
    assert_eq!(d[0].code, code::ENGAGEMENT_NOT_MEASURED);
    assert!(d[0].message.contains("`rough`"), "{}", d[0].message);
    assert!(
        matches!(&d[0].location, Some(Location::File { pointer: Some(p), .. }) if p == "/setups/0/operations/1"),
        "{:?}",
        d[0].location
    );
    // Without a target: no spans, no word.
    let (c, _) = ctx(&square_bar(|_| {}));
    let mut d = Vec::new();
    assert!(
        pipeline::engagement_spans(&loaded(&c), 0, &spans, &[], &mut d)
            .unwrap()
            .is_none()
    );
    assert!(d.is_empty(), "{d:?}");
    // A table setup measures them.
    let (c, _) = ctx(&square_bar(|job| {
        let s = &mut job["setups"][0];
        s["workholding"] = json!("table");
        s["clearance"] = json!({ "plane": {} });
        for op in s["operations"].as_array_mut().unwrap() {
            op.as_object_mut().unwrap().remove("tool_axis");
        }
    }));
    let mut d = Vec::new();
    let got = pipeline::engagement_spans(&loaded(&c), 0, &spans, &[], &mut d).unwrap();
    assert_eq!(got.map(<[_]>::len), Some(1));
    assert!(d.is_empty(), "{d:?}");
}

/// A thread on a rotary setup is `unsupported_axis_mode` at the operation: the analytic thread
/// the oracle judges against runs along +Z of the workpiece frame.
#[test]
fn a_thread_on_a_rotary_setup_is_unsupported_axis_mode() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><circle cx="10" cy="10" r="2.5"/></svg>"#;
    let mut f = square_bar(|job| {
        job["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "id": "holes",
            "source": { "path": "holes.svg", "sha256": sha256::hex(svg), "format": "svg" } }));
        job["tools"]
            .as_array_mut()
            .unwrap()
            .push(crate::commands::job::thread_tool_example());
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        ops.push(json!({ "id": "thread", "tool": "thread-m6",
            "kind": { "thread": { "major_d": 6, "pitch": 1 } },
            "geometry": { "part": "holes" },
            "feeds": { "rpm": 12000, "cut": 600, "plunge": 300 },
            "heights": { "bottom": 2 } }));
    });
    f.push(("w/holes.svg", svg.to_vec()));
    let (c, _) = ctx(&f);
    let thread = pathcraft_oracle::thread::ThreadSpec {
        axis_point: [10.0, 0.0, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: pathcraft_oracle::thread::Hand::Right,
        kind: pathcraft_oracle::thread::ThreadKind::Internal,
        z_lo: 2.0,
        z_hi: 12.0,
        phase_z: 2.0,
        crest_d: pathcraft_oracle::thread::basic_crest_d(
            6.0,
            1.0,
            pathcraft_oracle::thread::ThreadKind::Internal,
        ),
        root_d: pathcraft_oracle::thread::basic_root_d(
            6.0,
            1.0,
            pathcraft_oracle::thread::ThreadKind::Internal,
        ),
    };
    let e =
        pipeline::engagement_spans(&loaded(&c), 0, &[], &[thread], &mut Vec::new()).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
    assert!(
        matches!(&e.location, Some(Location::File { pointer: Some(p), .. }) if p == "/setups/0/operations/4/kind"),
        "{:?}",
        e.location
    );
}

/// The scene's points: tip and axis per point, from `points_f32`.
fn scene_points(toolpath: &Value) -> Vec<[f32; 6]> {
    let bytes = crate::base64::decode(toolpath["points_f32"].as_str().unwrap()).unwrap();
    let (chunks, _) = bytes.as_chunks::<24>();
    chunks
        .iter()
        .map(|c| {
            let f =
                |i: usize| f32::from_le_bytes([c[4 * i], c[4 * i + 1], c[4 * i + 2], c[4 * i + 3]]);
            [f(0), f(1), f(2), f(3), f(4), f(5)]
        })
        .collect()
}

/// `view.scene` of a rotary setup: the axis (A turns about -X through the WCS origin), its
/// clearance cylinder and each operation's index position with the motion into its frame; with
/// `op` the scene in that frame, where the operation's tool axis is +Z and its poses, part and
/// stock stand as they do under the tool.
#[test]
fn the_scene_of_a_rotary_setup_turns_to_an_index_position() {
    let f = square_bar(|job| {
        // Two index positions: A = 0 and A = 90.
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        ops.truncate(2);
    });
    let (mut c, _) = ctx(&f);
    let r = Registry::new();
    let scene = |c: &mut Ctx, op: Option<&str>| {
        let mut p = json!({ "path": "w/job.json" });
        if let Some(op) = op {
            p["op"] = json!(op);
        }
        r.invoke(c, "view.scene", p).unwrap()["value"].clone()
    };
    let v = scene(&mut c, None);
    assert_eq!(v["frame"], "workpiece");
    let rot = &v["rotary"];
    assert_eq!(rot["joint"], "A");
    assert_eq!(rot["axis_point"], json!([0.0, 0.0, 0.0]));
    assert_eq!(rot["axis_dir"], json!([-1.0, 0.0, 0.0]));
    // safe_r (D64): the farthest of the block's corners (sqrt(15² + 15²) from the axis) and the
    // top corners of the motor head's body (60 mm beside and 20 mm above the axis), plus 5 mm.
    let safe_r = rot["safe_r"].as_f64().unwrap();
    assert!((safe_r - (4000.0_f64.sqrt() + 5.0)).abs() < 1e-9, "{rot:#}");
    assert_eq!(rot["clearance_r"].as_f64(), Some(safe_r));
    let ops = rot["operations"].as_array().unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!(
        (ops[0]["op"].clone(), ops[0]["deg"].clone()),
        (json!("a0"), json!(0.0))
    );
    assert_eq!(
        (ops[1]["op"].clone(), ops[1]["deg"].clone()),
        (json!("a90"), json!(90.0))
    );
    // At A = 90 the part turns by -90° about +X: (x, y, z) goes to (x, z, -y), so the tool
    // axis there, workpiece -Y, is +Z.
    let m: Vec<Vec<f64>> = serde_json::from_value(ops[1]["to_operation"].clone()).unwrap();
    let want = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
    ];
    for (row, w) in m.iter().zip(want) {
        for (a, b) in row.iter().zip(w) {
            assert!((a - b).abs() < 1e-12, "{m:?}");
        }
    }

    // With the program generated: in the workpiece frame the second operation's poses point
    // along -Y; in its own frame along +Z, and the first operation's along -Y there.
    r.invoke(&mut c, "toolpath.generate", json!({ "path": "w/job.json" }))
        .unwrap();
    let axes_of = |v: &Value, block: usize| {
        let b = &v["toolpath"]["blocks"][block];
        let (first, count) = (
            b["first"].as_u64().unwrap() as usize,
            b["count"].as_u64().unwrap() as usize,
        );
        let pts = scene_points(&v["toolpath"]);
        pts[first + 1..=first + count]
            .iter()
            .map(|q| [q[3], q[4], q[5]])
            .collect::<Vec<_>>()
    };
    let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    let w = scene(&mut c, None);
    assert!(axes_of(&w, 1).iter().all(|a| close(*a, [0.0, -1.0, 0.0])));
    let at = scene(&mut c, Some("a90"));
    assert_eq!(at["frame"], "operation");
    assert_eq!(at["operation"], "a90");
    assert!(axes_of(&at, 1).iter().all(|a| close(*a, [0.0, 0.0, 1.0])));
    assert!(axes_of(&at, 0).iter().all(|a| close(*a, [0.0, 1.0, 0.0])));
    // The stock's box turned with it: the bar's square section stays a square.
    let lo: Vec<f64> = serde_json::from_value(at["stock"]["min"].clone()).unwrap();
    assert!(
        lo.iter()
            .zip([0.0, -15.0, -15.0])
            .all(|(a, b)| (a - b).abs() < 1e-9),
        "{lo:?}"
    );
    // An operation the setup lacks is an error at `op`.
    let e = r
        .invoke(
            &mut c,
            "view.scene",
            json!({ "path": "w/job.json", "op": "nope" }),
        )
        .unwrap_err();
    assert_eq!(e.code, code::UNKNOWN_REFERENCE);
}

/// `view.scene`'s face kinds on a rotary setup (M6.16): absent in the workpiece frame, with an
/// info; at an operation's index position read against its tool axis, +Z of its frame, so a
/// side face of the bar that is a wall at A = 0 is a floor at A = 90.
#[test]
fn face_kinds_on_a_rotary_setup_are_read_in_the_operation_frame() {
    let f = square_bar(|job| {
        let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
        ops.truncate(2);
    });
    let (mut c, _) = ctx(&f);
    let r = Registry::new();
    let scene = |c: &mut Ctx, op: Option<&str>| {
        let mut p = json!({ "path": "w/job.json" });
        if let Some(op) = op {
            p["op"] = json!(op);
        }
        r.invoke(c, "view.scene", p).unwrap()
    };
    let infos = |out: &Value| {
        out["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == "face_kinds")
            .count()
    };
    let w = scene(&mut c, None);
    assert!(w["value"]["parts"][0]["planar_faces"].is_array(), "{w:#}");
    assert!(w["value"]["parts"][0]["face_kinds"].is_null());
    assert_eq!(infos(&w), 1);
    // The face of the bar's side at y = -12: its outward normal is -Y in the workpiece frame.
    let side = |v: &Value, want: [f64; 3]| {
        let kinds = v["parts"][0]["face_kinds"].as_array().unwrap();
        kinds
            .iter()
            .position(|k| {
                let n: Vec<f64> = serde_json::from_value(k["normal"].clone()).unwrap();
                n.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9)
            })
            .unwrap()
    };
    let a0 = scene(&mut c, Some("a0"));
    assert_eq!(infos(&a0), 0, "{a0:#}");
    let p0 = &a0["value"]["parts"][0];
    assert_eq!(p0["face_frame"], "operation");
    assert_eq!(p0["face_axis"], json!([0.0, 0.0, 1.0]));
    let k = side(&a0["value"], [0.0, -1.0, 0.0]);
    assert_eq!(p0["face_kinds"][k]["kind"], "wall");
    // At A = 90 the part stands turned by -90° about +X: -Y goes to +Z, and the same face (the
    // same index) is a floor 12 mm above the axis.
    let a90 = scene(&mut c, Some("a90"));
    let f90 = &a90["value"]["parts"][0]["face_kinds"][k];
    assert_eq!(f90["kind"], "floor", "{f90:#}");
    assert!(
        (f90["height"].as_f64().unwrap() - 12.0).abs() < 1e-9,
        "{f90:#}"
    );
    assert_eq!(side(&a90["value"], [0.0, 0.0, 1.0]), k);
}

/// `machine.list` gives a rotary axis's range, whether it turns the part and whether it is a
/// removable unit (M6.16): the setup editor offers the joints a setup can hold its part on.
#[test]
fn machine_list_describes_the_rotary_axis() {
    let (mut c, _) = ctx(&[]);
    let v = Registry::new()
        .invoke(&mut c, "machine.list", json!({}))
        .unwrap();
    let axes = v["value"][0]["axes"].as_array().unwrap();
    let a = axes.iter().find(|a| a["name"] == "A").unwrap();
    assert_eq!(a["kind"], "rotary");
    assert_eq!(a["continuous"], true);
    assert_eq!(a["part_side"], true);
    assert!(a["range_deg"].is_null() && a["removable"].is_null() && a["min"].is_null());
    let x = axes.iter().find(|a| a["name"] == "X").unwrap();
    assert!(x["part_side"].is_null() && x["continuous"].is_null());
}

/// The explanations of what a rotary setup reports speak of it (M6.14): indexed work is
/// machined, a turn inside the clearance cylinder and a rotary axis past its range are named,
/// and a mounted unit's body is a fixture.
#[test]
fn the_explanations_speak_of_rotary_setups() {
    let meaning = |c: &str| crate::explain::explain(c).unwrap().meaning;
    assert!(meaning(code::UNSUPPORTED_AXIS_MODE).contains("fixed index angles"));
    assert!(meaning("rapid_clearance").contains("clearance cylinder"));
    assert!(meaning("envelope").contains("rotary axis past its range"));
    assert!(meaning("fixture_contact").contains("rotary unit"));
    assert!(meaning(code::ENGAGEMENT_NOT_MEASURED).contains("rotary axis"));
    assert!(meaning("playback_by_feed").contains("feed move that turns a rotary axis"));
}

/// A chamfer on picked edges (M2j.15) on a rotary setup is `unsupported`: the oracle's part is
/// then the bevelled one, whose triangles are not the part file's, and the rotary coverage per
/// face (M6.8) reads the faces of the file's triangles. Before the merge of M2j.15 and M6.14
/// the two met in `verify_input_for`, and a count mismatch would have been misreported as a part
/// placed more than once.
#[cfg(feature = "step")]
#[test]
fn a_chamfer_on_picked_edges_on_a_rotary_setup_is_unsupported() {
    let step = pathcraft_import::step::box_file([20.0, 24.0, 24.0], false).into_bytes();
    let hash = sha256::hex(&step);
    let probe_files = square_bar(|job| {
        job["parts"][0]["source"] = json!({ "path": "bar.step", "sha256": hash, "format": "step" });
    });
    let mut probe_files = probe_files;
    probe_files.push(("w/bar.step", step.clone()));
    let (c, _) = ctx(&probe_files);
    let probe = loaded(&c);
    let part = probe.job.parts[0].clone();
    let read = crate::load::load_part_with_faces(&c, &probe, 0, &part, true).unwrap();
    let crate::PartGeom::Solid(m) = &read.geom else {
        panic!("a solid")
    };
    let top = m.bbox().max.z;
    let picked: Vec<usize> = read
        .faces
        .edges()
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.vertices
                .iter()
                .all(|&v| m.vertices()[v as usize].z == top)
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(picked.len(), 4);
    let mut f = square_bar(|job| {
        job["parts"][0]["source"] = json!({ "path": "bar.step", "sha256": hash, "format": "step" });
        job["tools"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "id": "vee", "tool": {
                "number": 3, "name": "chamfer", "cutter": { "kind": "chamfer", "d": 12,
                    "angle": 90, "tip_d": 0 },
                "flute_length": 10, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true } }));
        job["setups"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "bevel", "tool": "vee", "kind": { "chamfer": { "width": 1 } },
                "geometry": { "select": { "edges": picked }, "faces_sha256": hash },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
            }));
    });
    f.push(("w/bar.step", step));
    let (c, _) = ctx(&f);
    let loaded = loaded(&c);
    let mut diagnostics = Vec::new();
    let parts = pipeline::setup_parts(&c, &loaded, 0, &mut diagnostics).unwrap();
    let machine = pipeline::machine(&c, &loaded).unwrap();
    let context = pipeline::setup_context(&loaded, Some(machine), 0, &parts).unwrap();
    let start = Pose::new(
        Vec3::new(0.0, 0.0, context.safe_z),
        pathcraft_geom::UnitVec3::Z,
    );
    let e =
        pipeline::verify_input_for(&c, &loaded, machine, 0, &context, &parts, start).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert!(
        e.message.contains("chamfer on picked edges") && e.message.contains("rotary"),
        "{}",
        e.message
    );
}
