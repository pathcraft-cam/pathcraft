//! A thread mill in the verifier (oracle.md §2c): an M6×1 internal thread bored by a flat end
//! mill (T1's file) and cut by a single-form thread mill (T2's file), helix by helix, judged in the thread region
//! against the analytic thread, with each injected fault reported at its line and a defect just
//! under each limit not reported.

mod common;
use common::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::thread::Hand;
use pathcraft_oracle::thread::ThreadKind;
use pathcraft_oracle::thread::ThreadSpec;
use pathcraft_oracle::verify_threads;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::f64::consts::PI;
use std::sync::OnceLock;

const CX: f64 = 10.0;
const CY: f64 = 10.0;

/// The suite's thread length and plate thickness (mm), which keeps it short.
const SHORT: f64 = 3.0;

thread_local! {
    /// The thread's length and the plate's thickness (mm): [`SHORT`]; the full-length test sets
    /// 10 mm on its own thread.
    static DEPTH: std::cell::Cell<f64> = const { std::cell::Cell::new(SHORT) };
}

fn depth() -> f64 {
    DEPTH.with(|d| d.get())
}

/// A 20 × 20 × `depth` block (top at z = 0) with a hole of radius `r` through it at (CX, CY),
/// the hole a circumscribed 256-gon so the mesh's bore holds the true circle.
fn block_with_hole(r: f64, depth: f64) -> Mesh {
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for z in [0.0, -depth] {
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            verts.push(Vec3::new(CX + rc * m::cos(th), CY + rc * m::sin(th), z));
        }
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            let (c, s) = (m::cos(th), m::sin(th));
            let t = 10.0 / c.abs().max(s.abs());
            verts.push(Vec3::new(CX + t * c, CY + t * s, z));
        }
    }
    let (ti, to, bi, bo) = (0, n, 2 * n, 3 * n);
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let q = |a: usize| a as u32;
    for k in 0..n {
        let k1 = (k + 1) % n;
        // Top (+z) and bottom (−z) annuli.
        tris.push([q(ti + k), q(to + k), q(to + k1)]);
        tris.push([q(ti + k), q(to + k1), q(ti + k1)]);
        tris.push([q(bi + k), q(bo + k1), q(bo + k)]);
        tris.push([q(bi + k), q(bi + k1), q(bo + k1)]);
        // Outer walls (outward) and the bore (toward the axis).
        tris.push([q(bo + k), q(bo + k1), q(to + k1)]);
        tris.push([q(bo + k), q(to + k1), q(to + k)]);
        tris.push([q(bi + k), q(ti + k1), q(bi + k1)]);
        tris.push([q(bi + k), q(ti + k), q(ti + k1)]);
    }
    Mesh::new(verts, tris).unwrap()
}

/// A 20 × 20 × 10 block (top at z = 0) with a blind hole of radius `r` and depth `hd` at
/// (CX, CY), the hole a circumscribed 256-gon with a flat floor.
fn block_with_blind_hole(r: f64, hd: f64) -> Mesh {
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for z in [0.0, -hd] {
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            verts.push(Vec3::new(CX + rc * m::cos(th), CY + rc * m::sin(th), z));
        }
    }
    for z in [0.0, -10.0] {
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            let (c, s) = (m::cos(th), m::sin(th));
            let t = 10.0 / c.abs().max(s.abs());
            verts.push(Vec3::new(CX + t * c, CY + t * s, z));
        }
    }
    verts.push(Vec3::new(CX, CY, -hd));
    verts.push(Vec3::new(CX, CY, -10.0));
    let (ti, bi, to, bo, fc, bc) = (0, n, 2 * n, 3 * n, 4 * n, 4 * n + 1);
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let q = |a: usize| a as u32;
    for k in 0..n {
        let k1 = (k + 1) % n;
        tris.push([q(ti + k), q(to + k), q(to + k1)]);
        tris.push([q(ti + k), q(to + k1), q(ti + k1)]);
        tris.push([q(bo + k), q(bo + k1), q(to + k1)]);
        tris.push([q(bo + k), q(to + k1), q(to + k)]);
        tris.push([q(bi + k), q(ti + k1), q(bi + k1)]);
        tris.push([q(bi + k), q(ti + k), q(ti + k1)]);
        // The hole's floor (+z) and the block's bottom (−z).
        tris.push([q(fc), q(bi + k), q(bi + k1)]);
        tris.push([q(bc), q(bo + k1), q(bo + k)]);
    }
    Mesh::new(verts, tris).unwrap()
}

fn thread_mill(number: u32) -> Tool {
    thread_mill_neck(number, 2.0)
}

/// The thread mill above with a neck of diameter `neck_d`: the tooth's flanks run from the
/// crest down to the neck, so the tooth stands out `1.6 − neck_d/2` and its centre plane moves.
fn thread_mill_neck(number: u32, neck_d: f64) -> Tool {
    Tool {
        number,
        name: format!("thread mill T{number}"),
        cutter: Cutter::ThreadMill {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(0.125),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d,
            neck_len: 15.0,
        },
        measured_d: None,
        flute_length: 1.0,
        shank_d: 4.0,
        stickout: 30.0,
        gauge_length: 50.0,
        flutes: 3,
        center_cutting: false,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn m6() -> ThreadSpec {
    ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, ThreadKind::Internal),
        root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1.0, ThreadKind::Internal),
        axis_point: [CX, CY, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: Hand::Right,
        kind: ThreadKind::Internal,
        z_lo: -depth(),
        z_hi: 0.0,
        phase_z: 0.0,
    }
}

/// The tooth's centre plane above the tip: `w₀ + (R − rₙ)·tan 30°` for the tool above.
fn c0() -> f64 {
    c0_neck(2.0)
}

fn c0_neck(neck_d: f64) -> f64 {
    0.0625 + (1.6 - 0.5 * neck_d) * m::tan(PI / 6.0)
}

fn setup() -> VerifyInput {
    let t = m6();
    let mut inp = input(
        block_with_hole(0.5 * t.minor_d(), depth()),
        Vec3::new(0.0, 0.0, -depth()),
        Vec3::new(20.0, 20.0, 0.0),
    );
    let mut t1 = flat_tool(1, 2.0);
    t1.flute_length = 15.0;
    t1.shank_d = 2.0;
    inp.tools.insert(1, t1);
    inp.tools.insert(2, thread_mill(2));
    inp
}

fn f(x: f64) -> String {
    format!("{x:.4}")
}

/// The bore, T1's file: a plunge at the centre and one full circle at the bottom.
fn bore() -> Vec<String> {
    let r1 = 0.5 * m6().minor_d() - 1.0;
    program(&[
        format!("G0 X{} Y{}", f(CX), f(CY)),
        "G0 Z1".to_string(),
        format!("G1 Z{} F300", f(-depth() - 0.5)),
        format!("G1 X{} F300", f(CX + r1)),
        format!("G3 X{} Y{} I{} J0", f(CX + r1), f(CY), f(-r1)),
        format!("G1 X{}", f(CX)),
        "G0 Z5".to_string(),
    ])
}

/// The thread, T2's file: in at the tip height `z0` to the helix radius `e`, `turns` turns of
/// lead `lead` up (G3), then `exit` (by default out to the centre).
fn thread_program(e: f64, lead: f64, z0: f64, turns: u32, exit: &[String]) -> Vec<String> {
    let mut b = vec![
        format!("G0 X{} Y{}", f(CX), f(CY)),
        format!("G0 Z{}", f(z0 + 1.0)),
        format!("G1 Z{} F300", f(z0)),
        format!("G1 X{} F300", f(CX + e)),
    ];
    let mut z = z0;
    for _ in 0..turns {
        z += lead;
        b.push(format!(
            "G3 X{} Y{} Z{} I{} J0",
            f(CX + e),
            f(CY),
            f(z),
            f(-e)
        ));
    }
    if exit.is_empty() {
        b.push(format!("G1 X{}", f(CX)));
    } else {
        b.extend(exit.iter().cloned());
    }
    b.push("G0 Z5".to_string());
    program(&b)
}

/// The correct helix: radius `D/2 − R`, the tip so that the tooth's centre meets the middle of
/// the root flat (phase P/2) at angle 0, from below the part to above it.
fn correct_start() -> (f64, f64, u32) {
    let e = 3.0 - 1.6;
    let z0 = 0.5 - c0() - (depth() + 1.0);
    (e, z0, depth() as u32 + 1)
}

/// Verifies the bore (T1) and the thread program (T2) as one sequence against the M6 thread.
fn run(thread: &[String], inp: &VerifyInput) -> Report {
    run_files(&bore(), thread, inp, m6())
}

fn run_files(bore: &[String], thread: &[String], inp: &VerifyInput, spec: ThreadSpec) -> Report {
    let files = [
        ProgramFile {
            name: "bore".into(),
            text: text(bore),
            tool: Some(1),
        },
        ProgramFile {
            name: "thread".into(),
            text: text(thread),
            tool: Some(2),
        },
    ];
    verify_threads(&files, inp, None, &[spec], &Cancel::never())
        .unwrap()
        .0
}

/// A report several tests judge, verified once: the oracle's report is a function of its input
/// alone (`the_report_is_the_same_on_one_thread_and_on_four`), so each test reads the report it
/// would have computed itself. Only for the suite's own thread length.
fn shared(cell: &'static OnceLock<Report>, verify: impl FnOnce() -> Report) -> &'static Report {
    assert_eq!(depth(), SHORT, "a shared report is the short thread's");
    cell.get_or_init(verify)
}

/// The helix 0.0068 mm too wide, a gouge at every turn
/// (`a_flank_gouge_past_the_limit_is_reported_at_each_turn`): its program and its report.
fn too_wide() -> (Vec<String>, &'static Report) {
    static REPORT: OnceLock<Report> = OnceLock::new();
    let (e, z0, turns) = correct_start();
    let prog = thread_program(e + 0.0068, 1.0, z0, turns, &[]);
    let r = shared(&REPORT, || run(&prog, &setup()));
    (prog, r)
}

/// Two turns of the correct helix, then out to the centre: the upper thread stays uncut.
fn two_turns() -> &'static Report {
    static REPORT: OnceLock<Report> = OnceLock::new();
    let (e, z0, _) = correct_start();
    shared(&REPORT, || {
        run(&thread_program(e, 1.0, z0, 2, &[]), &setup())
    })
}

/// [`nick_program`] with the nick: the program, the nick's line, the stepped-out position and
/// the report.
fn nicked() -> (Vec<String>, String, (f64, f64), &'static Report) {
    static REPORT: OnceLock<Report> = OnceLock::new();
    let (prog, inp, nick, at) = nick_program(true);
    let r = shared(&REPORT, || run(&prog, &inp));
    (prog, nick, at, r)
}

/// The 1-based lines of the thread program's helices.
fn helix_lines(prog: &[String]) -> Vec<usize> {
    (1..=prog.len())
        .filter(|&n| {
            prog.get(n - 1)
                .is_some_and(|l| l.starts_with("G3 ") || l.starts_with("G2 "))
        })
        .collect()
}

/// The thread file's findings of `code`, by line.
fn lines_of(r: &Report, code: &str) -> Vec<usize> {
    let mut v: Vec<usize> = r
        .findings
        .iter()
        .filter(|f| f.code == code && f.file == 1)
        .map(|f| f.line)
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn deepest(r: &Report) -> f64 {
    r.findings
        .iter()
        .filter(|f| f.code == code::GOUGE)
        .filter_map(|f| f.value)
        .fold(0.0, f64::max)
}

/// The axial length of the groove one turn of the correct helix cuts at radius `r` from the
/// hole's axis, as a share of the pitch, from the tooth's own geometry (not the oracle's
/// sweep). The tooth is the disc of crest radius `R = 1.6`, crest half-width `w₀ = 0.0625` and
/// 30° flanks, so a point at distance `ρ ≤ R` from the tool's axis lies within
/// `w₀ + (R − ρ)/√3` of the tooth's centre plane. At helix angle `ψ` from the point the centre
/// plane stands `ψ/2π` pitches higher and `ρ² = r² + e² − 2re·cos ψ`. The groove is the union of
/// those intervals over the `ψ` where `ρ ≤ R`: one interval, whose ends are the extremes of
/// `ψ/2π ± (w₀ + (R − ρ)/√3)`. `ρ` is convex in `ψ` there, so a ternary search finds them.
fn swept_share(r: f64) -> f64 {
    let (e, big_r, w0) = (1.4, 1.6, 0.0625);
    let q = (r * r + e * e - big_r * big_r) / (2.0 * r * e);
    if q >= 1.0 {
        return 0.0;
    }
    let lim = m::acos(q.max(-1.0));
    let half = |psi: f64| {
        let rho = (r * r + e * e - 2.0 * r * e * m::cos(psi)).max(0.0).sqrt();
        w0 + (big_r - rho) / 3f64.sqrt()
    };
    let top = |psi: f64| psi / (2.0 * PI) + half(psi);
    let bottom = |psi: f64| half(psi) - psi / (2.0 * PI);
    let peak = |g: &dyn Fn(f64) -> f64| {
        let (mut a, mut b) = (-lim, lim);
        for _ in 0..200 {
            let (u, v) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
            if g(u) < g(v) {
                a = u;
            } else {
                b = v;
            }
        }
        g(0.5 * (a + b))
    };
    (peak(&top) + peak(&bottom)).min(1.0)
}

/// The volume the bore and the thread remove, as the region's grid holds it, for a bore of
/// radius `rb`: every 0.02 mm cell whose centre lies in the region contributes its area times
/// the length removed along its column. That is the stock's 10 mm inside the bore and 10 swept
/// shares (the column spans ten whole pitches, all cut) in the ring out to the crest's reach.
fn swept_removed(rb: f64) -> f64 {
    let c = 0.02;
    let (lo, hi) = (((CX - 3.2) / c) as i64, ((CX + 3.2) / c) as i64);
    let mut v = 0.0;
    for i in lo..=hi {
        for j in lo..=hi {
            let (x, y) = ((i as f64 + 0.5) * c, (j as f64 + 0.5) * c);
            let r = ((x - CX) * (x - CX) + (y - CY) * (y - CY)).sqrt();
            let share = if r < rb { 1.0 } else { swept_share(r) };
            v += c * c * depth() * share;
        }
    }
    v
}

/// The bore and the ISO groove, `π r₁² L + ∫ 2πr · L · (1 − 2a(r)/P) dr` over the ring, with
/// `a(r)` the half-width of the wall's material at radius `r` (Simpson's rule is exact, the
/// integrand being quadratic).
fn iso_removed() -> f64 {
    let t = m6();
    let (r1, r2, p, l) = (0.5 * t.minor_d(), 3.0, t.pitch, depth());
    let g = |r: f64| {
        let a = p / 8.0 + (r - r1) * (5.0 * p / 16.0) / (r2 - r1);
        2.0 * PI * r * l * (1.0 - 2.0 * a / p)
    };
    PI * r1 * r1 * l + (r2 - r1) / 6.0 * (g(r1) + 4.0 * g(0.5 * (r1 + r2)) + g(r2))
}

#[test]
fn a_correct_internal_thread_passes() {
    correct_internal_thread_passes();
}

/// The full-length case, a 10 mm M6×1 internal thread of 11 turns (the oracle crate is
/// optimised in test builds too). Its time is printed, not asserted: D93 tracks run time.
#[test]
#[allow(clippy::disallowed_methods)]
fn the_full_length_m6_internal_thread_passes_in_bounded_time() {
    DEPTH.with(|d| d.set(10.0));
    let t = std::time::Instant::now();
    correct_internal_thread_passes();
    let took = t.elapsed();
    eprintln!("full-length M6x1 internal: {took:?}");
}

fn correct_internal_thread_passes() {
    let (e, z0, turns) = correct_start();
    let r = run(&thread_program(e, 1.0, z0, turns, &[]), &setup());
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    assert_eq!(r.count(code::SHANK_CONTACT), 0, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    assert_eq!(r.metrics.coverage_pct, 100.0);
    // The region's columns are exact along Z, so the report is the grid sum of the
    // independent sweep, up to two things. The bore's circle is cut as chords, whose sagitta
    // is at most the chord tolerance (`arc_chord_cell_fraction` × `cell_mm` = 0.0025 mm), so
    // the bore's radius lies between the program's (the rounded centre X, 2.4588 mm) less that
    // and the program's. The heights are f32: 1e-5 mm per column over the (6.4 mm / 0.02 mm)²
    // cells.
    let t = tolerances();
    let rb1 = 1.0 + f(0.5 * m6().minor_d() - 1.0 + CX).parse::<f64>().unwrap() - CX;
    let rb0 = rb1 - t.arc_chord_cell_fraction * t.cell_mm;
    let f32_bound = 1e-5 * 0.02 * 0.02 * 320.0 * 320.0;
    let v = r.metrics.removed_volume_mm3;
    let (lo, hi) = (swept_removed(rb0), swept_removed(rb1));
    assert!(
        lo - f32_bound <= v && v <= hi + f32_bound,
        "removed {v} mm³, the grid holds {lo} to {hi} mm³"
    );
    let grid = hi;
    // A disc tooth in a helical groove cuts past its own section on the flanks (the lead
    // angle), here 0.0072 mm deep, under `tol.gouge`: 0.142 mm³ a millimetre of thread more than
    // the ISO groove.
    let excess = grid - iso_removed();
    assert!(
        (0.13 * depth()..0.15 * depth()).contains(&excess),
        "{excess} mm³ over the ISO groove"
    );
}

/// A helix 0.0068 mm wider than the correct one pushes the tooth past `tol.gouge` at every
/// turn; 0.0045 mm wider stays under it. The disc tooth already cuts 0.0072 mm into the flanks
/// on the correct helix (the lead angle), and the depth grows by about half the widening. An
/// independent sweep of the tooth's section in the axial half-plane gives 0.01059 mm and
/// 0.00946 mm; the region measures 0.01060 mm for the first.
#[test]
fn a_flank_gouge_past_the_limit_is_reported_at_each_turn() {
    let (e, z0, turns) = correct_start();
    let (prog, r) = too_wide();
    assert!(!r.pass);
    assert_eq!(
        lines_of(r, code::GOUGE),
        helix_lines(&prog),
        "{:?}",
        blocks(r)
    );
    let d = deepest(r);
    assert!((0.0104..0.0108).contains(&d), "{d}");
    let r = run(&thread_program(e + 0.0045, 1.0, z0, turns, &[]), &setup());
    assert!(r.pass, "{:?}", blocks(&r));
}

/// A lead of 1.001 mm instead of 1 mm drifts the tooth along the flank by 0.001 mm a turn: the
/// gouge passes the limit in the later turns and is reported at those; a lead of 1.0002 mm
/// keeps it under the limit to the end.
#[test]
fn a_wrong_pitch_is_reported_where_the_drift_passes_the_limit() {
    let (e, z0, turns) = correct_start();
    let prog = thread_program(e, 1.001, z0, turns, &[]);
    let r = run(&prog, &setup());
    assert!(!r.pass);
    let found = lines_of(&r, code::GOUGE);
    let helices = helix_lines(&prog);
    assert!(found.contains(helices.last().unwrap()), "{found:?}");
    assert!(!found.contains(&helices[0]), "{found:?}");
    assert!(found.iter().all(|l| helices.contains(l)), "{found:?}");
    let r = run(&thread_program(e, 1.0002, z0, turns, &[]), &setup());
    assert!(r.pass, "{:?}", blocks(&r));
}

/// Five turns, then straight up at the helix radius: the tooth drags through the crests above
/// it, at the retract's line. Backing off to the centre first passes (with the uncut upper
/// thread as leftover, a warning).
#[test]
fn a_tooth_retracted_into_the_wall_above_is_reported_at_the_retract() {
    let (e, z0, _) = correct_start();
    let prog = thread_program(e, 1.0, z0, 2, &["G1 Z2".to_string()]);
    let r = run(&prog, &setup());
    assert!(!r.pass);
    assert_eq!(lines_of(&r, code::GOUGE), vec![line_of(&prog, "G1 Z2")]);
    assert!(deepest(&r) > 0.3, "{}", deepest(&r));
    let r = two_turns();
    assert!(r.pass, "{:?}", blocks(r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 1);
}

/// A tooth that stands out from its neck by 0.9 of the thread depth (`5H/8`) puts the neck
/// 0.054 mm into the crests: the neck meets the wall as the tool moves in and on every turn
/// (`shank_contact`, neck), and it lies inside the part (a gouge). Standing out by 1.02 of
/// the depth clears it.
#[test]
fn a_neck_touching_the_wall_is_reported() {
    let thread_depth = 5.0 / 8.0 * m6().h_fund();
    for (k, fails) in [(0.9, true), (1.02, false)] {
        let neck_d = 2.0 * (1.6 - k * thread_depth);
        let mut inp = setup();
        inp.tools.insert(2, thread_mill_neck(2, neck_d));
        let (e, _, turns) = correct_start();
        let z0 = 0.5 - c0_neck(neck_d) - (depth() + 1.0);
        let prog = thread_program(e, 1.0, z0, turns, &[]);
        let r = run(&prog, &inp);
        assert_eq!(!r.pass, fails, "{k}: {:?}", blocks(&r));
        if fails {
            let entry = line_of(&prog, &format!("G1 X{} F300", f(CX + e)));
            let mut expect = vec![entry];
            expect.extend(helix_lines(&prog));
            assert_eq!(
                lines_of(&r, code::SHANK_CONTACT),
                expect,
                "{:?}",
                blocks(&r)
            );
            assert!(
                r.findings
                    .iter()
                    .any(|f| f.code == code::SHANK_CONTACT && f.message.contains("neck")),
                "{:?}",
                blocks(&r)
            );
            assert!(r.count(code::GOUGE) > 0, "{:?}", blocks(&r));
        }
    }
}

/// The bore of a blind hole, T1's file: as [`bore`] to the floor at `-hd`.
fn blind_bore(hd: f64) -> Vec<String> {
    let r1 = 0.5 * m6().minor_d() - 1.0;
    program(&[
        format!("G0 X{} Y{}", f(CX), f(CY)),
        "G0 Z1".to_string(),
        format!("G1 Z{} F300", f(-hd)),
        format!("G1 X{} F300", f(CX + r1)),
        format!("G3 X{} Y{} I{} J0", f(CX + r1), f(CY), f(-r1)),
        format!("G1 X{}", f(CX)),
        "G0 Z5".to_string(),
    ])
}

/// A blind M6 thread to −2 in a hole drilled to −4: its spec and input.
fn blind() -> (ThreadSpec, VerifyInput) {
    let spec = ThreadSpec { z_lo: -2.0, ..m6() };
    let mut inp = setup();
    inp.part = block_with_blind_hole(0.5 * m6().minor_d(), 4.0);
    // The block is 10 mm thick whatever the suite's plate.
    inp.stock = pathcraft_oracle::StockShape::Box {
        min: Vec3::new(0.0, 0.0, -10.0),
        max: Vec3::new(20.0, 20.0, 0.0),
    };
    (spec, inp)
}

/// A blind M6 thread to −2 in a hole drilled to −4. Starting the tooth's centre at −1.5 (one
/// turn's runout above the thread's end) passes: the groove's uncut start lies within one
/// pitch of the end, in the runout band (D103), and is excused, with no leftover warning.
/// (The programs are separate tests, so they run side by side.)
#[test]
fn a_helix_ending_above_a_blind_threads_end_passes() {
    let (spec, inp) = blind();
    let ok = thread_program(1.4, 1.0, -1.5 - c0(), 2, &[]);
    let r = run_files(&blind_bore(4.0), &ok, &inp, spec);
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
}

/// The blind thread, the helix started a quarter turn later (in at 90°, the tooth's centre at
/// −1.25, on the same screw): the groove left uncut reaches a quarter pitch past the runout
/// band (−2 to −1), and that leftover is still reported, above the band.
#[test]
fn leftover_past_a_blind_threads_runout_band_is_reported() {
    let (spec, inp) = blind();
    let e = 1.4;
    let z0 = -1.25 - c0();
    let mut b = vec![
        format!("G0 X{} Y{}", f(CX), f(CY)),
        format!("G0 Z{}", f(z0 + 1.0)),
        format!("G1 Z{} F300", f(z0)),
        format!("G1 Y{} F300", f(CY + e)),
    ];
    for k in 1..=2 {
        b.push(format!(
            "G3 X{} Y{} Z{} I0 J{}",
            f(CX),
            f(CY + e),
            f(z0 + f64::from(k)),
            f(-e)
        ));
    }
    b.push(format!("G1 Y{}", f(CY)));
    b.push("G0 Z5".to_string());
    let late = program(&b);
    let r = run_files(&blind_bore(4.0), &late, &inp, spec);
    assert!(r.pass, "{:?}", blocks(&r));
    let left: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.code == code::UNEXPECTED_LEFTOVER)
        .collect();
    assert_eq!(left.len(), 1, "{:?}", r.findings);
    let z = left[0].at.unwrap()[2];
    assert!(z > -1.0 && z <= -0.75 + 1e-6, "{z}");
}

/// The blind thread's runout band excuses leftover only: a quarter turn of a helix 0.0068 mm
/// too wide (a flank gouge of 0.0106 mm, just past `tol.gouge`), the tooth's centre from −1.5
/// at 0° to −1.25 at 90° on the thread's screw, is a gouge, found inside the band (−2 to −1).
/// It starts at −1.5 because that is the lowest a full tooth can start: below it the tooth
/// cuts the plain bore under the thread's end, which is a real gouge of its own.
#[test]
fn a_gouge_in_a_blind_threads_runout_band_is_reported() {
    let (spec, inp) = blind();
    let e = 1.4 + 0.0068;
    let z0 = -1.5 - c0();
    let wide = program(&[
        format!("G0 X{} Y{}", f(CX), f(CY)),
        format!("G0 Z{}", f(z0 + 1.0)),
        format!("G1 Z{} F300", f(z0)),
        format!("G1 X{} F300", f(CX + e)),
        format!(
            "G3 X{} Y{} Z{} I{} J0",
            f(CX),
            f(CY + e),
            f(z0 + 0.25),
            f(-e)
        ),
        format!("G1 X{} Y{}", f(CX), f(CY)),
        "G0 Z5".to_string(),
    ]);
    let r = run_files(&blind_bore(4.0), &wide, &inp, spec);
    assert!(!r.pass);
    let helix = helix_lines(&wide)[0];
    let gouges: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.code == code::GOUGE)
        .collect();
    assert!(gouges.iter().any(|g| g.line == helix), "{:?}", blocks(&r));
    for g in gouges {
        let z = g.at.unwrap()[2];
        assert!((-2.0..=-1.0).contains(&z), "{z}: {:?}", blocks(&r));
    }
}

/// An end with no material beyond it has no band: the same M6 thread to −2, but through a block
/// only 2 mm thick, its end at the block's bottom. Started one turn's runout above the end, as
/// in [`a_helix_ending_above_a_blind_threads_end_passes`], its uncut groove is leftover, a
/// warning, within one pitch of the end.
#[test]
fn a_thread_ending_in_air_has_no_runout_band() {
    let spec = ThreadSpec { z_lo: -2.0, ..m6() };
    let mut inp = setup();
    inp.part = block_with_hole(0.5 * m6().minor_d(), 2.0);
    inp.stock = pathcraft_oracle::StockShape::Box {
        min: Vec3::new(0.0, 0.0, -2.0),
        max: Vec3::new(20.0, 20.0, 0.0),
    };
    let ok = thread_program(1.4, 1.0, -1.5 - c0(), 2, &[]);
    let r = run_files(&blind_bore(2.5), &ok, &inp, spec);
    assert!(r.pass, "{:?}", blocks(&r));
    let left: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.code == code::UNEXPECTED_LEFTOVER)
        .collect();
    assert_eq!(left.len(), 1, "{:?}", r.findings);
    let z = left[0].at.unwrap()[2];
    assert!((-2.0..=-1.0).contains(&z), "{z}");
}

/// The blind thread above, the tooth started two turns lower: the helix runs past the thread's
/// depth, so the tooth cuts the plain bore below −2, a gouge at the move in and the helices
/// that go there, none later.
#[test]
fn a_helix_over_running_a_blind_thread_is_reported() {
    let (spec, inp) = blind();
    let e = 1.4;
    let over = thread_program(e, 1.0, -3.5 - c0(), 4, &[]);
    let r = run_files(&blind_bore(4.0), &over, &inp, spec);
    assert!(!r.pass);
    let found = lines_of(&r, code::GOUGE);
    let helices = helix_lines(&over);
    let entry = line_of(&over, &format!("G1 X{} F300", f(CX + e)));
    assert_eq!(found[..2], [entry, helices[0]], "{:?}", blocks(&r));
    assert!(
        found
            .iter()
            .all(|l| *l == entry || helices[..3].contains(l)),
        "{:?}",
        blocks(&r)
    );
}

/// The thread from the top down, climbing (G2): in above the part with the tooth's centre on
/// the root at +0.5, `turns` turns of lead 1 down, out to the centre.
fn thread_program_down(e: f64, turns: u32) -> Vec<String> {
    let z0 = 0.5 - c0();
    let mut b = vec![
        format!("G0 X{} Y{}", f(CX), f(CY)),
        format!("G0 Z{}", f(z0 + 1.0)),
        format!("G1 Z{} F300", f(z0)),
        format!("G1 X{} F300", f(CX + e)),
    ];
    for k in 1..=turns {
        b.push(format!(
            "G2 X{} Y{} Z{} I{} J0",
            f(CX + e),
            f(CY),
            f(z0 - k as f64),
            f(-e)
        ));
    }
    b.push(format!("G1 X{}", f(CX)));
    b.push("G0 Z5".to_string());
    program(&b)
}

/// A descending helix is a ramp: the thread mill needs a `max_ramp_angle` at or above the
/// helix's angle, `atan(P / 2πe)` = 6.49° here. Without one every helix is `ramp_angle`; at
/// 6.5° the program passes, at 6.4° it does not. The ascending program never descends.
#[test]
fn a_descending_thread_needs_the_ramp_angle() {
    let prog = thread_program_down(1.4, depth() as u32 + 1);
    let helix = m::atan(1.0 / (2.0 * PI * 1.4)) * 180.0 / PI;
    assert!((6.48..6.5).contains(&helix));
    for (limit, passes) in [(None, false), (Some(6.4), false), (Some(6.5), true)] {
        let mut inp = setup();
        let mut t = thread_mill(2);
        t.max_ramp_angle = limit;
        inp.tools.insert(2, t);
        let r = run(&prog, &inp);
        assert_eq!(r.pass, passes, "{limit:?}: {:?}", blocks(&r));
        assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
        if !passes {
            assert_eq!(
                lines_of(&r, code::RAMP_ANGLE),
                helix_lines(&prog),
                "{:?}",
                blocks(&r)
            );
        }
    }
}

/// The heightmap is not cut by a thread mill (oracle.md §2c): it keeps the groove's columns at
/// the crest material above them. A rapid of the bore's end mill at −5, 1.6 mm out from the
/// axis after the thread is cut, passes over the groove but through the crests above it, and
/// is reported, as is the rapid up from there; the same rapids at the axis are not.
#[test]
fn a_rapid_over_an_undercut_groove_meets_the_crests_above() {
    let (e, z0, turns) = correct_start();
    let thread = thread_program(e, 1.0, z0, turns, &[]);
    let inp = setup();
    for (dx, hits) in [(1.6, true), (0.0, false)] {
        let after = program(&[
            format!("G0 X{} Y{}", f(CX), f(CY)),
            format!("G0 Z{}", f(-0.5 * depth())),
            format!("G0 X{}", f(CX + dx)),
            "G0 Z5".to_string(),
        ]);
        let files = [
            ProgramFile {
                name: "bore".into(),
                text: text(&bore()),
                tool: Some(1),
            },
            ProgramFile {
                name: "thread".into(),
                text: text(&thread),
                tool: Some(2),
            },
            ProgramFile {
                name: "after".into(),
                text: text(&after),
                tool: Some(1),
            },
        ];
        let r = verify_threads(&files, &inp, None, &[m6()], &Cancel::never())
            .unwrap()
            .0;
        let at: Vec<usize> = r
            .findings
            .iter()
            .filter(|f| f.code == code::RAPID_CONTACT && f.file == 2)
            .map(|f| f.line)
            .collect();
        if hits {
            let out = line_of(&after, &format!("G0 X{}", f(CX + dx)));
            assert_eq!(at, vec![out, out + 1], "{:?}", blocks(&r));
        } else {
            assert!(at.is_empty(), "{:?}", blocks(&r));
        }
    }
}

/// A stud of radius `r` from z = −10 to 0 at (CX, CY): an inscribed 256-gon prism, so that the
/// mesh never claims material outside the true cylinder.
fn stud(r: f64) -> Mesh {
    let n = 256usize;
    let mut verts = Vec::new();
    for z in [0.0, -depth()] {
        for k in 0..n {
            let th = 2.0 * PI * k as f64 / n as f64;
            verts.push(Vec3::new(CX + r * m::cos(th), CY + r * m::sin(th), z));
        }
    }
    verts.push(Vec3::new(CX, CY, 0.0));
    verts.push(Vec3::new(CX, CY, -depth()));
    let (t, b, tc, bc) = (0, n, 2 * n, 2 * n + 1);
    let q = |a: usize| a as u32;
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for k in 0..n {
        let k1 = (k + 1) % n;
        tris.push([q(tc), q(t + k), q(t + k1)]);
        tris.push([q(bc), q(b + k1), q(b + k)]);
        tris.push([q(b + k), q(b + k1), q(t + k1)]);
        tris.push([q(b + k), q(t + k1), q(t + k)]);
    }
    Mesh::new(verts, tris).unwrap()
}

/// A single-form thread mill of crest diameter `d`, crest flat `flat`, neck `neck_d` and shank
/// `shank_d`, ramping at up to `ramp` degrees.
fn mill(d: f64, flat: f64, neck_d: f64, shank_d: f64) -> Tool {
    let mut t = thread_mill(2);
    t.cutter = Cutter::ThreadMill {
        d,
        form_angle: 60.0,
        crest_flat: Some(flat),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d,
        neck_len: 15.0,
    };
    t.shank_d = shank_d;
    t
}

/// An ISO thread of major diameter `major` and pitch `p`, internal (in a through hole bored by
/// T1, a 2 mm end mill) or external (on a stud in a box of stock that T1 clears on a circle just
/// outside the major diameter), cut by `tool` from below the stock to above it, ascending. The
/// helix is the correct one: radius `D/2 − R` inside or `D₁/2 + R` outside, the tooth's centre
/// on the root's middle (phase `P/2` inside, 0 outside) at angle 0, moved `deeper` mm into the
/// wall.
fn thread_case(major: f64, p: f64, kind: ThreadKind, tool: Tool, deeper: f64) -> Report {
    let crest = pathcraft_oracle::thread::basic_crest_d(major, p, kind);
    let (drawn, blank) = match kind {
        ThreadKind::Internal => (0.5 * crest, 0.5 * crest),
        ThreadKind::External => (0.5 * crest, 0.5 * crest + 0.003),
    };
    thread_case_blank(major, p, kind, tool, deeper, drawn, blank, crest)
}

/// [`thread_case`] on a blank drawn at radius `drawn` (the part's bore or stud), which T1 bores
/// or turns to radius `blank`, the thread's crest at diameter `crest` (the reference's, D116).
#[allow(clippy::too_many_arguments)]
fn thread_case_blank(
    major: f64,
    p: f64,
    kind: ThreadKind,
    tool: Tool,
    deeper: f64,
    drawn: f64,
    blank: f64,
    crest: f64,
) -> Report {
    let root = pathcraft_oracle::thread::basic_root_d(major, p, kind);
    thread_case_root(major, p, kind, tool, deeper, drawn, blank, crest, root)
}

/// [`thread_case_blank`] with the deepest root at diameter `root` (D116 (c)).
#[allow(clippy::too_many_arguments)]
fn thread_case_root(
    major: f64,
    p: f64,
    kind: ThreadKind,
    tool: Tool,
    deeper: f64,
    drawn: f64,
    blank: f64,
    crest: f64,
    root: f64,
) -> Report {
    let spec = ThreadSpec {
        crest_d: crest,
        root_d: root,
        major_d: major,
        pitch: p,
        kind,
        ..m6()
    };
    let (r1, r2) = (0.5 * spec.minor_d(), 0.5 * major);
    let Cutter::ThreadMill {
        d,
        crest_flat,
        crest_r,
        neck_d,
        ..
    } = tool.cutter
    else {
        unreachable!()
    };
    let big_r = 0.5 * d;
    let t30 = m::tan(PI / 6.0);
    // e: the flank's axial distance from the centre plane at the crest radius.
    let e_crest = match (crest_flat, crest_r) {
        (Some(w), _) => 0.5 * w,
        (None, Some(rc)) => rc * ((1.0 + t30 * t30).sqrt() - t30),
        (None, None) => unreachable!(),
    };
    let c0 = e_crest + (big_r - 0.5 * neck_d) * t30;
    let (part, smin, smax, t1_prog, e, phase) = match kind {
        ThreadKind::Internal => (
            block_with_hole(drawn, depth()),
            Vec3::new(0.0, 0.0, -depth()),
            Vec3::new(20.0, 20.0, 0.0),
            program(&[
                format!("G0 X{} Y{}", f(CX), f(CY)),
                "G0 Z1".to_string(),
                format!("G1 Z{} F300", f(-depth() - 0.5)),
                format!("G1 X{} F300", f(CX + blank - 1.0)),
                format!(
                    "G3 X{} Y{} I{} J0",
                    f(CX + blank - 1.0),
                    f(CY),
                    f(1.0 - blank)
                ),
                format!("G1 X{}", f(CX)),
                "G0 Z5".to_string(),
            ]),
            r2 - big_r + deeper,
            0.5 * p,
        ),
        ThreadKind::External => {
            let rc = blank + 1.0;
            (
                stud(drawn),
                Vec3::new(CX - r2, CY - r2, -depth()),
                Vec3::new(CX + r2, CY + r2, 0.0),
                program(&[
                    format!("G0 X{} Y{}", f(CX + rc), f(CY)),
                    format!("G1 Z{} F300", f(-depth() - 0.5)),
                    format!("G3 X{} Y{} I{} J0", f(CX + rc), f(CY), f(-rc)),
                    "G0 Z5".to_string(),
                ]),
                r1 + big_r - deeper,
                0.0,
            )
        }
    };
    // From one pitch below the stock to one above it, in whole turns.
    let start = phase - p * ((depth() + p + phase) / p).ceil();
    let turns = ((p - start) / p).ceil() as u32 + 1;
    let tip = start - c0;
    let away = match kind {
        ThreadKind::Internal => CX,
        ThreadKind::External => CX + e + 2.0,
    };
    let mut b = vec![
        format!("G0 X{} Y{}", f(away), f(CY)),
        "G0 Z1".to_string(),
        format!("G1 Z{} F300", f(tip)),
        format!("G1 X{} F300", f(CX + e)),
    ];
    for k in 1..=turns {
        b.push(format!(
            "G3 X{} Y{} Z{} I{} J0",
            f(CX + e),
            f(CY),
            f(tip + k as f64 * p),
            f(-e)
        ));
    }
    b.push(format!("G1 X{}", f(away)));
    b.push("G0 Z5".to_string());
    let thread = program(&b);
    let mut inp = input(part, smin, smax);
    let mut t1 = flat_tool(1, 2.0);
    t1.flute_length = 15.0;
    t1.shank_d = 2.0;
    inp.tools.insert(1, t1);
    inp.tools.insert(2, tool);
    run_files(&t1_prog, &thread, &inp, spec)
}

/// The correct M6×1 and M3×0.5 threads, internal and external, pass: no gouge, no contact, no
/// leftover, the region covering every column. Each tool's own lead-angle interference stays
/// under `tol.gouge` (an independent sweep gives 0.0072, 0.0064, 0.0030 and 0.0022 mm).
#[test]
fn correct_m6_and_m3_threads_pass_inside_and_out() {
    let cases = [
        (6.0, 1.0, ThreadKind::Internal, mill(3.2, 0.125, 2.0, 4.0)),
        (3.0, 0.5, ThreadKind::Internal, mill(2.0, 0.0625, 1.4, 3.0)),
        (6.0, 1.0, ThreadKind::External, mill(3.2, 0.25, 2.0, 4.0)),
        (3.0, 0.5, ThreadKind::External, mill(3.2, 0.125, 2.0, 4.0)),
    ];
    for (major, p, kind, tool) in cases {
        let r = thread_case(major, p, kind, tool, 0.0);
        let name = format!("M{major}×{p} {kind:?}");
        assert!(r.pass, "{name}: {:?}", blocks(&r));
        assert_eq!(r.count(code::GOUGE), 0, "{name}");
        assert_eq!(r.count(code::SHANK_CONTACT), 0, "{name}");
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{name}: {:?}",
            r.findings
        );
        assert_eq!(r.metrics.coverage_pct, 100.0, "{name}");
    }
}

/// The blanks of D116: an M6×1 hole drawn at 5.05 mm, above `D₁` = 4.917 (a 6H nut's minor
/// diameter is 4.917–5.153), and a stud drawn at 5.90 mm, below `D` (a 6g bolt's major diameter
/// is 5.794–5.974). Each with its tool from `correct_m6_and_m3_threads_pass_inside_and_out`,
/// its drawn radius and the crest the reference derives: `max(D₁, drawn)` in the hole,
/// `min(D, drawn)` around the stud.
fn drawn_blanks() -> [(ThreadKind, Tool, f64, f64); 2] {
    let d1 = pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, ThreadKind::Internal);
    [
        (
            ThreadKind::Internal,
            mill(3.2, 0.125, 2.0, 4.0),
            0.5 * 5.05,
            5.05f64.max(d1),
        ),
        (
            ThreadKind::External,
            mill(3.2, 0.25, 2.0, 4.0),
            0.5 * 5.90,
            5.90f64.min(6.0),
        ),
    ]
}

/// D116: a blank made to its tolerance class is no gouge. The thread's crest ends at the drawn
/// diameter, so a hole bored above `D₁` and a stud turned below `D`, then threaded, pass. With
/// the crest at the basic profile's `D₁` or `D` instead, the same programs gouge it: the bore
/// and the turning removed crest material the drawing does not have.
#[test]
fn a_blank_drawn_within_its_tolerance_class_is_no_gouge() {
    for (kind, tool, drawn, crest) in drawn_blanks() {
        let blank = match kind {
            ThreadKind::Internal => drawn,
            ThreadKind::External => drawn + 0.003,
        };
        let r = thread_case_blank(6.0, 1.0, kind, tool.clone(), 0.0, drawn, blank, crest);
        assert!(r.pass, "{kind:?}: {:?}", blocks(&r));
        assert_eq!(r.count(code::GOUGE), 0, "{kind:?}");
        let basic = pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, kind);
        let r = thread_case_blank(6.0, 1.0, kind, tool, 0.0, drawn, blank, basic);
        assert!(!r.pass, "{kind:?} with the basic crest");
        assert!(
            deepest(&r) > tolerances().gouge_mm,
            "{kind:?}: {}",
            deepest(&r)
        );
    }
}

/// D116 relaxes the crest only to the drawing: a bore or turning that cuts past the drawn crest
/// by `tol.gouge` + 0.002 mm is still a gouge, reported above `tol.gouge` (a bore's arc, cut as
/// chords, a little deeper); by half `tol.gouge` it is not (the arc's chord allowance, about
/// 0.0025 mm on the bore, still keeps it under).
#[test]
fn a_cut_past_the_drawn_crest_is_still_a_gouge() {
    let g = tolerances().gouge_mm;
    for (kind, tool, drawn, crest) in drawn_blanks() {
        let past = |by: f64| {
            let blank = match kind {
                ThreadKind::Internal => drawn + by,
                ThreadKind::External => drawn - by,
            };
            thread_case_blank(6.0, 1.0, kind, tool.clone(), 0.0, drawn, blank, crest)
        };
        let r = past(g + 0.002);
        assert!(!r.pass, "{kind:?}");
        let d = deepest(&r);
        assert!((g..2.0 * g).contains(&d), "{kind:?}: {d}: {:?}", blocks(&r));
        let r = past(0.5 * g);
        assert_eq!(r.count(code::GOUGE), 0, "{kind:?}: {:?}", blocks(&r));
    }
}

/// The M6×1 limits proposed for D116 (c), as the reference states them: a nut's root up to
/// `D + H/4`, where the flanks meet, and a bolt's down to `d₃ = D₁ − H/6`; on the radius `H/8`
/// past `D/2` and `H/12` below `D₁/2`.
fn root_limit(kind: ThreadKind) -> (f64, f64) {
    let h = 0.75f64.sqrt();
    let d1 = pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, ThreadKind::Internal);
    match kind {
        ThreadKind::Internal => (6.0 + 0.25 * h, h / 8.0),
        ThreadKind::External => (d1 - h / 6.0, h / 12.0),
    }
}

/// M6×1 with a partial-profile mill whose flanks lie on the thread's flanks and whose crest
/// stands `past` mm beyond the basic root (radially): its crest flat is the groove's width
/// there, `P/8 − 2·past/√3` in a nut, `P/4 − 2·past/√3` on a bolt. Where that width would be
/// below 0 the tooth is sharp, and its flanks stand past the thread's by the rest. Its neck,
/// 1.6 mm, clears the crests that deep. The thread's deepest root is at diameter `root`.
fn deep_root_case(kind: ThreadKind, past: f64, root: f64) -> Report {
    let flat = match kind {
        ThreadKind::Internal => 0.125,
        ThreadKind::External => 0.25,
    } - 2.0 * past / 3f64.sqrt();
    let tool = mill(3.2, flat.max(0.0), 1.6, 4.0);
    let crest = pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, kind);
    let (drawn, blank) = match kind {
        ThreadKind::Internal => (0.5 * crest, 0.5 * crest),
        ThreadKind::External => (0.5 * crest, 0.5 * crest + 0.003),
    };
    thread_case_root(6.0, 1.0, kind, tool, past, drawn, blank, crest, root)
}

/// D116 (c): a root cut deeper than basic, to within 0.002 mm of its limit, is no gouge and
/// leaves no leftover, inside and out. With the basic root the same programs gouge it.
#[test]
fn a_root_deeper_than_basic_within_its_limit_is_no_gouge() {
    for kind in [ThreadKind::Internal, ThreadKind::External] {
        let (root, depth) = root_limit(kind);
        let r = deep_root_case(kind, depth - 0.002, root);
        assert!(r.pass, "{kind:?}: {:?}", blocks(&r));
        assert_eq!(r.count(code::GOUGE), 0, "{kind:?}");
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{kind:?}: {:?}",
            r.findings
        );
        // Every column is covered, but `100·a/a` need not round to 100 exactly.
        let cov = r.metrics.coverage_pct;
        assert!((cov - 100.0).abs() < 1e-12, "{kind:?}: {cov}");
        let basic = pathcraft_oracle::thread::basic_root_d(6.0, 1.0, kind);
        let r = deep_root_case(kind, depth - 0.002, basic);
        assert!(!r.pass, "{kind:?} with the basic root");
        assert!(
            deepest(&r) > tolerances().gouge_mm,
            "{kind:?}: {}",
            deepest(&r)
        );
    }
}

/// D116 (c) relaxes the root only to its limit. A root `tol.gouge` + 0.002 mm past it is a
/// gouge of about that depth, reported above `tol.gouge`: a bolt's below `d₃`, and a nut's past
/// the point where its flanks meet (a sharp tooth there; its flanks stand half that into the
/// thread's).
#[test]
fn a_root_past_its_limit_is_still_a_gouge() {
    let g = tolerances().gouge_mm;
    for kind in [ThreadKind::External, ThreadKind::Internal] {
        let (root, depth) = root_limit(kind);
        let r = deep_root_case(kind, depth + g + 0.002, root);
        assert!(!r.pass, "{kind:?}");
        let d = deepest(&r);
        assert!((g..2.0 * g).contains(&d), "{kind:?}: {d}: {:?}", blocks(&r));
    }
}

/// A single-form thread mill with a rounded crest of radius `crest_r`.
fn mill_round(d: f64, crest_r: f64, neck_d: f64, shank_d: f64) -> Tool {
    let mut t = mill(d, 0.0, neck_d, shank_d);
    if let Cutter::ThreadMill {
        crest_flat,
        crest_r: r,
        ..
    } = &mut t.cutter
    {
        *crest_flat = None;
        *r = Some(crest_r);
    }
    t
}

/// A rounded crest the radius `H/4` touches an external M6×1 thread's root flat at its middle,
/// its flanks on the thread's: it cannot reach the root's corners, about 0.033 mm deep (past
/// `tol.leftover`), and they are not leftover (oracle.md §2c item 5, M5.52). The excuse goes
/// no further than the tooth's reach: the same tooth 0.023 mm shallow leaves 0.023 mm on the
/// root's middle, which it could have reached, and that is reported just past `tol.leftover`
/// (0.02 mm, times cos λ₁ = 0.998); 0.018 mm shallow is under it.
#[test]
fn a_rounded_crest_leaves_only_the_root_corners_it_cannot_reach() {
    let rc = 0.25 * 0.75f64.sqrt();
    let case = |deeper: f64| {
        thread_case(
            6.0,
            1.0,
            ThreadKind::External,
            mill_round(3.2, rc, 2.0, 4.0),
            deeper,
        )
    };
    let r = case(0.0);
    assert!(r.pass, "{:?}", blocks(&r));
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
    assert_eq!(r.metrics.coverage_pct, 100.0);
    let r = case(-0.023);
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    let left: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.code == code::UNEXPECTED_LEFTOVER)
        .collect();
    assert_eq!(left.len(), 1, "{:?}", r.findings);
    let v = left[0].value.unwrap();
    assert!((0.0201..0.0235).contains(&v), "{v}");
    let r = case(-0.018);
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{:?}", r.findings);
}

/// The external case is judged too: its helix 0.02 mm too close to the axis is a gouge.
#[test]
fn an_external_thread_cut_too_deep_is_a_gouge() {
    let r = thread_case(
        6.0,
        1.0,
        ThreadKind::External,
        mill(3.2, 0.25, 2.0, 4.0),
        0.02,
    );
    assert!(!r.pass);
    let d = deepest(&r);
    assert!((0.01..0.03).contains(&d), "{d}: {:?}", blocks(&r));
}

/// A faulty program ends with its findings in bounded work: the tooth half a pitch off cuts
/// the crests on the way in and on every turn, and the distance searches stay within their
/// evaluation budget (never passed here, so no `unsupported`). The time is printed, not
/// asserted: D93 tracks run time.
#[test]
#[allow(clippy::disallowed_methods)]
fn a_thread_half_a_pitch_off_ends_in_bounded_time() {
    let (e, z0, turns) = correct_start();
    let prog = thread_program(e, 1.0, z0 + 0.5, turns, &[]);
    let t = std::time::Instant::now();
    let r = run(&prog, &setup());
    let took = t.elapsed();
    let mut expect = vec![line_of(&prog, &format!("G1 X{} F300", f(CX + e)))];
    expect.extend(helix_lines(&prog));
    assert_eq!(lines_of(&r, code::GOUGE), expect, "{:?}", blocks(&r));
    assert_eq!(r.count(code::UNSUPPORTED), 0, "{:?}", blocks(&r));
    assert!(deepest(&r) > 0.3, "{}", deepest(&r));
    eprintln!("half a pitch off: {took:?}");
}

/// The thread region's rays run in parallel (oracle.md §2c item 2), and the report is the same
/// on one thread and on four, finding for finding and metric for metric, for a program with
/// gouges at every turn.
#[test]
fn the_report_is_the_same_on_one_thread_and_on_four() {
    let (e, z0, turns) = correct_start();
    let prog = thread_program(e + 0.0068, 1.0, z0, turns, &[]);
    let one = pathcraft_oracle::par::with_threads(1, || run(&prog, &setup())).unwrap();
    let four = pathcraft_oracle::par::with_threads(4, || run(&prog, &setup())).unwrap();
    assert!(!one.pass);
    assert_eq!(format!("{one:?}"), format!("{four:?}"));
}

/// A sideways gouge the Z columns cannot see (oracle.md §2c item 5): after two turns the tooth
/// (its crest narrower than the root) follows the helix a further 45° and steps 0.0108 mm out
/// along that direction and back. The
/// nick past the root cylinder (r₂ = 3 mm) is a thin crescent whose part deeper than
/// `tol.gouge`, around its deepest point 0.0108 mm past r₂ at 45°, holds no column centre
/// (checked below on the program's own rounded coordinates), so no Z column sees a gouge; the
/// X and Y rays cross it and report the gouge at the step's line.
#[test]
fn a_sideways_nick_between_the_z_columns_is_reported_by_the_horizontal_rays() {
    let (prog, nick, (cx, cy), r) = nicked();
    // No column centre lies where the nick is deeper than `tol.gouge`: inside the tooth's crest
    // disc at the stepped-out position and more than 0.01 mm beyond r₂ (the crescent's shallow
    // ends along the cylinder hold columns, but not deep enough to be a gouge).
    let c = 0.02;
    for i in 590..630 {
        for j in 590..630 {
            let (x, y) = ((i as f64 + 0.5) * c, (j as f64 + 0.5) * c);
            let in_disc = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt() <= 1.6;
            let past = ((x - CX) * (x - CX) + (y - CY) * (y - CY)).sqrt() > 3.0 + 0.01;
            assert!(
                !(in_disc && past),
                "column ({x}, {y}) lies in the nick's gouge"
            );
        }
    }
    assert!(!r.pass);
    assert_eq!(
        lines_of(r, code::GOUGE),
        vec![line_of(&prog, &nick)],
        "{:?}",
        blocks(r)
    );
    let d = deepest(r);
    assert!((0.0104..=0.0109).contains(&d), "{d}");
}

/// The program of the sideways nick: two turns, the tooth (its crest 0.10 mm wide, narrower than
/// the root's 0.125 mm, so its flanks stand about 0.011 mm off the thread's) then follows the
/// helix a further 45° and, with `nick`, steps 0.0108 mm out along that direction and back.
/// Returns the program, the input, the nick's line and the stepped-out position.
fn nick_program(nick: bool) -> (Vec<String>, VerifyInput, String, (f64, f64)) {
    let mut inp = setup();
    inp.tools.insert(2, mill(3.2, 0.10, 2.0, 4.0));
    let e = 1.4;
    let z0 = 0.5 - (0.05 + 0.6 * m::tan(PI / 6.0)) - (depth() + 1.0);
    let (c45, s45) = (m::cos(PI / 4.0), m::sin(PI / 4.0));
    let delta = 0.0108;
    let mut prog = thread_program(e, 1.0, z0, 2, &[]);
    // Before the program's exit: the partial turn and the nick.
    let exit = prog
        .iter()
        .position(|l| *l == format!("G1 X{}", f(CX)))
        .unwrap();
    let z1 = z0 + 2.0 + 0.125;
    let at = |r: f64| (f(CX + r * c45), f(CY + r * s45));
    let (ax, ay) = at(e);
    let (nx, ny) = at(e + delta);
    let step = format!("G1 X{nx} Y{ny}");
    let mut moves = vec![format!("G3 X{ax} Y{ay} Z{} I{} J0", f(z1), f(-e))];
    if nick {
        moves.push(step.clone());
        moves.push(format!("G1 X{ax} Y{ay}"));
    }
    moves.push(format!("G1 Y{}", f(CY)));
    prog.splice(exit..exit, moves);
    let p = (nx.parse::<f64>().unwrap(), ny.parse::<f64>().unwrap());
    (prog, inp, step, p)
}

/// A gouge at a ring's edge, seen only by the X and Y rays (review of #459): the nick's
/// crescent lies just past r₂, and the rays' removed stretches run from the root inside the ring
/// into the mesh's material outside it; each side of the edge is decided on its own. The nick is
/// reported, and the columns in which it passes `tol.gouge` are uncovered: coverage drops by
/// five columns against the same program without the nick. (The unit test
/// `a_ray_uncovers_every_cell_its_gouge_passes_the_limit_in` checks one ray's cells.)
#[test]
fn a_gouge_at_a_ring_edge_uncovers_every_column_it_reaches() {
    let (prog, nick, _, with) = nicked();
    assert_eq!(lines_of(with, code::GOUGE), vec![line_of(&prog, &nick)]);
    let (prog, inp, _, _) = nick_program(false);
    let without = run(&prog, &inp);
    assert_eq!(without.count(code::GOUGE), 0, "{:?}", blocks(&without));
    // The stock is 20 × 20 mm; a column is 0.02 × 0.02 mm.
    let drop = (without.metrics.coverage_pct - with.metrics.coverage_pct) / 100.0 * 400.0 / 4e-4;
    eprintln!("columns uncovered by the nick: {drop}");
    assert!((4.5..60.0).contains(&drop), "{drop}");
}

/// Cells of the thread region outside the stock's XY are no columns (review of #459, B3c):
/// coverage counts the stock alone. An external thread 0.05 mm shallow leaves leftover over the
/// ring; the coverage is then the stock's area less the leftover area, within the cells along
/// the stock's edge, where the main grid and the region meet.
#[test]
fn coverage_counts_no_region_cell_outside_the_stock() {
    let r = thread_case(
        6.0,
        1.0,
        ThreadKind::External,
        mill(3.2, 0.25, 2.0, 4.0),
        -0.05,
    );
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
    let area: f64 = r
        .findings
        .iter()
        .filter(|f| f.code == code::UNEXPECTED_LEFTOVER)
        .filter_map(|f| {
            let m = f.message.split(": ").nth(1)?;
            m.split(" mm²").next()?.trim().parse::<f64>().ok()
        })
        .sum();
    assert!(area > 1.0, "{area}: {:?}", blocks(&r));
    // The stock is the stud's bounding square, 6 × 6 mm.
    let expect = 100.0 * (1.0 - area / 36.0);
    eprintln!("coverage {} %, expected {expect} %", r.metrics.coverage_pct);
    assert!(
        (r.metrics.coverage_pct - expect).abs() < 0.5,
        "{} against {expect}",
        r.metrics.coverage_pct
    );
}

/// Coverage and leftover count every column (review of #459): a gouged column is not
/// covered, and every column with leftover past the limit counts toward the leftover area,
/// not only those past the worst found before it (a stretch of leftover ends on the part's
/// surface, where its distance is 0, so only its interior passes the limit). Two turns leave
/// the upper part of the groove uncut over the whole ring, so the leftover area is nearly the
/// ring's.
#[test]
fn coverage_and_leftover_area_count_every_column() {
    let (_, r) = too_wide();
    assert!(r.count(code::GOUGE) > 0);
    assert!(r.metrics.coverage_pct < 100.0, "{}", r.metrics.coverage_pct);
    let r = two_turns();
    assert!(r.pass, "{:?}", blocks(r));
    let r1 = 0.5 * m6().minor_d();
    let ring = PI * (9.0 - r1 * r1);
    let area: f64 = r
        .findings
        .iter()
        .filter(|f| f.code == code::UNEXPECTED_LEFTOVER)
        .filter_map(|f| {
            let m = f.message.split(": ").nth(1)?;
            m.split(" mm²").next()?.trim().parse::<f64>().ok()
        })
        .sum();
    // Leftover is never overstated: the smaller of the axial distance and the mesh distance,
    // whose bore at r₁ is not the part's surface, so a band just outside r₁ measures under the
    // limit. Every other column of the ring counts.
    assert!(
        area >= 0.9 * ring,
        "{area} mm² of leftover against a ring of {ring} mm²"
    );
}

/// A narrow disc pushed radially into the thread is a gouge, though no point of the wall lies
/// deep in it (review of #512): a tooth 0.006 mm wide at its crest, 4° between its flanks,
/// pushed 0.03 mm into the crest flat at θ = 0, z = −1. The wall's points in it lie at most
/// its half-width, about 0.004 mm, inside it, so the exact check's depth stays under
/// `tol.gouge`; the crest it cuts is 0.03 mm deep in the part, and the region's Z rays report
/// it on the push.
#[test]
fn a_narrow_disc_pushed_into_the_thread_is_a_gouge() {
    let mut inp = setup();
    let mut disc = thread_mill(2);
    disc.cutter = Cutter::ThreadMill {
        d: 3.2,
        form_angle: 4.0,
        crest_flat: Some(0.006),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 2.0,
        neck_len: 15.0,
    };
    inp.tools.insert(2, disc);
    let c0 = 0.003 + 0.6 * m::tan(m::deg_to_rad(2.0));
    let tip = -1.0 - c0;
    let push = 0.03;
    let end = CX + 0.5 * m6().minor_d() + push - 1.6;
    let prog = program(&[
        format!("G0 X{} Y{}", f(CX), f(CY)),
        format!("G0 Z{}", f(tip + 1.0)),
        format!("G1 Z{} F300", f(tip)),
        format!("G1 X{} F300", f(end)),
        format!("G1 X{}", f(CX)),
        "G0 Z5".to_string(),
    ]);
    let r = run(&prog, &inp);
    assert!(!r.pass);
    let push_line = line_of(&prog, &format!("G1 X{} F300", f(end)));
    assert!(
        lines_of(&r, code::GOUGE).contains(&push_line),
        "{:?}",
        blocks(&r)
    );
}

/// A move past the exact check's budget is named on its finding (#539, rule 2): #508's
/// widened lead-in, two quarter arcs of radius `e/2` from the axis rising P/4, its tooth
/// 0.006 mm too far out at their end, still runs the exact check out of its budget (the
/// witness's certificate on the offset wall; the 0.0068 mm of #31 is decided since); the
/// `unsupported` finding carries the line of one of the two arcs. A 1 mm plate, which keeps
/// the rest of the verifier's work small.
#[test]
fn an_exact_check_past_its_budget_names_its_move() {
    DEPTH.with(|d| d.set(1.0));
    let (e0, z0, _) = correct_start();
    let e = e0 + 0.006;
    let r = 0.5 * e;
    let prog = program(&[
        format!("G0 X{} Y{}", f(CX), f(CY)),
        format!("G0 Z{}", f(z0 + 1.0)),
        format!("G1 Z{} F300", f(z0)),
        format!(
            "G3 X{} Y{} Z{} I0 J{}",
            f(CX + r),
            f(CY + r),
            f(z0 + 0.125),
            f(r)
        ),
        format!(
            "G3 X{} Y{} Z{} I{} J0",
            f(CX),
            f(CY + e),
            f(z0 + 0.25),
            f(-r)
        ),
        format!("G1 X{} Y{}", f(CX), f(CY)),
        "G0 Z5".to_string(),
    ]);
    let r = run(&prog, &setup());
    let arcs = helix_lines(&prog);
    let at = lines_of(&r, code::UNSUPPORTED);
    assert!(
        !at.is_empty() && at.iter().all(|l| arcs.contains(l)),
        "{at:?} {arcs:?} {:?}",
        blocks(&r)
    );
}
