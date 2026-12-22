//! Issue #41: a necked tool (its shank narrower than its cutter) removes only what its real
//! profile removes (oracle.md §2 step 3, "A necked cutter"): its flutes up to their length,
//! and above them the shank's narrower column. The stock above the flutes, between the neck and
//! the cutter's radius, stays, so a later rapid into it is reported.

mod common;
use common::*;
use pathcraft_oracle::Clearance;
use pathcraft_oracle::ProgramFile;
use pathcraft_oracle::Report;
use pathcraft_oracle::code;
use pathcraft_oracle::verify_sequence;

fn file(tool: u32, body: &[&str]) -> ProgramFile {
    let mut l = vec![
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "M3 S18000",
    ];
    l.extend_from_slice(body);
    l.extend_from_slice(&["G0 Z30", "M5", "M30"]);
    ProgramFile {
        name: format!("T{tool}"),
        tool: Some(tool),
        text: (l.join("\n") + "\n").into_bytes(),
    }
}

const SLOT: [&str; 3] = ["G0 X-5 Y0", "G1 Z0 F300", "G1 X45 F1000"];

/// The reproducer of #41: a 2 mm slot to Z0 (T2), the 6 mm cutter on a `shank` mm neck with 2 mm
/// flutes along it (T1, left out when `shank` is `None`), then a 6 mm rapid down into the slot
/// to Z`down` (T3).
fn run(shank: Option<f64>, down: f64) -> Report {
    let mut inp = input(
        box_mesh(v(0.0, -8.0, -8.0), v(40.0, 8.0, -1.0)),
        v(0.0, -10.0, -10.0),
        v(40.0, 10.0, 10.0),
    );
    inp.expect.clearance = Clearance::Plane { z: 15.0 };
    inp.start = v(0.0, 0.0, 30.0);
    inp.resolution.cell = 0.5;
    inp.tools.insert(2, flat_tool(2, 2.0));
    inp.tools.insert(3, flat_tool(3, 6.0));
    if let Some(t) = inp.tools.get_mut(&1) {
        t.flute_length = 2.0;
        t.shank_d = shank.unwrap_or(6.0);
    }
    let rapid = format!("G0 Z{}", f(down));
    let mut files = vec![file(2, &SLOT)];
    if shank.is_some() {
        files.push(file(1, &SLOT));
    }
    files.push(file(3, &["G0 X20 Y0", rapid.as_str()]));
    verify_sequence(&files, &inp)
}

fn rapid_blocked(r: &Report) -> bool {
    r.count(code::RAPID_CONTACT) + r.count(code::RAPID_CLEARANCE) > 0
}

/// #41's reproducer: with the necked T1 the 6 mm rapid down to Z5 into the 2 mm slot is blocked,
/// as it is without T1: T1 widened the slot only within its flutes, up to Z2.
#[test]
fn a_rapid_into_stock_above_a_necked_tools_flutes_is_blocked() {
    let without = run(None, 5.0);
    assert!(!without.pass);
    assert!(rapid_blocked(&without), "{:?}", without.findings);
    let with = run(Some(2.0), 5.0);
    assert!(!with.pass, "{:?}", with.findings);
    assert!(rapid_blocked(&with), "{:?}", with.findings);
    assert_eq!(with.count(code::UNSUPPORTED), 0, "{:?}", with.findings);
    // The neck is 2 mm wide like the slot, so it cuts nothing above the flutes.
    assert_eq!(with.count(code::SHANK_CONTACT), 0, "{:?}", with.findings);
}

/// With the shank as wide as the cutter the stock above the flutes is the shank's: T1 meets it
/// (`shank_contact`), and its 6 mm slot is cut the whole way up, so the rapid into it passes.
#[test]
fn a_shank_as_wide_as_the_cutter_is_judged_as_before() {
    let r = run(Some(6.0), 5.0);
    assert!(r.count(code::SHANK_CONTACT) > 0, "{:?}", r.findings);
    assert_eq!(r.count(code::RAPID_CONTACT), 0, "{:?}", r.findings);
}

/// The heightmap's rule (oracle.md §2 step 3, "A necked cutter"): a 6 mm cutter with 1 mm
/// flutes on a 2 mm neck, along X through stock whose top is at 0. At Z−2 its flutes reach up
/// to Z−1: the cells under the neck are lowered to −2, the ring beyond keeps its top (the
/// flutes cut under it). At Z−0.5 the flutes reach over the top, and the whole width is
/// lowered. A cutter without a neck lowers its whole width either way.
#[test]
fn the_heightmap_keeps_the_stock_above_a_necked_tools_flutes() {
    use pathcraft_geom::Pose;
    use pathcraft_geom::UnitVec3;
    use pathcraft_oracle::Resolution;
    use pathcraft_oracle::StockShape;
    use pathcraft_oracle::fk::PoseSegment;
    use pathcraft_oracle::heightmap::HeightField;
    use pathcraft_oracle::heightmap::Heightmap;
    use pathcraft_oracle::heightmap::StockModel;
    use pathcraft_oracle::profile::CutterShape;
    let along = |z: f64| PoseSegment {
        from: Pose::new(v(2.0, 10.0, z), UnitVec3::Z),
        to: Pose::new(v(18.0, 10.0, z), UnitVec3::Z),
    };
    let cut = |shank: f64, z: f64| {
        let mut h = Heightmap::from_stock(
            &StockShape::Box {
                min: v(0.0, 0.0, -10.0),
                max: v(20.0, 20.0, 0.0),
            },
            &Resolution { cell: 0.1 },
            3.0,
            64_000_000,
            &[],
        )
        .unwrap();
        let c = CutterShape::Flat {
            radius: 3.0,
            flute_length: 1.0,
            shank_radius: shank,
        };
        let got = h.cut(&c, &along(z), 1, 0.0).unwrap();
        let at = |y: f64| h.height_at(10.0, y).unwrap();
        (at(10.0), at(10.0 + 0.55), at(10.0 + 2.05), got)
    };
    // Under the neck, inside it but past it, in the ring.
    let (mid, neck_edge, ring, got) = cut(1.0, -2.0);
    assert_eq!((mid, neck_edge, ring), (-2.0, -2.0, 0.0));
    // The contact counts the ring's undercut too (it can only over-report).
    assert!(got.contact.cells > 0);
    let (mid, _, ring, _) = cut(1.0, -0.5);
    assert_eq!((mid, ring), (-0.5, -0.5));
    let (mid, _, ring, _) = cut(3.0, -2.0);
    assert_eq!((mid, ring), (-2.0, -2.0));
}

/// Review of #118, must-fix: a necked tool whose flutes are shorter than 2·`tol.gouge` (0.015
/// mm) cuts sideways into a part wall under stock it does not reach the top of. The heightmap
/// keeps the column's top there, and the exact check's depth search is capped at half the
/// flute length, so before the fix nothing reported it. The box part stands at x 20 to 40; a
/// 2 mm slot at X18.5 to Z−5 (T2), then the 6 mm cutter on a 2 mm neck along it (T1): its
/// flutes reach 1.5 mm into the wall, a gouge from the hollow's floor. With the shank as wide as
/// the cutter it is a gouge too (and `shank_contact`), as before.
#[test]
fn short_flutes_under_stock_into_a_wall_are_a_gouge() {
    let run = |shank: f64| {
        let mut inp = input(
            box_mesh(v(20.0, -10.0, -10.0), v(40.0, 10.0, 0.0)),
            v(0.0, -10.0, -10.0),
            v(40.0, 10.0, 0.0),
        );
        inp.expect.clearance = Clearance::Plane { z: 15.0 };
        inp.start = v(0.0, 0.0, 30.0);
        inp.resolution.cell = 0.25;
        inp.tools.insert(2, flat_tool(2, 2.0));
        if let Some(t) = inp.tools.get_mut(&1) {
            t.flute_length = 0.015;
            t.shank_d = shank;
        }
        let slot = ["G0 X18.5 Y-15", "G1 Z-5 F300", "G1 Y15 F1000"];
        verify_sequence(&[file(2, &slot), file(1, &slot)], &inp)
    };
    let necked = run(2.0);
    assert!(!necked.pass);
    let g: Vec<_> = necked.with_code(code::GOUGE).collect();
    assert!(!g.is_empty(), "{:?}", necked.findings);
    let deepest = g.iter().filter_map(|f| f.value).fold(0.0, f64::max);
    assert!(deepest > 1.0, "{deepest}: {:?}", necked.findings);
    let wide = run(6.0);
    assert!(wide.count(code::GOUGE) > 0, "{:?}", wide.findings);
}

/// Review of #118: a neck just wider than the slot meets its walls above the flutes:
/// `shank_contact`. On the reproducer's 0.5 mm cells the slot's first uncut cell centres lie
/// 1.25 mm off its axis, so the neck is 2.6 mm (1.3 mm radius), the narrowest the grid sees;
/// the 2 mm neck (`a_rapid_into_stock_above_a_necked_tools_flutes_is_blocked`) is no contact.
#[test]
fn a_neck_wider_than_the_slot_is_shank_contact() {
    let r = run(Some(2.6), 5.0);
    assert!(r.count(code::SHANK_CONTACT) > 0, "{:?}", r.findings);
}

/// Review of #118: the flutes' top exactly at the stock top lowers the column (the 1 mm flutes at
/// Z−1 reach the top at 0); 1e-7 mm lower they cut under it, and the column keeps its top over
/// a hollow whose floor the heightmap records.
#[test]
fn the_flutes_top_at_the_stock_top_is_the_boundary() {
    use pathcraft_geom::Pose;
    use pathcraft_geom::UnitVec3;
    use pathcraft_oracle::Resolution;
    use pathcraft_oracle::StockShape;
    use pathcraft_oracle::fk::PoseSegment;
    use pathcraft_oracle::heightmap::HeightField;
    use pathcraft_oracle::heightmap::Heightmap;
    use pathcraft_oracle::heightmap::StockModel;
    use pathcraft_oracle::profile::CutterShape;
    let cut = |z: f64| {
        let mut h = Heightmap::from_stock(
            &StockShape::Box {
                min: v(0.0, 0.0, -10.0),
                max: v(20.0, 20.0, 0.0),
            },
            &Resolution { cell: 0.1 },
            3.0,
            64_000_000,
            &[],
        )
        .unwrap();
        let c = CutterShape::Flat {
            radius: 3.0,
            flute_length: 1.0,
            shank_radius: 1.0,
        };
        let s = PoseSegment {
            from: Pose::new(v(2.0, 10.0, z), UnitVec3::Z),
            to: Pose::new(v(18.0, 10.0, z), UnitVec3::Z),
        };
        let got = h.cut(&c, &s, 7, 0.0).unwrap();
        let (i, j) = h.grid.cell_of(10.0, 12.05).unwrap();
        (
            h.height_at(10.0, 12.05).unwrap(),
            h.hollow(i, j),
            got.undercut,
        )
    };
    let (top, hollow, undercut) = cut(-1.0);
    assert_eq!((top, hollow, undercut), (-1.0, None, None));
    let (top, hollow, undercut) = cut(-1.000_000_1);
    assert_eq!(top, 0.0);
    assert_eq!(hollow, Some(((-1.000_000_1f64) as f32, 7)));
    assert!(undercut.is_some());
}
