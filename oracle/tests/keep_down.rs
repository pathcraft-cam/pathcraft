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
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::RapidPolicy;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::stock_agreement;
use pathcraft_oracle::verify;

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
    assert_eq!(c, 1.0, "the test is set around the proposed value");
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

/// Sideways too: a rapid beside the stock, below its top, with its tool 0.95 mm from the
/// stock's face is inside the clearance; at 1.1 mm it is clear. (Beside a face the heightmap
/// sees cell centres, 0.025 mm inside the face: oracle.md §2 step 3, the blind spot.)
#[test]
fn a_rapid_beside_the_stock_keeps_its_clearance_sideways() {
    let c = tolerances().rapid_keep_down_min_mm;
    let near = run(&beside(-3.95), keep(c));
    assert_eq!(near.count(code::RAPID_CONTACT), 1, "{:?}", blocks(&near));
    let far = run(&beside(-4.1), keep(c));
    assert!(far.pass, "{:?}", blocks(&far));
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
