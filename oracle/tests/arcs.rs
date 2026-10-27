//! Arcs and helices in the simulator (roadmap M1.15; oracle.md §2 steps 2–3): the chord bound,
//! the exact feed shares and bounding box, and gouge, ramp and envelope findings on arc lines.

mod common;
use common::*;
use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_oracle::arc::ArcPath;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;
use pathcraft_oracle::verify_sequence_with_stock;

/// A small deterministic generator (xorshift), so the random cases are reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

fn random_arc(rng: &mut Rng) -> ArcPath {
    let normals = [UnitVec3::Z, UnitVec3::Y, UnitVec3::X];
    let n = normals[(rng.next() * 3.0) as usize % 3];
    let center = v(
        rng.range(-20.0, 20.0),
        rng.range(-20.0, 20.0),
        rng.range(-5.0, 5.0),
    );
    let r0 = rng.range(0.05, 40.0);
    let r1 = r0 + rng.range(-0.002, 0.002);
    let (a0, a1) = (rng.range(-4.0, 4.0), rng.range(-4.0, 4.0));
    let nv = n.get();
    // Two in-plane axes for the normal.
    let (e1, e2) = if nv.z != 0.0 {
        (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0))
    } else if nv.y != 0.0 {
        (v(0.0, 0.0, 1.0), v(1.0, 0.0, 0.0))
    } else {
        (v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0))
    };
    let p = |a: f64, r: f64, h: f64| center + e1 * (r * m::cos(a)) + e2 * (r * m::sin(a)) + nv * h;
    let h = rng.range(-5.0, 5.0);
    let turns = if rng.next() < 0.2 { 2 } else { 0 };
    ArcPath::new(
        p(a0, r0, 0.0),
        p(a1, r1, h),
        center,
        n,
        rng.next() < 0.5,
        turns,
    )
    .unwrap()
}

#[test]
fn every_arc_point_lies_within_the_chord_tolerance_of_its_chord() {
    let eps = 0.0025;
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..300 {
        let arc = random_arc(&mut rng);
        let k = arc.chord_count(eps).unwrap();
        let angles = arc.chord_angles(k);
        let mut worst = 0.0f64;
        for w in angles.windows(2) {
            let (a, b) = (arc.point(w[0]), arc.point(w[1]));
            for s in 1..16 {
                let t = s as f64 / 16.0;
                let on_arc = arc.point(w[0] + (w[1] - w[0]) * t);
                let on_chord = a + (b - a) * t;
                worst = worst.max((on_arc - on_chord).length());
            }
        }
        assert!(worst <= eps * (1.0 + 1e-9), "{worst} > {eps} for {arc:?}");
    }
}

#[test]
fn full_circles_and_turns_sweep_whole_turns() {
    let c = v(0.0, 0.0, 0.0);
    let a = ArcPath::new(v(5.0, 0.0, 0.0), v(5.0, 0.0, -1.0), c, UnitVec3::Z, true, 0).unwrap();
    assert!((a.sweep() - 2.0 * m::PI).abs() < 1e-12);
    let a = ArcPath::new(v(5.0, 0.0, 0.0), v(5.0, 0.0, 0.0), c, UnitVec3::Z, false, 3).unwrap();
    assert!((a.sweep() - 8.0 * m::PI).abs() < 1e-12);
    let quarter =
        ArcPath::new(v(5.0, 0.0, 0.0), v(0.0, 5.0, 0.0), c, UnitVec3::Z, true, 0).unwrap();
    assert!((quarter.sweep() - m::PI / 2.0).abs() < 1e-12);
    let three_quarters =
        ArcPath::new(v(5.0, 0.0, 0.0), v(0.0, 5.0, 0.0), c, UnitVec3::Z, false, 0).unwrap();
    assert!((three_quarters.sweep() - 1.5 * m::PI).abs() < 1e-12);
    // The ends are exactly the program's.
    assert_eq!(quarter.point(0.0), v(5.0, 0.0, 0.0));
    assert_eq!(quarter.point(quarter.sweep()), v(0.0, 5.0, 0.0));
}

/// Dense samples of the arc: positions and unit tangents.
fn samples(arc: &ArcPath, n: usize) -> Vec<(Vec3, Vec3)> {
    (0..=n)
        .map(|i| {
            let t = arc.sweep() * i as f64 / n as f64;
            let tg = arc.tangent(t);
            (arc.point(t), tg * (1.0 / tg.length()))
        })
        .collect()
}

#[test]
fn feed_shares_and_extremes_match_dense_sampling() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for _ in 0..200 {
        let arc = random_arc(&mut rng);
        let s = samples(&arc, 20_000);
        let shares = arc.axis_shares();
        let comp = |p: Vec3, k: usize| [p.x, p.y, p.z][k];
        for (k, &share) in shares.iter().enumerate() {
            let dense = s.iter().map(|(_, t)| comp(*t, k).abs()).fold(0.0, f64::max);
            assert!(dense <= share + 1e-9, "axis {k}: {dense} > {share}");
            assert!(share <= dense + 1e-4, "axis {k}: {share} ≫ {dense}");
        }
        let mut pts: Vec<Vec3> = arc.extremes();
        pts.push(arc.point(0.0));
        pts.push(arc.point(arc.sweep()));
        for k in 0..3 {
            let hi = pts
                .iter()
                .map(|p| comp(*p, k))
                .fold(f64::NEG_INFINITY, f64::max);
            let lo = pts
                .iter()
                .map(|p| comp(*p, k))
                .fold(f64::INFINITY, f64::min);
            let dhi = s
                .iter()
                .map(|(p, _)| comp(*p, k))
                .fold(f64::NEG_INFINITY, f64::max);
            let dlo = s
                .iter()
                .map(|(p, _)| comp(*p, k))
                .fold(f64::INFINITY, f64::min);
            assert!(
                dhi <= hi + 1e-9 && dlo >= lo - 1e-9,
                "axis {k}: box misses samples"
            );
            assert!(
                hi <= dhi + 1e-3 && lo >= dlo - 1e-3,
                "axis {k}: box too large"
            );
        }
    }
}

/// Part: a block whose wall faces −Y at y = 10, standing in 20 × 20 stock.
fn wall_input() -> pathcraft_oracle::VerifyInput {
    input(
        box_mesh(v(0.0, 10.0, -10.0), v(20.0, 20.0, 0.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    )
}

/// A half circle of radius 8 (tool centre) bulging towards the wall, its apex `dy` past the
/// tangent position (cutter edge on the wall).
fn bulge_program(dy: f64) -> (Vec<String>, String) {
    let y0 = 10.0 - 3.0 - 8.0 + dy;
    let arc = format!("G2 X18 Y{} I8 J0 F800", f(y0));
    let lines = program(&[
        format!("G0 X2 Y{}", f(y0)),
        "G0 Z1".to_owned(),
        "G1 Z-2 F300".to_owned(),
        arc.clone(),
        "G0 Z5".to_owned(),
    ]);
    (lines, arc)
}

#[test]
fn an_arc_into_a_wall_gouges_at_its_line_and_one_just_clear_passes() {
    for (dy, gouge) in [(0.5, true), (0.012, true), (0.0, false), (-0.02, false)] {
        let (lines, arc) = bulge_program(dy);
        let r = verify(&text(&lines), &wall_input());
        let g: Vec<_> = r.with_code(code::GOUGE).collect();
        if gouge {
            assert!(!g.is_empty(), "dy {dy}: {:?}", blocks(&r));
            assert!(g.iter().all(|x| x.line == line_of(&lines, &arc)));
            // The exact check, once per arc.
            let exact: Vec<_> = g
                .iter()
                .filter(|x| x.detail.as_deref() == Some("exact"))
                .collect();
            assert_eq!(exact.len(), 1, "dy {dy}: {:?}", blocks(&r));
            assert!(
                exact[0].value.unwrap() >= dy - 1e-6,
                "dy {dy}: {:?}",
                exact[0]
            );
        } else {
            assert!(r.pass, "dy {dy}: {:?}", blocks(&r));
        }
        assert!(r.metrics.sweep_error_mm > 0.0);
    }
}

#[test]
fn a_circular_pocket_cut_with_arcs_has_the_analytic_volume() {
    // A 6 mm cutter on circles of radius 7 and 2 at depth 2 clears a disc of radius 10; the
    // helix down to the outer circle stays inside it.
    let inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(40.0, 40.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(40.0, 40.0, 0.0),
    );
    let mut body = vec![
        "G0 X20 Y20".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0 F300".to_owned(),
    ];
    body.push("G1 X27 F800".to_owned());
    body.push("G3 X27 Y20 Z-2 I-7 J0 F800".to_owned());
    body.push("G3 X27 Y20 I-7 J0".to_owned());
    body.push("G1 X22".to_owned());
    body.push("G3 X22 Y20 I-2 J0".to_owned());
    body.push("G0 Z5".to_owned());
    let lines = program(&body);
    let files = [pathcraft_oracle::ProgramFile {
        name: "p".into(),
        text: text(&lines),
        tool: None,
    }];
    let (r, _) = verify_sequence_with_stock(&files, &inp);
    assert!(r.pass, "{:?}", blocks(&r));
    let (rad, depth) = (10.0, 2.0);
    let truth = m::PI * rad * rad * depth;
    let cell = r.metrics.cell_mm;
    // oracle.md §3, "Analytic: volume", plus the chord error over the boundary.
    let bound = (2.0f64.sqrt() * 2.0 * m::PI * rad * cell * depth).min(0.01 * truth)
        + 2.0 * m::PI * rad * r.metrics.sweep_error_mm * depth;
    let got = r.metrics.removed_volume_mm3;
    assert!(got >= truth - bound, "{got} < {truth} − {bound}");
    assert!(got <= truth + bound, "{got} > {truth} + {bound}");
}

#[test]
fn a_helix_steeper_than_the_tool_allows_is_ramp_angle() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -5.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    let t = inp.tools.get_mut(&1).unwrap();
    t.center_cutting = false;
    t.max_ramp_angle = Some(5.0);
    // One turn of radius 4 is 25.13 mm long: 1.0 mm down is 2.28°, 3.0 mm is 6.8°.
    let gentle = "G2 X14 Y10 Z-1 I-4 J0 F500".to_owned();
    let steep = "G2 X14 Y10 Z-4 I-4 J0 F500".to_owned();
    let lines = program(&[
        "G0 X14 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z0 F300".to_owned(),
        gentle.clone(),
        steep.clone(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    let f: Vec<_> = r.with_code(code::RAMP_ANGLE).collect();
    assert_eq!(f.len(), 1, "{:?}", blocks(&r));
    assert_eq!(f[0].line, line_of(&lines, &steep));
    let want = m::atan(3.0 / (2.0 * m::PI * 4.0)) * 180.0 / m::PI;
    assert!((f[0].value.unwrap() - want).abs() < 1e-6, "{:?}", f[0]);
}

#[test]
fn a_g18_arc_sagging_into_a_floor_gouges_and_a_shallow_one_passes() {
    // Part top at z = −3; the arc runs in the XZ plane from z = −2.9 and sags by `sag`.
    let inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    for (sag, gouge) in [(0.15, true), (0.105, false)] {
        // Centre above the chord: (u + sag)² = 64 + u², so u = (64 − sag²)/(2·sag).
        let u = (64.0 - sag * sag) / (2.0 * sag);
        let arc = format!("G2 X18 Z-2.9 I8 K{}", f(u));
        let lines = program(&[
            "G0 X2 Y10".to_owned(),
            "G0 Z1".to_owned(),
            "G1 Z-2.9 F300".to_owned(),
            "G18".to_owned(),
            arc.clone(),
            "G17".to_owned(),
            "G0 Z5".to_owned(),
        ]);
        let r = verify(&text(&lines), &inp);
        if gouge {
            let g: Vec<_> = r.with_code(code::GOUGE).collect();
            assert!(!g.is_empty(), "sag {sag}: {:?}", blocks(&r));
            assert!(g.iter().all(|x| x.line == line_of(&lines, &arc)));
        } else {
            assert!(r.pass, "sag {sag}: {:?}", blocks(&r));
        }
    }
}

#[test]
fn an_arc_bulging_past_the_travel_is_envelope_while_its_ends_are_inside() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.limits.axes[0].max = Some(15.0);
    let ccw = "G3 X12 Y14 I0 J4 F800".to_owned(); // through x = 16
    let back = "G3 X12 Y6 I0 J-4 F800".to_owned(); // on round through x = 8
    let lines = program(&[
        "G0 X12 Y6".to_owned(),
        "G0 Z1".to_owned(),
        ccw.clone(),
        back.clone(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    let e: Vec<_> = r.with_code(code::ENVELOPE).collect();
    assert_eq!(e.len(), 1, "{:?}", blocks(&r));
    assert_eq!(e[0].line, line_of(&lines, &ccw));
    assert!((e[0].value.unwrap() - 16.0).abs() < 1e-9);
}

#[test]
fn an_arc_feed_component_is_checked_where_the_tangent_runs_along_the_axis() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.limits.axes[0].max_feed = 1000.0;
    // ±30° around the rightmost point: the X share stays at sin 30° = 0.5.
    let (c, r) = ((10.0, 10.0), 5.0);
    let (s, co) = (0.5, 3.0f64.sqrt() / 2.0);
    let ok = format!(
        "G3 X{} Y{} I{} J{} F1500",
        f(c.0 + r * co),
        f(c.1 + r * s),
        f(-r * co),
        f(r * s)
    );
    // From the rightmost point to the top: the tangent ends along −X.
    let fast = "G3 X10 Y15 I-5 J0 F1001".to_owned();
    let lines = program(&[
        format!("G0 X{} Y{}", f(c.0 + r * co), f(c.1 - r * s)),
        "G0 Z1".to_owned(),
        ok.clone(),
        format!("G1 X{} Y{} F800", f(c.0 + r), f(c.1)),
        fast.clone(),
        "G0 Z5".to_owned(),
    ]);
    let rep = verify(&text(&lines), &inp);
    let fl: Vec<_> = rep.with_code(code::FEED_LIMIT).collect();
    assert_eq!(fl.len(), 1, "{:?}", blocks(&rep));
    assert_eq!(fl[0].line, line_of(&lines, &fast));
    assert!((fl[0].value.unwrap() - 1001.0).abs() < 1e-6, "{:?}", fl[0]);
}

#[test]
fn an_arc_of_too_many_chords_is_unsupported_not_coarsened() {
    let mut inp = input(
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        v(0.0, 0.0, -10.0),
        v(20.0, 20.0, 0.0),
    );
    inp.dialect = pathcraft_gcode::Profile::rs274ngc();
    let big = "G2 X110 Y10 I-100 J0 P10000 F800".to_owned();
    let lines = program(&[
        "G0 X110 Y10".to_owned(),
        "G0 Z1".to_owned(),
        big.clone(),
        "G0 Z5".to_owned(),
    ]);
    let r = verify(&text(&lines), &inp);
    let u: Vec<_> = r.with_code(code::UNSUPPORTED).collect();
    assert_eq!(u.len(), 1, "{:?}", blocks(&r));
    assert_eq!(u[0].line, line_of(&lines, &big));
}
