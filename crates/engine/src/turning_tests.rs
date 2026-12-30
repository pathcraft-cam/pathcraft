//! Tool axes that turn while they cut (M7.16, architecture §12.1): a wrapped drawing and rotary
//! finishing through `job.run`'s pipeline, planned as pose chains, linked on the machine's chain
//! into `Simultaneous` blocks, posted, and judged by the oracle with the reference's wrapped
//! part. The oracle's reconstructed pose path stays within the dialect's `linearize_tol` of the
//! IR's path and its average tip speed within 1 % of the IR's feed on every turning move
//! (M7's exit criteria 2 and 3, D156), over [`programs`], which M7.19's corpus programs join.
//!
//! The machine is the library's 4-axis LinuxCNC mill (A about −X). No dialect writes
//! inverse-time feed before the owner's hardware check (M7.2), so `job.run` stops at the post
//! for a program with a feed move that turns the joint; the tests that judge such programs post
//! with a copy of the dialect that writes `G93` ([`g93`]), as the post's own goldens do.

use super::*;
use crate::load;
use crate::pipeline;
use crate::rotary_tests::ctx;
use crate::rotary_tests::square_bar;
use crate::tests::box_stl;
use crate::tests::dxf_loop;
use pathcraft_geom::Pose;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_ir::AxisMode;
use pathcraft_ir::Item;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Program;
use pathcraft_ir::Shape;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use serde_json::json;
use std::sync::OnceLock;

type Files = Vec<(&'static str, Vec<u8>)>;

/// The square bar's setup on cylinder stock of radius 15 on the A axis, its operations replaced
/// by `op`; a drawing `d` beside the bar's solid `p`.
fn files(op: Value) -> Files {
    let dxf = dxf_loop(&[(2.0, 2.0), (18.0, 2.0), (18.0, 30.0), (2.0, 30.0)]);
    let sha = sha256::hex(&dxf);
    let mut f = square_bar(|j| {
        j["parts"].as_array_mut().unwrap().push(json!({
            "id": "d", "source": { "path": "d.dxf", "sha256": sha, "format": "dxf" } }));
        let s = &mut j["setups"][0];
        s["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 0, 0], "center": [10, 0, 0], "radius": 15, "length": 20 } });
        s["operations"] = json!([op.clone()]);
    });
    f.push(("w/d.dxf", dxf));
    f
}

fn wrapped() -> Value {
    json!({ "id": "slot", "tool": "t", "kind": { "profile": {} },
            "tool_axis": { "wrapped": { "joint": "A" } }, "geometry": { "part": "d" },
            "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 }, "heights": { "bottom": -1 } })
}

fn rotary(kind: Value) -> Value {
    json!({ "id": "turn", "tool": "t", "kind": kind,
            "tool_axis": { "simultaneous": { "policy": "radial" } }, "geometry": { "part": "p" },
            "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 } })
}

fn validate(f: &[(&'static str, Vec<u8>)]) -> Result<Value, CommandError> {
    let (mut c, _) = ctx(f);
    Registry::new().invoke(&mut c, "job.validate", json!({ "path": "w/job.json" }))
}

fn run(f: &Files) -> (Result<Value, CommandError>, crate::tests::MemHost) {
    let (mut c, host) = ctx(f);
    let r = Registry::new().invoke(
        &mut c,
        "job.run",
        json!({ "path": "w/job.json", "output": "w/out.ngc" }),
    );
    (r, host)
}

fn pointer(e: &CommandError) -> Option<&str> {
    match &e.location {
        Some(Location::File {
            pointer: Some(p), ..
        }) => Some(p.as_str()),
        _ => None,
    }
}

/// Every turning axis is a valid job; `job.run` does not run `rotary_rough` yet, which stays
/// `unsupported_axis_mode` at its tool axis, with nothing written.
#[test]
fn turning_axes_validate_and_rotary_roughing_is_unsupported_axis_mode() {
    for op in [
        wrapped(),
        rotary(json!({ "rotary_finish": { "stepover": 1 } })),
        rotary(json!({ "rotary_rough": {} })),
    ] {
        let v = validate(&files(op.clone())).unwrap();
        assert_eq!(v["diagnostics"], json!([]), "{op}: {v:#}");
    }
    let (r, host) = run(&files(rotary(json!({ "rotary_rough": {} }))));
    let e = r.unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e:?}");
    assert_eq!(
        pointer(&e),
        Some("/setups/0/operations/0/tool_axis/simultaneous"),
        "{e:?}"
    );
    assert!(e.message.contains("rotary_rough"), "{e:?}");
    assert!(!host.0.borrow().contains_key("w/out.ngc"));
}

/// A drawing of closed loops and circles `(x, y, r)`, in mm.
/// A wrapped engraving with `onto` would be projected along +Z of the unrolled plane: refused
/// (rule 7; M7.40, D183).
#[test]
fn a_wrapped_engraving_onto_a_3d_part_is_unsupported() {
    let mut op = wrapped();
    op["kind"] = json!({ "engrave": { "onto": { "part": "p", "depth": 0.2 } } });
    let f = files(op);
    validate(&f).expect("the job is valid");
    let (r, host) = run(&f);
    let e = r.expect_err("refused");
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    assert_eq!(
        pointer(&e),
        Some("/setups/0/operations/0/kind/engrave/onto"),
        "{e:?}"
    );
    assert!(
        e.message.contains("M7.40") && e.message.contains("D183"),
        "{e:?}"
    );
    assert!(!host.0.borrow().contains_key("w/out.ngc"));
}

fn dxf(loops: &[&[(f64, f64)]], circles: &[(f64, f64, f64)]) -> Vec<u8> {
    let mut t = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for pts in loops {
        t += &format!("0\nLWPOLYLINE\n8\n0\n90\n{}\n70\n1\n", pts.len());
        for (x, y) in *pts {
            t += &format!("10\n{x}\n20\n{y}\n");
        }
    }
    for (x, y, r) in circles {
        t += &format!("0\nCIRCLE\n8\n0\n10\n{x}\n20\n{y}\n40\n{r}\n");
    }
    t += "0\nENDSEC\n0\nEOF\n";
    t.into_bytes()
}

/// The oracle's cell in these tests (mm, D111: a quick test). The oracle sweeps a turning feed
/// move in pieces of a twentieth of the cell, so its time grows with the cube of the cell's
/// inverse; the reconstructed path and the tip speeds do not depend on the cell (the oracle
/// reads them from the joints).
const CELL: f64 = 1.0;
/// The stock the cuts leave on the reference's walls and floor (mm): on a turning move the
/// oracle grows the cutter by its sweep bound, a twentieth of the cell, which a cut exactly to
/// a wall would read as that deep a gouge.
const ALLOW: f64 = 0.06;

/// Operations wrapped about A on a Ø30 × 20 mm cylinder along the A axis (the WCS origin on
/// the axis at its left end), with a Ø3 flat cutter and the drawing `drawing`. The joint's
/// direction is −X, so the drawing's first coordinate runs from 0 down to −20 along the stock
/// (D145). No `verify_part`: the reference's wrapped part judges it.
fn wrapped_job(drawing: Vec<u8>, ops: Value) -> Files {
    let sha = sha256::hex(&drawing);
    let mut f = square_bar(|j| {
        j["tools"][0]["tool"]["cutter"]["d"] = json!(3);
        j["tools"][0]["tool"]["shank_d"] = json!(3);
        j["parts"] = json!([
            { "id": "d", "source": { "path": "d.dxf", "sha256": sha, "format": "dxf" } }
        ]);
        let s = &mut j["setups"][0];
        s.as_object_mut().unwrap().remove("verify_part");
        s["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 0, 0], "center": [10, 0, 0], "radius": 15, "length": 20 } });
        s["operations"] = ops.clone();
    });
    f.retain(|(name, _)| *name != "w/bar.stl");
    f.push(("w/d.dxf", drawing));
    f
}

fn wrapped_op(id: &str, kind: Value, heights: Value) -> Value {
    json!({ "id": id, "tool": "t", "kind": kind,
            "tool_axis": { "wrapped": { "joint": "A" } }, "geometry": { "part": "d" },
            "feeds": { "rpm": 18000, "cut": 600, "plunge": 200 }, "heights": heights })
}

/// A pocket 10 × 6 mm, 1 mm deep, from `s0` around the cylinder.
fn pocket(s0: f64) -> Files {
    let d = dxf(
        &[&[(-15.0, s0), (-5.0, s0), (-5.0, s0 + 6.0), (-15.0, s0 + 6.0)]],
        &[],
    );
    wrapped_job(
        d,
        json!([wrapped_op(
            "pocket",
            json!({ "pocket": {} }),
            json!({ "bottom": -1, "allowance_xy": ALLOW, "allowance_z": ALLOW })
        )]),
    )
}

/// Four Ø3 holes 2 mm deep around the cylinder at x = −10.
fn holes() -> Files {
    let d = dxf(
        &[],
        &[
            (-10.0, 0.0, 1.5),
            (-10.0, 20.0, 1.5),
            (-10.0, 40.0, 1.5),
            (-10.0, -20.0, 1.5),
        ],
    );
    wrapped_job(
        d,
        json!([wrapped_op(
            "holes",
            json!({ "drill": {} }),
            json!({ "bottom": -2 })
        )]),
    )
}

/// A 6 × 6 mm square bar 6 mm long on the A axis in Ø10 round stock, finished around the axis
/// by a Ø4 ball cutter, the passes `passes` (`around` or `along`) 3 mm apart.
fn finish(passes: &str) -> Files {
    finish_at(passes, 300)
}

/// [`finish`] at a cutting feed of `cut` mm/min. Near the axis (3 mm from it) 300 mm/min
/// turns the joint at 5730 °/min, below the machine's 7200 °/min; 600 mm/min would be held
/// at the limit.
fn finish_at(passes: &str, cut: u32) -> Files {
    let stl = box_stl(Vec3::new(0.0, -3.0, -3.0), Vec3::new(6.0, 3.0, 3.0));
    let sha = sha256::hex(&stl);
    let mut f = square_bar(|j| {
        j["tools"][0]["tool"]["cutter"] = json!({ "kind": "ball", "d": 4 });
        j["tools"][0]["tool"]["shank_d"] = json!(4);
        j["parts"][0]["source"]["sha256"] = json!(sha);
        let s = &mut j["setups"][0];
        s["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 0, 0], "center": [3, 0, 0], "radius": 5, "length": 6 } });
        s["operations"] = json!([{
            "id": "finish", "tool": "t",
            "kind": { "rotary_finish": { "stepover": 3, "passes": passes } },
            "tool_axis": { "simultaneous": { "policy": "radial" } },
            "geometry": { "part": "p" },
            "feeds": { "rpm": 18000, "cut": cut, "plunge": 200 },
            "heights": { "allowance_xy": ALLOW, "allowance_z": ALLOW } }]);
    });
    for (name, bytes) in &mut f {
        if *name == "w/bar.stl" {
            *bytes = stl.clone();
        }
    }
    f
}

/// The rotary programs the exit-criterion tests run over (M7's criteria 2 and 3): each a name
/// and a job's files. M7.19's corpus programs are added here.
fn programs() -> Vec<(&'static str, Files)> {
    vec![
        ("a wrapped pocket", pocket(3.0)),
        ("a wrapped pocket across the seam", pocket(44.0)),
        ("a ring of wrapped holes", holes()),
        ("rotary finishing around the axis", finish("around")),
        ("rotary finishing along the axis", finish("along")),
    ]
}

/// LinuxCNC with `G93` on: a test-only copy until M7.2 enables it on the dialect.
fn g93() -> pathcraft_post::Dialect {
    let mut d = pathcraft_post::dialects::by_id("linuxcnc").unwrap();
    d.rotary.as_mut().unwrap().inverse_time = true;
    d
}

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

/// A program generated from its job, posted with [`g93`] and judged by the oracle at [`CELL`].
struct Judged {
    name: &'static str,
    program: Program,
    start: Pose,
    lines: Vec<pathcraft_post::ItemLines>,
    text: String,
    linearize_tol: f64,
    /// The rotary joint's direction and a point of its line.
    axis: (Vec3, Vec3),
    /// The scallop the oracle was told to expect.
    scallop_max: f64,
    report: Report,
}

fn judge(name: &'static str, f: &Files) -> Judged {
    let (c, _) = ctx(f);
    let loaded = loaded(&c);
    let g = pipeline::generate(&c, &loaded, None).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let machine = pipeline::machine(&c, &loaded).unwrap().clone();
    let (posted, dialect) = pipeline::post_with(&loaded, &machine, &g, g93())
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let (mut input, _) = pipeline::verify_input_for(
        &c,
        &loaded,
        &machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    input.resolution.cell = CELL;
    assert_eq!(posted.files.len(), 1, "{name}: one tool, one file");
    let file = &posted.files[0];
    let report = pathcraft_oracle::verify_sequence(
        &[ProgramFile {
            name: "T1".to_owned(),
            text: file.text.clone().into_bytes(),
            tool: Some(file.tool),
        }],
        &input,
    );
    let (chain, index) = crate::turning::setup_chain(&loaded, &machine, 0, "/setups/0").unwrap();
    let joint = &chain.joints()[index];
    let pathcraft_kin::JointKind::Rotary { pivot, .. } = joint.kind else {
        panic!("{name}: a rotary joint");
    };
    Judged {
        name,
        program: g.program,
        start: g.start,
        lines: posted.lines,
        text: file.text.clone(),
        linearize_tol: dialect.linearize_tol,
        axis: (joint.dir.get(), pivot),
        scallop_max: input.expect.scallop_max,
        report,
    }
}

/// [`programs`], each judged once for the tests that read the reports.
fn judged() -> &'static [Judged] {
    static JUDGED: OnceLock<Vec<Judged>> = OnceLock::new();
    JUDGED.get_or_init(|| programs().iter().map(|(name, f)| judge(name, f)).collect())
}

/// The IR's path of move `mv` from `from`, as `n` straight pieces: the tip on the line, or on
/// the arc or helix about the arc's line (`ir::Shape`).
fn ir_path(from: Pose, mv: &pathcraft_ir::Move, n: usize) -> Vec<Vec3> {
    let at = |t: f64| match mv.shape {
        Shape::Line => from.p + (mv.to.p - from.p) * t,
        Shape::Arc {
            center,
            normal,
            ccw,
            turns,
        } => {
            let nn = normal.get();
            let flat = |v: Vec3| v - nn * v.dot(nn);
            let u0 = flat(from.p - center);
            let r = u0.length();
            let u = u0 * (1.0 / r);
            let v = nn.cross(u);
            let e = flat(mv.to.p - center);
            let tau = 2.0 * m::PI;
            let a1 = m::atan2(e.dot(v), e.dot(u));
            let signed = if ccw { a1 } else { -a1 };
            let sweep = if (e - u0).length() <= 1e-9 {
                tau
            } else {
                signed.rem_euclid(tau)
            } + f64::from(turns) * tau;
            let a = if ccw { sweep * t } else { -sweep * t };
            let c = center - nn * (center - from.p).dot(nn);
            let rise = (mv.to.p - from.p).dot(nn);
            c + u * (r * m::cos(a)) + v * (r * m::sin(a)) + nn * (rise * t)
        }
    };
    (0..=n).map(|k| at(k as f64 / n as f64)).collect()
}

/// The distance of `p` from the polyline `path`.
fn distance(p: Vec3, path: &[Vec3]) -> f64 {
    path.windows(2)
        .map(|w| {
            let d = w[1] - w[0];
            let l2 = d.dot(d);
            let t = if l2 > 0.0 {
                ((p - w[0]).dot(d) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (p - (w[0] + d * t)).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Each IR move of `j` that wrote lines with motion records (a feed move that turns the joint
/// or runs in inverse time): where it starts, the move and the oracle's records of its lines.
/// Every record of the report belongs to one such move.
fn turning_moves(
    j: &Judged,
) -> Vec<(
    Pose,
    &pathcraft_ir::Move,
    Vec<&pathcraft_oracle::MoveRecord>,
)> {
    let mut out = Vec::new();
    let mut matched = 0;
    let mut at = j.start;
    for (b, block) in j.program.blocks.iter().enumerate() {
        for (i, item) in block.items.iter().enumerate() {
            let from = at;
            match item {
                Item::Move(mv) => at = mv.to,
                Item::Reorient { axis, to, .. } => at = Pose::new(*to, *axis),
                _ => {}
            }
            let Item::Move(mv) = item else { continue };
            let Some(l) = j.lines.iter().find(|l| l.block == b && l.item == i) else {
                continue;
            };
            let records: Vec<_> = j
                .report
                .motion
                .iter()
                .filter(|r| r.file == l.file && (l.first..l.first + l.count).contains(&r.line))
                .collect();
            if records.is_empty() {
                continue;
            }
            assert_eq!(
                block.axis_mode,
                AxisMode::Simultaneous,
                "{}: block {b} item {i} turns the joint outside a Simultaneous block",
                j.name
            );
            matched += records.len();
            out.push((from, mv, records));
        }
    }
    assert_eq!(
        matched,
        j.report.motion.len(),
        "{}: every motion record belongs to an IR move",
        j.name
    );
    out
}

/// A smoke test, not the gate (M7.19's corpus at the owner's cell is): every program is
/// planned, linked and posted, and the oracle at a 1 mm cell ([`CELL`]) finds nothing that
/// blocks, against the reference's wrapped part or the finished part. A cell that coarse
/// shows gross gouges and collisions only.
#[test]
fn every_turning_program_runs_through_the_oracle_at_a_coarse_cell() {
    for j in judged() {
        let blocks: Vec<String> = j
            .report
            .blocking()
            .map(|f| format!("{} line {}: {}", f.code, f.line, f.message))
            .collect();
        assert!(blocks.is_empty(), "{}: {blocks:#?}\n{}", j.name, j.text);
        assert!(j.report.metrics.tri_dexel, "{}", j.name);
        assert!(
            j.program
                .blocks
                .iter()
                .all(|b| b.axis_mode == AxisMode::Simultaneous),
            "{}",
            j.name
        );
    }
    // The programs with feed moves that turn the joint have motion records to compare.
    let with_records = judged()
        .iter()
        .filter(|j| !j.report.motion.is_empty())
        .count();
    assert!(with_records >= 4, "{with_records} programs with records");
}

/// M7's exit criterion 2: on every emitted rotary move the path the oracle reconstructs from
/// the G-code (the joints interpolated linearly, as the controller does; M7.6) stays within the
/// dialect's `linearize_tol` of the IR's path. Each reconstructed pose's tip is compared with
/// the IR move's own path; the records of a move start at its start and end at its end; and the
/// tool axis there is the radial one through the tip, never +Z by default (rule 7).
#[test]
fn the_oracles_reconstructed_path_stays_within_linearize_tol_of_the_ir() {
    let mut moves = 0;
    for j in judged() {
        let tol = j.linearize_tol;
        let (u, pivot) = j.axis;
        let mut worst = 0.0f64;
        for (from, mv, records) in turning_moves(j) {
            let path = ir_path(from, mv, 4000);
            let mut points: Vec<&pathcraft_oracle::PathPoint> = Vec::new();
            for r in &records {
                assert!(
                    r.path_missing.is_none() && r.path_error_mm.is_some(),
                    "{} line {}: {:?}",
                    j.name,
                    r.line,
                    r.path_missing
                );
                points.extend(r.path.iter());
            }
            for q in &points {
                let tip = Vec3::new(q.tip[0], q.tip[1], q.tip[2]);
                let d = distance(tip, &path);
                worst = worst.max(d);
                assert!(
                    d <= tol + 1e-9,
                    "{}: {d} mm from the IR path at {tip:?} (line {})",
                    j.name,
                    records[0].line
                );
                // The tool axis passes through the rotary axis, across it.
                let w = tip - pivot;
                let radial = w - u * w.dot(u);
                let axis = Vec3::new(q.axis[0], q.axis[1], q.axis[2]);
                assert!(
                    (axis - radial * (1.0 / radial.length())).length() <= 2e-3,
                    "{}: axis {axis:?} at {tip:?}",
                    j.name
                );
            }
            let ends = |q: &pathcraft_oracle::PathPoint, p: Vec3| {
                (Vec3::new(q.tip[0], q.tip[1], q.tip[2]) - p).length() <= tol + 1e-9
            };
            assert!(
                ends(points[0], from.p) && ends(points[points.len() - 1], mv.to.p),
                "{}: the records of line {} do not span the IR move",
                j.name,
                records[0].line
            );
            moves += 1;
        }
        eprintln!("{}: at most {worst:.6} mm from the IR path", j.name);
    }
    assert!(moves > 20, "{moves} turning moves compared");
}

/// M7's exit criterion 3 (D156): each feed move's average tool-tip speed, as the oracle
/// reconstructs it from the inverse-time words (the tip's path length over the time), is
/// within 1 % of the IR's feed.
#[test]
fn the_average_tip_speed_is_within_one_percent_of_the_irs_feed() {
    let mut moves = 0;
    for j in judged() {
        for (_, mv, records) in turning_moves(j) {
            let MoveKind::Feed { f, .. } = mv.kind else {
                panic!("{}: a motion record on a move that is no feed", j.name);
            };
            let length: f64 = records.iter().map(|r| r.tip_length_mm).sum();
            let minutes: f64 = records.iter().map(|r| r.minutes).sum();
            let speed = length / minutes;
            assert!(
                (speed - f).abs() <= 0.01 * f,
                "{}: {speed} mm/min for F{f} (line {})",
                j.name,
                records[0].line
            );
            for r in &records {
                assert_eq!(r.feed_mode, "inverse_time", "{} line {}", j.name, r.line);
                assert!(
                    (r.tip_speed_mm_min - f).abs() <= 0.01 * f,
                    "{} line {}: {} mm/min for F{f}",
                    j.name,
                    r.line,
                    r.tip_speed_mm_min
                );
            }
            moves += 1;
        }
    }
    assert!(moves > 20, "{moves} feed moves compared");
}

fn edit(f: &mut Files, change: impl Fn(&mut Value)) {
    for (name, bytes) in f.iter_mut() {
        if *name == "w/job.json" {
            let mut job: Value = serde_json::from_slice(bytes).unwrap();
            change(&mut job);
            *bytes = serde_json::to_vec_pretty(&job).unwrap();
        }
    }
}

/// `job.run` end to end on the machine's own dialect: two wrapped holes a quarter turn apart
/// turn the joint in rapids only, so the program is posted, verified against the reference's
/// wrapped part at the owner's resolution and written, with its cycle time. (A Ø8 × 6 mm
/// cylinder and a Ø2 cutter: the owner's 0.05 mm cell on a larger stock takes minutes in a
/// debug build.)
#[test]
fn job_run_writes_wrapped_holes() {
    // A quarter of the Ø8 cylinder's circumference: s = 2π mm.
    let d = dxf(&[], &[(-3.0, 0.0, 1.0), (-3.0, 2.0 * m::PI, 1.0)]);
    let mut f = wrapped_job(
        d,
        json!([wrapped_op(
            "holes",
            json!({ "drill": {} }),
            json!({ "bottom": -1 })
        )]),
    );
    edit(&mut f, |j| {
        j["tools"][0]["tool"]["cutter"]["d"] = json!(2);
        j["tools"][0]["tool"]["shank_d"] = json!(2);
        j["setups"][0]["stock"]["shape"] = json!({ "cylinder": {
            "axis": [1, 0, 0], "center": [3, 0, 0], "radius": 4, "length": 6 } });
    });
    let (r, host) = run(&f);
    let v = r.unwrap_or_else(|e| panic!("{e:?}"));
    let text = String::from_utf8(host.0.borrow()["w/out.ngc"].clone()).unwrap();
    // The second hole under the tool: the joint (A about −X) turned a quarter turn on the
    // clearance cylinder, then the plunge along the tool axis.
    assert!(text.contains(" A90\n"), "{text}");
    assert!(!text.contains("G93"), "{text}");
    let diagnostics = v["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics.iter().any(|d| d["code"] == "verify_part"
            && d["message"]
                .as_str()
                .unwrap()
                .contains("the cylinder less what the wrapped operations remove")),
        "{diagnostics:#?}"
    );
    assert!(
        v["value"]["cycle_time"]["total_s"].as_f64().unwrap() > 0.0,
        "{v:#}"
    );
    assert_eq!(v["value"]["report"]["pass"], json!(true), "{v:#}");
}

/// A program with a feed move that turns the joint needs inverse-time feed, which no dialect
/// writes before it is checked on the controller (M7.2): `job.run` stops at the post, at the
/// operation, and writes nothing.
#[test]
fn job_run_stops_at_the_post_while_no_dialect_writes_inverse_time() {
    for f in [pocket(3.0), finish("around")] {
        let (r, host) = run(&f);
        let e = r.unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
        assert!(e.message.contains("G93"), "{e:?}");
        assert!(matches!(e.location, Some(Location::Op { .. })), "{e:?}");
        assert!(!host.0.borrow().contains_key("w/out.ngc"));
    }
}

/// An indexed operation before and after a wrapped one: three blocks in the job's order, the
/// wrapped one `Simultaneous`, and the indexed one after it turns from the angle the wrapped
/// block left the joint at (the last hole's, −76.394°) to its own with a reorientation.
#[test]
fn indexed_and_wrapped_operations_share_a_setup() {
    let stl = box_stl(Vec3::new(0.0, -8.0, -8.0), Vec3::new(20.0, 8.0, 8.0));
    let sha = sha256::hex(&stl);
    let mut f = holes();
    edit(&mut f, |j| {
        j["parts"].as_array_mut().unwrap().push(json!({
            "id": "p", "source": { "path": "bar.stl", "sha256": sha, "format": "stl" } }));
        let s = &mut j["setups"][0];
        s["verify_part"] = json!("p");
        let face = |id: &str, a: f64| {
            json!({ "id": id, "tool": "t", "kind": { "facing": {} },
                    "geometry": { "part": "p" },
                    "feeds": { "rpm": 18000, "cut": 600, "plunge": 200 },
                    "tool_axis": { "indexed": { "joints": { "A": a } } },
                    "heights": { "bottom": 14 } })
        };
        let drill = s["operations"][0].clone();
        s["operations"] = json!([face("a90", 90.0), drill, face("a0", 0.0)]);
    });
    f.push(("w/bar.stl", stl));
    let (c, _) = ctx(&f);
    let loaded = loaded(&c);
    let g = pipeline::generate(&c, &loaded, None).unwrap_or_else(|e| panic!("{e:?}"));
    let modes: Vec<AxisMode> = g.program.blocks.iter().map(|b| b.axis_mode).collect();
    assert_eq!(
        modes,
        [AxisMode::Indexed, AxisMode::Simultaneous, AxisMode::Indexed]
    );
    let turn = g.program.blocks[2]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Reorient { hint, .. } => Some(hint.clone()),
            _ => None,
        })
        .expect("a reorientation back to A 0");
    assert_eq!(turn.len(), 1);
    assert_eq!((turn[0].joint.as_str(), turn[0].deg), ("A", 0.0));
    // The machine's own post writes it: the wrapped holes turn the joint in rapids only.
    let machine = pipeline::machine(&c, &loaded).unwrap();
    let (files, _) = pipeline::post(&loaded, machine, &g).unwrap();
    assert!(files[0].text.contains(" A-76.394"), "{}", files[0].text);
}

/// A machine-frame fixture stands still while the part turns (D44): a post that rises above
/// the clearance cylinder where a wrapped operation's link passes stops its rapid, at `safe_r`;
/// one that stays below the cylinder does not.
#[test]
fn a_machine_frame_fixture_stops_a_wrapped_operations_rapid() {
    let with = |top: f64| {
        let mut f = holes();
        edit(&mut f, |j| {
            let s = &mut j["setups"][0];
            s["clearance"] = json!({ "cylinder": { "safe_r": 20 } });
            // x 4 to 6 and y −2 to 2 in the WCS (its origin at (150, 150, −90) in machine
            // coordinates), up to `top` above the axis: between the program's start and the
            // holes at x = 10.
            s["fixtures"] = json!([{ "name": "post", "frame": "machine",
                "shape": { "box": { "min": [154, 148, -140], "max": [156, 152, top - 90.0] } } }]);
        });
        let (c, _) = ctx(&f);
        pipeline::generate(&c, &loaded(&c), None).map(|_| ())
    };
    let e = with(30.0).expect_err("the post in the way");
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(
        pointer(&e),
        Some("/setups/0/clearance/cylinder/safe_r"),
        "{e:?}"
    );
    assert!(e.message.contains("fixture `post`"), "{}", e.message);
    with(-30.0).unwrap();
}

/// `op.region` of a wrapped operation is the area on the unrolled plane with the cylinder it
/// lies on: a pocket's cleared area inside its drawn rectangle, a drill's holes at their
/// drawn centres.
#[test]
fn op_region_gives_a_wrapped_operations_area_on_its_cylinder() {
    let region = |f: &Files| {
        let (mut c, _) = ctx(f);
        let job: Value =
            serde_json::from_slice(&f.iter().find(|x| x.0 == "w/job.json").unwrap().1).unwrap();
        Registry::new()
            .invoke(
                &mut c,
                "op.region",
                json!({ "path": "w/job.json", "op": job["setups"][0]["operations"][0] }),
            )
            .unwrap_or_else(|e| panic!("{e:?}"))
    };
    let v = region(&pocket(3.0));
    let w = &v["value"]["wrapped"];
    assert_eq!(w["joint"], json!("A"), "{v:#}");
    assert_eq!(w["radius"], json!(15.0));
    assert_eq!(w["axis"], json!([-1.0, 0.0, 0.0]));
    assert_eq!(w["origin"], json!([0.0, 0.0, 0.0]));
    assert_eq!(v["value"]["axis"], json!([0.0, 0.0, 1.0]));
    let z = v["value"]["z"].as_f64().unwrap();
    assert!((z - (-1.0 + ALLOW)).abs() < 1e-12, "{z}");
    let areas = v["value"]["areas"].as_array().unwrap();
    assert_eq!(areas.len(), 1, "{v:#}");
    for p in areas[0]["outer"].as_array().unwrap() {
        let (x, s) = (p[0].as_f64().unwrap(), p[1].as_f64().unwrap());
        assert!(
            (-15.0..=-5.0).contains(&x) && (3.0..=9.0).contains(&s),
            "({x}, {s})"
        );
    }
    let v = region(&holes());
    assert_eq!(v["value"]["wrapped"]["radius"], json!(15.0), "{v:#}");
    let at: Vec<Value> = v["value"]["holes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["at"].clone())
        .collect();
    assert_eq!(at.len(), 4, "{v:#}");
    assert!(at.contains(&json!([-10.0, 20.0])), "{at:?}");
}

/// Rule 7: `view.scene` never places an operation whose axis turns as it cuts at an angle along
/// +Z. The setup's rotary view lists the indexed operation and leaves the wrapped and rotary
/// ones unplaced; asking for the frame of one is `unsupported_axis_mode` at its tool axis.
#[test]
fn the_scene_leaves_turning_operations_unplaced() {
    let mut f = files(wrapped());
    let mut job: Value = serde_json::from_slice(&f[1].1).unwrap();
    let ops = job["setups"][0]["operations"].as_array_mut().unwrap();
    ops.push(rotary(json!({ "rotary_finish": { "stepover": 1 } })));
    ops.push(json!({ "id": "a90", "tool": "t", "kind": { "facing": {} },
        "tool_axis": { "indexed": { "joints": { "A": 90 } } },
        "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 }, "heights": { "bottom": 12 } }));
    assert_eq!(f[1].0, "w/job.json");
    f[1].1 = serde_json::to_vec_pretty(&job).unwrap();
    let (mut c, _) = ctx(&f);
    let r = Registry::new();
    let v = r
        .invoke(&mut c, "view.scene", json!({ "path": "w/job.json" }))
        .unwrap();
    let placed: Vec<&str> = v["value"]["rotary"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["op"].as_str().unwrap())
        .collect();
    assert_eq!(placed, ["a90"], "{v:#}");
    // The wrapped operation is listed with the cylinder its drawing lies on (D145).
    let wrapped = v["value"]["rotary"]["wrapped"].as_array().unwrap();
    assert_eq!(wrapped.len(), 1, "{v:#}");
    for (k, want) in [
        ("op", json!("slot")),
        ("joint", json!("A")),
        ("origin", json!([0.0, 0.0, 0.0])),
        ("axis", json!([-1.0, 0.0, 0.0])),
        ("radius", json!(15.0)),
    ] {
        assert_eq!(wrapped[0][k], want, "{k}: {v:#}");
    }
    for (op, at) in [("slot", "wrapped"), ("turn", "simultaneous")] {
        let e = r
            .invoke(
                &mut c,
                "view.scene",
                json!({ "path": "w/job.json", "op": op }),
            )
            .unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{op}: {e:?}");
        let want = format!(
            "/setups/0/operations/{}/tool_axis/{at}",
            usize::from(op == "turn")
        );
        assert!(
            matches!(&e.location, Some(Location::File { pointer: Some(p), .. }) if *p == want),
            "{op}: {:?}",
            e.location
        );
    }
}

/// The chords of `lines_f32` (base64 `f32`, two points per chord).
fn chords(lines: &Value) -> Vec<[Vec3; 2]> {
    let bytes = crate::base64::decode(lines.as_str().unwrap()).unwrap();
    let f: Vec<f64> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f64::from(f32::from_le_bytes(*b)))
        .collect();
    f.as_chunks::<6>()
        .0
        .iter()
        .map(|c| [Vec3::new(c[0], c[1], c[2]), Vec3::new(c[3], c[4], c[5])])
        .collect()
}

/// `view.scene` lays a wrapped operation's drawing on its cylinder by the strategy's own map
/// (`strategy::wrap::Wrap::pose_at`, D145), and `op.region` its area: every chord's ends are
/// the map's points, and its middle stays within the tolerance of the cylinder. The drawing's
/// corner (2, 2) lies where the map puts it; the front end lays nothing itself.
#[test]
fn the_scene_lays_a_wrapped_drawing_on_its_cylinder_by_the_strategys_map() {
    let f = files(wrapped());
    let (mut c, _) = ctx(&f);
    let tol = 0.01;
    let v = Registry::new()
        .invoke(
            &mut c,
            "view.scene",
            json!({ "path": "w/job.json", "tolerance": tol }),
        )
        .unwrap();
    let w = &v["value"]["rotary"]["wrapped"][0];
    let lines = chords(&w["lines_f32"]);
    assert_eq!(w["lines"], json!(lines.len()), "{v:#}");
    assert_eq!(w["curve_lines"], json!([lines.len()]), "{v:#}");
    let map = pathcraft_strategy::wrap::Wrap {
        joint: "A".into(),
        origin: Vec3::new(0.0, 0.0, 0.0),
        axis: pathcraft_geom::UnitVec3::new(Vec3::new(-1.0, 0.0, 0.0)).unwrap(),
        radius: 15.0,
    };
    let corner = map.pose_at(Vec3::new(2.0, 2.0, 0.0)).unwrap().pose.p;
    // f32 in the transport.
    assert!(
        lines
            .iter()
            .flatten()
            .any(|p| (*p - corner).length() < 1e-5),
        "{corner} not among the laid points"
    );
    let radial = |p: Vec3| (p.y * p.y + p.z * p.z).sqrt();
    for [a, b] in &lines {
        for p in [a, b] {
            assert!((radial(*p) - 15.0).abs() < 1e-5, "{p}");
        }
        let mid = radial((*a + *b) * 0.5);
        assert!(mid > 15.0 - tol && mid <= 15.0 + 1e-5, "{a} {b}: {mid}");
    }
    // The drawing runs 28 mm round (s from 2 to 30): about 107°, so the laid loop turns.
    let turned = lines
        .iter()
        .flatten()
        .map(|p| m::atan2(p.y, p.z))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), a| {
            (lo.min(a), hi.max(a))
        });
    assert!(turned.1 - turned.0 > 1.8, "{turned:?}");
    // `op.region`: the area's rings, laid alike.
    let f = pocket(3.0);
    let (mut c, _) = ctx(&f);
    let job: Value =
        serde_json::from_slice(&f.iter().find(|x| x.0 == "w/job.json").unwrap().1).unwrap();
    let r = Registry::new()
        .invoke(
            &mut c,
            "op.region",
            json!({ "path": "w/job.json", "op": job["setups"][0]["operations"][0] }),
        )
        .unwrap();
    let w = &r["value"]["wrapped"];
    let lines = chords(&w["lines_f32"]);
    assert!(!lines.is_empty(), "{r:#}");
    let rings = r["value"]["areas"].as_array().unwrap().len();
    assert_eq!(w["curve_lines"].as_array().unwrap().len(), rings, "{r:#}");
    for p in lines.iter().flatten() {
        assert!((radial(*p) - 15.0).abs() < 1e-5, "{p}");
    }
}

/// The app's question (M2l.13) and Calculate agree on a wrapped setup: its drawing can be
/// judged, against the reference's wrapped part. The same rotary setup with its operation
/// indexed instead has no derived part.
#[test]
fn a_wrapped_setups_drawing_can_be_judged() {
    let f = pocket(2.0);
    let (_, bytes) = f.iter().find(|(name, _)| *name == "w/job.json").unwrap();
    let mut job: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(crate::pipeline::drawing_judgement_refusal(&job, 0), None);
    job["setups"][0]["operations"][0]["tool_axis"] = json!({ "indexed": { "joints": { "A": 0 } } });
    let no = crate::pipeline::drawing_judgement_refusal(&job, 0).unwrap();
    assert!(no.contains("rotary"), "{no}");
}

/// The scallop the oracle is told to expect of rotary finishing is the strategy's declaration
/// (`rotary_finish::declared_scallop`, which its own tests hold to the plan's), at the stock's
/// reach of 5 mm and the allowance: for a Ø4 ball at a stepover of 3 mm, the cusp between
/// passes 3 mm apart `around`, and between 11 passes a turn `along`, a stepover in millimetres
/// never read as their angle.
#[test]
fn the_expected_scallop_of_rotary_finishing_is_the_strategys_declaration() {
    use pathcraft_job::RotaryPasses;
    use pathcraft_strategy::rotary_finish;
    let ball = pathcraft_tool::Cutter::Ball { d: 4.0 };
    for (name, passes) in [
        ("rotary finishing around the axis", RotaryPasses::Around),
        ("rotary finishing along the axis", RotaryPasses::Along),
    ] {
        let j = judged().iter().find(|j| j.name == name).unwrap();
        let p = rotary_finish::RotaryFinish {
            stepover: 3.0,
            passes,
        };
        let declared = rotary_finish::declared_scallop(ball, &p, 5.0, ALLOW).unwrap();
        assert_eq!(j.scallop_max, declared, "{name}");
        let spacing = match passes {
            RotaryPasses::Around => 3.0,
            RotaryPasses::Along => 2.0 * std::f64::consts::PI / 11.0,
        };
        let cusp = rotary_finish::scallop(ball, passes, spacing, 5.0 + ALLOW).unwrap();
        assert_eq!(declared, cusp, "{name}");
    }
}

/// Open under D177: rotary finishing whose feed linking holds at the joint's `max_feed` is
/// refused at the post where a written line's rounded joint word turns the joint faster than
/// the limit by more than its F may take up. The error is explicit and at the operation;
/// nothing above the limit is posted.
#[test]
fn a_feed_held_at_the_joints_limit_can_stop_at_the_post() {
    let f = finish_at("around", 600);
    let (c, _) = ctx(&f);
    let loaded = loaded(&c);
    let g = pipeline::generate(&c, &loaded, None).unwrap();
    assert!(
        g.diagnostics.iter().any(|d| d.code == "feed_limited"),
        "{:?}",
        g.diagnostics
    );
    let machine = pipeline::machine(&c, &loaded).unwrap().clone();
    let e = pipeline::post_with(&loaded, &machine, &g, g93())
        .map(|_| ())
        .unwrap_err();
    assert_eq!(e.code, "feed_limit", "{e:?}");
    assert!(matches!(e.location, Some(Location::Op { .. })), "{e:?}");
}

/// The app's question and Calculate refuse a wrapped setup the reference derives no part for
/// alike, at the same place (M2l.13's one rule): an indexed operation beside the wrapped
/// pocket, at its tool axis; a wrapped engraving, at its kind; a wrapped outside profile, at
/// its geometry.
#[test]
fn a_wrapped_setup_without_a_derived_part_is_refused_alike_by_both() {
    let indexed = json!({ "id": "a90", "tool": "t", "kind": { "pocket": {} },
        "tool_axis": { "indexed": { "joints": { "A": 90 } } }, "geometry": { "part": "d" },
        "feeds": { "rpm": 18000, "cut": 600, "plunge": 200 }, "heights": { "bottom": -1 } });
    let wrapped = |id: &str, kind: Value| wrapped_op(id, kind, json!({ "bottom": -1 }));
    for (extra, pointer) in [
        (indexed, "/setups/0/operations/1/tool_axis"),
        (
            wrapped("e", json!({ "engrave": {} })),
            "/setups/0/operations/1/kind",
        ),
        (
            wrapped("o", json!({ "profile": { "side": "outside" } })),
            "/setups/0/operations/1/geometry",
        ),
    ] {
        let mut f = pocket(3.0);
        edit(&mut f, |j| {
            j["setups"][0]["operations"]
                .as_array_mut()
                .unwrap()
                .push(extra.clone());
        });
        let (_, bytes) = f.iter().find(|(name, _)| *name == "w/job.json").unwrap();
        let job: Value = serde_json::from_slice(bytes).unwrap();
        let app = crate::pipeline::drawing_judgement_refusal(&job, 0)
            .unwrap_or_else(|| panic!("{pointer}: the app offers the drawing"));
        let (c, _) = ctx(&f);
        let loaded = loaded(&c);
        let s: pathcraft_job::Setup = serde_json::from_value(job["setups"][0].clone()).unwrap();
        let (field, message) = crate::pipeline::derived_part_refusal(&s).unwrap();
        assert_eq!(format!("/setups/0{field}"), pointer);
        assert_eq!(app, message);
        // Calculate: the same refusal, at the same place of the job.
        let g =
            pipeline::generate(&c, &loaded, None).unwrap_or_else(|e| panic!("{pointer}: {e:?}"));
        let machine = pipeline::machine(&c, &loaded).unwrap().clone();
        let e = pipeline::verify_input_for(
            &c,
            &loaded,
            &machine,
            g.setup_index,
            &g.context,
            &g.parts,
            g.start,
        )
        .map(|_| ())
        .unwrap_err();
        let expected = if pointer.ends_with("/tool_axis") {
            code::UNSUPPORTED_AXIS_MODE
        } else {
            code::UNSUPPORTED
        };
        assert_eq!(e.code, expected, "{pointer}: {e:?}");
        assert_eq!(e.message, message, "{pointer}");
        assert_eq!(e.location, Some(loaded.locate(pointer)), "{pointer}: {e:?}");
    }
}

/// The engine's rule for a wrapped setup (`pipeline::wrapped_part_refusal`) and the reference's
/// own (`pathcraft_reference::wrap`) do not drift apart: for every operation kind and profile
/// side as a wrapped operation, an operation that is not wrapped beside a wrapped one, and a
/// second radius, the reference refuses exactly where the engine's rule does, with the same
/// code at the same pointer. (The jobs are edited after loading: the job's validation refuses
/// some of them before either is asked.)
#[test]
fn the_wrapped_setups_rule_is_the_references() {
    use pathcraft_job::OpKind;
    use pathcraft_job::ToolAxis;
    let kinds = [
        json!({ "facing": {} }),
        json!({ "profile": { "side": "inside" } }),
        json!({ "profile": { "side": "on" } }),
        json!({ "profile": { "side": "outside" } }),
        json!({ "pocket": {} }),
        json!({ "drill": {} }),
        json!({ "dropcutter": { "stepover": 1 } }),
        json!({ "waterline": {} }),
        json!({ "zlevel": {} }),
        json!({ "adaptive": {} }),
        json!({ "engrave": {} }),
        json!({ "vcarve": {} }),
        json!({ "chamfer": { "width": 0.5 } }),
        json!({ "thread": { "pitch": 1, "major_d": 6 } }),
        json!({ "laser_line": { "power": 50 } }),
        json!({ "laser_fill": { "power": 50 } }),
        json!({ "rotary_rough": {} }),
        json!({ "rotary_finish": { "stepover": 1 } }),
    ];
    // Every variant of `OpKind` is among them: `kind_index` has no wildcard arm, so a new
    // kind does not compile until it is given a place, and is missed here until it is listed.
    fn kind_index(k: &OpKind) -> usize {
        match k {
            OpKind::Facing(_) => 0,
            OpKind::Profile(_) => 1,
            OpKind::Pocket(_) => 2,
            OpKind::Drill(_) => 3,
            OpKind::Dropcutter(_) => 4,
            OpKind::Waterline(_) => 5,
            OpKind::Zlevel(_) => 6,
            OpKind::Adaptive(_) => 7,
            OpKind::Engrave(_) => 8,
            OpKind::Vcarve(_) => 9,
            OpKind::Chamfer(_) => 10,
            OpKind::Thread(_) => 11,
            OpKind::LaserLine(_) => 12,
            OpKind::LaserFill(_) => 13,
            OpKind::RotaryRough(_) => 14,
            OpKind::RotaryFinish(_) => 15,
        }
    }
    const KINDS: usize = 16;
    let mut seen = [false; KINDS];
    let mut cases: Vec<(String, bool, Vec<pathcraft_job::Operation>)> = Vec::new();
    let base = |f: &Files| {
        let (c, _) = ctx(f);
        let loaded = loaded(&c);
        let g = pipeline::generate(&c, &loaded, None).unwrap();
        let machine = pipeline::machine(&c, &loaded).unwrap().clone();
        (loaded, g, machine)
    };
    let (rect, rect_g, machine) = base(&pocket(3.0));
    let (round, round_g, _) = base(&holes());
    let op = rect.job.setups[0].operations[0].clone();
    for k in &kinds {
        let kind: OpKind = serde_json::from_value(k.clone()).unwrap_or_else(|e| panic!("{k}: {e}"));
        seen[kind_index(&kind)] = true;
        let drill = matches!(kind, OpKind::Drill(_));
        let mut o = if drill {
            round.job.setups[0].operations[0].clone()
        } else {
            op.clone()
        };
        o.kind = kind;
        cases.push((k.to_string(), drill, vec![o]));
    }
    assert!(seen.iter().all(|s| *s), "a kind is not listed: {seen:?}");
    let mut fixed = op.clone();
    fixed.tool_axis = ToolAxis::default();
    cases.push(("not wrapped".to_owned(), false, vec![op.clone(), fixed]));
    let mut other = op.clone();
    other.tool_axis = ToolAxis::Wrapped {
        joint: "A".to_owned(),
        radius: Some(12.0),
    };
    cases.push(("a second radius".to_owned(), false, vec![op.clone(), other]));
    let mut off = op.clone();
    off.enabled = false;
    off.kind = serde_json::from_value(json!({ "engrave": {} })).unwrap();
    cases.push((
        "a disabled engraving".to_owned(),
        false,
        vec![op.clone(), off],
    ));

    let (mut refused, mut derived) = (0, 0);
    for (name, drill, ops) in cases {
        let (loaded, g) = if drill {
            (&round, &round_g)
        } else {
            (&rect, &rect_g)
        };
        let mut job = loaded.job.clone();
        job.setups[0].operations = ops;
        let drawings = pipeline::drawings(&g.parts, g.context.wcs_origin).unwrap();
        let view = |id: &str| -> Option<pathcraft_reference::PartView> {
            Some(pathcraft_reference::PartView {
                curves: Some(drawings.get(id)?.as_slice()),
                top: 0.0,
                solid: None,
            })
        };
        let reference = pathcraft_reference::wrap::setup_cylinder(&job, 0, &machine)
            .and_then(|cyl| pathcraft_reference::wrap::wrapped_removals(&job, 0, &cyl, &view))
            .map(|_| ())
            .map_err(|e| (e.code, e.pointer));
        let engine = match pipeline::wrapped_part_refusal(&job.setups[0]) {
            Some((code, field, _)) => Err((code, format!("/setups/0{field}"))),
            None => Ok(()),
        };
        assert_eq!(engine, reference, "{name}");
        match engine {
            Ok(()) => derived += 1,
            Err(_) => refused += 1,
        }
    }
    // Pocket, drill, the inside profile, the profile on the curves and the disabled engraving.
    assert_eq!((derived, refused), (5, 16));
}

/// A rotary setup's simulation of `f`'s program in the session (M7.17), posted with [`g93`],
/// as `job.run` keeps it for playback.
fn simulated(f: &Files) -> Ctx {
    let (mut c, _) = ctx(f);
    let loaded = loaded(&c);
    let g = pipeline::generate(&c, &loaded, None).unwrap();
    let machine = pipeline::machine(&c, &loaded).unwrap().clone();
    let (posted, _) = pipeline::post_with(&loaded, &machine, &g, g93()).unwrap();
    let (input, _) = pipeline::verify_input_for(
        &c,
        &loaded,
        &machine,
        g.setup_index,
        &g.context,
        &g.parts,
        g.start,
    )
    .unwrap();
    let tools: Vec<u32> = posted.files.iter().map(|f| f.tool).collect();
    let files: std::sync::Arc<[ProgramFile]> = posted
        .files
        .iter()
        .zip(crate::verified::file_labels(&tools))
        .map(|(f, name)| ProgramFile {
            name,
            text: f.text.clone().into_bytes(),
            tool: Some(f.tool),
        })
        .collect();
    c.session.simulations.insert(
        (loaded.label(), g.setup_id.clone()),
        crate::sim::Simulation {
            setup: g.setup_id,
            files,
            input: std::sync::Arc::new(input),
            pass: false,
            final_stock: None,
            limits: crate::cycle_time::Limits::of_machine(&machine),
            play: None,
            line_moves: Default::default(),
            blank: None,
        },
    );
    c
}

/// Playback of work whose tool axis turns as it cuts (M7.17): `sim.stock`'s path turns the
/// part by the program's A at every point, so that the tool stands vertical at each one, as on
/// the machine. Rotary finishing turns the part through whole turns as it cuts (its angles
/// sweep 360° and more); a ring of wrapped holes stands at each hole's angle.
#[test]
fn playback_turns_the_part_under_a_turning_tool_axis() {
    use crate::sim_rotary_tests::f32s;
    use crate::sim_rotary_tests::turned;
    for (name, f, sweeps) in [
        ("rotary finishing around the axis", finish("around"), true),
        ("a ring of wrapped holes", holes(), false),
    ] {
        let mut c = simulated(&f);
        let v = Registry::new()
            .invoke(
                &mut c,
                "sim.stock",
                json!({ "path": "w/job.json", "at": 0 }),
            )
            .unwrap_or_else(|e| panic!("{name}: {e}\n{:#?}", e.diagnostics));
        let path = &v["value"]["path"];
        let rotary = &path["rotary"];
        assert_eq!(rotary["joint"], "A", "{name}");
        let d = Vec3::new(-1.0, 0.0, 0.0);
        assert_eq!(rotary["axis_dir"], json!([-1.0, 0.0, 0.0]), "{name}");
        let points = f32s(&path["points_f32"]);
        let angles = f32s(&rotary["angles_f32"]);
        assert_eq!(angles.len() * 6, points.len(), "{name}");
        for (k, (p, &a)) in points.as_chunks::<6>().0.iter().zip(&angles).enumerate() {
            let axis = Vec3::new(f64::from(p[3]), f64::from(p[4]), f64::from(p[5]));
            let up = turned(axis, d, f64::from(a));
            assert!(
                (up - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-4,
                "{name}, point {k}: axis {axis:?} turned by {a} is {up:?}"
            );
        }
        let (lo, hi) = angles
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &a| {
                (lo.min(a), hi.max(a))
            });
        if sweeps {
            assert!(hi - lo >= 360.0 - 1e-3, "{name}: {lo}..{hi}");
        } else {
            let mut distinct: Vec<i64> = angles.iter().map(|a| (*a * 10.0) as i64).collect();
            distinct.sort_unstable();
            distinct.dedup();
            assert!(distinct.len() >= 4, "{name}: {distinct:?}");
        }
    }
}
