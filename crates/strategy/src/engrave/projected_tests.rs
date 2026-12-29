//! M5.14: an engraving projected onto a 3D part, on parts generated in code.

use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Tool;
use std::sync::Arc;

const OP: &str = "/setups/0/operations/0";
const BALL: Cutter = Cutter::Ball { d: 2.0 };

fn v3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn v2(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn tool(cutter: Cutter) -> Tool {
    Tool {
        number: 3,
        name: "engraver".into(),
        cutter,
        measured_d: None,
        // Long enough that the shank stays out of the stock box (no material is given) over
        // the steepest test plane.
        flute_length: 80.0,
        shank_d: 3.0,
        stickout: 90.0,
        gauge_length: 130.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// The height field `f` over `[0, 40]²` on an `n × n` grid (an open surface is enough for the
/// drop-cutter).
fn field(n: usize, f: &dyn Fn(f64, f64) -> f64) -> Mesh {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    let id = |i: usize, j: usize| (i * (n + 1) + j) as u32;
    for i in 0..=n {
        for j in 0..=n {
            let (x, y) = (40.0 * i as f64 / n as f64, 40.0 * j as f64 / n as f64);
            vertices.push(v3(x, y, f(x, y)));
        }
    }
    for i in 0..n {
        for j in 0..n {
            triangles.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            triangles.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    Mesh::new(vertices, triangles).unwrap()
}

/// A plane rising along X, `slope_deg` steep, 10 mm high at x = 0.
fn plane(slope_deg: f64) -> (Mesh, impl Fn(f64, f64) -> f64) {
    let k = pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(slope_deg));
    let f = move |x: f64, _: f64| 10.0 + k * x;
    (field(8, &f), f)
}

fn line(a: (f64, f64), b: (f64, f64)) -> Polyline {
    Polyline::new(
        vec![Vertex::line(v2(a.0, a.1)), Vertex::line(v2(b.0, b.1))],
        false,
    )
    .unwrap()
}

fn ctx(part: Mesh, curves: Vec<Polyline>, cutter: Cutter, top: f64) -> Context {
    Context {
        op_pointer: OP.into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(cutter),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: v3(0.0, 0.0, 0.0),
            max: v3(40.0, 40.0, top),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(top),
        heights: Heights::default(),
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: top + 5.0,
        planar: Some(curves),
        solid: Some(Arc::new(part)),
        select: Selection::All,
        wants_leads: false,
        helix_r: None,
        keep_down: false,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
        part_edges: None,
    }
}

fn onto(depth: f64) -> Onto {
    Onto {
        part: "model".into(),
        depth,
    }
}

/// The points of a chain on the surface: all but its last, the feed straight up to the stock
/// top (checked here).
fn cut(c: &Chain, top: f64) -> &[Vec3] {
    let (lift, cut) = c.points.split_last().unwrap();
    let end = cut.last().unwrap();
    assert_eq!((lift.x, lift.y, lift.z), (end.x, end.y, top));
    cut
}

/// How deep (along Z) `cutter` with its tip at `tip` cuts below the surface `f`, at most,
/// sampled over its footprint on a polar grid (its lower envelope written out here: a ball's
/// sphere, a cone's tip flat and flank).
fn cut_below(cutter: &Cutter, tip: Vec3, f: &dyn Fn(f64, f64) -> f64) -> f64 {
    let big_r = cutter.diameter() / 2.0;
    let envelope = |rho: f64| -> f64 {
        match *cutter {
            Cutter::Ball { .. } => big_r - (big_r * big_r - rho * rho).max(0.0).sqrt(),
            Cutter::Vbit { angle, tip_d, .. } => {
                (rho - tip_d / 2.0).max(0.0)
                    / pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(angle / 2.0))
            }
            Cutter::Engraver {
                angle, tip_flat, ..
            } => {
                (rho - tip_flat / 2.0).max(0.0)
                    / pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(angle / 2.0))
            }
            _ => 0.0,
        }
    };
    let mut most = f64::NEG_INFINITY;
    for i in 0..=60 {
        let rho = big_r * i as f64 / 60.0;
        for k in 0..72 {
            let phi = 2.0 * std::f64::consts::PI * k as f64 / 72.0;
            let (sn, cs) = (pathcraft_geom::m::sin(phi), pathcraft_geom::m::cos(phi));
            let (x, y) = (tip.x + rho * cs, tip.y + rho * sn);
            most = most.max(f(x, y) - (tip.z + envelope(rho)));
        }
    }
    most
}

/// A sharp 60° V-bit and a 30° engraver with a 0.2 mm tip flat.
const VBIT: Cutter = Cutter::Vbit {
    d: 3.175,
    angle: 60.0,
    tip_d: 0.0,
};
const ENGRAVER: Cutter = Cutter::Engraver {
    d: 3.0,
    angle: 30.0,
    tip_flat: 0.2,
};

/// On a slope, the tool rides on the drop-cutter surface lowered by the depth: no point of it
/// cuts deeper than the depth below the surface along Z (the d + 0.002 mm bound of the chord
/// tolerance), uphill as downhill, with a ball, a V-bit and an engraver; and it cuts that deep
/// where it reaches. A tip moved down from the projected point instead would cut deeper uphill.
/// The oracle has no check of the depth along the axis; this bound is its guard.
#[test]
fn on_a_slope_the_cut_is_never_deeper_than_the_depth() {
    let d = 0.3;
    for cutter in [BALL, VBIT, ENGRAVER] {
        for slope in [0.0, 20.0, 40.0, 55.0] {
            let (mesh, f) = plane(slope);
            let curves = vec![
                line((5.0, 20.0), (35.0, 20.0)),
                line((20.0, 5.0), (20.0, 35.0)),
            ];
            let top =
                10.0 + 40.0 * pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(slope)) + 1.0;
            let c = ctx(mesh, curves, cutter, top);
            let p = plan(&onto(d), &c).unwrap();
            assert_eq!(p.toolpath.chains.len(), 2, "{cutter:?} {slope}°");
            let warned = p.diagnostics.iter().any(|x| x.code == code::UNREACHABLE);
            for ch in &p.toolpath.chains {
                for &tip in cut(ch, top) {
                    let deepest = cut_below(&cutter, tip, &f);
                    assert!(
                        deepest <= d + 0.002,
                        "{cutter:?} {slope}°: {deepest} at {tip}"
                    );
                    assert!(
                        deepest >= d - 0.01,
                        "{cutter:?} {slope}°: only {deepest} at {tip}"
                    );
                    // The naive tip: the surface under the point less the depth.
                    let naive = v3(tip.x, tip.y, f(tip.x, tip.y) - d);
                    if warned {
                        assert!(cut_below(&cutter, naive, &f) > d + 0.01, "{slope}°");
                    }
                }
            }
            let info = p
                .diagnostics
                .iter()
                .find(|x| x.code == code::CUT_WIDTH)
                .unwrap();
            assert!(
                info.message.contains("below the part's surface"),
                "{}",
                info.message
            );
            // A ball of radius r on a slope θ holds its tip r (1 / cos θ − 1) above the
            // surface under its centre: from 40° on that is more than the 0.3 mm depth. A cone
            // touches at its tip flat's edge on a slope no steeper than its flank (60° for the
            // V-bit, 75° for the engraver), its tip `m a` above the surface: never more than
            // the depth here.
            let want = matches!(cutter, Cutter::Ball { .. }) && slope >= 40.0;
            assert_eq!(warned, want, "{cutter:?} {slope}°: {:?}", p.diagnostics);
        }
    }
}

/// With a cone the depth sets the line's width, `tip + 2 d tan θ`: the `cut_width` info says
/// it, and on a level surface the tip runs the depth below it, so the cone is that wide where
/// it meets the surface.
#[test]
fn a_cones_depth_sets_its_line_width() {
    let (mesh, f) = plane(0.0);
    for (cutter, d, width) in [
        (VBIT, 0.2, "0.231"),
        (VBIT, 0.4, "0.462"),
        (ENGRAVER, 0.2, "0.307"),
    ] {
        let c = ctx(
            mesh.clone(),
            vec![line((5.0, 20.0), (35.0, 20.0))],
            cutter,
            11.0,
        );
        let p = plan(&onto(d), &c).unwrap();
        let info = p
            .diagnostics
            .iter()
            .find(|x| x.code == code::CUT_WIDTH)
            .unwrap();
        assert!(
            info.message.contains(&format!(
                "cuts a line {width} mm wide at the top, {d} mm deep"
            )),
            "{}",
            info.message
        );
        // The tip runs the depth below the level surface, so the cone is that wide there.
        let tip = cut(&p.toolpath.chains[0], 11.0)[0];
        let w: f64 = width.parse().unwrap();
        let a = match cutter {
            Cutter::Engraver { tip_flat, .. } => tip_flat / 2.0,
            _ => 0.0,
        };
        let half = pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(
            cutter.included_angle().unwrap() / 2.0,
        ));
        assert!((a + d * half - w / 2.0).abs() < 0.001, "{cutter:?} {d}");
        assert!((tip.z - (f(tip.x, tip.y) - d)).abs() < 1e-9, "{tip}");
    }
}

/// A plane just steeper than a V-bit's flank (61° against 60°) holds the bit up by its rim,
/// `R (tan 61° − tan 60°)` = 0.216 mm for a 6 mm bit, more than the 0.2 mm depth: the curve is
/// not engraved, an `unreachable` warning at its first place. Just less steep (59°) the bit
/// touches at its tip and cuts the depth on the curve, with no warning.
#[test]
fn a_wall_just_steeper_than_the_flank_holds_a_cone_up() {
    let wide = Cutter::Vbit {
        d: 6.0,
        angle: 60.0,
        tip_d: 0.0,
    };
    for (slope, warned) in [(59.0, false), (61.0, true)] {
        let (mesh, f) = plane(slope);
        let top = 10.0 + 40.0 * pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(slope)) + 1.0;
        let c = ctx(mesh, vec![line((20.0, 5.0), (20.0, 35.0))], wide, top);
        let p = plan(&onto(0.2), &c).unwrap();
        let w: Vec<_> = p
            .diagnostics
            .iter()
            .filter(|x| x.code == code::UNREACHABLE)
            .collect();
        assert_eq!(!w.is_empty(), warned, "{slope}°: {:?}", p.diagnostics);
        if warned {
            assert!(
                w[0].message.contains("the first at (20, 5)"),
                "{}",
                w[0].message
            );
            // About 0.016 mm by the formula; the needle reads the surface a little high.
            assert!(
                w[0].message.contains("up to 0.01")
                    && w[0].message.contains("cuts the depth into that wall")
                    && w[0]
                        .message
                        .contains("missing there and shallower than the depth"),
                "{}",
                w[0].message
            );
        } else {
            for &tip in cut(&p.toolpath.chains[0], top) {
                assert!((tip.z - (f(tip.x, tip.y) - 0.2)).abs() < 1e-6, "{tip}");
            }
        }
    }
}

/// Step-downs cut each curve in passes of growing depth along the same path, depth first.
#[test]
fn step_downs_cut_deeper_along_the_same_path() {
    let (mesh, _) = plane(20.0);
    let mut c = ctx(mesh, vec![line((5.0, 20.0), (35.0, 20.0))], BALL, 30.0);
    c.heights.step_down = Some(0.2);
    let p = plan(&onto(0.5), &c).unwrap();
    let chains = &p.toolpath.chains;
    assert_eq!(chains.len(), 3);
    assert!(chains.iter().all(|ch| ch.group == 0));
    let first = cut(&chains[0], 30.0);
    for (k, ch) in chains.iter().enumerate() {
        let pts = cut(ch, 30.0);
        assert_eq!(pts.len(), first.len());
        let lower = 0.5 * k as f64 / 3.0;
        for (a, b) in first.iter().zip(pts) {
            assert_eq!((a.x, a.y), (b.x, b.y));
            assert!((a.z - lower - b.z).abs() < 1e-9, "{a} {b}");
        }
    }
}

/// Beside a wall steeper than the tool cuts, the rim rides on the wall's edge and the lowered
/// tip stays above the floor under the curve: `unreachable`, with the place.
#[test]
fn a_wall_that_holds_the_tool_up_is_a_warning_with_its_place() {
    // A floor at z = 10 and a step up to 15 from y = 20 on.
    let mesh = field(80, &|_, y| if y < 20.0 { 10.0 } else { 15.0 });
    let c = ctx(
        mesh,
        vec![
            line((5.0, 10.0), (35.0, 10.0)),
            line((5.0, 19.6), (35.0, 19.6)),
        ],
        BALL,
        16.0,
    );
    let p = plan(&onto(0.3), &c).unwrap();
    let w: Vec<_> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == code::UNREACHABLE)
        .collect();
    assert_eq!(w.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(w[0].severity, Severity::Warning);
    assert_eq!(w[0].pointer, format!("{OP}/geometry"));
    assert!(
        w[0].message.contains("the first at (5, 19.6)"),
        "{}",
        w[0].message
    );
    assert!(w[0].message.contains("wall steeper than the tool cuts"));
}

/// A curve that leaves the part: the run ends at the part's edge (the curve's last point on the
/// part), an `off_part` warning names the first place, and nothing beyond the edge is cut.
#[test]
fn a_curve_that_leaves_the_part_is_a_warning_with_its_place() {
    // The part covers [0, 40]²; the curve runs on to x = 60.
    let (mesh, _) = plane(0.0);
    let mut c = ctx(mesh, vec![line((30.0, 20.0), (60.0, 20.0))], BALL, 11.0);
    c.stock = Aabb3 {
        min: v3(0.0, 0.0, 0.0),
        max: v3(70.0, 40.0, 11.0),
    };
    let p = plan(&onto(0.3), &c).unwrap();
    let off: Vec<&str> = p
        .diagnostics
        .iter()
        .filter(|d| d.code == dropcutter::OFF_PART)
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(off.len(), 1, "{:?}", p.diagnostics);
    assert!(off[0].contains("leave part `model`"), "{off:?}");
    // As a length (M2m.15): the 20 mm from the part's edge at x = 40 to the curve's end, to
    // within one sample (the last sample stands for no step of its own).
    let along: f64 = off[0]
        .split("along ")
        .nth(1)
        .and_then(|r| r.split(" mm").next())
        .and_then(|n| n.parse().ok())
        .expect("a length");
    assert!((along - 20.0).abs() < 0.1, "{along}: {}", off[0]);
    assert!(
        off[0].contains("beyond the edge nothing is engraved"),
        "{off:?}"
    );
    assert_eq!(p.toolpath.chains.len(), 1);
    let pts = cut(&p.toolpath.chains[0], 11.0);
    // The edge is where the needle (0.001 mm wide) still finds the part: within 0.0005 mm.
    for q in pts {
        assert!(q.x <= 40.0 + 0.001, "{q}");
        assert!((q.z - 9.7).abs() < 1e-6, "{q}");
    }
    assert!(pts.last().unwrap().x > 40.0 - 1e-6, "{:?}", pts.last());
}

/// #364's review: a curve running off a box's top. Riding the box's edge the tool went down its
/// side into the stock beside it (a 60° V-bit to z = 6.951, 4.05 mm below the stock top and
/// deeper than its cone; a 2 mm ball to 8.76). The run ends at the box's edge now: no point of
/// the tool lies more than the depth below the box's top, and the part beyond the edge is not
/// cut.
#[test]
fn beyond_the_parts_edge_the_tool_does_not_ride_down_its_side() {
    // A closed box 10 mm high over [10, 30]².
    let (lo, hi, top) = (10.0, 30.0, 10.0);
    let c = |x: f64, y: f64, z: f64| v3(x, y, z);
    let vertices = vec![
        c(lo, lo, 0.0),
        c(hi, lo, 0.0),
        c(hi, hi, 0.0),
        c(lo, hi, 0.0),
        c(lo, lo, top),
        c(hi, lo, top),
        c(hi, hi, top),
        c(lo, hi, top),
    ];
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mesh = Mesh::new(vertices, triangles).unwrap();
    let d = 0.3;
    for cutter in [VBIT, Cutter::Ball { d: 2.0 }] {
        let mut cx = ctx(
            mesh.clone(),
            vec![line((20.0, 20.3), (38.0, 20.3))],
            cutter,
            11.0,
        );
        cx.stock = Aabb3 {
            min: v3(0.0, 0.0, 0.0),
            max: v3(40.0, 40.0, 11.0),
        };
        let p = plan(&onto(d), &cx).unwrap();
        assert!(
            p.diagnostics.iter().any(|x| x.code == dropcutter::OFF_PART),
            "{cutter:?}: {:?}",
            p.diagnostics
        );
        // The edge is where the needle (0.001 mm wide) still finds the part: within 0.0005 mm,
        // where the V-bit touching the box's corner from there is 0.0009 mm lower.
        for ch in &p.toolpath.chains {
            for &q in cut(ch, 11.0) {
                assert!(q.x <= hi + 0.001, "{cutter:?}: {q} beyond the edge");
                assert!(
                    q.z >= top - d - 0.001,
                    "{cutter:?}: {q} below the top less the depth"
                );
            }
        }
    }
}

/// What the projection does not take is an error at its field, never planned as a flat
/// engraving (rule 2). Every cutter `engrave` takes is projected, the cones too.
#[test]
fn what_a_projection_cannot_take_is_refused_at_its_field() {
    let (mesh, _) = plane(0.0);
    let base = ctx(mesh, vec![line((5.0, 20.0), (35.0, 20.0))], BALL, 11.0);
    type Edit = Box<dyn Fn(&mut Context, &mut Onto)>;
    let cases: Vec<(Edit, &str, String)> = vec![
        (
            Box::new(|c, _| c.solid = None),
            code::INVALID_VALUE,
            format!("{OP}/kind/engrave/onto/part"),
        ),
        (
            Box::new(|c, _| c.heights.top = Some(11.0)),
            code::UNSUPPORTED,
            format!("{OP}/heights/top"),
        ),
        (
            Box::new(|_, o| o.depth = 81.0),
            code::INVALID_VALUE,
            format!("{OP}/kind/engrave/onto/depth"),
        ),
        (
            Box::new(|_, o| o.depth = f64::NAN),
            code::INVALID_VALUE,
            format!("{OP}/kind/engrave/onto/depth"),
        ),
        (
            Box::new(|c, _| c.tool_axis = ToolAxis::Fixed([1.0, 0.0, 0.0])),
            code::UNSUPPORTED_AXIS_MODE,
            format!("{OP}/tool_axis/fixed"),
        ),
    ];
    for (edit, want_code, want_at) in cases {
        let mut c = base.clone();
        let mut o = onto(0.3);
        edit(&mut c, &mut o);
        let e = plan(&o, &c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (want_code, want_at.as_str()),
            "{}",
            e.message
        );
    }
}

/// The kind reaches this planning through `crate::plan` (the job's `kind.engrave.onto`).
#[test]
fn the_kind_with_onto_plans_projected() {
    let (mesh, _) = plane(20.0);
    let c = ctx(mesh, vec![line((5.0, 20.0), (35.0, 20.0))], BALL, 30.0);
    let kind = pathcraft_job::OpKind::Engrave(pathcraft_job::Engrave {
        onto: Some(onto(0.3)),
    });
    assert_eq!(
        crate::plan(&kind, &c).unwrap(),
        plan(&onto(0.3), &c).unwrap()
    );
}
