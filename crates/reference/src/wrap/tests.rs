use super::*;
use pathcraft_geom::Vertex;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../../machines/generic-grbl-300x300.json");

/// The generic router with a rotary axis A of direction `dir` (crates/job/tests/turning.rs's).
fn machine(dir: [f64; 3]) -> Machine {
    let mut m = Machine::from_json(MACHINE).unwrap();
    m.id = "router-4".into();
    m.axes.push(pathcraft_job::Axis::Rotary {
        name: "A".into(),
        dir,
        pivot: [0.0, 150.0, -40.0],
        range: pathcraft_job::RotaryRange::Continuous(pathcraft_job::Continuous::Continuous),
        max_feed: 7200.0,
        max_accel: 3600.0,
        removable: false,
        body: None,
    });
    m.kinematics.part_side = vec!["A".into()];
    m
}

const R_STOCK: f64 = 15.0;

/// A rotary setup on cylinder stock of radius 15 and length 100 along X (x from 0 to 100, the
/// WCS origin on the axis), a 6 mm flat end mill, and one operation per (kind, bottom) of `ops`
/// (the kind as JSON), each wrapped about A.
fn job_on(dir: [f64; 3], ops: &[(&str, f64)]) -> (Job, Machine) {
    let m = machine(dir);
    let machines = BTreeMap::from([(m.id.clone(), m.clone())]);
    let ops: Vec<String> = ops
        .iter()
        .enumerate()
        .map(|(i, (kind, bottom))| {
            format!(
                r#"{{ "id": "op-{i}", "tool": "t", "kind": {kind},
                    "tool_axis": {{ "wrapped": {{ "joint": "A" }} }},
                    "geometry": {{ "part": "d" }},
                    "feeds": {{ "rpm": 18000, "cut": 1000, "plunge": 300 }},
                    "heights": {{ "bottom": {bottom} }} }}"#
            )
        })
        .collect();
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "machine": {{ "ref": {{ "id": "router-4" }} }},
        "tools": [{{ "id": "t", "tool": {{
            "number": 1, "name": "flat", "cutter": {{ "kind": "flat", "d": 6 }},
            "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70, "flutes": 2,
            "center_cutting": true }} }}],
        "parts": [{{ "id": "d",
            "source": {{ "path": "d.dxf", "sha256": "{}", "format": "dxf" }} }}],
        "setups": [{{
            "id": "s",
            "stock": {{ "shape": {{ "cylinder": {{
                "axis": [1, 0, 0], "center": [50, 0, 0], "radius": {R_STOCK}, "length": 100 }} }},
                "material": "aluminium" }},
            "wcs": {{ "register": "G54", "origin": {{ "explicit": [0, 0, 0] }} }},
            "workholding": {{ "rotary": {{ "joint": "A" }} }},
            "clearance": {{ "cylinder": {{}} }},
            "operations": [{}]
        }}]
    }}"#,
        "0".repeat(64),
        ops.join(", ")
    );
    let j = Job::from_json(&text, &machines).unwrap();
    (j, machines.into_values().next().unwrap())
}

fn job(ops: &[(&str, f64)]) -> (Job, Machine) {
    job_on([1.0, 0.0, 0.0], ops)
}

fn part(j: &Job, m: &Machine, curves: &[Polyline]) -> Result<Mesh, Error> {
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves),
            top: 0.0,
            solid: None,
        })
    };
    wrapped_part(j, 0, m, &view)
}

fn v(x: f64, y: f64) -> Vertex {
    Vertex::line(Vec2::new(x, y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    Polyline::new(vec![v(x0, y0), v(x1, y0), v(x1, y1), v(x0, y1)], true).unwrap()
}

fn line(a: Vec2, b: Vec2) -> Polyline {
    Polyline::new(vec![Vertex::line(a), Vertex::line(b)], false).unwrap()
}

/// A full circle of diameter `d` about `(x, y)`, two half arcs.
fn circle(x: f64, y: f64, d: f64) -> Polyline {
    let r = 0.5 * d;
    Polyline::new(
        vec![
            Vertex::arc(Vec2::new(x + r, y), 1.0),
            Vertex::arc(Vec2::new(x - r, y), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// Whether `p` lies inside closed mesh `mesh` (crossings of a ray in a fixed odd direction).
fn solid(mesh: &Mesh, p: Vec3) -> bool {
    let d = Vec3::new(0.1234, 0.5678, 0.8137);
    let mut n = 0;
    for [a, b, c] in mesh.iter_triangles() {
        let (e1, e2) = (b - a, c - a);
        let h = d.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-14 {
            continue;
        }
        let s = p - a;
        let u = s.dot(h) / det;
        let q = s.cross(e1);
        let w = d.dot(q) / det;
        let t = e2.dot(q) / det;
        if u >= 0.0 && w >= 0.0 && u + w <= 1.0 && t > 0.0 {
            n += 1;
        }
    }
    n % 2 == 1
}

/// The mesh's enclosed volume.
fn volume(mesh: &Mesh) -> f64 {
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

/// The point at axial `x`, at radial height `h` and tangential offset `t` from the radial line
/// through drawing arc length `s` (A along +X: s = 0 is +Z, s grows towards +Y).
fn at(x: f64, s: f64, h: f64, t: f64) -> Vec3 {
    let th = s / R_STOCK;
    let er = Vec3::new(0.0, m::sin(th), m::cos(th));
    let et = Vec3::new(0.0, m::cos(th), -m::sin(th));
    Vec3::new(x, 0.0, 0.0) + er * h + et * t
}

/// How far the reference may stand outside the cut: [`LINEAR_TOL`] from the wrap, twice that
/// from a profile's band (grown by it, and its arcs circumscribed within it), and a margin for
/// the probe.
const BOUND: f64 = 3.0 * LINEAR_TOL + 1e-4;

fn circumference() -> f64 {
    2.0 * std::f64::consts::PI * R_STOCK
}

#[test]
fn the_map_lays_the_drawing_under_the_tool_unmirrored() {
    let c = Cylinder {
        axis: Vec3::new(1.0, 0.0, 0.0),
        radius: 10.0,
        x0: 0.0,
        x1: 1.0,
    };
    // s = 0 is the top; a quarter turn on is +Y for A along +X (Z × u).
    let close = |a: Vec3, b: Vec3| (a - b).length() < 1e-12;
    assert!(close(c.point(3.0, 0.0, 10.0), Vec3::new(3.0, 0.0, 10.0)));
    let q = c.circumference() / 4.0;
    assert!(close(c.point(3.0, q, 10.0), Vec3::new(3.0, 10.0, 0.0)));
    // The point under the tool at joint angle a: kin's R_u(−a)·Ẑ, for A along −X too.
    let neg = Cylinder {
        axis: Vec3::new(-1.0, 0.0, 0.0),
        ..c
    };
    assert!(close(neg.point(3.0, q, 10.0), Vec3::new(-3.0, -10.0, 0.0)));
    // Unmirrored: (u, ∂p/∂s, outward) is right-handed for either sign.
    for cyl in [c, neg] {
        let p = cyl.point(2.0, 1.0, 10.0);
        let ds = cyl.point(2.0, 1.0 + 1e-6, 10.0) - p;
        let out = p - cyl.axis * cyl.axis.dot(p);
        assert!(cyl.axis.dot(ds.cross(out)) > 0.0);
    }
}

#[test]
fn a_wrapped_slot_keeps_its_width_at_every_depth() {
    // A slot along the axis: the tool's centre on x 30..70 at s = 20, 2 mm deep.
    let (j, m) = job(&[(r#"{ "profile": { "side": "on" } }"#, -2.0)]);
    let curves = [line(Vec2::new(30.0, 20.0), Vec2::new(70.0, 20.0))];
    let mesh = part(&j, &m, &curves).unwrap();
    // The reference stands within BOUND outside the cut, never inside it.
    for h in [14.6, 14.0, 13.1] {
        // Within the tool's radius (3) of the radial line through the slot's centre: cut.
        assert!(!solid(&mesh, at(50.0, 20.0, h, 3.0 - 1e-4)), "h {h}");
        assert!(!solid(&mesh, at(50.0, 20.0, h, -3.0 + 1e-4)), "h {h}");
        // Past it: material, at every depth (a radial wall would stand 3·(1 − h/15) inside).
        assert!(solid(&mesh, at(50.0, 20.0, h, 3.0 + BOUND)), "h {h}");
        assert!(solid(&mesh, at(50.0, 20.0, h, -3.0 - BOUND)), "h {h}");
    }
    // The floor: the cylinder 13 from the axis (its chords stand up to SHARE inside).
    assert!(!solid(&mesh, at(50.0, 20.0, 13.0 + 1e-4, 0.0)));
    assert!(solid(
        &mesh,
        at(50.0, 20.0, 13.0 - chain::SHARE - 1e-4, 0.0)
    ));
    // The ends of the slot: the footprint about its end points.
    assert!(!solid(&mesh, at(73.0 - 1e-4, 20.0, 14.0, 0.0)));
    assert!(solid(&mesh, at(73.0 + BOUND, 20.0, 14.0, 0.0)));
    assert!(solid(&mesh, at(27.0 - BOUND, 20.0, 14.0, 0.0)));
    // Elsewhere the stock.
    assert!(solid(&mesh, at(50.0, 40.0, 14.9, 0.0)));
    assert!(!solid(&mesh, at(50.0, 40.0, 15.01, 0.0)));
}

#[test]
fn a_groove_all_the_way_round_has_the_volume_of_its_ring() {
    // A pocket from x 40 to 50 over the whole circumference, 3 mm deep: its two edges at s = 0
    // and s = L meet on the cylinder.
    let l = circumference();
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, -3.0)]);
    let mesh = part(&j, &m, &[rect(40.0, 0.0, 50.0, l)]).unwrap();
    let pi = std::f64::consts::PI;
    let want = pi * R_STOCK * R_STOCK * 100.0 - pi * ((15.0 * 15.0) - (12.0 * 12.0)) * 10.0;
    let got = volume(&mesh);
    // The chords of the surface and the floor stand inside the arcs (≤ SHARE each).
    assert!(
        (got - want).abs() < 2e-3 * want / 100.0 + 0.5,
        "{got} vs {want}"
    );
    for s in [0.0, 1.0, l / 2.0, l - 0.01] {
        assert!(!solid(&mesh, at(45.0, s, 13.0, 0.0)), "s {s}");
        assert!(solid(&mesh, at(45.0, s, 11.99, 0.0)), "s {s}");
        assert!(solid(&mesh, at(39.99, s, 13.0, 0.0)), "s {s}");
        assert!(solid(&mesh, at(50.01, s, 13.0, 0.0)), "s {s}");
    }
}

#[test]
fn a_wrapped_pocket_with_an_island_has_parallel_walls() {
    // A pocket 20 × 30 (x 30..50, s −10..20, across the seam) with a 6 × 8 island.
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    let curves = [rect(30.0, -10.0, 50.0, 20.0), rect(37.0, 1.0, 43.0, 9.0)];
    let mesh = part(&j, &m, &curves).unwrap();
    // The pocket's wall at s = 20 is the side of a tool whose centre stood 3 mm inside it:
    // parallel to the radial line through s = 17, 3 mm off it.
    for h in [14.5, 13.5] {
        assert!(!solid(&mesh, at(40.0, 17.0, h, 2.99)), "h {h}");
        assert!(solid(&mesh, at(40.0, 17.0, h, 3.01)), "h {h}");
        assert!(!solid(&mesh, at(40.0, -7.0, h, -2.99)), "h {h}");
        assert!(solid(&mesh, at(40.0, -7.0, h, -3.01)), "h {h}");
        // The island's wall at s = 9: the side of a tool centred 3 mm outside, at s = 12.
        assert!(!solid(&mesh, at(40.0, 12.0, h, -2.99)), "h {h}");
        assert!(solid(&mesh, at(40.0, 12.0, h, -3.01)), "h {h}");
        // Its walls along the arc stand at x 37 and 43 at every depth.
        assert!(solid(&mesh, at(37.01, 5.0, h, 0.0)), "h {h}");
        assert!(!solid(&mesh, at(36.99, 5.0, h, 0.0)), "h {h}");
        assert!(!solid(&mesh, at(43.01, 5.0, h, 0.0)), "h {h}");
    }
    // The island's top is the stock; the floor beside it is cut to 13.
    assert!(solid(&mesh, at(40.0, 5.0, 14.99, 0.0)));
    assert!(!solid(&mesh, at(33.0, 0.0, 13.01, 0.0)));
    assert!(solid(&mesh, at(33.0, 0.0, 12.99, 0.0)));
}

#[test]
fn a_ring_of_holes_across_the_seam() {
    // Six 6 mm holes, 4 mm deep, one on the seam (s = 0), drilled with the 6 mm tool.
    let l = circumference();
    let (j, m) = job(&[(r#"{ "drill": {} }"#, -4.0)]);
    let curves: Vec<Polyline> = (0..6)
        .map(|i| circle(50.0, l * i as f64 / 6.0, 6.0))
        .collect();
    let mesh = part(&j, &m, &curves).unwrap();
    for i in 0..6 {
        let s = l * i as f64 / 6.0;
        for h in [14.5, 12.0, 11.1] {
            // The hole's wall: the drill's side, 3 mm from its radial axis.
            for (dx, t) in [(0.0, 2.99), (0.0, -2.99), (2.99, 0.0), (-2.99, 0.0)] {
                assert!(!solid(&mesh, at(50.0 + dx, s, h, t)), "hole {i}, h {h}");
            }
            for (dx, t) in [(0.0, 3.01), (0.0, -3.01), (3.01, 0.0), (-3.01, 0.0)] {
                assert!(solid(&mesh, at(50.0 + dx, s, h, t)), "hole {i}, h {h}");
            }
        }
        assert!(solid(&mesh, at(50.0, s, 10.99, 0.0)), "hole {i}");
    }
}

#[test]
fn an_axis_along_minus_x_mirrors_nothing() {
    // RS274's part-side A (direction −X): drawing x runs along −X, s from +Z towards −Y.
    let (j, m) = job_on([-1.0, 0.0, 0.0], &[(r#"{ "pocket": {} }"#, -1.0)]);
    let curves = [rect(-60.0, 5.0, -50.0, 10.0)];
    let mesh = part(&j, &m, &curves).unwrap();
    // Drawing (−55, 7.5) at radius 14.5: x = 55, angle 7.5/15 from +Z towards −Y.
    let th = 7.5 / R_STOCK;
    let p = Vec3::new(55.0, -14.5 * m::sin(th), 14.5 * m::cos(th));
    assert!(!solid(&mesh, p));
    let mirrored = Vec3::new(55.0, 14.5 * m::sin(th), 14.5 * m::cos(th));
    assert!(solid(&mesh, mirrored));
}

#[test]
fn what_cannot_be_represented_is_refused() {
    let l = circumference();
    let pocket = || job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    let code_of = |j: &Job, m: &Machine, c: &[Polyline]| part(j, m, c).unwrap_err();
    // Wider than the circumference.
    let (j, m) = pocket();
    let e = code_of(&j, &m, &[rect(30.0, 0.0, 40.0, l + 1.0)]);
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/operations/0/geometry"),
        "{e:?}"
    );
    // Running off an end of the cylinder.
    let (j, m) = pocket();
    let e = code_of(&j, &m, &[rect(95.0, 0.0, 105.0, 10.0)]);
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    // Two removals that overlap.
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, -2.0), (r#"{ "drill": {} }"#, -4.0)]);
    let e = code_of(
        &j,
        &m,
        &[rect(30.0, 0.0, 50.0, 20.0), circle(40.0, 10.0, 6.0)],
    );
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
    // A floor within the tool's radius of the axis.
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, -13.0)]);
    let e = code_of(&j, &m, &[rect(30.0, 0.0, 50.0, 20.0)]);
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/operations/0/heights/bottom")
    );
    // A bottom at or above the cylinder.
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, 0.0)]);
    let e = code_of(&j, &m, &[rect(30.0, 0.0, 50.0, 20.0)]);
    assert_eq!(e.code, code::INVALID_VALUE);
    // Kinds the wrapped reference does not derive.
    let (j, m) = job(&[(r#"{ "profile": { "side": "outside" } }"#, -1.0)]);
    assert_eq!(
        code_of(&j, &m, &[rect(30.0, 0.0, 50.0, 20.0)]).code,
        code::UNSUPPORTED
    );
    // A setup that is not wrapped.
    let (mut j, m) = pocket();
    j.setups[0].operations[0].tool_axis = ToolAxis::Fixed([0.0, 0.0, 1.0]);
    let e = code_of(&j, &m, &[rect(30.0, 0.0, 50.0, 20.0)]);
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
}

#[test]
fn hostile_numbers_are_errors_not_panics() {
    let pocket = || job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    let curves = [rect(30.0, 0.0, 50.0, 20.0)];
    // A zero, negative or NaN wrap radius (the job's validation refuses them; the reference
    // refuses them on its own).
    for r in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        let (mut j, m) = pocket();
        j.setups[0].operations[0].tool_axis = ToolAxis::Wrapped {
            joint: "A".into(),
            radius: Some(r),
        };
        let e = part(&j, &m, &curves).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{r}: {e:?}");
    }
    // NaN in the drawing.
    let (j, m) = pocket();
    let bad = Polyline::new(
        vec![v(30.0, 0.0), v(f64::NAN, 0.0), v(50.0, 20.0), v(30.0, 20.0)],
        true,
    );
    if let Ok(bad) = bad {
        assert!(part(&j, &m, &[bad]).is_err());
    }
    // NaN and infinite bottoms.
    for b in [f64::NAN, f64::NEG_INFINITY] {
        let (mut j, m) = pocket();
        j.setups[0].operations[0].heights.bottom = Some(b);
        assert!(part(&j, &m, &curves).is_err(), "{b}");
    }
    // Stock with NaN.
    let (mut j, m) = pocket();
    if let pathcraft_job::StockShape::Cylinder { length, .. } = &mut j.setups[0].stock.shape {
        *length = f64::NAN;
    }
    assert!(part(&j, &m, &curves).is_err());
}

#[test]
fn a_profile_all_the_way_round_and_a_hole_beside_it() {
    // A tool-wide groove: a profile on a line from s = 0 to s = L at x 30, 2 mm deep, and a
    // hole elsewhere 5 mm deep: two removals at two depths.
    let l = circumference();
    let (j, m) = job(&[
        (r#"{ "profile": { "side": "on" } }"#, -2.0),
        (r#"{ "drill": {} }"#, -5.0),
    ]);
    let curves = [
        line(Vec2::new(30.0, 0.0), Vec2::new(30.0, l)),
        circle(60.0, 10.0, 6.0),
    ];
    let view = |_: &str| {
        Some(PartView {
            curves: Some(&curves),
            top: 0.0,
            solid: None,
        })
    };
    // Each operation reads its own curve.
    let mut j = j;
    j.setups[0].operations[0].geometry.select = pathcraft_job::Selection::Curves(vec![0]);
    j.setups[0].operations[1].geometry.select = pathcraft_job::Selection::Curves(vec![1]);
    let mesh = wrapped_part(&j, 0, &m, &view).unwrap();
    let pi = std::f64::consts::PI;
    // The groove is 6 mm wide (plus the arcs' allowance) all round. The hole is the drill's
    // cylinder of radius 3 out from 10 from the axis to the surface (between 4.4 and 5 mm along
    // its axis), plus what the floor's cylinder (D144) takes below the drill's flat
    // bottom, ∫ t²/(2·10) over its disc = π·3⁴/80, and what the walls' allowance (≤ 3 µm over
    // a 19 mm round, 5 mm deep) adds: under 0.3 mm³.
    let groove = pi * ((15.0 * 15.0) - (13.0 * 13.0)) * (6.0 + 2.0 * LINEAR_TOL);
    let cyl = pi * (15.0 * 15.0) * 100.0;
    let got = volume(&mesh);
    let hole_lo = pi * 9.0 * (15.0 - 3.0 * 3.0 / 15.0 - 10.0);
    let hole_hi = pi * 9.0 * 5.0 + pi * 81.0 / 80.0 + 0.3;
    assert!(
        got < cyl - groove - hole_lo + 0.05 && got > cyl - groove - hole_hi - 0.05,
        "{got}: {} .. {}",
        cyl - groove - hole_hi,
        cyl - groove - hole_lo
    );
    for s in [0.0, l / 3.0, l - 0.5] {
        assert!(!solid(&mesh, at(32.99, s, 13.5, 0.0)), "s {s}");
        assert!(solid(&mesh, at(33.01, s, 13.5, 0.0)), "s {s}");
        assert!(solid(&mesh, at(30.0, s, 12.99, 0.0)), "s {s}");
    }
    assert!(!solid(&mesh, at(60.0, 10.0, 10.01, 2.99)));
    assert!(solid(&mesh, at(60.0, 10.0, 10.01, 3.01)));
    assert!(solid(&mesh, at(60.0, 10.0, 9.99, 0.0)));
}

#[test]
fn a_sharp_material_corner_the_walls_would_round_is_refused() {
    // A diamond island: at its corners across the axis the cut's wall rounds the corner by
    // more than the reference represents with straight walls.
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    let island = Polyline::new(
        vec![v(40.0, 0.0), v(45.0, 5.0), v(40.0, 10.0), v(35.0, 5.0)],
        true,
    )
    .unwrap();
    let e = part(&j, &m, &[rect(25.0, -15.0, 55.0, 25.0), island]).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/operations/0/geometry"),
        "{e:?}"
    );
    assert!(
        e.message.contains("corner of the material"),
        "{}",
        e.message
    );
}

/// Whether the point at drawing (`x`, `s`), radius `rho` lies in the true cut of a tool of
/// radius 3 whose centre runs from `a` to `b` (radial axis, floor below `rho`): the footprint
/// about the nearest of 2 000 centres, refined by golden-section search.
fn in_true_slot(a: Vec2, b: Vec2, x: f64, s: f64, rho: f64) -> bool {
    let f = |t: f64| {
        let c = a + (b - a) * t;
        let sn = m::sin((s - c.y) / R_STOCK);
        (x - c.x) * (x - c.x) + rho * rho * sn * sn
    };
    let n = 2_000;
    let best = (0..=n)
        .map(|i| i as f64 / n as f64)
        .min_by(|p, q| f(*p).total_cmp(&f(*q)))
        .unwrap();
    let (mut lo, mut hi) = (
        (best - 1.0 / n as f64).max(0.0),
        (best + 1.0 / n as f64).min(1.0),
    );
    for _ in 0..60 {
        let (p, q) = (lo + (hi - lo) * 0.382, lo + (hi - lo) * 0.618);
        if f(p) < f(q) {
            hi = q;
        } else {
            lo = p;
        }
    }
    f((lo + hi) / 2.0).min(f(best)) <= 9.0
}

#[test]
fn a_diagonal_slot_matches_the_swept_tool_within_the_bound() {
    // A slot at 45° on the unrolled plane (a helix), 3 mm deep: its walls twist with depth.
    let (a, b) = (Vec2::new(30.0, 10.0), Vec2::new(60.0, 40.0));
    let (j, mm) = job(&[(r#"{ "profile": { "side": "on" } }"#, -3.0)]);
    let mesh = part(&j, &mm, &[line(a, b)]).unwrap();
    let mid = (a + b) * 0.5;
    let n = Vec2::new(1.0, -1.0) * (1.0 / 2.0f64.sqrt());
    for rho in [14.8, 13.5, 12.2] {
        for side in [1.0, -1.0] {
            // The true wall along the plane's normal through the middle, by bisection.
            let pt = |d: f64| mid + n * (side * d);
            let (mut lo, mut hi) = (0.0, 6.0);
            for _ in 0..60 {
                let d = (lo + hi) / 2.0;
                let p = pt(d);
                if in_true_slot(a, b, p.x, p.y, rho) {
                    lo = d;
                } else {
                    hi = d;
                }
            }
            let probe = |d: f64| {
                let p = pt(d);
                let th = p.y / R_STOCK;
                Vec3::new(p.x, rho * m::sin(th), rho * m::cos(th))
            };
            assert!(
                !solid(&mesh, probe(lo - 1e-4)),
                "rho {rho} side {side} wall {lo}"
            );
            assert!(
                solid(&mesh, probe(lo + BOUND)),
                "rho {rho} side {side} wall {lo}"
            );
        }
    }
}

#[test]
fn a_ring_round_the_cylinder_beside_a_hole_is_no_overlap() {
    // A tool-wide groove all the way round at x 85, and a hole at x 60 (the groove at +x of
    // the other removal).
    let l = circumference();
    let (mut j, m) = job(&[
        (r#"{ "drill": {} }"#, -4.0),
        (r#"{ "profile": { "side": "on" } }"#, -2.0),
    ]);
    j.setups[0].operations[0].geometry.select = pathcraft_job::Selection::Curves(vec![0]);
    j.setups[0].operations[1].geometry.select = pathcraft_job::Selection::Curves(vec![1]);
    let curves = [
        circle(60.0, 10.0, 6.0),
        line(Vec2::new(85.0, 0.0), Vec2::new(85.0, l)),
    ];
    let mesh = part(&j, &m, &curves).unwrap();
    assert!(!solid(&mesh, at(85.0, 3.0, 13.5, 0.0)));
    assert!(!solid(&mesh, at(60.0, 10.0, 12.0, 0.0)));
    assert!(solid(&mesh, at(72.0, 10.0, 13.5, 0.0)));
}

#[test]
fn a_wrap_cylinder_past_the_stock_or_a_lost_angle_is_refused() {
    let curves = [rect(30.0, 0.0, 50.0, 20.0)];
    // A `radius` larger than the stock's.
    let (mut j, m) = job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    j.setups[0].operations[0].tool_axis = ToolAxis::Wrapped {
        joint: "A".into(),
        radius: Some(20.0),
    };
    let e = part(&j, &m, &curves).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::UNSUPPORTED, "/setups/0/stock/shape"),
        "{e:?}"
    );
    // A smaller one is the part: the stock beyond it is leftover.
    let (mut j, m) = job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    j.setups[0].operations[0].tool_axis = ToolAxis::Wrapped {
        joint: "A".into(),
        radius: Some(14.0),
    };
    assert!(part(&j, &m, &curves).is_ok());
    // A drawing so far round that its angle is lost to rounding.
    let (j, m) = job(&[(r#"{ "pocket": {} }"#, -2.0)]);
    let e = part(&j, &m, &[rect(30.0, 1e17, 50.0, 1e17 + 1e3)]).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e:?}");
}

#[test]
fn slots_at_any_angle_are_derived() {
    // Slots in the review's directions, shorter: where a cap meets a side the two edges are
    // collinear only up to rounding.
    for (d, depth) in [((8.0, 8.0), -1.0), ((8.0, 8.0), -6.0), ((10.0, 1.0), -2.0)] {
        let (j, m) = job(&[(r#"{ "profile": { "side": "on" } }"#, depth)]);
        let c = [line(Vec2::new(20.0, 5.0), Vec2::new(20.0 + d.0, 5.0 + d.1))];
        assert!(part(&j, &m, &c).is_ok(), "{d:?} at {depth}");
    }
}
