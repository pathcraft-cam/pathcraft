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
        crest_d: pathcraft_oracle::thread::basic_crest_d(6.0, 1.0, ThreadKind::Internal),
        root_d: pathcraft_oracle::thread::basic_root_d(6.0, 1.0, ThreadKind::Internal),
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
    block_with_hole_to(r, DEPTH)
}

/// [`block_with_hole`], `depth` deep.
fn block_with_hole_to(r: f64, depth: f64) -> Mesh {
    let n = 256usize;
    let rc = r / m::cos(PI / n as f64);
    let mut verts = Vec::new();
    for z in [0.0, -depth] {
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

// ---------------------------------------------------------------------------------------------
// Issue #494: a helix whose centre the post rounded off the axis, and the drilled bore's skin
// inside the minor diameter.

/// The thread mill of the cross-check.
fn m6_mill() -> pathcraft_oracle::thread::MillShape {
    MillData {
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
    .unwrap()
}

/// The outcome of a thread program against the M6×1 thread in a block whose bore has radius
/// `bore` (the minor radius less a skin): the exact check's blamed moves and whether it passed
/// its budget. With `lead_in`, the helix is entered as the generator of #447 enters it: two
/// quarter arcs of radius `e/2` from the axis, rising at the helix's slope. Each of the `turns`
/// full turns is centred `off` mm off the thread's axis (a post rounding its centre); `widen`
/// moves the helix out into the wall.
///
/// The rays are not run: #494 leaves them as they are, the cross-check above holds their
/// blame to the exact check's, and on this block they take minutes where the exact check
/// takes seconds.
fn skin_case(bore: f64, widen: f64, off: f64, lead_in: bool, turns: u32) -> (Vec<u32>, bool) {
    skin_case_leads(bore, widen, widen, off, lead_in, turns)
}

/// [`skin_case`] with the lead-in widened by `widen_in` and the full turns by `widen`.
fn skin_case_leads(
    bore: f64,
    widen_in: f64,
    widen: f64,
    off: f64,
    lead_in: bool,
    turns: u32,
) -> (Vec<u32>, bool) {
    let tol = tolerances();
    let mills = BTreeMap::from([(2, m6_mill())]);
    let (e0, z_start, _) = correct();
    let e = e0 + widen;
    let k = 1.0 / TAU;
    let mut paths = Vec::new();
    // The helix starts at 90° with a lead-in (the tip passes z_start at 0°, so P/4 higher
    // there), else at 0°.
    let mut z = if lead_in { z_start + 0.25 } else { z_start };
    if lead_in {
        // From the axis to (CX, CY + e) at 90°, over half a turn of radius e/2 about
        // (CX, CY + e/2), rising P/4: the helix's slope P/(2π e) over the arc's length π e/2.
        let r = 0.5 * (e0 + widen_in);
        let rise = 0.25;
        z -= rise;
        for q in 0..2 {
            let a0 = -0.5 * PI + f64::from(q) * 0.5 * PI;
            paths.push(MillPath::Helix(
                Helix {
                    cx: CX,
                    cy: CY + r,
                    e: r,
                    alpha0: a0,
                    sweep: 0.5 * PI,
                    z0: z,
                    k: rise / PI,
                },
                0.0,
            ));
            z += 0.5 * rise;
        }
    }
    // Full turns starting at 90° (where the lead-in ends), centred `off` mm off the axis.
    let start = if lead_in { 0.5 * PI } else { 0.0 };
    for _ in 0..turns {
        paths.push(MillPath::Helix(
            Helix {
                cx: CX,
                cy: CY - off,
                e,
                alpha0: start,
                sweep: TAU,
                z0: z,
                k,
            },
            0.0,
        ));
        z += 1.0;
    }
    let mut moves = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let tag = i as u32 + 1;
        moves.push(MillMove {
            tool: 2,
            path: *path,
            tag,
        });
    }
    let part = block_with_hole(bore);
    let bvh = Bvh::new(&part);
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
    (
        exact.gouges.keys().copied().collect(),
        exact.unsupported.is_none(),
    )
}

/// A helix whose centre lies 0.0007 mm off the axis (as a 3-decimal post leaves it) is still
/// judged on the thread's screw: the correct turn ends within the budget with no gouge, and one
/// widened just past the limit (0.0068 mm, a flank gouge of 0.0106 mm) is blamed.
#[test]
fn a_helix_rounded_off_the_axis_is_judged_on_the_screw() {
    let r1 = 0.5 * m6().minor_d();
    let (exact, ok) = skin_case(r1, 0.0, 0.0007, false, 1);
    assert!(ok, "passed its budget");
    assert!(exact.is_empty(), "{exact:?}");
    let (exact, ok) = skin_case(r1, 0.0068, 0.0007, false, 1);
    assert!(ok, "passed its budget");
    assert_eq!(exact, vec![1]);
}

/// The geometry of #447: the drilled bore 0.0087 mm inside the minor radius, entered on two
/// quarter-arc leads. The leads cut that skin through, but no part of it lies deeper than
/// 0.0087 mm: the exact check (its depth confirmed by a witness at most that deep) reports no
/// gouge. A skin 0.012 mm thick, cut through by the same leads, lies deeper than `tol.gouge`
/// and is reported.
#[test]
fn a_thin_skin_is_judged_by_its_depth_in_the_part() {
    let r1 = 0.5 * m6().minor_d();
    let (exact, ok) = skin_case(r1 - 0.0087, 0.0, 0.0, true, 0);
    assert!(ok, "passed its budget");
    assert!(exact.is_empty(), "{exact:?}");
    let (exact, ok) = skin_case(r1 - 0.012, 0.0, 0.0, true, 0);
    assert!(ok, "passed its budget");
    assert!(!exact.is_empty(), "no gouge on a 0.012 mm skin");
}

/// A tooth pushed radially through the 0.0087 mm skin of #447 into a crest flat of the thread
/// (the minor flat at θ = 0, z = −1), its crest `push` past the minor radius, and back: the
/// exact check's blamed moves and whether it passed its budget. `flat` is the 0.125 mm crest
/// flat of the M6 mill, else a sharp tooth (its apex at the crest flat's middle).
fn nick_through_skin(push: f64, flat: bool) -> (Vec<u32>, bool) {
    let tol = tolerances();
    let crest = if flat { 0.125 } else { 0.0 };
    let tool = MillData {
        d: 3.2,
        form_angle: 60.0,
        crest_flat: Some(crest),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 2.0,
        neck_len: 15.0,
        shank_d: 4.0,
    }
    .shape()
    .unwrap();
    let mills = BTreeMap::from([(2, tool)]);
    let r1 = 0.5 * m6().minor_d();
    let tip = -1.0 - (0.5 * crest + 0.6 * m::tan(PI / 6.0));
    let end = CX + r1 + push - 1.6;
    let paths = [
        MillPath::Line([CX, CY, tip], [end, CY, tip]),
        MillPath::Line([end, CY, tip], [CX, CY, tip]),
    ];
    let mut moves = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let tag = i as u32 + 1;
        moves.push(MillMove {
            tool: 2,
            path: *path,
            tag,
        });
    }
    let part = block_with_hole(r1 - 0.0087);
    let bvh = Bvh::new(&part);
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
    (
        exact.gouges.keys().copied().collect(),
        exact.unsupported.is_none(),
    )
}

/// A sharp tooth's nick through the skin (review of #512, B1). The bore in the skin is judged:
/// its point in front of the apex lies `(push + 0.0087)·sin 30°` deep in the tool, and its
/// witness line reaches the cut crest `push` deep in the part. `push` 0.012 is reported (as on
/// main); 0.0105 is not, its bore point 0.0096 deep (main misses it too: the same depth).
#[test]
fn a_nick_through_the_skin_into_the_thread_is_reported() {
    for (push, reported) in [(0.021, true), (0.012, true), (0.0105, false)] {
        let (exact, ok) = nick_through_skin(push, false);
        assert!(ok, "{push}: passed its budget");
        assert_eq!(exact.contains(&1), reported, "{push}: {exact:?}");
    }
}

/// A flat crest's nick through the skin, at the limit of the witness's prune: the crest's cut
/// `push` deep in the thread's material is `push` deep by the rays' measure. Past `tol.gouge`
/// (0.0105) the tool reaches the offset wall, the certificate fails, and the witness reports
/// the cut crest; under it (0.0095) the certificate holds and the skin is pruned, no gouge.
#[test]
fn a_nick_at_the_witness_prunes_limit_is_reported() {
    for (push, reported) in [(0.0105, true), (0.0095, false)] {
        let (exact, ok) = nick_through_skin(push, true);
        assert!(ok, "{push}: passed its budget");
        assert_eq!(exact.contains(&1), reported, "{push}: {exact:?}");
    }
}

/// The thread's end face over the skin band, which the exact check leaves to the region's rays,
/// is judged by them at the limit (review of #512). No G-code plunge can cut there alone (a
/// thread mill's crest flat is 0.125 mm tall, and an end mill opens no region), so the region
/// gets a synthetic removal: a flat cutter 0.009 mm wide drawn 0.1 mm along Y at the M6
/// thread's top, at θ = π (the groove's phase, where the wall lies far), 0.005 mm inside the
/// minor radius, `depth` below the top. The bore lies 0.03 mm inside the minor radius, so the
/// top is the nearest surface and the removal is `depth` deep by the rays' measure. The column
/// at x = 7.55, 0.00875 mm inside the minor radius, lies in the band and under the cut. A
/// thread mill's move in the bore's air opens the region there. 0.0105 is a gouge; 0.0095 is
/// not. The block and the thread are 0.6 mm deep, which keeps the rays' work small.
#[test]
fn a_removal_under_the_thread_end_over_the_skin_band_is_judged_by_the_rays() {
    let tol = tolerances();
    let r1 = 0.5 * m6().minor_d();
    let x = CX - (r1 - 0.005);
    let deep = 0.6;
    let thread = ThreadSpec {
        z_lo: -deep,
        ..m6()
    };
    let part = block_with_hole_to(r1 - 0.03, deep);
    let bvh = Bvh::new(&part);
    let stock = StockShape::Box {
        min: v(0.0, 0.0, -deep),
        max: v(20.0, 20.0, 0.0),
    };
    let flat = pathcraft_oracle::profile::CutterShape::Flat {
        radius: 0.0045,
        flute_length: 5.0,
        shank_radius: 0.0045,
    };
    for (depth, gouge) in [(0.0105, true), (0.0095, false)] {
        let mills = BTreeMap::from([(2, m6_mill())]);
        let mut log = RegionLog::new(
            tol.cell_thread_mm,
            tol.cell_cap,
            tol.dexel_intervals_max,
            mills,
        );
        // In the bore's air (the crest reaches 2.1 mm from the axis, the bore 2.43 mm).
        log.record_mill(
            2,
            MillPath::Line([CX - 0.5, CY, 1.0], [CX - 0.5, CY, -0.3]),
            1,
            true,
            90.0,
        );
        log.record_convex(&flat, v(x, CY - 0.05, -depth), v(x, CY + 0.05, -depth), 2);
        let r = log
            .judge(
                &stock,
                &bvh,
                &[thread],
                tol.gouge_mm,
                tol.leftover_mm,
                0.0,
                tol.height_noise_mm,
                &Cancel::never(),
            )
            .unwrap();
        assert!(r.unsupported.is_none(), "{:?}", r.unsupported);
        assert!(!r.gouges.contains_key(&1), "{depth}: {:?}", r.gouges);
        assert_eq!(r.gouges.contains_key(&2), gouge, "{depth}: {:?}", r.gouges);
    }
}

/// A boss of radius `r` about the axis, from −DEPTH to 0 (a circumscribed 256-gon).
fn boss(r: f64) -> Mesh {
    let rc = r / m::cos(PI / BOSS_N as f64);
    boss_with(|_| rc)
}

/// The sides of [`boss`]: a 256-gon prism whose `k`-th vertical edge, at angle `2πk/256`,
/// lies `radius(k)` from the axis.
const BOSS_N: usize = 256;

fn boss_with(radius: impl Fn(usize) -> f64) -> Mesh {
    let n = BOSS_N;
    let mut verts = Vec::new();
    for z in [0.0, -DEPTH] {
        for k in 0..n {
            let th = TAU * k as f64 / n as f64;
            let rc = radius(k);
            verts.push(Vec3::new(CX + rc * m::cos(th), CY + rc * m::sin(th), z));
        }
    }
    verts.push(Vec3::new(CX, CY, 0.0));
    verts.push(Vec3::new(CX, CY, -DEPTH));
    let (top, bot, tc, bc) = (0, n, 2 * n, 2 * n + 1);
    let q = |a: usize| a as u32;
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for k in 0..n {
        let k1 = (k + 1) % n;
        tris.push([q(bot + k), q(bot + k1), q(top + k1)]);
        tris.push([q(bot + k), q(top + k1), q(top + k)]);
        tris.push([q(tc), q(top + k), q(top + k1)]);
        tris.push([q(bc), q(bot + k1), q(bot + k)]);
    }
    Mesh::new(verts, tris).unwrap()
}

/// The exact check's blamed moves and whether it passed its budget, for `paths` of the tool
/// `tool` against the external M6×1 thread on a boss 0.0087 mm outside its major radius (the
/// external side of #447's skin).
fn on_boss(tool: pathcraft_oracle::thread::MillShape, paths: &[MillPath]) -> (Vec<u32>, bool) {
    let tol = tolerances();
    let ext = ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(
            m6().major_d,
            m6().pitch,
            ThreadKind::External,
        ),
        root_d: pathcraft_oracle::thread::basic_root_d(
            m6().major_d,
            m6().pitch,
            ThreadKind::External,
        ),
        kind: ThreadKind::External,
        ..m6()
    };
    let mills = BTreeMap::from([(2, tool)]);
    let moves: Vec<MillMove> = paths
        .iter()
        .enumerate()
        .map(|(i, path)| MillMove {
            tool: 2,
            path: *path,
            tag: i as u32 + 1,
        })
        .collect();
    let bvh = Bvh::new(&boss(0.5 * ext.major_d + 0.0087));
    let exact = exact_gouges(
        &mills,
        &moves,
        &BTreeSet::new(),
        &[ext],
        &bvh,
        tol.gouge_mm,
        &Cancel::never(),
    )
    .unwrap();
    (
        exact.gouges.keys().copied().collect(),
        exact.unsupported.is_none(),
    )
}

/// The external side of the skin (review of #512, S6): on a boss 0.0087 mm outside an external
/// M6's major radius, a sharp tooth pushed radially in to the crest (the major flat at θ = 0,
/// z = −1.5) `push` past the major radius is reported at 0.012 and not at 0.0105, as on main;
/// a correct helix through the skin (the M6 mill's tooth on the root's middle, one turn) is
/// no gouge, where main reports the skin.
#[test]
fn the_external_skin_is_judged_as_the_internal_one() {
    let r2 = 3.0;
    let sharp = MillData {
        d: 3.2,
        form_angle: 60.0,
        crest_flat: Some(0.0),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 2.0,
        neck_len: 15.0,
        shank_d: 4.0,
    }
    .shape()
    .unwrap();
    let tip = -1.5 - 0.6 * m::tan(PI / 6.0);
    let far = CX + r2 + 1.7;
    for (push, reported) in [(0.012, true), (0.0105, false)] {
        let end = CX + r2 - push + 1.6;
        let paths = [
            MillPath::Line([far, CY, tip], [end, CY, tip]),
            MillPath::Line([end, CY, tip], [far, CY, tip]),
        ];
        let (exact, ok) = on_boss(sharp.clone(), &paths);
        assert!(ok, "{push}: passed its budget");
        assert_eq!(exact.contains(&1), reported, "{push}: {exact:?}");
    }
    let r1 = 0.5 * m6().minor_d();
    let c0 = 0.0625 + 0.6 * m::tan(PI / 6.0);
    let helix = MillPath::Helix(
        Helix {
            cx: CX,
            cy: CY,
            e: r1 + 1.6,
            alpha0: 0.0,
            sweep: TAU,
            z0: -2.0 - c0,
            k: 1.0 / TAU,
        },
        0.0,
    );
    let (exact, ok) = on_boss(m6_mill(), &[helix]);
    assert!(ok, "passed its budget");
    assert!(exact.is_empty(), "{exact:?}");
}

/// The external M10×1.5 thread of #539: a boss whose facets touch the major cylinder along
/// their middles (its mesh at the major diameter), cut by an 8 mm thread mill with a P/4
/// crest flat on a descending climb helix posted with 3 decimals (its centre 0.001 mm off the
/// axis), as M5.46's part 39 is. Each facet runs from the thread's ring, whose points are not
/// kept, into the skin band outside it; a cell across that line is capped as a skin cell, so
/// the move is judged within its budget, with no gouge.
#[test]
fn a_boss_at_the_major_diameter_is_judged_within_the_budget() {
    let exact = m10_climb(&boss(5.0));
    assert!(exact.unsupported.is_none(), "{:?}", exact.unsupported);
    assert!(exact.gouges.is_empty(), "{:?}", exact.gouges);
}

/// The cap of a skin cell that runs into the ring (#539) still finds a gouge in its skin part:
/// on the boss above, one edge where the tooth passes stands `g` outside the major radius and
/// the next one 1 µm inside it, so the facet between them runs from the ring into the skin. At
/// `g` = the gouge limit + 1 µm, past the skin band (as wide as the limit), the move is
/// reported at a point of that facet past the band; at the limit − 1 µm, the facet's outer
/// part all skin, it is not.
#[test]
fn a_gouge_in_the_skin_part_of_a_facet_into_the_ring_is_reported() {
    let limit = tolerances().gouge_mm;
    let rc = 5.0 / m::cos(PI / BOSS_N as f64);
    // The tooth's crest is at angle π − 0.75 halfway through the move.
    let k0 = ((PI - 0.75) / TAU * BOSS_N as f64).round() as usize;
    for (g, reported) in [(limit + 1e-3, true), (limit - 1e-3, false)] {
        let part = boss_with(|k| match k {
            _ if k == k0 => 5.0 + g,
            _ if k == k0 + 1 => 5.0 - 1e-3,
            _ => rc,
        });
        let exact = m10_climb(&part);
        assert!(exact.unsupported.is_none(), "{g}: {:?}", exact.unsupported);
        assert_eq!(
            exact.gouges.contains_key(&1),
            reported,
            "{g}: {:?}",
            exact.gouges
        );
        // Past the band the facet is no skin: its point counts its whole depth in the tool.
        if let Some((d, p)) = exact.gouges.get(&1) {
            let (dx, dy) = (p[0] - CX, p[1] - CY);
            let r = (dx * dx + dy * dy).sqrt();
            assert!(
                *d > limit && r > 5.0 + limit && r <= 5.0 + g,
                "{g}: {d} at r {r}"
            );
        }
    }
}

/// The geometry of #538: the correct helix's last turn crosses the part's top, over the skin
/// a drilled bore 0.0087 mm inside the minor radius leaves, while another thread ending at the
/// same height is listed first. The groove opens through the top over the skin, the thread's
/// end face, which is the rays'; the exact check reports no gouge there whichever thread comes
/// first in the list.
#[test]
fn the_top_over_a_skin_is_the_end_face_of_its_own_thread() {
    let tol = tolerances();
    let r1 = 0.5 * m6().minor_d();
    let (e, z_start, _) = correct();
    let other = ThreadSpec {
        axis_point: [CX + 30.0, CY, 0.0],
        ..m6()
    };
    // The turn whose tooth centre runs from −0.5 to 0.5: it crosses the top at θ = π.
    let path = MillPath::Helix(
        Helix {
            cx: CX,
            cy: CY,
            e,
            alpha0: 0.0,
            sweep: TAU,
            z0: z_start + DEPTH,
            k: 1.0 / TAU,
        },
        0.0,
    );
    let mills = BTreeMap::from([(2, m6_mill())]);
    let moves = [MillMove {
        tool: 2,
        path,
        tag: 1,
    }];
    let bvh = Bvh::new(&block_with_hole(r1 - 0.0087));
    for threads in [vec![m6()], vec![other, m6()]] {
        let exact = exact_gouges(
            &mills,
            &moves,
            &BTreeSet::new(),
            &threads,
            &bvh,
            tol.gouge_mm,
            &Cancel::never(),
        )
        .unwrap();
        assert!(exact.unsupported.is_none(), "{:?}", exact.unsupported);
        assert!(
            exact.gouges.is_empty(),
            "{} threads: {:?}",
            threads.len(),
            exact.gouges
        );
    }
}

/// The external M10×1.5 climb of [`a_boss_at_the_major_diameter_is_judged_within_the_budget`]
/// (move tag 1) against `part`.
fn m10_climb(part: &Mesh) -> pathcraft_oracle::thread_exact::ExactResult {
    let tol = tolerances();
    let m10 = ThreadSpec {
        crest_d: pathcraft_oracle::thread::basic_crest_d(10.0, 1.5, ThreadKind::External),
        root_d: pathcraft_oracle::thread::basic_root_d(10.0, 1.5, ThreadKind::External),
        major_d: 10.0,
        pitch: 1.5,
        kind: ThreadKind::External,
        ..m6()
    };
    let mill = MillData {
        d: 8.0,
        form_angle: 60.0,
        crest_flat: Some(0.375),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 4.0,
        neck_len: 8.0,
        shank_d: 6.0,
    }
    .shape()
    .unwrap();
    let r1 = 0.5 * m10.minor_d();
    let c0 = 0.1875 + 2.0 * m::tan(PI / 6.0);
    // From θ = π (the tooth's centre on the root's middle there, z = −0.75), a quarter turn
    // and a bit clockwise, down the right-hand screw.
    let rise = 1.5 / TAU;
    let path = MillPath::Helix(
        Helix {
            cx: CX - 0.001,
            cy: CY,
            e: r1 + 4.0,
            alpha0: PI,
            sweep: -1.5,
            z0: -0.75 - c0,
            // Turning clockwise, the tip falls: k is the rise per radian turned.
            k: -rise,
        },
        0.0,
    );
    let mills = BTreeMap::from([(2, mill)]);
    let moves = [MillMove {
        tool: 2,
        path,
        tag: 1,
    }];
    exact_gouges(
        &mills,
        &moves,
        &BTreeSet::new(),
        &[m10],
        &Bvh::new(part),
        tol.gouge_mm,
        &Cancel::never(),
    )
    .unwrap()
}

/// A move past the exact check's budget is named (#539, rule 2's locations): the lead-in arcs
/// of #508 widened 0.006 mm, whose witness certificate (the offset wall just outside the tool)
/// still runs out of it, leave the first arc's tag on the result.
#[test]
fn a_move_past_the_budget_is_named() {
    let r1 = 0.5 * m6().minor_d();
    let tol = tolerances();
    let mills = BTreeMap::from([(2, m6_mill())]);
    let (e0, z_start, _) = correct();
    let e = e0 + 0.006;
    let r = 0.5 * e;
    let rise = 0.25;
    let mut z = z_start;
    let mut moves = Vec::new();
    for q in 0..2 {
        let a0 = -0.5 * PI + f64::from(q) * 0.5 * PI;
        moves.push(MillMove {
            tool: 2,
            path: MillPath::Helix(
                Helix {
                    cx: CX,
                    cy: CY + r,
                    e: r,
                    alpha0: a0,
                    sweep: 0.5 * PI,
                    z0: z,
                    k: rise / PI,
                },
                0.0,
            ),
            tag: q + 1,
        });
        z += 0.5 * rise;
    }
    let bvh = Bvh::new(&block_with_hole(r1));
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
    assert!(exact.unsupported.is_some(), "{:?}", exact.gouges);
    assert!(
        matches!(exact.unsupported_tag, Some(1 | 2)),
        "{:?}",
        exact.unsupported_tag
    );
}

/// #31: a move past its budget does not end the check. The lead-in of #447 widened 0.006 mm
/// (its witness certificate runs out of the budget) is `unsupported`, and the full turn after
/// it, widened 0.0068 mm (0.0008 mm past the lead-in's end), a flank gouge of 0.0106 mm, is
/// still named.
#[test]
fn a_gouge_after_a_move_past_its_budget_is_still_named() {
    let r1 = 0.5 * m6().minor_d();
    let (exact, ok) = skin_case_leads(r1, 0.006, 0.0068, 0.0, true, 1);
    assert!(!ok, "the lead-in passes its budget");
    assert_eq!(exact, vec![3], "the full turn's gouge");
}

/// #31: the lead-in arcs of #508 widened 0.0068 mm reach 0.00977 mm deep at most, 0.33 µm
/// under `tol.gouge + DIST_EPS`. With Lipschitz bounds alone their search ran out of its budget;
/// the centred bounds decide it within the budget, with no gouge.
#[test]
fn a_lead_in_just_under_the_limit_is_decided_within_the_budget() {
    let r1 = 0.5 * m6().minor_d();
    let (exact, ok) = skin_case(r1, 0.0068, 0.0, true, 0);
    assert!(ok, "passed its budget");
    assert!(exact.is_empty(), "{exact:?}");
}

/// #31: the same lead-in widened 0.0076 mm cuts the flank about 0.0102 mm deep, past
/// `tol.gouge + DIST_EPS`: the centred bounds still report its second arc as a gouge.
#[test]
fn a_lead_in_just_past_the_limit_is_a_gouge() {
    let r1 = 0.5 * m6().minor_d();
    let (exact, ok) = skin_case(r1, 0.0076, 0.0, true, 0);
    assert!(ok, "passed its budget");
    assert_eq!(exact, vec![2]);
}
