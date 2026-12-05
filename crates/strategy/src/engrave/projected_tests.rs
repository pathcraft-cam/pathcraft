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
        // Long enough that the shank stays out of the stock box (no material is given).
        flute_length: 40.0,
        shank_d: 3.0,
        stickout: 50.0,
        gauge_length: 90.0,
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
        safe_z: top + 5.0,
        planar: Some(curves),
        solid: Some(Arc::new(part)),
        select: Selection::All,
        wants_leads: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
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

/// How deep (along Z) a ball of radius `r` with its tip at `tip` cuts below the surface `f`,
/// at most, sampled over its footprint.
fn ball_cut(tip: Vec3, r: f64, f: &dyn Fn(f64, f64) -> f64) -> f64 {
    let mut most = f64::NEG_INFINITY;
    let n = 40;
    for i in 0..=n {
        for j in 0..=n {
            let dx = r * (2.0 * i as f64 / n as f64 - 1.0);
            let dy = r * (2.0 * j as f64 / n as f64 - 1.0);
            let q = r * r - dx * dx - dy * dy;
            if q < 0.0 {
                continue;
            }
            let bottom = tip.z + r - q.sqrt();
            most = most.max(f(tip.x + dx, tip.y + dy) - bottom);
        }
    }
    most
}

/// On a slope, the tool rides on the drop-cutter surface lowered by the depth: no point of it
/// cuts deeper than the depth below the surface along Z, uphill as downhill, and it cuts that
/// deep (the rim touches the surface uphill). A tip moved down from the projected point instead
/// would cut deeper uphill.
#[test]
fn on_a_slope_the_cut_is_never_deeper_than_the_depth() {
    for slope in [0.0, 20.0, 40.0] {
        let (mesh, f) = plane(slope);
        let curves = vec![
            line((5.0, 20.0), (35.0, 20.0)),
            line((20.0, 5.0), (20.0, 35.0)),
        ];
        let top = 10.0 + 40.0 * pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(slope)) + 1.0;
        let c = ctx(mesh, curves, BALL, top);
        let p = plan(&onto(0.3), &c).unwrap();
        assert_eq!(p.toolpath.chains.len(), 2, "{slope}°");
        for ch in &p.toolpath.chains {
            for &tip in cut(ch, top) {
                let deepest = ball_cut(tip, 1.0, &f);
                assert!(deepest <= 0.3 + 0.003, "{slope}°: {deepest} at {tip}");
                assert!(deepest >= 0.3 - 0.01, "{slope}°: only {deepest} at {tip}");
                // The naive tip: the surface under the point less the depth.
                let naive = v3(tip.x, tip.y, f(tip.x, tip.y) - 0.3);
                if slope > 0.0 {
                    assert!(ball_cut(naive, 1.0, &f) > 0.3 + 0.01, "{slope}°");
                }
            }
        }
        let info = p
            .diagnostics
            .iter()
            .find(|d| d.code == code::CUT_WIDTH)
            .unwrap();
        assert!(
            info.message.contains("below the part's surface"),
            "{}",
            info.message
        );
        // A ball of radius r on a slope θ holds its tip r (1 / cos θ − 1) above the surface
        // under its centre: at 40° that is 0.305 mm, more than the 0.3 mm depth, so the line
        // is cut beside the curve, not on it, which is a warning.
        let warned = p.diagnostics.iter().any(|d| d.code == code::UNREACHABLE);
        assert_eq!(warned, slope >= 40.0, "{slope}°: {:?}", p.diagnostics);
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

/// A curve that leaves the part: where the cutter reaches no part the tool lifts out and comes
/// back down, and both the stretch and the curve's leaving are warnings with their places.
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
    assert_eq!(off.len(), 2, "{:?}", p.diagnostics);
    assert!(
        off.iter().any(|m| m.contains("leave part `model`")),
        "{off:?}"
    );
    assert!(off.iter().any(|m| m.contains("not engraved")), "{off:?}");
    // What is cut stays within the cutter's reach of the part.
    for ch in &p.toolpath.chains {
        for q in cut(ch, 11.0) {
            assert!(q.x <= 41.0 + 1e-6, "{q}");
        }
    }
}

/// What the projection does not take is an error at its field, never planned as a flat
/// engraving (rule 2).
#[test]
fn what_a_projection_cannot_take_is_refused_at_its_field() {
    let (mesh, _) = plane(0.0);
    let base = ctx(mesh, vec![line((5.0, 20.0), (35.0, 20.0))], BALL, 11.0);
    let vbit = Cutter::Vbit {
        d: 3.0,
        angle: 60.0,
        tip_d: 0.1,
    };
    type Edit = Box<dyn Fn(&mut Context, &mut Onto)>;
    let cases: Vec<(Edit, &str, String)> = vec![
        (
            Box::new(move |c, _| c.tool = tool(vbit)),
            code::UNSUPPORTED,
            format!("{OP}/tool"),
        ),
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
            Box::new(|_, o| o.depth = 41.0),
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
