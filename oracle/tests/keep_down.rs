//! Keep-down rapids (M2h.15, oracle.md §2 step 3 "Rapids", §3 "Rapid clearance"): under
//! `RapidPolicy::KeepDown { clearance }` a rapid may travel below the clearance plane, and is
//! held to its stated clearance from the simulated stock instead: stock closer than that to its
//! tool, swept over the dog-leg box, is `rapid_contact`. A clearance below the owner's minimum
//! (`rapid_keep_down_min_mm`) is `rapid_clearance`; one that is not finite and above 0 is
//! `invalid_input`. Under `Retract` nothing changes.
//!
//! The stock is 20 × 20 mm with its top at z = 0 over a part 2 mm high; T1 is the 6 mm flat
//! cutter. The heightmap's cell is 0.05 mm.

mod common;
use common::*;
use pathcraft_oracle::FixtureFrame;
use pathcraft_oracle::KeepOut;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RapidPolicy;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::stock_agreement;
use pathcraft_oracle::verify;
use pathcraft_tool::Cutter;

fn stock(policy: RapidPolicy) -> pathcraft_oracle::VerifyInput {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -8.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.expect.rapid_policy = policy;
    inp
}

fn keep(c: f64) -> RapidPolicy {
    RapidPolicy::KeepDown { clearance: c }
}

/// A rapid across the whole stock in X at height `z`, at y = 10, entered and left beside it.
fn across(z: f64) -> Vec<String> {
    program(&[
        "G0 X-10 Y10".to_owned(),
        format!("G0 Z{}", f(z)),
        "G0 X30".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

/// A rapid along Y beside the stock's x = 0 face at x = `x` (tool centre), 5 mm below its top.
fn beside(x: f64) -> Vec<String> {
    program(&[
        format!("G0 X{} Y-10", f(x)),
        "G0 Z-5".to_owned(),
        "G0 Y30".to_owned(),
        "G0 Z5".to_owned(),
    ])
}

fn run(l: &[String], policy: RapidPolicy) -> Report {
    verify(&text(l), &stock(policy))
}

/// The stated clearance holds exactly over the stock: 1.001 mm above its top passes (the
/// clearance plus twice the height noise), and 0.999 mm, just inside the 1 mm clearance, is
/// `rapid_contact` with the distance and the clearance as the limit.
#[test]
fn a_rapid_just_inside_its_clearance_is_reported() {
    let tol = tolerances();
    let c = tol.rapid_keep_down_min_mm;
    assert_eq!(c, 1.0, "the test is set around the owner's value");
    assert_eq!(tol.height_noise_mm, 0.0005);
    let clear = run(&across(1.001), keep(c));
    assert!(clear.pass, "{:?}", blocks(&clear));
    assert_eq!(
        clear.count(code::RAPID_CLEARANCE),
        0,
        "below the plane is allowed"
    );
    let inside = run(&across(0.999), keep(c));
    assert!(!inside.pass);
    let f: Vec<_> = inside.with_code(code::RAPID_CONTACT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&inside));
    assert!(
        (f[0].value.expect("a value") - 0.999).abs() < 1e-6,
        "{:?}",
        f[0]
    );
    assert_eq!(f[0].limit, Some(c));
    assert!(f[0].message.contains("keep-down"), "{}", f[0].message);
    // A larger stated clearance is held as stated.
    let wide = run(&across(1.999), keep(2.0));
    assert_eq!(wide.count(code::RAPID_CONTACT), 1, "{:?}", blocks(&wide));
    assert!(run(&across(2.001), keep(2.0)).pass);
}

/// Sideways too, as close to the limit as the heightmap resolves. Beside a face the heightmap
/// sees the cell centres, half a cell (0.025 mm) inside the face (oracle.md §2 step 3, the blind
/// spot), so sideways the clearance is held to within half a cell: a tool 0.97 mm from the
/// stock's face (the grown tool 0.005 mm past the first cell centre) is inside the clearance,
/// and one exactly 1 mm from it is clear.
#[test]
fn a_rapid_beside_the_stock_keeps_its_clearance_sideways() {
    let c = tolerances().rapid_keep_down_min_mm;
    assert_eq!(
        tolerances().cell_mm,
        0.05,
        "the test is set around half a cell"
    );
    let near = run(&beside(-3.97), keep(c));
    assert_eq!(near.count(code::RAPID_CONTACT), 1, "{:?}", blocks(&near));
    let far = run(&beside(-4.0), keep(c));
    assert!(far.pass, "{:?}", blocks(&far));
}

/// The shank keeps the clearance too. A 2 mm cutter on an 8 mm shank (flute length 5) travels
/// beside the stock's face with its flutes 1.5 mm from it, while its shank reaches over the
/// stock: with the shank's underside 0.99 mm over the stock top (0.01 mm inside the clearance)
/// it is `rapid_contact`, at 1.01 mm it is clear. Before the review fix the grown shank started
/// `2c` too high and this passed.
#[test]
fn the_shank_keeps_the_clearance() {
    let c = tolerances().rapid_keep_down_min_mm;
    let mut t = flat_tool(1, 2.0);
    t.shank_d = 8.0;
    t.flute_length = 5.0;
    let tip = |under: f64| {
        let l = program(&[
            "G0 X-2.5 Y-10".to_owned(),
            format!("G0 Z{}", f(under - 5.0)),
            "G0 Y30".to_owned(),
            "G0 Z5".to_owned(),
        ]);
        let mut inp = stock(keep(c));
        inp.tools.insert(1, t.clone());
        verify(&text(&l), &inp)
    };
    let inside = tip(0.99);
    let f: Vec<_> = inside.with_code(code::RAPID_CONTACT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&inside));
    assert!(
        (f[0].value.expect("a value") - 0.99).abs() < 1e-6,
        "{:?}",
        f[0]
    );
    let clear = tip(1.01);
    assert!(clear.pass, "{:?}", blocks(&clear));
}

/// Ball, bull-nose and cone cutters are grown as the flat one is: each, its lowest point 0.999 mm
/// over the stock, is `rapid_contact`; at 1.001 mm it is clear.
#[test]
fn other_cutters_keep_the_clearance_just_past_it() {
    let c = tolerances().rapid_keep_down_min_mm;
    for cutter in [
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
        Cutter::Vbit {
            d: 6.0,
            angle: 90.0,
            tip_d: 0.0,
        },
    ] {
        let at = |z: f64| {
            let mut inp = stock(keep(c));
            let mut t = flat_tool(1, 6.0);
            t.cutter = cutter.clone();
            inp.tools.insert(1, t);
            verify(&text(&across(z)), &inp)
        };
        let inside = at(0.999);
        assert_eq!(
            inside.count(code::RAPID_CONTACT),
            1,
            "{cutter:?}: {:?}",
            blocks(&inside)
        );
        let clear = at(1.001);
        assert!(clear.pass, "{cutter:?}: {:?}", blocks(&clear));
    }
}

/// A descent under keep-down rapids keeps the standoff (`rapid_standoff_mm`, 1 mm) as under
/// Retract: stopping 1.001 mm over the stock passes, 0.999 mm is `rapid_clearance` (and the
/// grown sweep, which holds the same 1 mm, reports `rapid_contact` too).
#[test]
fn a_descent_keeps_the_standoff_just_past_it() {
    let tol = tolerances();
    assert_eq!(tol.rapid_standoff_mm, 1.0);
    let c = tol.rapid_keep_down_min_mm;
    let down = |z: f64| {
        program(&[
            "G0 X10 Y10".to_owned(),
            format!("G0 Z{}", f(z)),
            "G0 Z5".to_owned(),
        ])
    };
    let ok = run(&down(1.001), keep(c));
    assert!(ok.pass, "{:?}", blocks(&ok));
    let low = run(&down(0.999), keep(c));
    let f: Vec<_> = low.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&low));
    assert_eq!(f[0].limit, Some(tol.rapid_standoff_mm));
    assert_eq!(low.count(code::RAPID_CONTACT), 1, "{:?}", blocks(&low));
}

/// Under `Retract` the checks are those of before: the rapid at 1.001 mm over the stock is
/// below the clearance plane (z = 5), and one into the stock touches it.
#[test]
fn retract_rapids_are_judged_as_before() {
    let low = run(&across(1.001), RapidPolicy::Retract);
    assert!(!low.pass);
    assert_eq!(low.count(code::RAPID_CLEARANCE), 1, "{:?}", blocks(&low));
    assert_eq!(low.count(code::RAPID_CONTACT), 0);
    let into = run(&across(-0.5), RapidPolicy::Retract);
    let f: Vec<_> = into.with_code(code::RAPID_CONTACT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&into));
    assert_eq!(f[0].limit, Some(0.0));
    assert!(!f[0].message.contains("keep-down"));
    let beside_ok = run(&beside(-3.1), RapidPolicy::Retract);
    assert!(beside_ok.pass, "{:?}", blocks(&beside_ok));
}

/// A clearance below the owner's minimum is `rapid_clearance` (the job is well formed but asks
/// for less than the owner allows); one that is not finite and above 0 is `invalid_input`.
#[test]
fn a_clearance_below_the_owners_minimum_is_blocked() {
    let min = tolerances().rapid_keep_down_min_mm;
    let l = across(5.0);
    assert!(run(&l, keep(min)).pass);
    let small = run(&l, keep(min - 0.001));
    let f: Vec<_> = small.with_code(code::RAPID_CLEARANCE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&small));
    assert!((f[0].value.expect("a value") - (min - 0.001)).abs() < 1e-12);
    assert_eq!(f[0].limit, Some(min));
    for bad in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
        let r = run(&l, keep(bad));
        assert!(!r.pass, "{bad}");
        assert_eq!(r.count(code::INVALID_INPUT), 1, "{bad}: {:?}", blocks(&r));
    }
}

/// The tri-dexel stock sees the keep-down rapids as the heightmap does (oracle.md §3, M5.47).
#[test]
fn the_tri_dexel_stock_agrees_on_keep_down_rapids() {
    for z in [1.001, 0.999] {
        let files = [ProgramFile {
            name: "p.nc".to_owned(),
            text: text(&across(z)),
            tool: None,
        }];
        let (_, agree) =
            stock_agreement(&files, &stock(keep(1.0)), &pathcraft_geom::Cancel::never())
                .expect("not cancelled");
        let a = agree.expect("a heightmap");
        assert!(a.rapids >= 3, "{a:?}");
        assert_eq!(a.rapid_mismatches, 0, "{:?}", a.first_mismatch);
        assert_eq!(a.error, None);
    }
}

/// A rapid straight up from a cut floor moves away from the stock: it is swept as a retract
/// rapid, so the floor and walls it starts beside are no contact. A rapid that leaves the cut
/// sideways at the floor's height is held to the clearance, and so is one that rises with the
/// least XY change the program can write (0.001 mm): "straight up" is the same exact XY
/// comparison as a vertical descent's (`Run::rapid`), no epsilon.
#[test]
fn a_rapid_straight_up_out_of_a_cut_is_no_contact() {
    let c = tolerances().rapid_keep_down_min_mm;
    let slot = |out: &str| {
        program(&[
            "G0 X-10 Y10".to_owned(),
            "G0 Z1".to_owned(),
            "G1 Z-2 F300".to_owned(),
            "G1 X10 F1000".to_owned(),
            out.to_owned(),
            "G0 Z5".to_owned(),
        ])
    };
    let up = run(&slot("G0 Z5"), keep(c));
    assert!(up.pass, "{:?}", blocks(&up));
    let nudged = run(&slot("G0 X10.001 Z5"), keep(c));
    assert!(
        nudged.count(code::RAPID_CONTACT) >= 1,
        "{:?}",
        blocks(&nudged)
    );
    // Retract draws the same line: with any XY change the rapid is one across the work, below
    // the clearance plane at its lower end, while straight up it is a retract.
    let nudged_retract = run(&slot("G0 X10.001 Z5"), RapidPolicy::Retract);
    assert_eq!(
        nudged_retract.count(code::RAPID_CLEARANCE),
        1,
        "{:?}",
        blocks(&nudged_retract)
    );
    assert!(run(&slot("G0 Z5"), RapidPolicy::Retract).pass);
    let sideways = run(&slot("G0 X12"), keep(c));
    assert!(
        sideways.count(code::RAPID_CONTACT) >= 1,
        "{:?}",
        blocks(&sideways)
    );
}

/// Fixtures keep the keep-down clearance (D121, Q1 (a)). A rapid along X at y = −20, its tip at
/// z = −3, passes beside the stock. A clamp beside its path 0.99 mm from the tool is
/// `fixture_contact`, and at 1.01 mm it is clear; so is a clamp under the path whose top lies
/// 0.99 mm and 1.01 mm below the tip. Under Retract the 0 mm rule stands: 0.99 mm passes.
#[test]
fn fixtures_keep_the_keep_down_clearance() {
    let c = tolerances().rapid_keep_down_min_mm;
    let l = program(&[
        "G0 X-10 Y-20".to_owned(),
        "G0 Z-3".to_owned(),
        "G0 X30".to_owned(),
        "G0 Z5".to_owned(),
    ]);
    let with = |policy: RapidPolicy, min: pathcraft_geom::Vec3, max: pathcraft_geom::Vec3| {
        let mut inp = stock(policy);
        inp.fixtures.push(KeepOut {
            name: "clamp".into(),
            min,
            max,
            frame: FixtureFrame::Workpiece,
        });
        verify(&text(&l), &inp)
    };
    // Beside the path: the 6 mm tool's edge is at y = −17.
    let beside = |gap: f64, policy| with(policy, v(5.0, -17.0 + gap, -10.0), v(15.0, -14.0, 5.0));
    let near = beside(0.99, keep(c));
    let f: Vec<_> = near.with_code(code::FIXTURE_CONTACT).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&near));
    assert!(f[0].message.contains("keep-down"), "{}", f[0].message);
    assert!(beside(1.01, keep(c)).pass);
    let retract = beside(0.99, RapidPolicy::Retract);
    assert!(retract.pass, "{:?}", blocks(&retract));
    // Under the path, its top below the tip at z = −3.
    let under = |gap: f64| with(keep(c), v(5.0, -22.0, -20.0), v(15.0, -18.0, -3.0 - gap));
    let low = under(0.99);
    assert_eq!(low.count(code::FIXTURE_CONTACT), 1, "{:?}", blocks(&low));
    let ok = under(1.01);
    assert!(ok.pass, "{:?}", blocks(&ok));
}
