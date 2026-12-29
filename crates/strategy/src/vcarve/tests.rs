use super::*;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vertex;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Tool;

const OP: &str = "/setups/0/operations/0";

fn vbit(angle: f64, tip_d: f64) -> Tool {
    Tool {
        number: 3,
        name: "V".into(),
        cutter: Cutter::Vbit {
            d: 12.7,
            angle,
            tip_d,
        },
        measured_d: None,
        flute_length: 25.0,
        shank_d: 6.35,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn poly(pts: &[(f64, f64)]) -> Polyline {
    Polyline::new(
        pts.iter().map(|&(x, y)| Vertex::line(v(x, y))).collect(),
        true,
    )
    .unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn circle(cx: f64, cy: f64, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(v(cx + r, cy), 1.0),
            Vertex::arc(v(cx - r, cy), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// A slot from (0, 0) to (len, 0) of half width `r`, with round ends.
fn slot(len: f64, r: f64) -> Polyline {
    Polyline::new(
        vec![
            Vertex::line(v(0.0, -r)),
            Vertex::arc(v(len, -r), 1.0),
            Vertex::line(v(len, r)),
            Vertex::arc(v(0.0, r), 1.0),
        ],
        true,
    )
    .unwrap()
}

/// The upper half of the disc of radius 5 about (10, 0): a chord and an arc, two corners.
fn half_disc() -> Polyline {
    Polyline::new(
        vec![Vertex::line(v(5.0, 0.0)), Vertex::arc(v(15.0, 0.0), 1.0)],
        true,
    )
    .unwrap()
}

/// A lens between (4, 5) and (16, 5): two arcs, two corners.
fn lens() -> Polyline {
    Polyline::new(
        vec![
            Vertex::arc(v(4.0, 5.0), 0.4),
            Vertex::arc(v(16.0, 5.0), 0.4),
        ],
        true,
    )
    .unwrap()
}

fn ngon(n: usize, r: f64) -> Polyline {
    let pts: Vec<(f64, f64)> = (0..n)
        .map(|k| {
            let a = 2.0 * m::PI * k as f64 / n as f64;
            (r * m::cos(a), r * m::sin(a))
        })
        .collect();
    poly(&pts)
}

/// The curves on stock from (−30, −30, −20) to (60, 60, 0), carved with `tool`.
fn ctx(curves: Vec<Polyline>, tool: Tool) -> Context {
    Context {
        op_pointer: OP.into(),
        setup_pointer: "/setups/0".into(),
        tool,
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-30.0, -30.0, -20.0),
            max: Vec3::new(60.0, 60.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(0.0),
        heights: Heights::default(),
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: 5.0,
        planar: Some(curves),
        solid: None,
        select: Selection::All,
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
        part_edges: None,
    }
}

fn carve(c: &Context) -> Result<Plan, StrategyError> {
    plan(&OpKind::Vcarve(Vcarve::default()), c)
}

/// The boundary of the context's regions as straight edges (arcs within 1e-7 mm).
fn walls(c: &Context) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for curve in c.planar.as_deref().unwrap() {
        let pts = curve.linearize(1e-7, 1_000_000).unwrap();
        for i in 0..pts.len() {
            out.push((pts[i], pts[(i + 1) % pts.len()]));
        }
    }
    out
}

fn regions(c: &Context) -> Vec<Region> {
    planar::selected_regions(c, &c.select).unwrap()
}

/// The distance from `p` to the nearest wall.
fn clearance(walls: &[(Vec2, Vec2)], p: Vec2) -> f64 {
    walls
        .iter()
        .map(|&(a, b)| {
            let d = b - a;
            let dd = d.dot(d);
            let t = if dd > 0.0 {
                ((p - a).dot(d) / dd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (p - (a + d * t)).length()
        })
        .fold(f64::INFINITY, f64::min)
}

/// The half angle's tangent and the tip radius of the context's V-bit.
fn cone(c: &Context) -> (f64, f64) {
    let Cutter::Vbit { angle, tip_d, .. } = c.tool.cutter else {
        panic!("a V-bit");
    };
    (m::tan(m::deg_to_rad(angle / 2.0)), tip_d / 2.0)
}

/// The chain's cutting points: without the move straight up that takes the tool out of the
/// groove at its end.
fn cut(ch: &Chain) -> &[Vec3] {
    let n = ch.points.len();
    match ch.points.as_slice() {
        [.., a, b] if a.xy() == b.xy() && b.z == ch.material_top && a.z < b.z => {
            &ch.points[..n - 1]
        }
        all => all,
    }
}

/// A move as a key: its two ends, in either order.
fn move_key(a: Vec3, b: Vec3) -> [i64; 6] {
    let k = |q: Vec3| {
        [
            (q.x * 1e9).round() as i64,
            (q.y * 1e9).round() as i64,
            (q.z * 1e9).round() as i64,
        ]
    };
    let (ka, kb) = (k(a), k(b));
    let (lo, hi) = if ka <= kb { (ka, kb) } else { (kb, ka) };
    [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
}

/// The plan's cutting moves in order, each once: a move the tool repeats (a join travelling
/// back along a groove, `join`) counts the first time only.
fn moves_once(p: &Plan) -> Vec<[Vec3; 2]> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for ch in &p.toolpath.chains {
        for w in cut(ch).windows(2) {
            if seen.insert(move_key(w[0], w[1])) {
                out.push([w[0], w[1]]);
            }
        }
    }
    out
}

/// Tool positions along the plan's chains, at most `step` apart.
fn positions(p: &Plan, step: f64) -> Vec<Vec3> {
    let mut out = Vec::new();
    for ch in &p.toolpath.chains {
        out.push(ch.points[0]);
        for w in ch.points.windows(2) {
            let n = ((w[1] - w[0]).length() / step).ceil().max(1.0) as usize;
            for i in 1..=n {
                out.push(w[0] + (w[1] - w[0]) * (i as f64 / n as f64));
            }
        }
    }
    out
}

/// How deep below the top the cone (flank slope `t`, tip radius `a`) with its tip at one of
/// `tips` cuts at `q`: the deepest of the cones' surfaces there, 0 where none reaches.
fn carved(tips: &[Vec3], t: f64, a: f64, q: Vec2) -> f64 {
    tips.iter()
        .map(|tip| -tip.z - ((q - tip.xy()).length() - a).max(0.0) / t)
        .fold(0.0, f64::max)
}

/// A deterministic point sequence in the unit square (the additive recurrence of the plastic
/// number).
fn scatter(n: usize) -> impl Iterator<Item = (f64, f64)> {
    (1..=n).map(|k| {
        let k = k as f64;
        (
            (k * 0.754_877_666_246_693).fract(),
            (k * 0.569_840_290_998_053).fract(),
        )
    })
}

/// Shapes whose every place a sharp V-bit of 12.7 mm reaches without a depth limit: a
/// rectangle, a triangle, an L (a reflex corner), a plate with a round hole, a slot with round
/// ends and a ring.
fn shapes() -> Vec<(&'static str, Vec<Polyline>)> {
    vec![
        ("rectangle", vec![rect(0.0, 0.0, 20.0, 8.0)]),
        (
            "triangle",
            vec![poly(&[(0.0, 0.0), (18.0, 0.0), (4.0, 10.0)])],
        ),
        (
            "L",
            vec![poly(&[
                (0.0, 0.0),
                (16.0, 0.0),
                (16.0, 5.0),
                (6.0, 5.0),
                (6.0, 14.0),
                (0.0, 14.0),
            ])],
        ),
        (
            "plate with a hole",
            vec![rect(0.0, 0.0, 24.0, 16.0), circle(11.0, 8.0, 3.0)],
        ),
        ("slot", vec![slot(15.0, 3.0)]),
        ("ring", vec![circle(0.0, 0.0, 9.0), circle(1.0, 0.5, 4.0)]),
        // Two corners joined by one edge of the axis: no junction at all.
        ("half disc", vec![half_disc()]),
        ("lens", vec![lens()]),
    ]
}

/// The package's analytic check: wherever the path goes, the tip is at the depth where the
/// cone is as wide as the region, h = (r − a) / tan θ with r the distance to the nearest wall
/// (less the wall margin), on every point and along every move.
#[test]
fn the_tip_follows_the_centre_lines_at_the_analytic_v_depth() {
    for (name, curves) in shapes() {
        for (angle, tip_d) in [(90.0, 0.0), (60.0, 0.0), (120.0, 0.0), (90.0, 0.4)] {
            let c = ctx(curves.clone(), vbit(angle, tip_d));
            let p = carve(&c).unwrap();
            let walls = walls(&c);
            let (t, a) = cone(&c);
            let mut deepest: f64 = 0.0;
            for ch in &p.toolpath.chains {
                assert!(ch.bends.is_empty() && ch.feed_scale.is_empty() && ch.power.is_empty());
                assert!(ch.enters_material);
                assert_eq!(ch.material_top, 0.0);
                let last = cut(ch).len() - 1;
                for (k, q) in cut(ch).iter().enumerate() {
                    let want = (clearance(&walls, q.xy()) - margin(t) - a) / t;
                    // The axis's own points are exact; a chain's ends are where a move of
                    // the axis crosses the top, on a chord within the axis tolerance.
                    let tol = if k == 0 || k == last {
                        2.0 * AXIS_TOL
                    } else {
                        1e-6
                    };
                    assert!(
                        (-q.z - want).abs() <= tol / t + 1e-9,
                        "{name} {angle}° tip {tip_d}: point {k} at {q:?} is {} deep, the \
                         walls ask for {want}",
                        -q.z
                    );
                    deepest = deepest.max(-q.z);
                }
                // Between two points the depth is linear; the axis is followed within its
                // tolerance in position and radius.
                for w in cut(ch).windows(2) {
                    let mid = (w[0] + w[1]) * 0.5;
                    let want = (clearance(&walls, mid.xy()) - margin(t) - a) / t;
                    assert!(
                        (-mid.z - want).abs() <= 2.0 * AXIS_TOL / t,
                        "{name} {angle}°: the move {:?} to {:?} is {} deep at its middle, \
                         the walls ask for {want}",
                        w[0],
                        w[1],
                        -mid.z
                    );
                }
            }
            assert!(deepest > 1.0, "{name}: {deepest}");
            // Nothing limits these, so nothing is reported for a sharp bit.
            if tip_d == 0.0 {
                assert_eq!(p.diagnostics, vec![], "{name} {angle}°");
            }
        }
    }
}

/// The walls themselves: the surface the cone leaves along the path is, at any point of the
/// region, as deep as its distance to the outline over tan θ (the analytic V), never deeper,
/// and nothing is cut outside the region.
#[test]
fn the_walls_are_carved_to_the_analytic_v_depth() {
    for (name, curves) in shapes() {
        for angle in [90.0, 60.0] {
            let c = ctx(curves.clone(), vbit(angle, 0.0));
            let p = carve(&c).unwrap();
            let walls = walls(&c);
            let regions = regions(&c);
            let (t, a) = cone(&c);
            let tips = positions(&p, 0.01);
            let mut inside = 0;
            for (x, y) in scatter(600) {
                let q = v(-3.0 + 30.0 * x, -12.0 + 30.0 * y);
                let d = clearance(&walls, q);
                let got = carved(&tips, t, a, q);
                if regions.iter().any(|r| r.contains(q)) {
                    inside += 1;
                    let want = d / t;
                    // Never deeper than the V (a gouge), and short of it by no more than the
                    // margin, the axis tolerance and the 0.01 mm between two tool positions.
                    assert!(got <= want + 1e-9, "{name} {angle}° at {q}: {got} > {want}");
                    assert!(
                        got >= want - (margin(t) + 2.0 * AXIS_TOL) / t - 0.005,
                        "{name} {angle}° at {q}: {got} of {want}"
                    );
                } else {
                    assert_eq!(got, 0.0, "{name} {angle}° at {q}, {d} outside");
                }
            }
            assert!(inside > 20, "{name}: {inside}");
        }
    }
}

/// A rectangle's path, point by point: a ridge half the width deep and a branch into each
/// corner that rises to the top, in one chain from a corner, the tool going back along a cut
/// branch to the ridge where the walk goes on (`join`).
#[test]
fn a_rectangle_is_a_ridge_with_a_branch_into_each_corner() {
    let c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    let p = carve(&c).unwrap();
    assert_eq!(p.toolpath.axis, pathcraft_geom::UnitVec3::Z);
    assert!(p.toolpath.reorder);
    let mg = margin(1.0);
    assert_eq!(mg, 0.002);
    // Four corners and two junctions of three branches: one chain, joined in the grooves.
    assert_eq!(p.toolpath.chains.len(), 1, "{:?}", p.toolpath.chains);
    let ch = &p.toolpath.chains[0];
    assert_eq!(ch.group, 0);
    // It starts at the top, the margin short of a corner.
    let q = ch.points[0];
    assert_eq!(q.z, 0.0);
    let corner = v((q.x / 20.0).round() * 20.0, (q.y / 8.0).round() * 8.0);
    let off = q.xy() - corner;
    assert!((off.x.abs() - mg).abs() < 1e-9 && (off.y.abs() - mg).abs() < 1e-9);
    // It reaches the top at every corner.
    let mut corners: Vec<(f64, f64)> = cut(ch)
        .iter()
        .filter(|q| q.z == 0.0)
        .map(|q| (q.x.round(), q.y.round()))
        .collect();
    corners.sort_by(|a, b| a.partial_cmp(b).unwrap());
    corners.dedup();
    assert_eq!(corners, [(0.0, 0.0), (0.0, 8.0), (20.0, 0.0), (20.0, 8.0)]);
    // Each move once: the ridge from (4, 4) to (16, 4), 4 mm deep less the margin, and the
    // four branches.
    let mut ridge = 0.0f64;
    let mut length = 0.0;
    for [a, b] in moves_once(&p) {
        length += (b.xy() - a.xy()).length();
        if (a.z + 4.0 - mg).abs() < 1e-9 && (b.z + 4.0 - mg).abs() < 1e-9 {
            assert!((a.y - 4.0).abs() < 1e-9 && (b.y - 4.0).abs() < 1e-9);
            ridge += (b - a).length();
        }
    }
    assert!((ridge - 12.0).abs() < 1e-9, "{ridge}");
    assert!(
        (length - 12.0 - 4.0 * (4.0 - mg) * 2f64.sqrt()).abs() < 1e-9,
        "{length}"
    );
    // The joins go back along two branches (one per junction): the whole path is that much
    // longer.
    let all: f64 = cut(ch)
        .windows(2)
        .map(|w| (w[1].xy() - w[0].xy()).length())
        .sum();
    assert!(
        (all - length - 2.0 * (4.0 - mg) * 2f64.sqrt()).abs() < 1e-9,
        "{all}"
    );
    joins_recut_only_what_is_cut(&p, "rectangle");
    // The same plan every time.
    assert_eq!(carve(&c).unwrap(), p);
}

/// The joins of `join` travel only where the tool has cut, in the order linking keeps (a
/// region's chains in a row, `linking::ordered`): every move across is either an exact repeat
/// of an earlier move (in either direction), or a cut that is nowhere shallower than what is
/// already cut at its ends; a move straight down stays within the depth already cut there.
fn joins_recut_only_what_is_cut(p: &Plan, name: &str) {
    let mut seen = std::collections::BTreeSet::new();
    let mut deepest: std::collections::BTreeMap<[i64; 2], f64> = Default::default();
    let at = |q: Vec3| [(q.x * 1e9).round() as i64, (q.y * 1e9).round() as i64];
    for ch in &p.toolpath.chains {
        let pts = cut(ch);
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a.xy() == b.xy() {
                if b.z < a.z {
                    let cut = deepest.get(&at(a)).copied().unwrap_or(0.0);
                    assert!(-b.z <= cut + 1e-9, "{name}: down to {b} below {cut}");
                }
            } else if seen.insert(move_key(a, b)) {
                for q in [a, b] {
                    let cut = deepest.get(&at(q)).copied().unwrap_or(0.0);
                    assert!(-q.z >= cut - 1e-9, "{name}: {q} above the {cut} cut there");
                }
            }
            for q in [a, b] {
                let d = deepest.entry(at(q)).or_insert(0.0);
                *d = d.max(-q.z);
            }
        }
    }
}

/// Every shape, two bits, in one pass and in passes: the joins re-cut only what is cut, and
/// the carving is the one of the pieces alone (the analytic test): nothing deeper, nothing
/// left.
#[test]
fn the_joins_travel_only_in_cut_grooves() {
    for (name, curves) in shapes() {
        for angle in [60.0, 90.0] {
            for step in [None, Some(0.7)] {
                let mut c = ctx(curves.clone(), vbit(angle, 0.0));
                c.heights.step_down = step;
                let p = carve(&c).unwrap();
                joins_recut_only_what_is_cut(&p, name);
            }
        }
    }
}

/// A disc is carved by one plunge at its centre; a polygon that stands for one too, since the
/// branches into its nearly straight corners would cut slivers below `SLIVER`.
#[test]
fn a_disc_is_one_plunge() {
    let c = ctx(vec![circle(5.0, 5.0, 4.0)], vbit(90.0, 0.0));
    let p = carve(&c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    // Down to the depth of its radius, and straight up again: no rapid inside the cone.
    assert_eq!(
        p.toolpath.chains[0].points,
        vec![
            Vec3::new(5.0, 5.0, -(4.0 - 0.002)),
            Vec3::new(5.0, 5.0, 0.0)
        ]
    );
    assert_eq!(p.diagnostics, vec![]);

    let c = ctx(vec![ngon(256, 4.0)], vbit(90.0, 0.0));
    let p = carve(&c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1, "{:?}", p.toolpath.chains.len());
    let q = p.toolpath.chains[0].points[0];
    assert_eq!(cut(&p.toolpath.chains[0]).len(), 1);
    let inradius = 4.0 * m::cos(m::PI / 256.0);
    assert!(q.xy().length() < 1e-6 && (q.z + inradius - 0.002).abs() < 1e-6);
    // The slivers left: 4·(1/cos(π/256) − 1) = 0.0003 mm.
    assert!(4.0 * (1.0 / m::cos(m::PI / 256.0) - 1.0) < SLIVER);
    // A polygon of fewer sides has real corners, and its branches are cut.
    let c = ctx(vec![ngon(12, 4.0)], vbit(90.0, 0.0));
    let p = carve(&c).unwrap();
    // Each move once (the joins go back along branches already cut).
    let cut: f64 = moves_once(&p)
        .iter()
        .map(|[a, b]| (b.xy() - a.xy()).length())
        .sum();
    assert!((cut - 12.0 * 4.0).abs() < 0.1, "{cut}");
}

/// Wider than the bit carves at its cutting depth, the tool follows the centre line at that
/// depth: an info names the limit and the deepest place, a warning the walls left uncut.
#[test]
fn the_depth_is_limited_by_the_bits_cutting_depth() {
    // A 6.35 mm 90° bit cuts 3.175 mm deep; the rectangle asks for 4.
    let mut tool = vbit(90.0, 0.0);
    tool.cutter = Cutter::Vbit {
        d: 6.35,
        angle: 90.0,
        tip_d: 0.0,
    };
    let c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], tool.clone());
    let p = carve(&c).unwrap();
    let deepest = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| &ch.points)
        .fold(0.0, |d: f64, q| d.max(-q.z));
    assert_eq!(deepest, 3.175);
    // The ridge is followed at the limit over its whole length, and the branches from where
    // they reach it: at (3.177, 3.177), the margin beyond the depth.
    // Each move once (the joins go back along branches already cut).
    let level: f64 = moves_once(&p)
        .iter()
        .filter(|[a, b]| a.z == -3.175 && b.z == -3.175)
        .map(|[a, b]| (*b - *a).length())
        .sum();
    let on_branches = 4.0 * (4.0 - 3.177) * 2f64.sqrt();
    assert!((level - 12.0 - on_branches).abs() < 1e-6, "{level}");
    assert_eq!(p.diagnostics.len(), 2, "{:?}", p.diagnostics);
    let (info, warning) = (&p.diagnostics[0], &p.diagnostics[1]);
    assert_eq!(
        (info.severity, info.code, info.pointer.as_str()),
        (
            Severity::Info,
            code::DEPTH_LIMITED,
            "/setups/0/operations/0/geometry"
        )
    );
    assert!(
        info.message.starts_with(
            "region 0: carving to its walls would take the bit 3.998 mm deep at (4, 4)"
        ) || info.message.starts_with(
            "region 0: carving to its walls would take the bit 3.998 mm deep at (16, 4)"
        ),
        "{}",
        info.message
    );
    assert!(
        info.message.ends_with(
            "where the region is 8.000 mm wide; the depth is limited to 3.175 mm by the \
             cutting depth of tool T3 (the height of its cone), along 16.656 mm of the centre \
             lines"
        ),
        "{}",
        info.message
    );
    assert_eq!(
        (warning.severity, warning.code),
        (Severity::Warning, code::UNREACHABLE)
    );
    assert!(
        warning.message.starts_with(
            "region 0: at the limited depth the bit does not reach the walls: a strip up to \
             0.823 mm wide is left uncut along them, the widest at the wall near ("
        ),
        "{}",
        warning.message
    );

    // The flute length limits it when it is shorter than the cone.
    tool.flute_length = 2.5;
    let p = carve(&ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], tool)).unwrap();
    let deepest = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| &ch.points)
        .fold(0.0, |d: f64, q| d.max(-q.z));
    assert_eq!(deepest, 2.5);
    assert!(
        p.diagnostics[0]
            .message
            .contains("limited to 2.500 mm by the flute length of tool T3"),
        "{}",
        p.diagnostics[0].message
    );
}

/// `heights.bottom` is the operation's maximum depth, from the stock top.
#[test]
fn the_depth_is_limited_by_the_operations_bottom() {
    let mut c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    // The stock top, said or not, is the same plan.
    c.heights.top = Some(0.0);
    c.heights.bottom = Some(-2.5);
    let p = carve(&c).unwrap();
    let (mut lowest, mut highest) = (0.0f64, f64::MIN);
    for q in p.toolpath.chains.iter().flat_map(cut) {
        lowest = lowest.min(q.z);
        highest = highest.max(q.z);
    }
    assert_eq!((lowest, highest), (-2.5, 0.0));
    let said = p.clone();
    c.heights.top = None;
    assert_eq!(carve(&c).unwrap(), said);
    assert_eq!(p.diagnostics.len(), 2);
    assert!(
        p.diagnostics[0]
            .message
            .contains("limited to 2.500 mm by the operation's maximum depth (`heights.bottom`)"),
        "{}",
        p.diagnostics[0].message
    );
    assert!(
        p.diagnostics[1]
            .message
            .contains("a strip up to 1.498 mm wide"),
        "{}",
        p.diagnostics[1].message
    );
    // A bottom below what the walls ask for limits nothing.
    c.heights.bottom = Some(-6.0);
    let p = carve(&c).unwrap();
    assert_eq!(p.diagnostics, vec![]);
    // The rapids stop above the stock top, not above the carving's.
    assert!(p.toolpath.chains.iter().all(|ch| ch.material_top == 0.0));

    for (bottom, what) in [(0.0, "0 is not below the top 0"), (f64::NAN, "NaN is not")] {
        c.heights.bottom = Some(bottom);
        let e = carve(&c).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE);
        assert_eq!(e.pointer, format!("{OP}/heights/bottom"));
        assert!(e.message.starts_with(what), "{}", e.message);
    }
}

/// With a step-down the carving is cut in passes: each no deeper than its level, none over
/// what the pass before finished, and together the same walls as one pass.
#[test]
fn a_step_down_cuts_in_passes() {
    for (name, curves) in shapes() {
        let mut c = ctx(curves, vbit(90.0, 0.0));
        let whole = carve(&c).unwrap();
        let depth = whole
            .toolpath
            .chains
            .iter()
            .flat_map(|ch| &ch.points)
            .fold(0.0, |d: f64, q| d.max(-q.z));
        c.heights.step_down = Some(1.0);
        let p = carve(&c).unwrap();
        assert_eq!(p.diagnostics, whole.diagnostics);
        let n = depth.ceil();
        // A region's cuts come level by level (the joins between them repeat cut moves): each
        // new move lies within one level's band, below the level before, and the bands never
        // go back up along the region's chains.
        let band = |d: f64| (d * n / depth - 1e-9).ceil().max(1.0);
        let mut level = 1.0;
        let mut seen = std::collections::BTreeSet::new();
        for ch in &p.toolpath.chains {
            assert!(ch.points.len() >= 2);
            for w in cut(ch).windows(2) {
                if w[0].xy() == w[1].xy() || !seen.insert(move_key(w[0], w[1])) {
                    continue;
                }
                let (lo, hi) = (-w[0].z.min(w[1].z), -w[0].z.max(w[1].z));
                let b = band(lo);
                assert!(b <= n, "{name}");
                assert!(
                    hi >= depth * (b - 1.0) / n - 1e-9,
                    "{name}: a move of level {b} from {hi} to {lo}"
                );
                assert!(b >= level, "{name}: level {b} after {level}");
                level = b;
            }
        }
        assert_eq!(level, n, "{name}");
        // The envelope of all passes is the single pass's.
        let (one, all) = (positions(&whole, 0.02), positions(&p, 0.02));
        for (x, y) in scatter(200) {
            let q = v(-3.0 + 30.0 * x, -12.0 + 30.0 * y);
            let (a, b) = (carved(&one, 1.0, 0.0, q), carved(&all, 1.0, 0.0, q));
            assert!((a - b).abs() < 0.011, "{name} at {q}: {a} and {b}");
        }
    }
    // A disc is plunged once per level.
    let mut c = ctx(vec![circle(0.0, 0.0, 3.0)], vbit(90.0, 0.0));
    c.heights.step_down = Some(1.0);
    let p = carve(&c).unwrap();
    let zs: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .map(|ch| {
            assert_eq!(cut(ch).len(), 1);
            ch.points[0].z
        })
        .collect();
    assert_eq!(zs.len(), 3);
    assert!((zs[0] + 2.998 / 3.0).abs() < 1e-12 && (zs[2] + 2.998).abs() < 1e-12);

    for bad in [0.0, -1.0, f64::NAN] {
        c.heights.step_down = Some(bad);
        let e = carve(&c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (
                code::INVALID_VALUE,
                "/setups/0/operations/0/heights/step_down"
            )
        );
    }
    c.heights.step_down = Some(1e-7);
    let e = carve(&c).unwrap_err();
    assert_eq!(e.code, code::TOO_LARGE);
}

/// A tip flat is as wide as the region where it cannot go deeper than the top: the corners of
/// a region stay uncut there, with a warning.
#[test]
fn a_tip_flat_leaves_the_corners_with_a_warning() {
    let c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.5));
    let p = carve(&c).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!((d.severity, d.code), (Severity::Warning, code::UNREACHABLE));
    // Each corner branch is uncut over 0.25·√2 mm.
    let len = 4.0 * 0.25 * 2f64.sqrt();
    assert!(
        d.message.starts_with(&format!(
            "region 0: narrower than the bit's tip flat (0.5 mm) along {len:.3} mm of its \
             centre lines, first near ("
        )),
        "{}",
        d.message
    );
    // The path starts where the flat fits (with the margin), at the top.
    for ch in &p.toolpath.chains {
        let q = ch.points[0];
        assert_eq!(q.z, 0.0);
        let r = clearance(&walls(&c), q.xy());
        assert!((r - 0.25 - 0.002).abs() < 1e-9, "{r}");
    }
    // A region the flat fits nowhere is not carved at all.
    let c = ctx(
        vec![rect(0.0, 0.0, 20.0, 8.0), rect(30.0, 0.0, 30.4, 5.0)],
        vbit(90.0, 0.5),
    );
    let p = carve(&c).unwrap();
    assert!(p.toolpath.chains.iter().all(|ch| ch.group == 0));
    assert_eq!(p.diagnostics.len(), 3, "{:?}", p.diagnostics);
    assert!(p.diagnostics[1].message.starts_with("region 1: narrower"));
    assert_eq!(
        (p.diagnostics[2].severity, p.diagnostics[2].code),
        (Severity::Warning, code::UNREACHABLE)
    );
    assert_eq!(
        p.diagnostics[2].message,
        "region 1 ((30, 0) to (30.4, 5)) is not carved at all: the bit fits nowhere in it"
    );
    let c = ctx(vec![rect(30.0, 0.0, 30.4, 5.0)], vbit(90.0, 0.5));
    let e = carve(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::NOTHING_TO_CUT, "/setups/0/operations/0/geometry")
    );
}

#[test]
fn only_a_v_bit_carves() {
    let base = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    for (cutter, name) in [
        (Cutter::Flat { d: 6.0 }, "flat end mill"),
        (Cutter::Ball { d: 6.0 }, "ball end mill"),
        (Cutter::Bull { d: 6.0, r: 1.0 }, "bull-nose end mill"),
        (
            Cutter::Chamfer {
                d: 12.7,
                angle: 90.0,
                tip_d: 0.0,
            },
            "chamfer mill",
        ),
        (
            Cutter::Engraver {
                d: 3.175,
                angle: 30.0,
                tip_flat: 0.2,
            },
            "engraver",
        ),
    ] {
        let mut c = base.clone();
        c.tool.cutter = cutter;
        // The dispatch refuses it (`pathcraft_job::cutter_problem`), and the strategy would.
        let e = carve(&c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{name}");
        assert_eq!(e.pointer, format!("{OP}/tool"));
        assert_eq!(
            e.message,
            format!(
                "vcarve does not cut with {name}s, and tool T3 (V) is one (cutter kind `{}`); \
                 vcarve cuts with V-bits",
                cutter.kind()
            )
        );
        let e = Vcarve::default().plan(&c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{name}");
        assert_eq!(e.pointer, format!("{OP}/tool"));
        assert!(
            e.message.starts_with(&format!(
                "vcarve cuts with V-bits only: tool T3 (V) is a {name}"
            )),
            "{}",
            e.message
        );
    }
    // A measured diameter says nothing about a cone.
    let mut c = base.clone();
    c.tool.measured_d = Some(12.0);
    let e = carve(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer),
        (code::UNSUPPORTED, format!("{OP}/tool"))
    );
    // A cone that is none.
    for cutter in [
        Cutter::Vbit {
            d: 12.7,
            angle: 180.0,
            tip_d: 0.0,
        },
        Cutter::Vbit {
            d: 12.7,
            angle: f64::NAN,
            tip_d: 0.0,
        },
        Cutter::Vbit {
            d: 12.7,
            angle: 90.0,
            tip_d: 12.7,
        },
        Cutter::Vbit {
            d: f64::INFINITY,
            angle: 90.0,
            tip_d: 0.0,
        },
    ] {
        let mut c = base.clone();
        c.tool.cutter = cutter;
        let e = carve(&c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer),
            (code::INVALID_VALUE, format!("{OP}/tool")),
            "{cutter:?}"
        );
    }
    assert!(!crate::reads_material(&OpKind::Vcarve(Vcarve::default())));
}

/// Rule 7: every tool-axis policy is matched, and only fixed +Z is carved.
#[test]
fn other_tool_axes_are_unsupported_axis_modes() {
    let base = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    // An indexed context is in its operation frame (M6.11): carved as +Z.
    let mut indexed = base.clone();
    indexed.tool_axis = ToolAxis::Indexed {
        joints: [("A".to_owned(), 90.0)].into(),
    };
    assert_eq!(
        carve(&indexed).unwrap().toolpath,
        carve(&base).unwrap().toolpath
    );
    for (axis, at) in [
        (ToolAxis::Fixed([1.0, 0.0, 0.0]), "fixed"),
        (
            ToolAxis::Wrapped {
                joint: "a".into(),
                radius: None,
            },
            "wrapped",
        ),
        (
            ToolAxis::Simultaneous {
                policy: "normal".into(),
            },
            "simultaneous",
        ),
    ] {
        let mut c = base.clone();
        c.tool_axis = axis;
        let e = carve(&c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
        assert_eq!(e.pointer, format!("{OP}/tool_axis/{at}"));
    }
}

#[test]
fn what_it_cannot_do_is_an_error_at_its_field() {
    let base = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    // Allowances are not dropped.
    for name in ["allowance_xy", "allowance_z"] {
        let mut c = base.clone();
        if name == "allowance_xy" {
            c.heights.allowance_xy = Some(0.1);
        } else {
            c.heights.allowance_z = Some(0.1);
        }
        let e = carve(&c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer),
            (code::UNSUPPORTED, format!("{OP}/heights/{name}"))
        );
    }
    // A bit that may not ramp as steeply as the centre lines descend: the branch into a
    // square corner under a 90° bit descends at atan(1/√2) = 35.3°.
    let mut c = base.clone();
    c.tool.max_ramp_angle = Some(20.0);
    let e = carve(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/tool")
    );
    assert!(
        e.message
            .starts_with("the centre line descends at 35.3° near ("),
        "{}",
        e.message
    );
    c.tool.max_ramp_angle = Some(36.0);
    assert!(carve(&c).is_ok());
    // Carving through the stock: a 50 mm square asks for 25 mm, the stock is 20 thick.
    let mut tool = vbit(90.0, 0.0);
    tool.cutter = Cutter::Vbit {
        d: 60.0,
        angle: 90.0,
        tip_d: 0.0,
    };
    tool.flute_length = 40.0;
    let mut c = ctx(vec![rect(0.0, 0.0, 50.0, 50.0)], tool);
    let e = carve(&c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (code::INVALID_VALUE, "/setups/0/operations/0/heights/bottom")
    );
    assert!(
        e.message
            .starts_with("the carving would reach -24.998, below the stock bottom -20"),
        "{}",
        e.message
    );
    c.heights.bottom = Some(-19.0);
    assert!(carve(&c).is_ok());
    // No drawing, a 3D selection, an open curve among the selected ones.
    let mut c = base.clone();
    c.planar = None;
    assert_eq!(
        carve(&c).unwrap_err().pointer,
        format!("{OP}/geometry/part")
    );
    let mut c = base.clone();
    c.select = Selection::Faces(vec![0]);
    assert_eq!(carve(&c).unwrap_err().code, code::UNSUPPORTED);
    let mut c = base.clone();
    c.select = Selection::Regions(vec![3]);
    assert_eq!(
        carve(&c).unwrap_err().pointer,
        format!("{OP}/geometry/select/regions/0")
    );
    // Cancelled before it starts.
    let mut c = base.clone();
    c.cancel = pathcraft_geom::Cancel::new();
    c.cancel.set();
    assert_eq!(carve(&c).unwrap_err().code, code::CANCELLED);
}

/// Hostile coordinates and sizes give errors or plans, never a panic.
#[test]
fn hostile_numbers_never_panic() {
    let sizes = [1e-9, 1e-5, 1e-3, 1.0, 1e3, 1e7, 1e12, f64::MAX];
    for &s in &sizes {
        for curves in [
            Polyline::new(
                vec![
                    Vertex::line(v(0.0, 0.0)),
                    Vertex::line(v(s, 0.0)),
                    Vertex::line(v(s, s * 0.4)),
                    Vertex::line(v(0.0, s * 0.4)),
                ],
                true,
            ),
            Polyline::new(
                vec![Vertex::arc(v(s, 0.0), 1.0), Vertex::arc(v(-s, 0.0), 1.0)],
                true,
            ),
        ]
        .into_iter()
        .flatten()
        {
            for (angle, tip) in [(90.0, 0.0), (1e-3, 0.0), (179.999, 0.0), (60.0, 12.0)] {
                let mut c = ctx(vec![curves.clone()], vbit(angle, tip));
                c.stock.min.z = -1e30;
                for step in [None, Some(1e-3), Some(1e300)] {
                    c.heights.step_down = step;
                    match carve(&c) {
                        Ok(p) => assert!(
                            p.toolpath.chains.iter().flat_map(|ch| &ch.points).all(|q| q
                                .x
                                .is_finite()
                                && q.y.is_finite()
                                && q.z.is_finite())
                        ),
                        Err(e) => assert!(!e.message.is_empty()),
                    }
                }
            }
        }
    }
    // A figure of eight is not a region.
    let c = ctx(
        vec![poly(&[(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)])],
        vbit(90.0, 0.0),
    );
    let e = carve(&c).unwrap_err();
    assert_eq!(e.code, code::CROSSING_CURVES);
    assert!(e.message.starts_with("contour 1 crosses itself"), "{e}");
}

/// `pass` on a hand-made trail: the pieces of each level, cut where the trail crosses it.
#[test]
fn a_pass_cuts_only_below_the_pass_before() {
    let w = |x: f64, h: f64| Want {
        p: v(x, 0.0),
        h,
        r: h,
        wall: v(x, h),
    };
    // Up from a corner to 3 deep, down to 0.5, up to 2 and out.
    let trail = [
        w(0.0, -0.1),
        w(3.1, 3.0),
        w(6.0, 0.5),
        w(8.0, 2.0),
        w(10.0, 0.0),
    ];
    let flat = |pieces: Vec<Vec<(Vec2, f64)>>| -> Vec<Vec<(f64, f64)>> {
        pieces
            .into_iter()
            .map(|p| {
                p.into_iter()
                    .map(|(q, h)| ((q.x * 1e6).round() / 1e6, (h * 1e6).round() / 1e6))
                    .collect()
            })
            .collect()
    };
    // One pass at any depth: the whole trail from where it enters the material.
    assert_eq!(
        flat(pass(&trail, 0.0, 10.0)),
        vec![vec![
            (0.1, 0.0),
            (3.1, 3.0),
            (6.0, 0.5),
            (8.0, 2.0),
            (10.0, 0.0)
        ]]
    );
    // The first of three levels stays at 1 where the walls ask for more.
    assert_eq!(
        flat(pass(&trail, 0.0, 1.0)),
        vec![vec![
            (0.1, 0.0),
            (1.1, 1.0),
            (3.1, 1.0),
            (5.42, 1.0),
            (6.0, 0.5),
            (6.666667, 1.0),
            (8.0, 1.0),
            (9.0, 1.0),
            (10.0, 0.0)
        ]]
    );
    // The second cuts only where the first was limited: two pieces.
    assert_eq!(
        flat(pass(&trail, 1.0, 2.0)),
        vec![
            vec![(1.1, 1.0), (2.1, 2.0), (3.1, 2.0), (4.26, 2.0), (5.42, 1.0)],
            vec![(6.666667, 1.0), (8.0, 2.0), (9.0, 1.0)]
        ]
    );
    assert_eq!(
        flat(pass(&trail, 2.0, 3.0)),
        vec![vec![(2.1, 2.0), (3.1, 3.0), (4.26, 2.0)]]
    );
    assert_eq!(flat(pass(&trail, 3.0, 4.0)), Vec::<Vec<(f64, f64)>>::new());
    // A single point is cut while it is deeper than the pass before.
    assert_eq!(flat(pass(&[w(1.0, 2.5)], 0.0, 1.0)), vec![vec![(1.0, 1.0)]]);
    assert_eq!(flat(pass(&[w(1.0, 2.5)], 2.0, 3.0)), vec![vec![(1.0, 2.5)]]);
    assert!(pass(&[w(1.0, 2.5)], 2.5, 3.0).is_empty());
    assert!(pass(&[], 0.0, 1.0).is_empty());
}

/// A region whose axis is one edge between two corners (a half disc, a lens) is carved like
/// any other: its only edge is the whole centre line, not a corner branch to leave out. Before
/// the fix it got no chain and no diagnostic.
#[test]
fn a_region_between_two_corners_is_carved() {
    for (name, curve) in [("half disc", half_disc()), ("lens", lens())] {
        let alone = carve(&ctx(vec![curve.clone()], vbit(90.0, 0.0))).unwrap();
        assert_eq!(alone.toolpath.chains.len(), 1, "{name}");
        assert_eq!(alone.diagnostics, vec![], "{name}");
        let deepest = cut(&alone.toolpath.chains[0])
            .iter()
            .fold(0.0, |d: f64, q| d.max(-q.z));
        assert!(deepest > 2.0, "{name}: {deepest}");
        // Beside a rectangle both regions get their chains.
        let c = ctx(vec![rect(0.0, -20.0, 20.0, -12.0), curve], vbit(90.0, 0.0));
        let both = carve(&c).unwrap();
        for group in [0, 1] {
            assert!(
                both.toolpath.chains.iter().any(|ch| ch.group == group),
                "{name}: region {group} has no chain"
            );
        }
        assert_eq!(both.diagnostics, vec![], "{name}");
    }
}

/// An axis that is not one (an edge without two points, or with a node that is not there) is
/// an error, never an edge left out.
#[test]
fn a_malformed_axis_is_an_error() {
    use pathcraft_geom::MedialEdge;
    use pathcraft_geom::MedialNode;
    let region = Region::new(rect(0.0, 0.0, 2.0, 2.0), vec![]).unwrap();
    let node = |x: f64| MedialNode {
        p: v(x, 1.0),
        r: 1.0,
        kind: MedialNodeKind::Inner,
    };
    let point = |x: f64| MedialPoint {
        p: v(x, 1.0),
        r: 1.0,
        left: v(x, 2.0),
        right: v(x, 0.0),
    };
    for edge in [
        MedialEdge {
            a: 0,
            b: 1,
            points: vec![point(0.5)],
        },
        MedialEdge {
            a: 0,
            b: 7,
            points: vec![point(0.5), point(1.5)],
        },
    ] {
        let axis = MedialAxis {
            nodes: vec![node(0.5), node(1.5)],
            edges: vec![edge],
        };
        let e = trails(&axis, &region).unwrap_err();
        assert!(
            e.starts_with("edge 0 of its medial axis is malformed"),
            "{e}"
        );
    }
}

/// The carving starts at the stock top: a `heights.top` below it would bury the bit in
/// material the plan takes for gone (the depth limit and the cut's width count from the
/// surface that stands), one above it would carve narrower than drawn. Before the fix a top of
/// −10 under a stock top of 0 planned the tip at −13.998 without a word.
#[test]
fn a_top_other_than_the_stock_top_is_refused() {
    let mut tool = vbit(90.0, 0.0);
    tool.cutter = Cutter::Vbit {
        d: 12.7,
        angle: 90.0,
        tip_d: 0.0,
    };
    for top in [-10.0, -0.001, 0.5, f64::NAN, f64::INFINITY] {
        let mut c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], tool.clone());
        c.heights.top = Some(top);
        let e = carve(&c).unwrap_err();
        assert_eq!(e.pointer, format!("{OP}/heights/top"), "{top}");
        if top.is_finite() {
            assert_eq!(e.code, code::UNSUPPORTED, "{top}");
            assert!(
                e.message.starts_with(&format!(
                    "V-carving carves into the stock top (0): a top of {top}"
                )),
                "{}",
                e.message
            );
        } else {
            assert_eq!(e.code, code::INVALID_VALUE, "{top}");
        }
    }
}

/// A disc wider than the bit carves is one plunge at the limit; the warning names a point of
/// its wall (not its centre) and says the strip runs all around.
#[test]
fn a_depth_limited_disc_names_a_wall_point() {
    let c = ctx(vec![circle(0.0, 0.0, 20.0)], vbit(90.0, 0.0));
    let p = carve(&c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    assert_eq!(cut(&p.toolpath.chains[0]), [Vec3::new(0.0, 0.0, -6.35)]);
    assert_eq!(p.diagnostics.len(), 2, "{:?}", p.diagnostics);
    assert_eq!(
        p.diagnostics[0].message,
        "region 0: carving to its walls would take the bit 19.998 mm deep at (0, 0), where the \
         region is 40.000 mm wide; the depth is limited to 6.350 mm by the cutting depth of \
         tool T3 (the height of its cone), at the plunge in its centre"
    );
    let w = &p.diagnostics[1].message;
    assert!(
        w.starts_with(
            "region 0: at the limited depth the bit does not reach the walls: a strip up to \
             13.648 mm wide is left uncut along them, all around the plunge, the widest at the \
             wall near ("
        ),
        "{w}"
    );
    assert!(
        w.contains("near (20, 0) (the tool passes at (0, 0))")
            || w.contains("near (-20, 0) (the tool passes at (0, 0))"),
        "{w}"
    );
    // A polygon that stands for a disc: the wall point is the foot of a branch left out.
    let c = ctx(vec![ngon(1024, 20.0)], vbit(90.0, 0.0));
    let p = carve(&c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    let w = &p.diagnostics[1].message;
    let at = w.split("near (").nth(1).unwrap().split(')').next().unwrap();
    let xy: Vec<f64> = at.split(", ").map(|x| x.parse().unwrap()).collect();
    let r = (xy[0] * xy[0] + xy[1] * xy[1]).sqrt();
    assert!((r - 20.0).abs() < 1e-3, "{w}");
}

/// A disc narrower than the bit's tip flat, beside a region that is carved: its warning names
/// the plunge in its centre, not "0.000 mm" of centre line.
#[test]
fn a_disc_narrower_than_the_tip_flat_names_its_plunge() {
    let c = ctx(
        vec![rect(0.0, 0.0, 20.0, 8.0), circle(30.0, 4.0, 0.125)],
        vbit(90.0, 0.5),
    );
    let p = carve(&c).unwrap();
    assert!(p.toolpath.chains.iter().all(|ch| ch.group == 0));
    let of_disc: Vec<&str> = p
        .diagnostics
        .iter()
        .filter(|d| d.message.starts_with("region 1"))
        .map(|d| {
            assert_eq!((d.severity, d.code), (Severity::Warning, code::UNREACHABLE));
            d.message.as_str()
        })
        .collect();
    assert_eq!(
        of_disc,
        [
            "region 1: narrower than the bit's tip flat (0.5 mm) at the plunge in its centre, \
             (30, 4); it is not carved there",
            "region 1 ((29.875, 3.875) to (30.125, 4.125)) is not carved at all: the bit fits \
             nowhere in it"
        ]
    );
    assert!(
        p.diagnostics
            .iter()
            .all(|d| !d.message.contains("0.000 mm"))
    );
}

mod flat;
mod start;

/// `join::chains` on a hand-made axis: three branches from the top at their outer ends down to
/// a junction 3 mm deep, in two levels. Joined, it is one chain; with no way down allowed
/// (a tool that may not descend), every join that would go down is refused and the walk ends
/// the chain there instead. Either way each stretch of the axis is cut, each once per level,
/// and nothing else: the joins add no move that is not a repeat (rule 2: nothing dropped).
#[test]
fn join_cuts_every_piece_whatever_the_joins() {
    let w = |x: f64, y: f64, h: f64| Want {
        p: v(x, y),
        h,
        r: 0.0,
        wall: v(x, y),
    };
    let trails = vec![
        vec![w(-6.0, 0.0, 0.0), w(0.0, 0.0, 3.0), w(6.0, 0.0, 0.0)],
        vec![w(0.0, 6.0, 0.0), w(0.0, 0.0, 3.0)],
    ];
    let levels = [1.5, 3.0];
    let moves = |chains: &[Vec<Vec3>]| {
        let mut all = std::collections::BTreeSet::new();
        for ch in chains {
            for p in ch.windows(2) {
                if p[0].xy() != p[1].xy() {
                    all.insert(move_key(p[0], p[1]));
                }
            }
        }
        all
    };
    let joined = super::join::chains(&trails, &levels, 0.0, &|_, _| true);
    let alone = super::join::chains(&trails, &levels, 0.0, &|a: Vec3, b: Vec3| b.z >= a.z);
    assert_eq!(joined.len(), 1, "{joined:?}");
    assert!(alone.len() > joined.len(), "{alone:?}");
    assert_eq!(moves(&joined), moves(&alone));
    // Three branches, each split at the first level: two moves per branch per level they reach
    // below the level before (the outer half only at the first).
    assert_eq!(moves(&joined).len(), 3 * 2 + 3, "{joined:?}");
    for ch in &alone {
        for p in ch.windows(2) {
            assert!(p[1].z >= p[0].z || p[0].xy() != p[1].xy(), "{ch:?}");
        }
    }
    // Every depth is the level's: min(h, level), never deeper.
    for ch in joined.iter().chain(&alone) {
        for q in ch {
            let h = 3.0 * (1.0 - q.x.abs().max(q.y.abs()) / 6.0);
            assert!(-q.z <= h + 1e-9, "{q:?}");
        }
    }
}

/// The review of #461: whatever a level's rounds leave is cut, each piece as a chain of its
/// own at min(h, level), never dropped (rule 2). With the rounds limited to one per level (a
/// test hook), the walk cuts a single stretch per level and the rest comes from the fallback:
/// the same moves as the unlimited walk, every depth within the wanted one.
#[test]
fn what_the_rounds_leave_is_cut_alone() {
    let w = |x: f64, y: f64, h: f64| Want {
        p: v(x, y),
        h,
        r: 0.0,
        wall: v(x, y),
    };
    let trails = vec![
        vec![w(-6.0, 0.0, 0.0), w(0.0, 0.0, 3.0), w(6.0, 0.0, 0.0)],
        vec![w(0.0, 6.0, 0.0), w(0.0, 0.0, 3.0)],
    ];
    let levels = [1.5, 3.0];
    let moves = |chains: &[Vec<Vec3>]| {
        let mut all = std::collections::BTreeSet::new();
        for ch in chains {
            for p in ch.windows(2) {
                if p[0].xy() != p[1].xy() {
                    all.insert(move_key(p[0], p[1]));
                }
            }
        }
        all
    };
    let whole = super::join::chains(&trails, &levels, 0.0, &|_, _| true);
    super::join::ROUNDS.with(|r| r.set(Some(1)));
    let limited = super::join::chains(&trails, &levels, 0.0, &|_, _| true);
    super::join::ROUNDS.with(|r| r.set(Some(0)));
    let none = super::join::chains(&trails, &levels, 0.0, &|_, _| true);
    super::join::ROUNDS.with(|r| r.set(None));
    assert!(limited.len() > whole.len(), "{limited:?}");
    assert_eq!(moves(&limited), moves(&whole));
    // No rounds at all: every piece of every level alone, two points each.
    assert_eq!(moves(&none), moves(&whole));
    assert!(none.iter().all(|ch| ch.len() == 2), "{none:?}");
    for ch in limited.iter().chain(&none) {
        for q in ch {
            let h = 3.0 * (1.0 - q.x.abs().max(q.y.abs()) / 6.0);
            assert!(-q.z <= h + 1e-9, "{q:?}");
        }
    }
}
