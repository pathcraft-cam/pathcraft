//! The exact check of a thread mill's moves (oracle.md §2c item 4, M5.51): a defect thinner
//! than the thread region's cell in two directions, which no ray meets, is reported by the
//! exact check alone; and on the injected faults every move the region blames, the exact check
//! blames too (the cross-check of D91).

mod common;
use common::*;
use pathcraft_geom::Cancel;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::StockShape;
use pathcraft_oracle::code;
use pathcraft_oracle::solid::Bvh;
use pathcraft_oracle::thread::Hand;
use pathcraft_oracle::thread::Helix;
use pathcraft_oracle::thread::MillData;
use pathcraft_oracle::thread::ThreadKind;
use pathcraft_oracle::thread::ThreadSpec;
use pathcraft_oracle::thread_exact::MillMove;
use pathcraft_oracle::thread_exact::exact_gouges;
use pathcraft_oracle::thread_region::MillPath;
use pathcraft_oracle::thread_region::RegionLog;
use pathcraft_oracle::verify_threads;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::f64::consts::TAU;

fn mill_tool(crest_flat: f64) -> Tool {
    Tool {
        number: 2,
        name: "thread mill".into(),
        cutter: Cutter::ThreadMill {
            d: 3.2,
            form_angle: 60.0,
            crest_flat: Some(crest_flat),
            crest_r: None,
            teeth: 1,
            pitch: None,
            neck_d: 2.0,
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

/// The face of the block, `x = FACE`, lies 0.0075 mm past the column centres at x = 12.99, so
/// what lies deeper than `tol.gouge` behind a push of 0.025 mm (12.9925 to 13.0075) falls
/// between the columns at 12.99 and 13.01.
const FACE: f64 = 12.9825;

/// A sharp tooth's crest plane at z = −1.5, midway between the horizontal rays at −1.49 and
/// −1.51, pushed `push` mm into the block's face along y = 10 and back: where it lies deeper
/// than 0.01 mm the V is at most `(push − 0.01)·tan 30°` = 0.0087 mm from its plane, so no ray
/// of the 0.02 mm lattice meets it.
fn push_program(push: f64) -> (Vec<String>, String) {
    let c0 = 0.6 * m::tan(PI / 6.0);
    let tip = -1.5 - c0;
    let away = FACE - 1.6 - 1.0;
    let at = FACE - 1.6 + push;
    let line = format!("G1 X{at:.4} F300");
    let body = vec![
        format!("G0 X{away:.4} Y10"),
        "G0 Z1".to_string(),
        format!("G1 Z{tip:.4} F300"),
        line.clone(),
        format!("G1 X{away:.4}"),
        "G0 Z5".to_string(),
    ];
    (program(&body), line)
}

fn push_report(push: f64) -> pathcraft_oracle::Report {
    // The stock is the block itself, so the tool moves through air up to the face.
    let part = box_mesh(v(FACE, 0.0, -3.0), v(20.0, 20.0, 0.0));
    let mut inp = input(part, v(FACE, 0.0, -3.0), v(20.0, 20.0, 0.0));
    inp.tools = BTreeMap::from([(2, mill_tool(0.0))]);
    let (prog, _) = push_program(push);
    let files = [ProgramFile {
        name: "push".into(),
        text: text(&prog),
        tool: Some(2),
    }];
    verify_threads(&files, &inp, None, &[], &Cancel::never())
        .unwrap()
        .0
}

#[test]
fn a_nick_between_every_ray_is_reported_by_the_exact_check_alone() {
    let (prog, line) = push_program(0.025);
    let r = push_report(0.025);
    let gouges: Vec<_> = r
        .findings
        .iter()
        .filter(|f| f.code == code::GOUGE)
        .collect();
    assert_eq!(gouges.len(), 1, "{:?}", blocks(&r));
    let g = gouges[0];
    assert_eq!(g.line, line_of(&prog, &line));
    assert_eq!(g.detail.as_deref(), Some("thread mill, exact check"));
    // A true depth past the limit, at most the deepest face point in the sharp tooth (the push
    // times sin 30°): the search stops once a point passes the limit.
    let d = g.value.unwrap();
    assert!(d > 0.01 && d <= 0.0125 + 1e-9, "{d}");
    assert!(
        r.blocking().all(|f| f.code == code::GOUGE),
        "{:?}",
        blocks(&r)
    );
}

/// Just under the limit (a push of 0.019 mm, 0.0095 mm deep in the tooth) nothing is reported.
#[test]
fn a_nick_under_the_limit_is_not_reported() {
    let r = push_report(0.019);
    assert_eq!(r.count(code::GOUGE), 0, "{:?}", blocks(&r));
}

// ---------------------------------------------------------------------------------------------
// Reporting a move that continues the gouge of the move before it.

/// A second block whose face `x = FACE2` looks toward +X, across the gap from the first: what
/// lies deeper than 0.01 mm behind a push of 0.025 mm into it (3.0125 to 3.0275) falls between
/// the columns at 3.01 and 3.03.
const FACE2: f64 = 3.0375;

/// Nick the first block's face, then step back along −X: with `second`, on into a nick of the
/// second block's face, else to the gap between them. Returns the program and its two moves.
fn two_blocks(second: bool) -> (Vec<String>, String, String) {
    let c0 = 0.6 * m::tan(PI / 6.0);
    let tip = -1.5 - c0;
    let nick = format!("G1 X{:.4} F300", FACE - 1.6 + 0.025);
    let back = if second {
        format!("G1 X{:.4}", FACE2 + 1.6 - 0.025)
    } else {
        "G1 X8.0000".to_string()
    };
    let body = vec![
        "G0 X8 Y10".to_string(),
        "G0 Z1".to_string(),
        format!("G1 Z{tip:.4} F300"),
        nick.clone(),
        back.clone(),
        "G1 X8".to_string(),
        "G0 Z5".to_string(),
    ];
    (program(&body), nick, back)
}

fn two_blocks_report(prog: &[String]) -> pathcraft_oracle::Report {
    let a = box_mesh(v(FACE, 0.0, -3.0), v(20.0, 20.0, 0.0));
    let b = box_mesh(v(0.0, 0.0, -3.0), v(FACE2, 20.0, 0.0));
    let n = a.vertices().len() as u32;
    let mut verts = a.vertices().to_vec();
    verts.extend(b.vertices().iter().copied());
    let mut tris = a.triangles().to_vec();
    tris.extend(b.triangles().iter().map(|t| t.map(|i| i + n)));
    let part = Mesh::new(verts, tris).unwrap();
    let mut inp = input(part, v(0.0, 0.0, -3.0), v(20.0, 20.0, 0.0));
    inp.tools = BTreeMap::from([(2, mill_tool(0.0))]);
    let files = [ProgramFile {
        name: "blocks".into(),
        text: text(prog),
        tool: Some(2),
    }];
    verify_threads(&files, &inp, None, &[], &Cancel::never())
        .unwrap()
        .0
}

fn gouge_lines(r: &pathcraft_oracle::Report) -> Vec<usize> {
    r.findings
        .iter()
        .filter(|f| f.code == code::GOUGE)
        .map(|f| f.line)
        .collect()
}

/// The step back starts inside the first nick and leaves it: it holds no point deeper than at
/// its start, so it is not reported again.
#[test]
fn a_step_back_out_of_a_nick_is_not_reported_again() {
    let (prog, nick, _) = two_blocks(false);
    let r = two_blocks_report(&prog);
    assert_eq!(
        gouge_lines(&r),
        vec![line_of(&prog, &nick)],
        "{:?}",
        blocks(&r)
    );
}

/// The same step back running on into a second, separate nick is reported: the second nick's
/// points were not in the tool at the move's start.
#[test]
fn a_move_that_leaves_a_nick_and_nicks_again_is_reported() {
    let (prog, nick, back) = two_blocks(true);
    let r = two_blocks_report(&prog);
    assert_eq!(
        gouge_lines(&r),
        vec![line_of(&prog, &nick), line_of(&prog, &back)],
        "{:?}",
        blocks(&r)
    );
    assert!(
        r.findings
            .iter()
            .filter(|f| f.code == code::GOUGE)
            .all(|f| f.detail.as_deref() == Some("thread mill, exact check")),
        "{:?}",
        blocks(&r)
    );
}

// ---------------------------------------------------------------------------------------------
// The cross-check: the region's blamed moves are a subset of the exact check's.

const CX: f64 = 10.0;
const CY: f64 = 10.0;
const DEPTH: f64 = 3.0;

fn m6() -> ThreadSpec {
    ThreadSpec {
        axis_point: [CX, CY, 0.0],
        axis_dir: [0.0, 0.0, 1.0],
        major_d: 6.0,
        pitch: 1.0,
        hand: Hand::Right,
        kind: ThreadKind::Internal,
        z_lo: -DEPTH,
        z_hi: 0.0,
        phase_z: 0.0,
    }
}

/// A 20 × 20 × DEPTH block with a hole at the minor diameter (a circumscribed 256-gon).
fn block_with_hole(r: f64) -> Mesh {
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for z in [0.0, -DEPTH] {
        for k in 0..n {
            let th = TAU * k as f64 / n as f64;
            verts.push(Vec3::new(CX + rc * m::cos(th), CY + rc * m::sin(th), z));
        }
        for k in 0..n {
            let th = TAU * k as f64 / n as f64;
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
        tris.push([q(ti + k), q(to + k), q(to + k1)]);
        tris.push([q(ti + k), q(to + k1), q(ti + k1)]);
        tris.push([q(bi + k), q(bo + k1), q(bo + k)]);
        tris.push([q(bi + k), q(bi + k1), q(bo + k1)]);
        tris.push([q(bo + k), q(bo + k1), q(to + k1)]);
        tris.push([q(bo + k), q(to + k1), q(to + k)]);
        tris.push([q(bi + k), q(ti + k1), q(bi + k1)]);
        tris.push([q(bi + k), q(ti + k), q(ti + k1)]);
    }
    Mesh::new(verts, tris).unwrap()
}

/// The region's and the exact check's gouges, by move, for turns of a helix of radius `e` and
/// lead `lead` from tip height `z0`, on the M6×1 thread with the 0.125 mm crest flat.
fn both(e: f64, lead: f64, z0: f64, turns: u32) -> (Vec<u32>, Vec<u32>) {
    let tol = tolerances();
    let shape = MillData {
        d: 3.2,
        form_angle: 60.0,
        crest_flat: Some(0.125),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 2.0,
        neck_len: 15.0,
        shank_d: 4.0,
    }
    .shape()
    .unwrap();
    let mills = BTreeMap::from([(2, shape)]);
    let mut log = RegionLog::new(
        tol.cell_thread_mm,
        tol.cell_cap,
        tol.dexel_intervals_max,
        mills.clone(),
    );
    let mut moves = Vec::new();
    let mut z = z0;
    for tag in 1..=turns {
        let h = Helix {
            cx: CX,
            cy: CY,
            e,
            alpha0: 0.0,
            sweep: TAU,
            z0: z,
            k: lead / TAU,
        };
        log.record_mill(2, MillPath::Helix(h, 0.0), tag, true, 90.0);
        moves.push(MillMove {
            tool: 2,
            path: MillPath::Helix(h, 0.0),
            tag,
        });
        z += lead;
    }
    let part = block_with_hole(0.5 * m6().minor_d());
    let bvh = Bvh::new(&part);
    let stock = StockShape::Box {
        min: v(0.0, 0.0, -DEPTH),
        max: v(20.0, 20.0, 0.0),
    };
    let r = log
        .judge(
            &stock,
            &bvh,
            &[m6()],
            tol.gouge_mm,
            tol.leftover_mm,
            0.0,
            tol.height_noise_mm,
            &Cancel::never(),
        )
        .unwrap();
    assert!(r.unsupported.is_none(), "{:?}", r.unsupported);
    // The exact check on every move, the ones the rays blamed included.
    let exact = exact_gouges(
        &mills,
        &moves,
        &BTreeSet::new(),
        &[m6()],
        &bvh,
        tol.gouge_mm,
        &Cancel::never(),
    )
    .unwrap();
    assert!(exact.unsupported.is_none(), "{:?}", exact.unsupported);
    (
        r.gouges.keys().copied().collect(),
        exact.gouges.keys().copied().collect(),
    )
}

/// The correct helix (thread_mill.rs): radius `D/2 − R`, the tooth's centre on the root flat's
/// middle at angle 0, from below the part to above it.
fn correct() -> (f64, f64, u32) {
    let c0 = 0.0625 + 0.6 * m::tan(PI / 6.0);
    (3.0 - 1.6, 0.5 - c0 - (DEPTH + 1.0), DEPTH as u32 + 1)
}

#[test]
fn the_exact_check_blames_every_move_the_region_blames() {
    let (e, z0, turns) = correct();
    for (what, e, lead, z0) in [
        ("correct", e, 1.0, z0),
        ("a flank gouge", e + 0.0068, 1.0, z0),
        ("half a pitch off", e, 1.0, z0 + 0.5),
        ("a wrong pitch", e, 1.03, z0),
    ] {
        let (region, exact) = both(e, lead, z0, turns);
        eprintln!("{what}: region {region:?}, exact {exact:?}");
        assert!(
            region.iter().all(|t| exact.contains(t)),
            "{what}: region {region:?}, exact {exact:?}"
        );
        if what == "correct" {
            assert!(exact.is_empty(), "{exact:?}");
        } else {
            assert!(!exact.is_empty(), "{what}");
        }
    }
}
