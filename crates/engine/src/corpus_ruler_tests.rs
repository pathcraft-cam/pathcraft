//! `57-ruler-slopes` cuts no slot beside the ruler (M2m.14, D160, D166): the M2m exit criterion
//! "a slope-limited raster on the ruler leaves the stock beside the part uncut", read from the
//! ball's file of its golden program, which `corpus_tests::goldens_match` keeps equal to what
//! `job.run` writes.
//!
//! The bar lies in a stock 6 mm wider on either long side; the rough clears down to the edges'
//! height (z = 2) there. The raster is limited to slopes of 5° to 45°, so by contact (D160) it
//! keeps the passes whose ball touches one of the two sloped faces. Beside the bar the ball
//! touches nothing in the range: a pass kept there rides down to the stock's bottom and cuts a
//! slot along the bar, which is what the owner's ruler showed. Where the ball rolls off the
//! foot of a slope, stock lies beyond the edge, so that pass is left out too (D166). Beyond
//! the bar's two ends the stock ends with the bar: there the ball rolls off over air, which is
//! kept, and below the foot it cuts nothing.

use crate::corpus_tests::RULER;
use crate::corpus_tests::ruler_z;
use pathcraft_geom::m;
use serde_json::Value;
use std::collections::BTreeSet;

const JOB: &str = "corpus/55-ruler/job.json";
const GOLDEN: &str = "tests/golden/57-ruler-slopes/expected.T2.nc";
/// The 6 mm ball's radius, mm.
const R: f64 = 3.0;

/// A feed move of a program in the bar's frame: from where the tool was to where it ends.
type Move = ([f64; 3], [f64; 3]);

/// The feed moves of a program, in the order cut, in the bar's frame: the workpiece origin is
/// the stock's corner at its top, so the bar's y is the program's less 6 and its z the
/// program's plus the thickness.
fn feed_moves(program: &str) -> Vec<Move> {
    let t = RULER[2];
    let (mut x, mut y, mut z) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut out = Vec::new();
    for line in program.lines() {
        let word = |c: char| {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(c).and_then(|v| v.parse::<f64>().ok()))
        };
        let from = [x, y - 6.0, z + t];
        x = word('X').unwrap_or(x);
        y = word('Y').unwrap_or(y);
        z = word('Z').unwrap_or(z);
        if line.starts_with("G1 ") {
            out.push((from, [x, y - 6.0, z + t]));
        }
    }
    out
}

/// The lowest the tip goes on the part of a move that lies over the stock along the bar
/// (x from 0 to its length); `None` for a move wholly beyond the bar's ends.
fn lowest_over_stock(&(a, b): &Move) -> Option<f64> {
    let l = RULER[0];
    let (lo, hi) = (a[0].min(b[0]), a[0].max(b[0]));
    if hi < 0.0 || lo > l {
        return None;
    }
    // The tip's height where the move is at `x`: the moves are straight.
    let at = |x: f64| {
        if (b[0] - a[0]).abs() < 1e-12 {
            a[2].min(b[2])
        } else {
            a[2] + (b[2] - a[2]) * (x - a[0]) / (b[0] - a[0])
        }
    };
    Some(at(lo.max(0.0)).min(at(hi.min(l))))
}

/// The height a ball touching a slope's foot has its tip at: no pass that touches a slope
/// goes lower.
fn foot() -> f64 {
    let [_, _, t, s, e] = RULER;
    e - R * (1.0 - m::cos(m::atan2(t - e, s)))
}

/// The feed moves of a program that go below the slopes' foot over the stock: a slot.
fn slot_moves(program: &str) -> Vec<Move> {
    feed_moves(program)
        .into_iter()
        .filter(|mv| lowest_over_stock(mv).is_some_and(|z| z < foot() - 0.002))
        .collect()
}

#[test]
fn the_slope_limited_raster_cuts_no_slot_beside_the_ruler() {
    let root = crate::corpus_tests::root();
    let job: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(JOB)).unwrap()).unwrap();
    let setup = &job["setups"][2];
    assert_eq!(setup["id"], "slopes");
    // The stock stands 6 mm beside the bar on either long side and ends with it.
    let [l, w, t, s, e] = RULER;
    let corner = |name: &str| -> Vec<f64> {
        setup["stock"]["shape"]["box"][name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    assert_eq!(corner("min"), [0.0, -6.0, 0.0]);
    assert_eq!(corner("max"), [l, w + 6.0, t]);
    let finish = &setup["operations"][1];
    assert_eq!(finish["tool"], "ball6");
    let slope = &finish["kind"]["dropcutter"]["slope"];
    assert_eq!(slope["min_deg"].as_f64(), Some(5.0));
    assert_eq!(slope["max_deg"].as_f64(), Some(45.0));
    let stepover = finish["kind"]["dropcutter"]["stepover"].as_f64().unwrap();

    let program = std::fs::read_to_string(root.join(GOLDEN)).unwrap();
    let slots = slot_moves(&program);
    assert!(
        slots.is_empty(),
        "{} moves go below the foot of the slopes ({}) over the stock, the first {:?}",
        slots.len(),
        foot(),
        slots.first()
    );

    // Both slopes have their passes: moves along the bar, over the stock, the tip where a ball
    // touching the slope has it. The centre lies `side` further out than the place it touches.
    let theta = m::atan2(t - e, s);
    let (side, dip) = (R * m::sin(theta), R * (1.0 - m::cos(theta)));
    let moves = feed_moves(&program);
    // Whether a tip at height `z` is where a ball touching the slope `from_edge` mm from the
    // bar's edge has it.
    let on_slope = |z: f64, from_edge: f64| {
        (-0.01..=s + 0.01).contains(&from_edge) && (z - (ruler_z(from_edge) - dip)).abs() < 0.01
    };
    // The passes, by their y in thousandths: moves along x at one y and one height over the
    // stock (a pass is cut in several of them).
    let (mut front, mut back) = (BTreeSet::new(), BTreeSet::new());
    let mut lowest = f64::INFINITY;
    for (a, b) in &moves {
        let along = (a[1] - b[1]).abs() < 1e-6 && (a[2] - b[2]).abs() < 1e-6;
        let over = a[0].max(b[0]).min(l) - a[0].min(b[0]).max(0.0);
        if !along || over < 1.0 {
            continue;
        }
        let y = (b[1] * 1000.0).round() as i64;
        lowest = lowest.min(b[2]);
        if on_slope(b[2], b[1] + side) {
            front.insert(y);
        }
        if on_slope(b[2], w - (b[1] - side)) {
            back.insert(y);
        }
    }
    let (front, back) = (front.len(), back.len());
    // 8 mm of slope at the stepover, less the pass at the foot's edge (below).
    let passes = (s / stepover) as usize;
    assert!(
        front + 2 >= passes && back + 2 >= passes,
        "{front} {back} of {passes}"
    );
    // The lowest pass kept touches the slope within one stepover of its foot: the pass below
    // it would touch the foot's edge with stock beyond it, and is left out (D166).
    let step_rise = stepover * (t - e) / s;
    assert!(lowest < foot() + step_rise + 0.01, "{lowest} {}", foot());
    // Beyond the bar's ends the ball rolls off over air, lower than the foot (D166).
    assert!(
        moves
            .iter()
            .any(|mv| lowest_over_stock(mv).is_none() && mv.1[2] < foot() - 0.1)
    );
}

/// The test above fails on a slot: a pass beside the bar at the stock's bottom, one straight
/// move from before the bar's start to past its end (both ends beyond the stock), is found; so
/// is a plunge to the bottom beside the bar. The golden program has neither.
#[test]
fn a_slot_beside_the_bar_is_found() {
    let root = crate::corpus_tests::root();
    let golden = std::fs::read_to_string(root.join(GOLDEN)).unwrap();
    assert!(slot_moves(&golden).is_empty());
    // 3 mm beside the bar's front edge in the program's frame (y = 3), at the stock's bottom.
    let slot = "G0 X-3 Y3\nG1 Z-6 F300\nG1 X123 F1200\n";
    let found = slot_moves(&format!("{golden}{slot}"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1, [123.0, -3.0, 0.0]);
    // A plunge over the stock is a move over it too.
    let plunge = "G0 X60 Y3\nG1 Z-6 F300\n";
    assert_eq!(slot_moves(&format!("{golden}{plunge}")).len(), 1);
    // A move that only dips below the foot beyond the bar's end is the roll-off over air.
    let air = "G0 X-3 Y3 Z-4\nG1 Z-6 F300\nG1 X-0.5\n";
    assert!(slot_moves(&format!("{golden}{air}")).is_empty());
}

/// `58-ruler-cut-out` (D162): the bar is cut out of a stock 9 mm wider all round with a 6 mm
/// end mill, held by four tabs. The golden report passes with the bar covered and no leftover;
/// the frame the cut separates is `scrap`, its area the 3 mm frame's (1080 mm²) and a little
/// of the tabs' reach, and each of the four tabs is an `ignored_leftover`.
#[test]
fn the_ruler_cut_out_leaves_its_frame_as_scrap_and_four_tabs() {
    let root = crate::corpus_tests::root();
    let report: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("tests/golden/58-ruler-cut-out/expected.verify.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(report["pass"], true);
    let metric = |name: &str| report["metrics"][name].as_f64().unwrap();
    assert_eq!(metric("coverage_pct"), 100.0);
    assert_eq!(metric("max_gouge_mm"), 0.0);
    assert_eq!(metric("max_leftover_mm"), 0.0);
    let [l, w, ..] = RULER;
    // The stock's footprint less the bar's with the 6 mm cut round it.
    let frame = (l + 18.0) * (w + 18.0) - (l + 12.0) * (w + 12.0);
    assert_eq!(frame, 1080.0);
    let scrap = metric("scrap_area_mm2");
    assert!((frame..frame + 40.0).contains(&scrap), "{scrap}");
    let codes: Vec<&str> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes.iter().filter(|c| **c == "ignored_leftover").count(),
        4
    );
    assert_eq!(codes.iter().filter(|c| **c == "scrap").count(), 1);
    assert!(!codes.contains(&"part_not_held"), "{codes:?}");
}

/// `59-ruler-faces` (M2m.5, the M2m exit criterion "the ruler's slopes are finished by a ball
/// end mill on its picked faces only"): the two slopes picked by a triangle each. Read from the
/// ball's golden program, no feed move goes below the foot of the slopes anywhere, and none
/// leaves the bar's length: picked faces are strict, so the ball does not roll off the slopes'
/// ends as the slope range's passes do. Both slopes have their passes, 0.25 mm apart.
#[test]
fn the_picked_slopes_are_finished_without_a_slot_or_a_roll_off() {
    let root = crate::corpus_tests::root();
    let job: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(JOB)).unwrap()).unwrap();
    let setup = &job["setups"][4];
    assert_eq!(setup["id"], "faces");
    let finish = &setup["operations"][1];
    assert_eq!(finish["tool"], "ball6");
    assert!(finish["kind"]["dropcutter"].get("slope").is_none());
    let picked: Vec<usize> = finish["geometry"]["select"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_u64().unwrap() as usize)
        .collect();
    assert_eq!(picked, crate::corpus_tests::RULER_SLOPES);
    assert_eq!(
        finish["geometry"]["faces_sha256"],
        job["parts"][1]["source"]["sha256"]
    );
    let stepover = finish["kind"]["dropcutter"]["stepover"].as_f64().unwrap();

    let program =
        std::fs::read_to_string(root.join("tests/golden/59-ruler-faces/expected.T2.nc")).unwrap();
    assert!(slot_moves(&program).is_empty());
    let [l, w, t, s, e] = RULER;
    let theta = m::atan2(t - e, s);
    let (side, dip) = (R * m::sin(theta), R * (1.0 - m::cos(theta)));
    let moves = feed_moves(&program);
    assert!(moves.len() > 100, "{}", moves.len());
    let (mut front, mut back) = (BTreeSet::new(), BTreeSet::new());
    for (a, b) in &moves {
        for p in [a, b] {
            // The first feed comes down from the rapid above the bar.
            assert!(
                (-0.01..=l + 0.01).contains(&p[0]),
                "{p:?} lies beyond the bar's ends"
            );
        }
        assert!(b[2] >= foot() - 0.002, "{b:?} lies below the slopes' foot");
        let along = (a[1] - b[1]).abs() < 1e-6 && (a[2] - b[2]).abs() < 1e-6;
        if !along || (a[0] - b[0]).abs() < 1.0 {
            continue;
        }
        let y = (b[1] * 1000.0).round() as i64;
        let on = |from_edge: f64| {
            (-0.01..=s + 0.01).contains(&from_edge)
                && (b[2] - (ruler_z(from_edge) - dip)).abs() < 0.01
        };
        if on(b[1] + side) {
            front.insert(y);
        }
        if on(w - (b[1] - side)) {
            back.insert(y);
        }
    }
    let passes = (s / stepover) as usize;
    assert!(
        front.len() + 2 >= passes && back.len() + 2 >= passes,
        "{} {} of {passes}",
        front.len(),
        back.len()
    );
}
