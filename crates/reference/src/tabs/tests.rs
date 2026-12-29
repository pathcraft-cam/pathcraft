use super::*;
use pathcraft_geom::Vertex;
use pathcraft_job::Selection;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn closed(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
        true,
    )
    .unwrap()
}

/// A full circle of two half arcs, counter-clockwise.
fn circle(c: Vec2, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(c + v(r, 0.0), 1.0),
            Vertex::arc(c + v(-r, 0.0), 1.0),
        ],
        true,
    )
    .unwrap()
}

fn polyline_length(p: &[Vec2]) -> f64 {
    p.windows(2).map(|w| (w[1] - w[0]).length()).sum()
}

/// The point halfway along a span: the tab's centre.
fn centre(p: &[Vec2]) -> Vec2 {
    let half = polyline_length(p) / 2.0;
    let mut acc = 0.0;
    for w in p.windows(2) {
        let l = (w[1] - w[0]).length();
        if acc + l >= half {
            return w[0] + (w[1] - w[0]) * ((half - acc) / l);
        }
        acc += l;
    }
    *p.last().unwrap()
}

fn close(a: Vec2, b: Vec2, tol: f64) -> bool {
    (a - b).length() <= tol
}

fn signed_area(p: &[Vec2]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|k| {
            let (a, b) = (p[k], p[(k + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        / 2.0
}

fn loops(
    curves: &[Polyline],
    side: ProfileSide,
    direction: CutDirection,
    off: f64,
) -> Vec<Vec<Vec2>> {
    tool_loops(
        curves,
        &Selection::All,
        pathcraft_job::Overlaps::Refuse,
        side,
        direction,
        off,
        "/op",
    )
    .unwrap()
    .into_iter()
    .map(|l| {
        assert!(l.owners.is_none(), "one region per loop here");
        l.pts
    })
    .collect()
}

#[test]
fn tabs_are_centred_at_k_plus_a_half_l_over_n_and_width_long() {
    // A 10 mm square loop starting at (0, 5): L = 40.
    let pts = [
        v(0.0, 5.0),
        v(0.0, 10.0),
        v(10.0, 10.0),
        v(10.0, 0.0),
        v(0.0, 0.0),
    ];
    let spans = place(&pts, 2, 3.0).unwrap();
    assert_eq!(spans.len(), 2);
    // Centres at 10 and 30 along the loop: (5, 10) and (5, 0).
    assert!(close(centre(&spans[0]), v(5.0, 10.0), 1e-12));
    assert!(close(centre(&spans[1]), v(5.0, 0.0), 1e-12));
    for s in &spans {
        assert!((polyline_length(s) - 3.0).abs() < 1e-12);
    }
    assert_eq!(spans[0], vec![v(3.5, 10.0), v(6.5, 10.0)]);
    // Too wide for the loop: L / n = 20.
    assert!(place(&pts, 2, 20.0).is_none());
    assert!(place(&pts, 2, f64::NAN).is_none());
}

#[test]
fn a_square_on_its_curve_starts_on_the_first_of_its_equal_edges_in_the_cut_direction() {
    // Drawn counter-clockwise from (0, 0); every edge is 10 mm long.
    let sq = [closed(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (0.0, 10.0),
    ])];
    // Climb runs clockwise (`Polyline::reversed`: v3, v2, v1, v0), so the first edge is
    // (0,10) → (10,10).
    let climb = loops(&sq, ProfileSide::On, CutDirection::Climb, 0.0);
    assert_eq!(climb.len(), 1);
    assert_eq!(climb[0][0], v(5.0, 10.0));
    assert!(signed_area(&climb[0]) < 0.0);
    // Four tabs 2 mm wide: centred on the corners, in clockwise order, each bent round its corner.
    let spans = place(&climb[0], 4, 2.0).unwrap();
    let want = [v(10.0, 10.0), v(10.0, 0.0), v(0.0, 0.0), v(0.0, 10.0)];
    for (s, w) in spans.iter().zip(want) {
        assert!(close(centre(s), w, 1e-12), "{s:?}");
    }
    assert_eq!(spans[0], vec![v(9.0, 10.0), v(10.0, 10.0), v(10.0, 9.0)]);

    // Conventional runs counter-clockwise from the middle of (0,0) → (10,0).
    let conv = loops(&sq, ProfileSide::On, CutDirection::Conventional, 0.0);
    assert_eq!(conv[0][0], v(5.0, 0.0));
    assert!(signed_area(&conv[0]) > 0.0);
    let spans = place(&conv[0], 4, 2.0).unwrap();
    let want = [v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0), v(0.0, 0.0)];
    for (s, w) in spans.iter().zip(want) {
        assert!(close(centre(s), w, 1e-12), "{s:?}");
    }
}

#[test]
fn an_outside_rectangle_puts_two_tabs_on_its_short_sides_in_either_direction() {
    // The 90 × 60 outline of corpus part 15, 6 mm tool: the loop is offset by 3.001 mm with
    // rounded corners; its longest edges are the two 90 mm sides (a tie).
    let off = 3.001;
    let rect = [closed(&[
        (0.0, 0.0),
        (90.0, 0.0),
        (90.0, 60.0),
        (0.0, 60.0),
    ])];
    for (dir, clockwise) in [
        (CutDirection::Climb, true),
        (CutDirection::Conventional, false),
    ] {
        let ls = loops(&rect, ProfileSide::Outside, dir, off);
        assert_eq!(ls.len(), 1);
        let l = &ls[0];
        assert_eq!(signed_area(l) < 0.0, clockwise, "{dir:?}");
        // Starts in the middle of a 90 mm side.
        assert!(
            close(l[0], v(45.0, -off), 1e-9) || close(l[0], v(45.0, 60.0 + off), 1e-9),
            "{:?}",
            l[0]
        );
        let spans = place(l, 2, 6.0).unwrap();
        let mut cs: Vec<Vec2> = spans.iter().map(|s| centre(s)).collect();
        cs.sort_by(|a, b| a.x.total_cmp(&b.x));
        // The arcs are polygons within 0.002 mm, so L differs from the true length by less
        // than a hundredth of a millimetre; the centres land in the middle of the short sides.
        assert!(close(cs[0], v(-off, 30.0), 0.01), "{cs:?}");
        assert!(close(cs[1], v(90.0 + off, 30.0), 0.01), "{cs:?}");
        for s in &spans {
            assert!((polyline_length(s) - 6.0).abs() < 1e-9);
            // On a straight side: the span is a straight 6 mm segment.
            assert!(s.iter().all(|p| (p.x - s[0].x).abs() < 1e-9));
        }
        // One tab: opposite the start, on the other 90 mm side.
        let one = place(l, 1, 6.0).unwrap();
        assert!(close(
            centre(&one[0]),
            v(90.0 - l[0].x, 60.0 - l[0].y),
            0.01
        ));
    }
}

#[test]
fn tabs_on_a_circle_are_evenly_spaced_on_its_tool_centre_circle() {
    let c = v(20.0, 10.0);
    let drawn = [circle(c, 10.0)];
    // `on`: the circle itself; `inside`: the hole's region shrunk by 3.001 mm; `outside`: grown.
    for (side, r) in [
        (ProfileSide::On, 10.0),
        (ProfileSide::Inside, 10.0 - 3.001),
        (ProfileSide::Outside, 10.0 + 3.001),
    ] {
        let off = if side == ProfileSide::On { 0.0 } else { 3.001 };
        let ls = loops(&drawn, side, CutDirection::Climb, off);
        assert_eq!(ls.len(), 1, "{side:?}");
        let spans = place(&ls[0], 3, 4.0).unwrap();
        let cs: Vec<Vec2> = spans.iter().map(|s| centre(s)).collect();
        for (k, s) in spans.iter().enumerate() {
            assert!((polyline_length(s) - 4.0).abs() < 1e-9);
            assert!(
                ((cs[k] - c).length() - r).abs() <= PATH_TOL + 1e-9,
                "{side:?}: {:?}",
                cs[k]
            );
            // 120° apart: chord 2·r·sin 60° = r·√3, within the arc tolerance.
            let next = cs[(k + 1) % 3];
            let chord = (next - cs[k]).length();
            assert!(
                (chord - r * 3f64.sqrt()).abs() < 0.01,
                "{side:?}: {chord} vs {}",
                r * 3f64.sqrt()
            );
        }
    }
}

#[test]
fn open_curves_get_no_tabs() {
    let open = [Polyline::new(
        vec![Vertex::line(v(0.0, 0.0)), Vertex::line(v(10.0, 0.0))],
        false,
    )
    .unwrap()];
    assert!(loops(&open, ProfileSide::On, CutDirection::Climb, 0.0).is_empty());
}

/// The tabs `place_on_loop` gives every loop of a profile of `curves` (6 mm tool), by region
/// and loop order.
fn tabs_of(
    curves: &[Polyline],
    side: ProfileSide,
    direction: CutDirection,
    count: u32,
    width: f64,
) -> Vec<Vec<Vec2>> {
    let mut work = 0;
    tool_loops(
        curves,
        &Selection::All,
        pathcraft_job::Overlaps::Refuse,
        side,
        direction,
        3.001,
        "/op",
    )
    .unwrap()
    .iter()
    .flat_map(|l| seats::place_on_loop(l, 3.0, count, width, &mut work).unwrap())
    .collect()
}

/// Whether span `s` runs straight from `a` to `b`.
fn runs(s: &[Vec2], a: Vec2, b: Vec2) -> bool {
    close(s[0], a, 1e-6)
        && close(*s.last().unwrap(), b, 1e-6)
        && (polyline_length(s) - (b - a).length()).abs() < 1e-6
}

/// Issue #333's parts: two 10 × 20 mm rectangles 4 mm apart, closer than the 6 mm tool.
fn two_close_parts() -> [Polyline; 2] {
    [
        closed(&[(0.0, 0.0), (10.0, 0.0), (10.0, 20.0), (0.0, 20.0)]),
        closed(&[(14.0, 0.0), (24.0, 0.0), (24.0, 20.0), (14.0, 20.0)]),
    ]
}

#[test]
fn two_close_parts_share_one_loop_and_each_keeps_its_tabs_on_its_own_stretch() {
    let parts = two_close_parts();
    let ls = tool_loops(
        &parts,
        &Selection::All,
        pathcraft_job::Overlaps::Refuse,
        ProfileSide::Outside,
        CutDirection::Climb,
        3.001,
        "/op",
    )
    .unwrap();
    assert_eq!(ls.len(), 1, "one loop around both");
    let owners = ls[0].owners.as_ref().expect("a shared loop");
    assert!(owners.contains(&0) && owners.contains(&1));
    // Two 10 mm tabs each: every corner of a part is a quarter arc of radius 3.001 (a barrier:
    // 3·π/2 mm of wall, more than a quarter of the width), and so is the notch where the two
    // parts' arcs meet above and below the gap. A part's seats are its 10 mm top and bottom
    // sides and its 20 mm outer side; its tabs, centred a quarter and three quarters along its
    // runs, move from the arcs to its top and bottom sides, filling them. Climb runs clockwise.
    let tabs = tabs_of(&parts, ProfileSide::Outside, CutDirection::Climb, 2, 10.0);
    assert_eq!(tabs.len(), 4, "{tabs:?}");
    let want = [
        (v(0.0, 23.001), v(10.0, 23.001)),
        (v(14.0, 23.001), v(24.0, 23.001)),
        (v(24.0, -3.001), v(14.0, -3.001)),
        (v(10.0, -3.001), v(0.0, -3.001)),
    ];
    for (a, b) in want {
        assert!(
            tabs.iter().any(|s| runs(s, a, b)),
            "no tab {a:?} → {b:?}: {tabs:?}"
        );
    }
    // Conventional runs the other way round, over the same places.
    let conv = tabs_of(
        &parts,
        ProfileSide::Outside,
        CutDirection::Conventional,
        2,
        10.0,
    );
    for (a, b) in want {
        assert!(
            conv.iter().any(|s| runs(s, b, a)),
            "no tab {b:?} → {a:?}: {conv:?}"
        );
    }
}

#[test]
fn a_run_through_the_loops_start_is_one_run_measured_from_its_own_start() {
    // One 5 mm tab each: a part's runs are measured from where its run begins, at a notch, so
    // its tab goes halfway round, to the middle of its outer side. The left part's run passes
    // through the loop's start (the middle of the first 20 mm side), and its tab with it.
    let tabs = tabs_of(
        &two_close_parts(),
        ProfileSide::Outside,
        CutDirection::Climb,
        1,
        5.0,
    );
    assert_eq!(tabs.len(), 2, "{tabs:?}");
    assert!(
        tabs.iter()
            .any(|s| runs(s, v(-3.001, 7.5), v(-3.001, 12.5)) && s.len() == 3),
        "{tabs:?}"
    );
    assert!(
        tabs.iter()
            .any(|s| runs(s, v(27.001, 12.5), v(27.001, 7.5))),
        "{tabs:?}"
    );
}

#[test]
fn a_tab_on_a_corner_moves_to_the_nearest_place_in_a_seat() {
    // A 30 × 20 rectangle cut outside with three 6 mm tabs: L = 100 + 2π·3.001, centres at
    // L/6, L/2 and 5L/6 from the middle of a 30 mm side. The first and last fall across a
    // corner arc (a barrier) and move to the short sides' ends nearest them; the middle one
    // lies in the middle of the opposite long side and stays.
    let rect = [closed(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (0.0, 20.0),
    ])];
    let tabs = tabs_of(&rect, ProfileSide::Outside, CutDirection::Climb, 3, 6.0);
    assert_eq!(tabs.len(), 3);
    let side = |s: &Vec<Vec2>| {
        s.iter().all(|p| (p.x + 3.001).abs() < 1e-6)
            || s.iter().all(|p| (p.x - 33.001).abs() < 1e-6)
    };
    let ys = |s: &Vec<Vec2>| {
        let (a, b) = (
            s[0].y.min(s.last().unwrap().y),
            s[0].y.max(s.last().unwrap().y),
        );
        (a, b)
    };
    let (first, mid, last) = (&tabs[0], &tabs[1], &tabs[2]);
    for t in [first, last] {
        assert!(side(t), "{t:?}");
        let (a, b) = ys(t);
        assert!(
            (a.abs() < 1e-6 && (b - 6.0).abs() < 1e-6)
                || ((a - 14.0).abs() < 1e-6 && (b - 20.0).abs() < 1e-6),
            "a short side's end: {t:?}"
        );
    }
    // The long side opposite the one the loop starts on.
    let l = &loops(&rect, ProfileSide::Outside, CutDirection::Climb, 3.001)[0];
    let opposite = if l[0].y > 10.0 { -3.001 } else { 23.001 };
    assert!(close(centre(mid), v(15.0, opposite), 1e-6), "{mid:?}");
}

/// The job of issue #333's two close parts: an outside profile 6 mm deep with a 6 mm flat end
/// mill, its `tabs` object holding `tabs`.
fn two_close_parts_job(tabs: &str) -> pathcraft_job::Job {
    let m = pathcraft_job::Machine::from_json(include_str!(
        "../../../../machines/generic-grbl-300x300.json"
    ))
    .unwrap();
    let machines = std::collections::BTreeMap::from([(m.id.clone(), m)]);
    pathcraft_job::Job::from_json(
        &format!(
            r#"{{
        "schema": "pathcraft.job/1", "meta": {{ "name": "two close parts" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{ "id": "flat6", "tool": {{
            "number": 1, "name": "6 mm flat", "cutter": {{ "kind": "flat", "d": 6 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }}],
        "parts": [{{ "id": "p", "source": {{ "path": "p.dxf", "sha256": "{}", "format": "dxf" }} }}],
        "setups": [{{
            "id": "top",
            "stock": {{ "shape": {{ "box": {{ "min": [0, 0, 0], "max": [44, 40, 6] }} }},
                        "material": "aluminium" }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner":
                {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "cut", "tool": "flat6",
                "kind": {{ "profile": {{ "side": "outside",
                    "tabs": {{ {} }} }} }},
                "feeds": {{ "rpm": 18000, "cut": 1200, "plunge": 300 }},
                "heights": {{ "bottom": -6 }}
            }}]
        }}]
    }}"#,
            "0".repeat(64),
            tabs
        ),
        &machines,
    )
    .unwrap()
}

/// Issue #333 end to end: the job of two close parts with two 10 mm tabs each, the tabs the
/// reference rebuilds handed to the oracle as the engine hands them, and a program that cuts
/// the shared loop 6 mm deep and leaves its tabs where the placement rule puts them (each
/// part's top and bottom sides, as in the test above), `tab_z` high.
fn verify_two_close_parts(tab_z: &dyn Fn(usize) -> f64) -> pathcraft_oracle::Report {
    use pathcraft_oracle as o;
    let parts = two_close_parts();
    let job = two_close_parts_job(r#""count": 2, "width": 10, "height": 1.5"#);
    // The drawing in the workpiece frame; the stock runs 10 mm around the parts.
    let view = |_: &str| {
        Some(crate::PartView {
            curves: Some(&parts[..]),
            top: 0.0,
            solid: None,
        })
    };
    let tabs = setup_tabs(&job, 0, &view).unwrap();
    assert_eq!(tabs.len(), 4);
    assert!(tabs.iter().all(|t| (t.top + 4.5).abs() < 1e-12));
    let mut ignore: Vec<o::IgnoreRegion> = tabs
        .iter()
        .map(|t| o::IgnoreRegion {
            shape: o::RegionShape::Tab {
                span: t.span.iter().map(|p| [p.x, p.y]).collect(),
                radius: t.radius,
            },
            top: Some(t.top),
        })
        .collect();
    // The frame beyond the slot's box, which this program never cuts, so that what a tab
    // leaves stands apart from it.
    ignore.push(o::IgnoreRegion {
        shape: o::RegionShape::Polygon(vec![
            [-10.0, -10.0],
            [34.0, -10.0],
            [34.0, 30.0],
            [-10.0, 30.0],
            [-10.0, -10.0],
            [-6.0, -6.0],
            [-6.0, 26.0],
            [30.0, 26.0],
            [30.0, -6.0],
            [-6.0, -6.0],
        ]),
        top: None,
    });

    // The program: the loop at Z −6, over each tab's side at `tab_z(tab)`. The tabs are the
    // parts' top and bottom sides (their straight edges of the loop), numbered in loop order.
    let l = &tool_loops(
        &parts,
        &Selection::All,
        pathcraft_job::Overlaps::Refuse,
        ProfileSide::Outside,
        CutDirection::Climb,
        3.001,
        "/op",
    )
    .unwrap()[0]
        .pts;
    let tab_of = |a: Vec2, b: Vec2| -> Option<usize> {
        let on = |y: f64| (a.y - y).abs() < 1e-9 && (b.y - y).abs() < 1e-9;
        // Within the side (a tab side may come as more than one edge of the loop).
        let span = |x0: f64, x1: f64| {
            let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
            lo >= x0 - 1e-9 && hi <= x1 + 1e-9 && hi > lo
        };
        [
            on(23.001) && span(0.0, 10.0),
            on(23.001) && span(14.0, 24.0),
            on(-3.001) && span(14.0, 24.0),
            on(-3.001) && span(0.0, 10.0),
        ]
        .iter()
        .position(|&t| t)
    };
    let f = |x: f64| format!("{x:.4}");
    let mut g = String::from("G21\nG17 G90 G91.1 G94\nG54\nG0 Z5\nM3 S18000\n");
    g += &format!("G0 X{} Y{}\nG1 Z-6 F300\n", f(l[0].x), f(l[0].y));
    let mut path = l.clone();
    path.push(l[0]);
    let mut lifted = std::collections::BTreeSet::new();
    for w in path.windows(2) {
        match tab_of(w[0], w[1]) {
            Some(t) => {
                lifted.insert(t);
                g += &format!("G1 Z{} F300\n", f(tab_z(t)));
                g += &format!("G1 X{} Y{} F1000\n", f(w[1].x), f(w[1].y));
                g += "G1 Z-6 F300\n";
            }
            None => g += &format!("G1 X{} Y{} F1000\n", f(w[1].x), f(w[1].y)),
        }
    }
    assert_eq!(lifted.len(), 4, "every tab side lies on the loop");
    g += "G0 Z5\nM5\nM30\n";

    // The model: the two parts standing 6 mm high on the stock's floor, everything around them
    // cut away (the reference's own derivation, as for a 2D job).
    let stock = pathcraft_geom::Aabb3 {
        min: pathcraft_geom::Vec3::new(-10.0, -10.0, -6.0),
        max: pathcraft_geom::Vec3::new(34.0, 30.0, 0.0),
    };
    let ring =
        |x0: f64, y0: f64, x1: f64, y1: f64| vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)];
    let part = crate::derive::derived_part(
        stock,
        &[crate::derive::Cut {
            removal: crate::derive::Removal::Inside(vec![
                ring(-10.0, -10.0, 34.0, 30.0),
                ring(0.0, 0.0, 10.0, 20.0),
                ring(14.0, 0.0, 24.0, 20.0),
            ]),
            bottom: -6.0,
            part: None,
        }],
    )
    .unwrap();
    let mut tools = std::collections::BTreeMap::new();
    tools.insert(1, job.tools[0].tool.clone());
    let lim = |name, min, max| o::AxisLimit {
        name,
        min: Some(min),
        max: Some(max),
        max_feed: 5000.0,
    };
    let input = o::VerifyInput {
        part,
        stock: o::StockShape::Box {
            min: stock.min,
            max: stock.max,
        },
        dialect: pathcraft_gcode::Profile::grbl_1_1(),
        tools,
        kinematics: pathcraft_kin::Chain::new(
            ["X", "Y", "Z"]
                .iter()
                .zip([
                    pathcraft_geom::Vec3::new(1.0, 0.0, 0.0),
                    pathcraft_geom::Vec3::new(0.0, 1.0, 0.0),
                    pathcraft_geom::Vec3::new(0.0, 0.0, 1.0),
                ])
                .map(|(n, d)| pathcraft_kin::Joint {
                    name: (*n).into(),
                    dir: pathcraft_geom::UnitVec3::new(d).unwrap(),
                    kind: pathcraft_kin::JointKind::Linear { limits: None },
                    max_feed: 5000.0,
                    max_accel: 500.0,
                })
                .collect(),
            &[],
            &["X", "Y", "Z"],
        )
        .unwrap(),
        limits: o::Limits {
            axes: vec![
                lim('X', -500.0, 500.0),
                lim('Y', -500.0, 500.0),
                lim('Z', -100.0, 100.0),
            ],
            max_cut_feed: 4000.0,
            rpm_min: 1000.0,
            rpm_max: 24000.0,
            wcs_origin: Some(pathcraft_geom::Vec3::ZERO),
        },
        expect: o::Expectations {
            allowance_xy: 0.0,
            allowance_z: 0.0,
            scallop_max: 0.01,
            clearance: o::Clearance::Plane { z: 5.0 },
            rapid_policy: o::RapidPolicy::Retract,
            ignore_regions: ignore,
            faces: None,
            target_triangles: None,
        },
        resolution: o::Resolution::owner(&o::Tolerances::owner().unwrap()),
        start: pathcraft_geom::Vec3::new(0.0, 0.0, 5.0),
        tessellation_tol: None,
        fixtures: vec![],
    };
    o::verify(g.as_bytes(), &input)
}

/// The unexpected leftover found on a tab's side of the loop (within the tool radius of it):
/// the frame outside the slot and the strip between the parts are leftover of their own.
fn leftover_at_tabs(r: &pathcraft_oracle::Report) -> Vec<[f64; 3]> {
    r.with_code(pathcraft_oracle::code::UNEXPECTED_LEFTOVER)
        .filter_map(|f| f.at)
        .filter(|p| {
            let near_side = |y: f64| (p[1] - y).abs() <= 3.0;
            let over_part = (0.0..=10.0).contains(&p[0]) || (14.0..=24.0).contains(&p[0]);
            over_part && (near_side(23.001) || near_side(-3.001))
        })
        .collect()
}

#[test]
fn the_tabs_of_two_close_parts_are_excused_and_hold_them() {
    let r = verify_two_close_parts(&|_| -4.5);
    assert_eq!(
        leftover_at_tabs(&r),
        Vec::<[f64; 3]>::new(),
        "{:?}",
        r.findings
    );
    assert!(
        r.with_code(pathcraft_oracle::code::IGNORED_LEFTOVER)
            .count()
            > 0
    );
    assert_eq!(
        r.with_code(pathcraft_oracle::code::PART_NOT_HELD).count(),
        0,
        "{:?}",
        r.findings
    );
}

#[test]
fn a_tab_cut_too_low_or_left_too_high_there_is_still_reported() {
    use pathcraft_oracle::code;
    // Every tab 1 mm below its top: the parts are cut free at the tabs' top.
    let low = verify_two_close_parts(&|_| -5.5);
    assert!(
        low.with_code(code::PART_NOT_HELD).count() > 0,
        "{:?}",
        low.findings
    );
    // One tab 1 mm above its top: the excess over it is unexpected leftover, measured from the top.
    let high = verify_two_close_parts(&|t| if t == 1 { -3.5 } else { -4.5 });
    let at = leftover_at_tabs(&high);
    assert!(
        at.iter()
            .any(|p| (14.0..=24.0).contains(&p[0]) && p[1] > 10.0),
        "{:?}",
        high.findings
    );
    assert!(
        high.metrics.max_leftover_mm >= 1.0 - 0.05,
        "{}",
        high.metrics.max_leftover_mm
    );
}

/// A job of one outside profile with two 10 mm tabs 1.5 mm high and a 6 mm end mill, on part
/// `p` in `format` (sha256 all `a`), selecting `select` (JSON), with `heights` (JSON).
fn picked_job(format: &str, select: &str, heights: &str) -> pathcraft_job::Job {
    let m = pathcraft_job::Machine::from_json(include_str!(
        "../../../../machines/generic-grbl-300x300.json"
    ))
    .unwrap();
    let machines = std::collections::BTreeMap::from([(m.id.clone(), m)]);
    let sha = if select.contains("faces") {
        format!(r#", "faces_sha256": "{}""#, "a".repeat(64))
    } else {
        String::new()
    };
    pathcraft_job::Job::from_json(
        &format!(
            r#"{{
        "schema": "pathcraft.job/1", "meta": {{ "name": "walls" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{ "id": "flat6", "tool": {{
            "number": 1, "name": "6 mm flat", "cutter": {{ "kind": "flat", "d": 6 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
            "flutes": 2, "center_cutting": true }} }}],
        "parts": [{{ "id": "p", "source": {{ "path": "p.{format}", "sha256": "{a}",
            "format": "{format}" }} }}],
        "setups": [{{
            "id": "top",
            "stock": {{ "shape": {{ "box": {{ "min": [-10, -10, -12], "max": [50, 30, 0] }} }},
                        "material": "aluminium" }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner":
                {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "cut", "tool": "flat6",
                "kind": {{ "profile": {{ "side": "outside",
                    "tabs": {{ "count": 2, "width": 10, "height": 1.5 }} }} }},
                "geometry": {{ "select": {select}{sha} }},
                "feeds": {{ "rpm": 18000, "cut": 1200, "plunge": 300 }},
                "heights": {heights}
            }}]
        }}]
    }}"#,
            a = "a".repeat(64)
        ),
        &machines,
    )
    .unwrap()
}

/// The centres of the tabs' spans, sorted.
fn span_centres(tabs: &[TabRegion]) -> Vec<(f64, f64)> {
    let mut c: Vec<(f64, f64)> = tabs
        .iter()
        .map(|t| {
            let p = centre(&t.span);
            (p.x, p.y)
        })
        .collect();
    c.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    c
}

/// M2j.3 (D134): a profile on the four picked walls of a 40 × 20 × 12 block rebuilds the tabs
/// a profile of the block's outline drawn as a rectangle gets: the walls' bottom outline is the
/// loop, the walls' lowest point the bottom when `heights.bottom` is not given (the tabs' top
/// 1.5 mm above it), and the job's own bottom when it is.
#[test]
fn a_profile_on_picked_walls_gets_the_tabs_of_its_outline() {
    let mesh = crate::walls::tests::box_mesh(-12.0, 0.0);
    let runs = [2usize; 6];
    let solid = crate::SolidView {
        mesh: &mesh,
        faces: crate::faces::PartFaces::Step {
            face_runs: &runs,
            triangles: 12,
        },
        edges: &[],
    };
    let block = |_: &str| -> Option<crate::PartView> {
        Some(crate::PartView {
            curves: None,
            top: 0.0,
            solid: Some(solid),
        })
    };
    let walls = picked_job("step", r#"{ "faces": [2, 3, 4, 5] }"#, "{}");
    let picked = setup_tabs(&walls, 0, &block).unwrap();
    assert_eq!(picked.len(), 2);
    assert!(
        picked.iter().all(|t| (t.top + 10.5).abs() < 1e-12),
        "{picked:?}"
    );

    let rect = [closed(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 20.0),
        (0.0, 20.0),
    ])];
    let drawing = |_: &str| {
        Some(crate::PartView {
            curves: Some(&rect[..]),
            top: 0.0,
            solid: None,
        })
    };
    let drawn = setup_tabs(
        &picked_job("dxf", r#""all""#, r#"{ "bottom": -12 }"#),
        0,
        &drawing,
    )
    .unwrap();
    assert_eq!(drawn.len(), 2);
    let (a, b) = (span_centres(&picked), span_centres(&drawn));
    for (p, q) in a.iter().zip(&b) {
        assert!(close(v(p.0, p.1), v(q.0, q.1), 1e-9), "{a:?} {b:?}");
    }
    assert!((picked[0].radius - drawn[0].radius).abs() < 1e-12);

    let given = picked_job(
        "step",
        r#"{ "faces": [2, 3, 4, 5] }"#,
        r#"{ "bottom": -6 }"#,
    );
    let tabs = setup_tabs(&given, 0, &block).unwrap();
    assert!(tabs.iter().all(|t| (t.top + 4.5).abs() < 1e-12), "{tabs:?}");
}

/// M2j.3: walls that do not close are an error at the selection naming the chain's ends, and a
/// profile on picked faces without the part's solid is `unsupported`, never a guess.
#[test]
fn picked_walls_that_do_not_close_or_cannot_be_read_are_refused() {
    let mesh = crate::walls::tests::box_mesh(-12.0, 0.0);
    let runs = [2usize; 6];
    let solid = crate::SolidView {
        mesh: &mesh,
        faces: crate::faces::PartFaces::Step {
            face_runs: &runs,
            triangles: 12,
        },
        edges: &[],
    };
    let view = |solid| {
        move |_: &str| -> Option<crate::PartView> {
            Some(crate::PartView {
                curves: None,
                top: 0.0,
                solid,
            })
        }
    };
    let open = picked_job("step", r#"{ "faces": [2, 3, 4] }"#, "{}");
    let e = setup_tabs(&open, 0, &view(Some(solid))).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e:?}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
    assert!(e.message.contains("do not close"), "{}", e.message);
    let e = setup_tabs(&open, 0, &view(None)).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
}

/// M2j.18: a profile with `select: all` on a 3D part runs on the part's silhouette: the block's
/// tabs are those of its outline drawn as a rectangle, the bottom the part's lowest point when
/// `heights.bottom` is not given. (The selection is set on the parsed picked-faces job here, so
/// both jobs differ in it alone; the format takes `all` for a profile on a 3D part as well,
/// M2j.5, D134.)
#[test]
fn a_profile_on_a_3d_parts_silhouette_gets_the_tabs_of_its_outline() {
    let mesh = crate::walls::tests::box_mesh(-12.0, 0.0);
    let runs = [2usize; 6];
    let solid = crate::SolidView {
        mesh: &mesh,
        faces: crate::faces::PartFaces::Step {
            face_runs: &runs,
            triangles: 12,
        },
        edges: &[],
    };
    let block = |_: &str| -> Option<crate::PartView> {
        Some(crate::PartView {
            curves: None,
            top: 0.0,
            solid: Some(solid),
        })
    };
    let mut job = picked_job("step", r#"{ "faces": [2, 3, 4, 5] }"#, "{}");
    let op = &mut job.setups[0].operations[0];
    op.geometry.select = Selection::All;
    op.geometry.faces_sha256 = None;
    let outline = setup_tabs(&job, 0, &block).unwrap();
    assert_eq!(outline.len(), 2);
    assert!(
        outline.iter().all(|t| (t.top + 10.5).abs() < 1e-12),
        "{outline:?}"
    );
    let rect = [closed(&[
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 20.0),
        (0.0, 20.0),
    ])];
    let drawing = |_: &str| {
        Some(crate::PartView {
            curves: Some(&rect[..]),
            top: 0.0,
            solid: None,
        })
    };
    let drawn = setup_tabs(
        &picked_job("dxf", r#""all""#, r#"{ "bottom": -12 }"#),
        0,
        &drawing,
    )
    .unwrap();
    let (a, b) = (span_centres(&outline), span_centres(&drawn));
    assert_eq!(a.len(), b.len());
    for (p, q) in a.iter().zip(&b) {
        assert!(close(v(p.0, p.1), v(q.0, q.1), 1e-9), "{a:?} {b:?}");
    }
}

/// D149: every tab carries the job's `tabs.shape` and the operation's bottom, which a
/// triangular tab rises from; a job that names no shape has rectangular tabs. Handed to the
/// oracle as a triangular tab, the 10 mm wide, 1.5 mm high triangle under the 6 mm tool stands
/// 3 mm down its flank on the tool-centre line at its middle.
#[test]
fn a_tab_carries_its_shape_and_its_bottom_from_the_job() {
    use pathcraft_job::TabShape;
    use pathcraft_oracle as o;
    let parts = two_close_parts();
    let view = |_: &str| {
        Some(crate::PartView {
            curves: Some(&parts[..]),
            top: 0.0,
            solid: None,
        })
    };
    let tabs_of = |tabs: &str| setup_tabs(&two_close_parts_job(tabs), 0, &view).unwrap();
    let plain = tabs_of(r#""count": 2, "width": 10, "height": 1.5"#);
    let rect = tabs_of(r#""count": 2, "width": 10, "height": 1.5, "shape": "rect""#);
    let tri = tabs_of(r#""count": 2, "width": 10, "height": 1.5, "shape": "triangle""#);
    assert_eq!(plain.len(), 4);
    assert_eq!(plain, rect);
    assert!(plain.iter().all(|t| t.shape == TabShape::Rect));
    assert!(tri.iter().all(|t| t.shape == TabShape::Triangle));
    for (t, r) in tri.iter().zip(&rect) {
        // The shape changes nothing else: the same span, radius, top and bottom.
        assert_eq!(
            (&t.span, t.radius, t.top, t.bottom),
            (&r.span, r.radius, r.top, r.bottom)
        );
        assert_eq!((t.bottom, t.top), (-6.0, -4.5));
        let region = o::IgnoreRegion {
            shape: o::RegionShape::TriangleTab {
                span: t.span.iter().map(|p| [p.x, p.y]).collect(),
                radius: t.radius,
                base: t.bottom,
            },
            top: Some(t.top),
        };
        // The middle of the span's length (the tabs lie on straight edges).
        let (a, b) = (t.span[0], t.span[t.span.len() - 1]);
        let mid = (a + b) * 0.5;
        let h = region.tab_surface(mid.x, mid.y).unwrap();
        assert!((h - (t.top - 1.5 * 3.0 / 5.0)).abs() < 1e-9, "{h}");
    }
}
