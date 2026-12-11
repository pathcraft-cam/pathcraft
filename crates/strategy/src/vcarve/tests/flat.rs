//! Flat-bottom mode (M5.8): the walls down to the floor against the analytic V, the offset
//! curves, the passes, and the floor material neither end mill reached.

use super::*;
use crate::Bend;
use crate::material::Cut;
use crate::material::InProcess;
use pathcraft_job::Pocket;
use std::sync::Arc;

fn endmill(d: f64) -> Tool {
    Tool {
        number: 1,
        name: "flat".into(),
        cutter: Cutter::Flat { d },
        measured_d: None,
        flute_length: 20.0,
        shank_d: d,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// The context of a flat-bottom carving `depth` deep after the cuts `cuts`.
fn flat_ctx(curves: Vec<Polyline>, tool: Tool, depth: f64, cuts: Vec<Arc<Cut>>) -> Context {
    let mut c = ctx(curves, tool);
    c.heights.bottom = Some(-depth);
    c.material = Some(Arc::new(InProcess::new(OP, c.stock, cuts)));
    c
}

fn carve_flat(c: &Context) -> Result<Plan, StrategyError> {
    plan(
        &OpKind::Vcarve(Vcarve {
            flat_bottom: true,
            ..Vcarve::default()
        }),
        c,
    )
}

/// The cut of a pocket (`rest` or not) of the curves with an end mill of diameter `d`, down to
/// `depth` with `allowance` on the walls, after the cuts `before`.
fn pocket_cut(
    curves: &[Polyline],
    d: f64,
    depth: f64,
    allowance: f64,
    before: &[Arc<Cut>],
) -> Arc<Cut> {
    let mut c = ctx(curves.to_vec(), endmill(d));
    c.heights.bottom = Some(-depth);
    c.heights.allowance_xy = Some(allowance);
    let rest = !before.is_empty();
    if rest {
        c.material = Some(Arc::new(InProcess::new(OP, c.stock, before.to_vec())));
    }
    let kind = OpKind::Pocket(Pocket {
        rest,
        ..Pocket::default()
    });
    let p = plan(&kind, &c).unwrap();
    Arc::new(Cut {
        op_pointer: OP.into(),
        tool: c.tool.clone(),
        toolpath: p.toolpath,
    })
}

/// Tool positions along the plan's chains, at most `step` apart, on the arcs where a move is
/// one.
pub(super) fn positions_on_arcs(p: &Plan, step: f64) -> Vec<Vec3> {
    let mut out = Vec::new();
    for ch in &p.toolpath.chains {
        out.push(ch.points[0]);
        for (k, w) in ch.points.windows(2).enumerate() {
            match ch.bends.get(k) {
                Some(&Bend::Arc { center, ccw }) => {
                    let (c, z) = (center.xy(), w[0].z);
                    assert_eq!(w[1].z, z, "a level arc");
                    let (u, e) = (w[0].xy() - c, w[1].xy() - c);
                    let r = u.length();
                    assert!((e.length() - r).abs() < 1e-6, "the ends lie on the circle");
                    let mut sweep = m::atan2(u.cross(e), u.dot(e));
                    if ccw && sweep <= 0.0 {
                        sweep += 2.0 * m::PI;
                    }
                    if !ccw && sweep >= 0.0 {
                        sweep -= 2.0 * m::PI;
                    }
                    let n = ((sweep.abs() * r) / step).ceil().max(1.0) as usize;
                    let a0 = m::atan2(u.y, u.x);
                    for i in 1..=n {
                        let a = a0 + sweep * (i as f64 / n as f64);
                        out.push(Vec3::new(c.x + r * m::cos(a), c.y + r * m::sin(a), z));
                    }
                }
                _ => {
                    let n = ((w[1] - w[0]).length() / step).ceil().max(1.0) as usize;
                    for i in 1..=n {
                        out.push(w[0] + (w[1] - w[0]) * (i as f64 / n as f64));
                    }
                }
            }
        }
    }
    out
}

fn star(points: usize, outer: f64, inner: f64) -> Polyline {
    let pts: Vec<(f64, f64)> = (0..2 * points)
        .map(|k| {
            let a = m::PI * k as f64 / points as f64 + 0.3;
            let r = if k % 2 == 0 { outer } else { inner };
            (r * m::cos(a), r * m::sin(a))
        })
        .collect();
    poly(&pts)
}

/// Shapes with a floor at 1.5 mm for the bits below: sharp corners, reflex corners (arcs in
/// the offset curves), a hole, round ends, acute points.
fn flat_shapes() -> Vec<(&'static str, Vec<Polyline>)> {
    let mut all = shapes();
    all.push(("star", vec![star(5, 14.0, 6.0)]));
    all
}

/// The package's analytic check with a flat floor: along the whole path the tip is never
/// deeper than the floor and the cone never wider than the region where it stands; the walls
/// it leaves are, at any point nearer the outline than the floor's edge, as deep as the
/// distance to the outline over tan θ (the analytic V, within the oracle's gouge tolerance of
/// 0.01 mm and never deeper); beyond the floor's edge nothing is deeper than the floor, and
/// nothing is cut outside the region.
#[test]
fn flat_walls_are_the_analytic_v_down_to_the_floor() {
    const F: f64 = 1.5;
    for (angle, tip_d) in [(90.0, 0.0), (60.0, 0.0), (60.0, 0.4)] {
        for (name, curves) in flat_shapes() {
            let c = flat_ctx(curves, vbit(angle, tip_d), F, vec![]);
            let (t, a) = cone(&c);
            let p = carve_flat(&c).unwrap_or_else(|e| panic!("{name} {angle}: {e:?}"));
            let walls = walls(&c);
            let regions = regions(&c);
            let tips = positions_on_arcs(&p, 0.02);
            let mut at_floor = 0;
            for tip in &tips {
                let depth = -tip.z;
                assert!(depth <= F + 1e-9, "{name}: {depth} below the floor");
                at_floor += usize::from((depth - F).abs() < 1e-9);
                let r = clearance(&walls, tip.xy());
                assert!(
                    a + depth * t <= r + 1e-6,
                    "{name} {angle}: at {} the cone is {} wide in a clearance of {r}",
                    tip.xy(),
                    a + depth * t
                );
            }
            assert!(at_floor > 100, "{name}: {at_floor} positions on the floor");
            let bb = regions
                .iter()
                .map(Region::bbox)
                .reduce(pathcraft_geom::Aabb2::union)
                .unwrap();
            let (mut wall_pts, mut floor_pts) = (0, 0);
            for (sx, sy) in scatter(600) {
                let q = v(
                    bb.min.x - 1.0 + (bb.size().x + 2.0) * sx,
                    bb.min.y - 1.0 + (bb.size().y + 2.0) * sy,
                );
                let got = carved(&tips, t, a, q);
                if !regions.iter().any(|r| r.contains(q)) {
                    assert!(got <= 1e-9, "{name}: cut {got} outside the region at {q}");
                    continue;
                }
                let d = clearance(&walls, q);
                // The flank through the outline: d / tan θ deep at d from it. A tip flat cuts
                // its own width flat along the centre lines, at most a / tan θ above the V.
                let want = d / t;
                if want < F - 0.02 {
                    wall_pts += 1;
                    assert!(
                        got <= want + 1e-9 && got > want - 0.01 - a / t,
                        "{name} {angle}/{tip_d}: the wall at {q} is {got} deep, the V is {want}"
                    );
                } else {
                    floor_pts += 1;
                    assert!(got <= F + 1e-9, "{name}: {got} below the floor at {q}");
                }
            }
            assert!(
                wall_pts > 50 && floor_pts > 20,
                "{name}: {wall_pts} {floor_pts}"
            );
        }
    }
}

/// The runs of `pts` above `z` (the excursions up the centre line from a loop at `z`), each
/// with the point before and after it (the centre line's end on the level).
fn excursions(pts: &[Vec3], z: f64) -> Vec<&[Vec3]> {
    let mut out = Vec::new();
    let mut k = 0;
    while k < pts.len() {
        if pts[k].z > z + 1e-9 {
            let start = k.saturating_sub(1);
            while k < pts.len() && pts[k].z > z + 1e-9 {
                k += 1;
            }
            out.push(&pts[start..(k + 1).min(pts.len())]);
        }
        k += 1;
    }
    out
}

/// A rectangle 20 × 8 with a 90° bit and a floor 2 mm down: the floor's edge once around, 2 mm
/// (and the wall margin) inside the outline with the tip on the floor, and at each of its
/// corners the branch up into the outline's corner and back down the same path, in the one
/// chain.
#[test]
fn a_rectangle_is_four_corner_branches_and_the_floors_edge() {
    let c = flat_ctx(
        vec![rect(0.0, 0.0, 20.0, 8.0)],
        vbit(90.0, 0.0),
        2.0,
        vec![],
    );
    let p = carve_flat(&c).unwrap();
    let chains = &p.toolpath.chains;
    let inset = 2.0 + margin(1.0);
    assert_eq!(chains.len(), 1, "{chains:#?}");
    let pts = cut(&chains[0]);
    assert_eq!(pts.first(), pts.last());
    let branches = excursions(pts, -2.0);
    assert_eq!(branches.len(), 4, "{pts:?}");
    for b in &branches {
        // From the floor's corner up to the corner's margin point (no depth), and back down
        // the same path.
        let n = b.len();
        assert!(n >= 3 && n % 2 == 1, "{b:?}");
        for k in 0..n / 2 {
            assert_eq!(b[k], b[n - 1 - k], "{b:?}");
        }
        let (low, top) = (b[0], b[n / 2]);
        assert!(top.z.abs() < 1e-9 && (low.z + 2.0).abs() < 1e-9, "{b:?}");
        let corner = v(
            if low.x < 10.0 { inset } else { 20.0 - inset },
            if low.y < 4.0 { inset } else { 8.0 - inset },
        );
        // At most `FIT` beyond the floor's corner, the loop's vertex, on the floor (where the
        // region is that little wider than the bit cuts, the centre line carves it).
        assert!(
            (low.xy() - corner).length() < 2.0 * super::super::flat::FIT,
            "{low} {corner} {b:?}"
        );
    }
    // The ring: the points on the floor's edge, without the branches' ends beside its corners.
    let mut ring: Vec<Vec3> = Vec::new();
    for &q in pts.iter().filter(|q| q.z == -2.0) {
        let d = q.x.min(20.0 - q.x).min(q.y).min(8.0 - q.y);
        if (d - inset).abs() < 1e-9 {
            if ring.last() != Some(&q) {
                ring.push(q);
            }
        } else {
            assert!((d - inset).abs() < 2.0 * super::super::flat::FIT, "{q}");
        }
    }
    let len: f64 = ring.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    assert!(
        (len - 2.0 * (20.0 + 8.0 - 4.0 * inset)).abs() < 1e-6,
        "{len}"
    );
    // Every chain ends at the top, and enters as a plunge.
    for ch in chains {
        let n = ch.points.len();
        assert_eq!(ch.points[n - 1].z, 0.0);
        // Straight up, unless the cut itself ends at the top (a branch cut into its corner).
        assert!(
            ch.points[n - 1].xy() == ch.points[n - 2].xy() || cut(ch).len() == n,
            "{ch:?}"
        );
        assert!(ch.enters_material && ch.material_top == 0.0);
        assert!(ch.bends.is_empty() || ch.bends.len() == n - 1);
    }
    // No depth limit is reported: the floor is meant.
    assert!(
        p.diagnostics.iter().all(|d| d.code != code::DEPTH_LIMITED),
        "{:#?}",
        p.diagnostics
    );
}

/// A region the bit fits whole above the floor is carved as without the mode, and has no
/// floor to report.
#[test]
fn a_narrow_region_is_carved_as_without_a_floor() {
    let curves = vec![rect(0.0, 0.0, 20.0, 3.0)];
    let flat = carve_flat(&flat_ctx(curves.clone(), vbit(90.0, 0.0), 2.0, vec![])).unwrap();
    let plain = carve(&ctx(curves, vbit(90.0, 0.0))).unwrap();
    assert_eq!(flat.toolpath, plain.toolpath);
    assert!(flat.diagnostics.is_empty(), "{:#?}", flat.diagnostics);
}

/// With a step-down each level is a carving with its floor at the level: its offset curve lies
/// where the bit is as wide as the wall is far, no pass is deeper than its level, and together
/// the passes leave the walls of one pass.
#[test]
fn a_step_down_cuts_the_walls_level_by_level() {
    let mut c = flat_ctx(
        vec![rect(0.0, 0.0, 20.0, 10.0)],
        vbit(60.0, 0.0),
        3.0,
        vec![],
    );
    let one = carve_flat(&c).unwrap();
    c.heights.step_down = Some(1.0);
    let stepped = carve_flat(&c).unwrap();
    let (t, a) = cone(&c);
    let walls = walls(&c);
    // The loops, in order: every half step (0.5 mm) down to 3 mm, each at its own distance
    // from the outline.
    let loops: Vec<&Chain> = stepped
        .toolpath
        .chains
        .iter()
        .filter(|ch| cut(ch).first() == cut(ch).last() && cut(ch).len() > 2)
        .collect();
    assert_eq!(loops.len(), 6);
    for (k, ch) in loops.iter().enumerate() {
        let level = (k + 1) as f64 * 0.5;
        // On the level, less the corner branches cut from the loop's corners (above it, and
        // their ends at most `FIT` further from the walls).
        let fit = super::super::flat::FIT;
        for q in cut(ch) {
            assert!(q.z >= -level - 1e-9, "{q}");
            if q.z > -level + 1e-9 {
                continue;
            }
            let r = clearance(&walls, q.xy()) - (level * t + margin(t));
            assert!((-1e-9..fit + 1e-9).contains(&r), "{q}: {r}");
        }
        assert_eq!(excursions(cut(ch), -level).len(), 4, "{ch:?}");
    }
    // Chains never get deeper again along the order they are cut in.
    let deepest: Vec<f64> = stepped
        .toolpath
        .chains
        .iter()
        .map(|ch| ch.points.iter().fold(0.0, |d: f64, q| d.max(-q.z)))
        .collect();
    assert!(
        deepest.windows(2).all(|w| w[0] <= w[1] + 1e-9),
        "{deepest:?}"
    );
    let (tips_one, tips_stepped) = (positions(&one, 0.02), positions(&stepped, 0.02));
    for (sx, sy) in scatter(300) {
        let q = v(20.0 * sx, 10.0 * sy);
        let (x, y) = (carved(&tips_one, t, a, q), carved(&tips_stepped, t, a, q));
        assert!((x - y).abs() < 2e-3, "at {q}: {x} in one pass, {y} in six");
    }
}

/// The floor material no tool reached is a warning with its location. The exit criterion's
/// test: with a 6 mm clearing pocket alone its end mill leaves the floor's four corners, more
/// than [`crate::vcarve::flat::CORNER`] deep, each a warning near that corner; the corner cleanup (a `rest`
/// pocket with a smaller end mill) takes them, and the warnings go; without any operation
/// before, the whole floor stands. A 3 mm pocket's corners the bit carves itself
/// (`a_flat_carving_carves_the_corners_its_pocket_left`).
#[test]
fn floor_material_no_tool_reached_is_a_warning_with_its_location() {
    const F: f64 = 2.0;
    let curves = vec![rect(0.0, 0.0, 30.0, 16.0)];
    let bit = vbit(60.0, 0.0);
    let t = m::tan(m::deg_to_rad(30.0));
    let inset = F * t;
    let unreachable = |cuts: Vec<Arc<Cut>>| -> Vec<Diagnostic> {
        let p = carve_flat(&flat_ctx(curves.clone(), bit.clone(), F, cuts)).unwrap();
        assert!(
            p.diagnostics.iter().all(|d| d.code == code::UNREACHABLE
                && d.severity == Severity::Warning
                && d.pointer == format!("{OP}/geometry")),
            "{:#?}",
            p.diagnostics
        );
        p.diagnostics
    };
    // Nothing before: the whole floor, with what to add.
    let none = unreachable(vec![]);
    assert_eq!(none.len(), 1, "{none:#?}");
    let area = (30.0 - 2.0 * inset) * (16.0 - 2.0 * inset);
    assert!(
        none[0].message.contains(&format!("about {area:.2} mm²"))
            && none[0].message.contains("flat floor")
            && none[0].message.contains("add the pocket"),
        "{}",
        none[0].message
    );
    // The clearing pocket (a 6 mm end mill): the four corners of the floor, r²·(1 − π/4) each.
    let clear = pocket_cut(&curves, 6.0, F, inset, &[]);
    let corners = unreachable(vec![clear.clone()]);
    assert_eq!(corners.len(), 4, "{corners:#?}");
    let corner_area = 3.0 * 3.0 * (1.0 - m::PI / 4.0);
    let mut seen = [false; 4];
    for d in &corners {
        let a: f64 = d
            .message
            .strip_prefix("about ")
            .and_then(|s| s.split(' ').next())
            .and_then(|s| s.parse().ok())
            .unwrap();
        assert!((a - corner_area).abs() < 0.05, "{}", d.message);
        // "... near (x, y)": within the corner's leftover.
        let near = d.message.rsplit("near ").next().unwrap();
        let xy: Vec<f64> = near
            .trim_matches(|ch| ch == '(' || ch == ')')
            .split(", ")
            .map(|s| s.parse().unwrap())
            .collect();
        let k = usize::from(xy[0] > 15.0) + 2 * usize::from(xy[1] > 8.0);
        seen[k] = true;
        let corner = v(
            if xy[0] > 15.0 { 30.0 - inset } else { inset },
            if xy[1] > 8.0 { 16.0 - inset } else { inset },
        );
        assert!((v(xy[0], xy[1]) - corner).length() < 1.2, "{}", d.message);
    }
    assert_eq!(seen, [true; 4]);
    // With the corner cleanup (a 1 mm end mill, `rest`): what is left is below the smallest
    // piece that is reported.
    let cleanup = pocket_cut(&curves, 1.0, F, inset, std::slice::from_ref(&clear));
    assert!(!cleanup.toolpath.chains.is_empty());
    let crumb = 0.5 * 0.5 * (1.0 - m::PI / 4.0);
    assert!(crumb < std::hint::black_box(crate::rest::MIN_AREA));
    assert_eq!(unreachable(vec![clear, cleanup]), vec![]);
}

/// The review of #418: material no level of the corner passes comes near is no carved floor.
/// A pocket that leaves an island's foot standing in mid-floor (its curves have the island, the
/// carving's do not): the bit carves the floor's corners, and the island's foot, far from the
/// offset curve, is a warning with its place, as before the corner passes.
#[test]
fn floor_material_no_level_comes_near_is_still_reported() {
    const F: f64 = 2.0;
    let outer = rect(0.0, 0.0, 30.0, 16.0);
    let island = rect(12.0, 5.0, 18.0, 11.0);
    for (angle, tip_d) in [(60.0, 0.0), (90.0, 0.4)] {
        let probe = flat_ctx(vec![outer.clone()], vbit(angle, tip_d), F, vec![]);
        let (t, a) = cone(&probe);
        let clear = pocket_cut(&[outer.clone(), island.clone()], 1.0, F, F * t + a, &[]);
        let p = carve_flat(&flat_ctx(
            vec![outer.clone()],
            vbit(angle, tip_d),
            F,
            vec![clear],
        ))
        .unwrap();
        let floor: Vec<&Diagnostic> = p
            .diagnostics
            .iter()
            .filter(|d| d.message.contains("flat floor"))
            .collect();
        assert_eq!(floor.len(), 1, "{angle}/{tip_d}: {:#?}", p.diagnostics);
        let m = &floor[0].message;
        let area: f64 = m
            .strip_prefix("about ")
            .and_then(|s| s.split(' ').next())
            .and_then(|s| s.parse().ok())
            .unwrap();
        assert!(area > 36.0, "{angle}/{tip_d}: {m}");
        let xy: Vec<f64> = m
            .rsplit("near ")
            .next()
            .unwrap()
            .trim_matches(|ch| ch == '(' || ch == ')')
            .split(", ")
            .map(|s| s.parse().unwrap())
            .collect();
        assert!(
            (v(xy[0], xy[1]) - v(15.0, 8.0)).length() < 1.0,
            "{angle}/{tip_d}: {m}"
        );
    }
}

/// The bit carves the corners of the floor its clearing pocket left (`flat` module docs, "The
/// floor's corners"): after a 3 mm pocket alone nothing is reported, and every point of the
/// corners' material is cut to within [`crate::vcarve::flat::RIDGE`] of the floor, by tips that stay where the
/// cone keeps off the walls (at least a + F·tan θ from the outline). The same for a bit with a
/// tip flat, whose ring the pocket leaves to it.
#[test]
fn a_flat_carving_carves_the_corners_its_pocket_left() {
    const F: f64 = 2.0;
    let curves = vec![rect(0.0, 0.0, 30.0, 16.0)];
    // (angle, tip diameter, start depth S): the walls start S down, so the floor's edge and
    // the offset curve lie (F − S)·tan θ in.
    for (angle, tip_d, start) in [
        (60.0, 0.0, 0.0),
        (90.0, 0.0, 0.0),
        (90.0, 0.4, 0.0),
        (60.0, 0.0, 0.5),
    ] {
        let probe = flat_ctx(curves.clone(), vbit(angle, tip_d), F, vec![]);
        let (t, a) = cone(&probe);
        let walls = walls(&probe);
        let w = (F - start) * t;
        let clear = pocket_cut(&curves, 3.0, F, w + a, &[]);
        let c = flat_ctx(curves.clone(), vbit(angle, tip_d), F, vec![clear]);
        let p = plan(
            &OpKind::Vcarve(Vcarve {
                flat_bottom: true,
                start_depth: start,
                inlay: None,
            }),
            &c,
        )
        .unwrap();
        let case = format!("{angle}/{tip_d}/S {start}");
        // (A tip flat also leaves the outline's sharp corners: a warning of its own.)
        assert!(
            !p.diagnostics
                .iter()
                .any(|d| d.message.contains("flat floor")),
            "{case}: {:#?}",
            p.diagnostics
        );
        let tips = positions(&p, 0.001);
        let keep = a + w + margin(t);
        for q in &tips {
            assert!(
                clearance(&walls, q.xy()) >= keep - 1e-6 || q.z > -F + 1e-9,
                "{case}: a tip on the floor at {q}, nearer the outline than {keep}"
            );
        }
        // The 3 mm tool's leftover in the floor's corner at (keep, keep): out to
        // 1.5·(√2 − 1) along the bisector, 1.5·(1 − sin 45°) from the floor's edges.
        let lo = v(keep, keep);
        for (sx, sy) in scatter(400) {
            let q = lo + v(0.65 * sx, 0.65 * sy);
            let centre = lo + v(1.5, 1.5);
            if (q - centre).length() < 1.5 {
                continue;
            }
            let got = carved(&tips, t, a, q);
            assert!(
                got >= F - crate::vcarve::flat::RIDGE - 1e-6,
                "{case}: at {q} the floor's corner is cut to {got}, not {F}"
            );
        }
    }
}

/// A tip flat clears the ring it runs in: a pocket that leaves that ring to the bit (its
/// allowance larger by the flat's width) leaves nothing to report but its corners.
#[test]
fn the_tip_flat_clears_its_ring_of_the_floor() {
    const F: f64 = 2.0;
    let curves = vec![circle(0.0, 0.0, 12.0)];
    let bit = vbit(90.0, 1.0);
    let clear = pocket_cut(&curves, 3.0, F, F + 1.0, &[]);
    let p = carve_flat(&flat_ctx(curves.clone(), bit, F, vec![clear.clone()])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:#?}", p.diagnostics);
    // A sharp bit has no ring: the same pocket leaves a ring 1 mm wide standing.
    let p = carve_flat(&flat_ctx(curves, vbit(90.0, 0.0), F, vec![clear])).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:#?}", p.diagnostics);
    let ring = m::PI * (10.0 * 10.0 - 9.0 * 9.0);
    let got: f64 = p.diagnostics[0]
        .message
        .strip_prefix("about ")
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap();
    assert!((got - ring).abs() < 0.02 * ring, "{got} of {ring}");
}

/// What flat-bottom mode cannot do is an error at its field, never a path.
#[test]
fn flat_bottom_errors_name_their_field() {
    let curves = vec![rect(0.0, 0.0, 20.0, 8.0)];
    // No floor height.
    let mut c = flat_ctx(curves.clone(), vbit(90.0, 0.0), 2.0, vec![]);
    c.heights.bottom = None;
    let e = carve_flat(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/heights/bottom")
    );
    // A floor below the cone: the flank cannot cut the walls down to it.
    let c = flat_ctx(curves.clone(), vbit(90.0, 0.0), 7.0, vec![]);
    let e = carve_flat(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/heights/bottom")
    );
    assert!(e.message.contains("deeper than tool T3"), "{}", e.message);
    // No in-process material to read.
    let mut c = flat_ctx(curves, vbit(90.0, 0.0), 2.0, vec![]);
    c.material = None;
    let e = carve_flat(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::UNSUPPORTED,
            "/setups/0/operations/0/kind/vcarve/flat_bottom"
        )
    );
    // The mode reads the material; the plain carving does not.
    assert!(crate::reads_material(&OpKind::Vcarve(Vcarve {
        flat_bottom: true,
        ..Vcarve::default()
    })));
}

/// `shallow` on a hand-made trail: the pieces where the bit fits at the cap or above, cut where
/// the trail crosses it.
#[test]
fn shallow_keeps_the_trail_where_the_bit_fits() {
    let w = |x: f64, h: f64| Want {
        p: v(x, 0.0),
        h,
        r: h,
        wall: v(x, h),
    };
    let trail = [
        w(0.0, 0.0),
        w(4.0, 4.0),
        w(8.0, 4.0),
        w(10.0, 2.0),
        w(11.0, 3.0),
    ];
    let got = super::super::flat::shallow(&trail, 2.0, 0.0);
    let xs: Vec<Vec<(f64, f64)>> = got
        .iter()
        .map(|piece| piece.iter().map(|q| (q.p.x, q.h)).collect())
        .collect();
    // Up to the crossing at x = 2; the single point at x = 10 is no piece.
    assert_eq!(xs, vec![vec![(0.0, 0.0), (2.0, 2.0)]]);
    let got = super::super::flat::shallow(&trail, 3.0, 0.0);
    let xs: Vec<Vec<(f64, f64)>> = got
        .iter()
        .map(|piece| piece.iter().map(|q| (q.p.x, q.h)).collect())
        .collect();
    assert_eq!(
        xs,
        vec![
            vec![(0.0, 0.0), (3.0, 3.0)],
            vec![(9.0, 3.0), (10.0, 2.0), (11.0, 3.0)]
        ]
    );
    // A plunge is kept when it fits.
    assert_eq!(
        super::super::flat::shallow(&[w(0.0, 1.0)], 2.0, 0.0).len(),
        1
    );
    assert!(super::super::flat::shallow(&[w(0.0, 3.0)], 2.0, 0.0).is_empty());
    // The slack widens what counts as fitting, the crossing moving with it.
    let got: Vec<Vec<(f64, f64)>> = super::super::flat::shallow(&trail, 2.0, 0.5)
        .iter()
        .map(|piece| piece.iter().map(|q| (q.p.x, q.h)).collect())
        .collect();
    assert_eq!(
        got,
        vec![
            vec![(0.0, 0.0), (2.5, 2.5)],
            vec![(9.5, 2.5), (10.0, 2.0), (10.5, 2.5)]
        ]
    );
}

/// The guard behind [`super::super::flat::FIT`]: a point of the centre line deeper than the
/// floor (plus the slack) and outside every piece the offset kept is reported; one inside a
/// piece, or shallow enough, is not.
#[test]
fn uncut_finds_the_centre_line_neither_pass_carves() {
    let w = |x: f64, h: f64| Want {
        p: v(x, 1.0),
        h,
        r: h,
        wall: v(x, 0.0),
    };
    let trails = vec![vec![w(1.0, 1.0), w(5.0, 3.0), w(15.0, 3.0)]];
    let inner = Region::new(rect(10.0, 0.0, 20.0, 2.0), vec![]).unwrap();
    let uncut =
        |inner: &[Region], slack: f64| super::super::flat::uncut(&trails, 2.0, slack, inner);
    assert_eq!(uncut(&[], 0.0), vec![v(5.0, 1.0), v(15.0, 1.0)]);
    assert_eq!(uncut(std::slice::from_ref(&inner), 0.0), vec![v(5.0, 1.0)]);
    assert!(uncut(&[inner], 1.0).is_empty());
}

/// The review of #340: each pass cuts at most `step_down` into the material that stands where
/// its tip goes. A level's offset curve lies further in than the one before, where the cone
/// before left the material higher than at its own tip; at levels a full step apart the tip cut
/// twice the step. Measured along every chain against the cones of the chains cut before it
/// (the end mills cleared only the floor beyond the walls, so ignoring them can only count
/// more).
#[test]
fn no_pass_cuts_deeper_than_the_step_down() {
    for (angle, tip_d, depth, step) in [
        (60.0, 0.0, 3.0, 1.0),
        (60.0, 0.0, 3.0, 0.5),
        (90.0, 0.0, 2.0, 0.7),
        (60.0, 0.4, 2.0, 0.6),
    ] {
        let mut c = flat_ctx(
            vec![rect(0.0, 0.0, 20.0, 12.0)],
            vbit(angle, tip_d),
            depth,
            vec![],
        );
        c.heights.step_down = Some(step);
        let (t, a) = cone(&c);
        let p = carve_flat(&c).unwrap();
        // The tips cut before, by 1 mm cell: a cone reaches at most depth · tan θ + a around.
        let mut before: std::collections::BTreeMap<(i64, i64), Vec<Vec3>> = Default::default();
        let cell = |q: Vec2| ((q.x).floor() as i64, (q.y).floor() as i64);
        let reach = (depth * t + a).ceil() as i64 + 1;
        let mut most: f64 = 0.0;
        for ch in &p.toolpath.chains {
            let mut one = Chain {
                points: cut(ch).to_vec(),
                ..ch.clone()
            };
            one.bends.truncate(one.points.len().saturating_sub(1));
            let alone = Plan {
                toolpath: Toolpath {
                    chains: vec![one],
                    ..p.toolpath.clone()
                },
                diagnostics: vec![],
            };
            for q in &positions_on_arcs(&alone, 0.05) {
                let (cx, cy) = cell(q.xy());
                let mut standing: f64 = 0.0;
                for dx in -reach..=reach {
                    for dy in -reach..=reach {
                        if let Some(near) = before.get(&(cx + dx, cy + dy)) {
                            standing = standing.max(carved(near, t, a, q.xy()));
                        }
                    }
                }
                most = most.max(-q.z - standing);
            }
            for q in positions_on_arcs(&alone, 0.005) {
                before.entry(cell(q.xy())).or_default().push(q);
            }
        }
        assert!(
            most <= step + 5e-3,
            "{angle}° tip {tip_d}, {depth} deep in steps of {step}: a pass cut {most}"
        );
    }
}

/// The review of #340: a region a hair wider than the bit cuts at the floor (2c + ε) is carved
/// along its centre line or its offset curve, never neither: its centre is cut to the floor and
/// its walls to the analytic V, whatever ε, and nothing is left without a warning.
#[test]
fn a_region_just_wider_than_the_bit_cuts_is_carved_whole() {
    const F: f64 = 2.0;
    for eps in [
        0.0, 1e-9, 1e-8, 5e-8, 1e-7, 5e-7, 1e-6, 5e-6, 1e-5, 2e-5, 5e-5, 1e-4, 1e-3, 1e-2,
    ] {
        let probe = flat_ctx(vec![rect(0.0, 0.0, 20.0, 5.0)], vbit(90.0, 0.0), F, vec![]);
        let (t, a) = cone(&probe);
        let c = a + F * t + margin(t);
        let w = 2.0 * c + eps;
        let ctx = flat_ctx(vec![rect(0.0, 0.0, 20.0, w)], vbit(90.0, 0.0), F, vec![]);
        let p = carve_flat(&ctx).unwrap_or_else(|e| panic!("ε {eps}: {e:?}"));
        let uncut: Vec<_> = p
            .diagnostics
            .iter()
            .filter(|d| d.message.contains("centre line"))
            .collect();
        assert!(uncut.is_empty(), "ε {eps}: {uncut:#?}");
        let tips = positions_on_arcs(&p, 0.02);
        let walls = walls(&ctx);
        for x in [3.0, 7.5, 10.0, 12.5, 17.0] {
            // On the floor, less what an offset strip ε wide leaves between its two sides
            // (the end mills' floor).
            let centre = carved(&tips, t, a, v(x, w / 2.0));
            assert!(
                centre <= F + 1e-9 && centre >= F - eps / (2.0 * t) - 2e-3,
                "ε {eps}: {centre} at x {x}"
            );
            for d in [0.5, 1.0, 1.5] {
                let q = v(x, d);
                let want = ((clearance(&walls, q) - margin(t) - a) / t).min(F);
                let got = carved(&tips, t, a, q);
                assert!(
                    got <= want + 0.01 && got >= want - 0.01,
                    "ε {eps}: {got} at {q}, the V is {want}"
                );
            }
        }
    }
}

/// The second review of #340: regions whose widest place is a single point, a square and a disc
/// a hair wider than the bit cuts at the floor, offset to a curve smaller than `Region::offset`
/// keeps. The centre line carves them: no error, no warning, the centre at the floor less what
/// an offset curve that small leaves.
#[test]
fn a_square_or_disc_just_wider_than_the_bit_cuts_is_carved() {
    const F: f64 = 2.0;
    let probe = flat_ctx(vec![rect(0.0, 0.0, 20.0, 5.0)], vbit(90.0, 0.0), F, vec![]);
    let (t, a) = cone(&probe);
    let c = a + F * t + margin(t);
    for d in [
        0.0, 1e-6, 1.05e-5, 1.2e-5, 1.4e-5, 1.6e-5, 2e-5, 5e-5, 1e-4, 2e-4, 1e-3,
    ] {
        let r = c + d;
        for (name, shape) in [
            ("square", rect(-r, -r, r, r)),
            ("disc", circle(0.0, 0.0, r)),
        ] {
            let ctx = flat_ctx(vec![shape], vbit(90.0, 0.0), F, vec![]);
            let p = carve_flat(&ctx).unwrap_or_else(|e| panic!("{name} d {d}: {e:?}"));
            let warned: Vec<_> = p
                .diagnostics
                .iter()
                .filter(|x| x.message.contains("centre line"))
                .collect();
            assert!(warned.is_empty(), "{name} d {d}: {warned:#?}");
            let centre = carved(&positions_on_arcs(&p, 0.01), t, a, v(0.0, 0.0));
            assert!(
                centre <= F + 1e-9 && centre >= F - d / t - 2e-3,
                "{name} d {d}: the centre is {centre} deep"
            );
        }
    }
}

/// The guard at plan level: with the centre line taking nothing wider than the bit cuts, a
/// disc a hair wider loses its offset curve, and the plan says so with the place (rule 2).
#[test]
fn what_both_passes_miss_is_a_warning_with_its_place() {
    const F: f64 = 2.0;
    let probe = flat_ctx(vec![rect(0.0, 0.0, 20.0, 5.0)], vbit(90.0, 0.0), F, vec![]);
    let (t, a) = cone(&probe);
    let r = a + F * t + margin(t) + 1.2e-5;
    // Beside a region the bit carves, so that the plan has chains to cut.
    let ctx = flat_ctx(
        vec![circle(5.0, 3.0, r), rect(20.0, 0.0, 40.0, 10.0)],
        vbit(90.0, 0.0),
        F,
        vec![],
    );
    super::super::flat::NO_SLACK.with(|s| s.set(true));
    let p = carve_flat(&ctx);
    super::super::flat::NO_SLACK.with(|s| s.set(false));
    let p = p.unwrap();
    let warned: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|x| x.message.contains("centre line"))
        .collect();
    assert_eq!(warned.len(), 1, "{:#?}", p.diagnostics);
    assert_eq!(warned[0].code, code::UNREACHABLE);
    assert!(
        warned[0].message.contains("near (5.000, 3.000)"),
        "{}",
        warned[0].message
    );
}

/// The owner's testing of corpus 30: each corner branch was a chain of its own, entered from
/// the clearance height and left back up to it. An L (five convex corners, one reflex) with a
/// 60° bit, in one pass and in four: the corner branches are cut from the loop of their level,
/// so the carving is one chain per level (one entry, one retract), and on the first level the
/// tool climbs into each of the five corners and back down the same path.
#[test]
fn the_corner_branches_add_no_retract() {
    let l = poly(&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 8.0),
        (8.0, 8.0),
        (8.0, 20.0),
        (0.0, 20.0),
    ]);
    for (step, levels) in [(None, 1), (Some(1.0), 4)] {
        let mut c = flat_ctx(vec![l.clone()], vbit(60.0, 0.0), 2.0, vec![]);
        c.heights.step_down = step;
        let p = carve_flat(&c).unwrap();
        let chains = &p.toolpath.chains;
        assert_eq!(chains.len(), levels, "step {step:?}: {chains:#?}");
        for (k, ch) in chains.iter().enumerate() {
            let level = 2.0 * (k + 1) as f64 / levels as f64;
            let pts = cut(ch);
            assert_eq!(pts.first(), pts.last(), "a loop");
            let ups = excursions(pts, -level);
            assert_eq!(ups.len(), 5, "step {step:?}, level {level}: {pts:?}");
            for b in ups {
                let n = b.len();
                assert!(
                    (0..n / 2).all(|i| b[i] == b[n - 1 - i]),
                    "the same way back"
                );
                // Up to the outline's corner on the first level, to the level before after.
                let top = level - 2.0 / levels as f64;
                assert!((b[n / 2].z + top).abs() < 1e-9, "{b:?}");
            }
        }
        // Nothing of the centre line left (the floor itself is the end mills', none here).
        assert!(
            p.diagnostics
                .iter()
                .all(|d| !d.message.contains("centre line")),
            "{:#?}",
            p.diagnostics
        );
    }
}

/// `splice` cuts a piece of the centre line from the loop only where its end on the level is
/// within `JOIN` of a vertex that lies on its last move, and the way back may descend; every other piece comes back to be
/// cut alone (rule 2), and a spliced piece is cut up and back down the same path.
#[test]
fn splice_keeps_what_it_cannot_join() {
    use super::super::flat::JOIN;
    use super::super::flat::Loop;
    use super::super::flat::splice;
    let z = -1.0;
    let square = || Loop {
        points: [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
        ]
        .iter()
        .map(|&(x, y)| Vec3::new(x, y, z))
        .collect(),
        bends: Vec::new(),
    };
    let p = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
    // From the outline's corner at (11, 11) through the loop's corner at (10, 10) to the deep
    // end just past it, deep end last.
    let joins = vec![
        p(11.0, 11.0, 0.0),
        p(10.0 - 0.4 * JOIN, 10.0 - 0.4 * JOIN, z),
    ];
    let far = vec![p(-1.0, -1.0, 0.0), p(-1.1 * JOIN, 0.0, z)];
    // Within JOIN of the corner at (10, 0), but the vertex is not on its last move.
    let off = vec![p(10.0 + 0.5 * JOIN, 5.0, 0.0), p(10.0 + 0.5 * JOIN, 0.0, z)];
    let level = vec![p(5.0, 5.0, -0.5), p(6.0, 6.0, -0.5)];
    let single = vec![p(10.0, 0.0, z)];
    let strokes = vec![
        joins.clone(),
        far.clone(),
        off.clone(),
        level.clone(),
        single.clone(),
    ];
    let mut budget = 100;
    let (loops, alone) = splice(vec![square()], strokes.clone(), z, &mut budget, |_| true).unwrap();
    assert_eq!(alone, vec![far, off, level, single]);
    assert_eq!(budget, 98);
    let pts = &loops[0].points;
    let corner = p(10.0, 10.0, z);
    let k = pts.iter().position(|&q| q == corner).unwrap();
    assert_eq!(
        &pts[k..k + 5],
        &[corner, joins[1], joins[0], joins[1], corner],
        "{pts:?}"
    );
    assert_eq!(pts.len(), 9);
    assert_eq!(loops[0].bends, vec![Bend::Straight; 8]);
    // A way back steeper than the tool may ramp: nothing is spliced, nothing lost.
    let (loops, alone) =
        splice(vec![square()], strokes.clone(), z, &mut budget, |_| false).unwrap();
    assert_eq!(alone, strokes);
    assert_eq!(loops[0].points, square().points);
    // Out of budget: `None`, never a partial splice.
    let mut none = 1;
    assert!(splice(vec![square()], strokes, z, &mut none, |_| true).is_none());
}

/// The review of #385: the move from the loop's corner to the branch's end at the level costs
/// no clearance, down to the sharpest corner `splice` joins. A wedge with a 12° point (its
/// branch ends FIT / sin 6° ≈ 9.6e-4 mm past the loop's corner, just within `JOIN`) and one
/// with a 10° point (beyond it): every move at the floor keeps the bit at least the wall
/// margin (less the offset's tolerance) from the outline; the 12° point is cut from the loop,
/// the 10° point's branch alone, and none is lost.
#[test]
fn joining_a_branch_costs_no_clearance_at_the_sharpest_corner() {
    const F: f64 = 1.0;
    let fit = super::super::flat::FIT;
    let join = super::super::flat::JOIN;
    let on = super::super::flat::ON_BRANCH;
    for (apex, chains) in [(12.0_f64, 1), (10.0, 2)] {
        let half = (apex / 2.0).to_radians();
        assert_eq!(
            fit / m::sin(half) <= join,
            chains == 1,
            "the wedge tests the limit"
        );
        let w = 40.0 * m::tan(half);
        let ctx = flat_ctx(
            vec![poly(&[(0.0, 0.0), (40.0, -w), (40.0, w)])],
            vbit(60.0, 0.0),
            F,
            vec![],
        );
        let p = carve_flat(&ctx).unwrap();
        assert_eq!(
            p.toolpath.chains.len(),
            chains,
            "{apex}°: {:#?}",
            p.toolpath.chains
        );
        let (t, a) = cone(&ctx);
        let walls = walls(&ctx);
        let c = a + F * t + margin(t);
        let mut least = f64::INFINITY;
        for ch in &p.toolpath.chains {
            for (k, s) in ch.points.windows(2).enumerate() {
                if s[0].z != -F || s[1].z != -F {
                    continue;
                }
                if matches!(ch.bends.get(k), Some(Bend::Arc { .. })) {
                    continue;
                }
                for i in 0..=100 {
                    let q = s[0].xy() + (s[1].xy() - s[0].xy()) * (i as f64 / 100.0);
                    least = least.min(clearance(&walls, q) - c);
                }
            }
        }
        assert!(least.is_finite(), "{apex}°: moves at the floor");
        assert!(
            least >= -on,
            "{apex}°: {least} short of the clearance the cone needs"
        );
        // The point is carved: some tip reaches its branch.
        let tips = positions_on_arcs(&p, 0.01);
        let at = v(c / m::sin(half) + 0.5, 0.0);
        assert!(carved(&tips, t, a, at) > 0.0, "{apex}°");
    }
}
