use super::*;
use crate::Bend;
use crate::dense;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Polyline;
use pathcraft_geom::Vec3;
use pathcraft_geom::Vertex;
use pathcraft_geom::m;
use pathcraft_geom::regions_from_loops;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::Selection;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Tool;

fn tool(cutter: Cutter) -> Tool {
    Tool {
        number: 3,
        name: "bevel".into(),
        cutter,
        measured_d: None,
        flute_length: 10.0,
        shank_d: 6.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// A 90° chamfer mill of 12 mm with a 2 mm tip flat: a = 1, tan θ = 1, flank 5 mm high.
fn mill() -> Cutter {
    Cutter::Chamfer {
        d: 12.0,
        angle: 90.0,
        tip_d: 2.0,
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

/// The curves on a stock 60 x 40 around them with its top at 0, the 90° chamfer mill.
fn ctx(curves: Vec<Polyline>) -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(mill()),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-10.0, -10.0, -21.0),
            max: Vec3::new(50.0, 30.0, 0.0),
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

fn chamfer(width: f64, tip_offset: f64) -> Chamfer {
    Chamfer {
        width,
        tip_offset,
        side: ChamferSide::Outside,
        direction: CutDirection::Climb,
    }
}

fn kind(c: Chamfer) -> OpKind {
    OpKind::Chamfer(c)
}

/// The location a diagnostic names: "… near (x, y) …".
fn place(message: &str) -> Vec2 {
    let at = message.split_once(" near (").unwrap().1;
    let xy: Vec<f64> = at
        .split_once(')')
        .unwrap()
        .0
        .split(", ")
        .map(|t| t.parse().unwrap())
        .collect();
    v(xy[0], xy[1])
}

/// Signed area of a chain's XY path (positive: counter-clockwise).
fn area(c: &Chain) -> f64 {
    dense(c)
        .windows(2)
        .map(|w| w[0].x * w[1].y - w[1].x * w[0].y)
        .sum::<f64>()
        / 2.0
}

/// Shortest distance from `p` to the segment `a b`.
fn seg_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd > 0.0 {
        ((p - a).dot(d) / dd).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + d * t)).length()
}

/// Shortest distance from `p` to the XY path of the chains.
fn path_distance(chains: &[Chain], p: Vec2) -> f64 {
    chains
        .iter()
        .flat_map(|c| {
            let d = dense(c);
            d.windows(2)
                .map(|w| seg_distance(p, w[0].xy(), w[1].xy()))
                .collect::<Vec<_>>()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Every boundary of the even-odd regions of `curves`, as closed point lists (chords within
/// 1e-6 mm).
fn boundaries(curves: &[Polyline]) -> Vec<Vec<Vec2>> {
    regions_from_loops(curves)
        .unwrap()
        .iter()
        .flat_map(|r| {
            std::iter::once(r.outer())
                .chain(r.holes())
                .map(|b| {
                    let mut pts = b.linearize(1e-6, 1_000_000).unwrap();
                    pts.push(pts[0]);
                    pts
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// How far `p` lies from the material of `curves` (their even-odd regions): 0 inside it.
fn material_distance(curves: &[Polyline], bounds: &[Vec<Vec2>], p: Vec2) -> f64 {
    if regions_from_loops(curves)
        .unwrap()
        .iter()
        .any(|r| r.contains(p))
    {
        return 0.0;
    }
    bounds
        .iter()
        .flat_map(|b| b.windows(2).map(|w| seg_distance(p, w[0], w[1])))
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn the_flank_cuts_the_bevel_with_the_tip_below_it_and_the_centre_off_the_wall() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.toolpath.axis, pathcraft_geom::UnitVec3::Z);
    assert!(p.toolpath.reorder);
    assert_eq!(p.toolpath.chains.len(), 1);
    let chain = &p.toolpath.chains[0];
    // The tip: 2 mm of bevel (90°: as deep as wide) and 0.5 mm of offset below the edge at 0,
    // the margin above that.
    let (exit, cut) = chain.points.split_last().unwrap();
    assert!(cut.iter().all(|q| q.z == -2.5 + WALL_MARGIN));
    // The way out: straight up to the stock's top from where the loop closes, at feed, so that
    // no rapid starts with the cone in its cut.
    let end = cut.last().unwrap();
    assert_eq!((exit.x, exit.y, exit.z), (end.x, end.y, 0.0));
    assert_eq!(chain.bends.len() + 1, chain.points.len());
    assert_eq!(chain.bends.last(), Some(&Bend::Straight));
    assert_eq!(cut.first().map(|q| q.xy()), Some(end.xy()));
    // The centre: the cone is 1 + 0.5 = 1.5 mm wide there, plus the margin, everywhere.
    let off = 1.5 + WALL_MARGIN;
    let pts = dense(chain);
    for q in &pts {
        let dx = (0.0 - q.x).max(q.x - 40.0).max(0.0);
        let dy = (0.0 - q.y).max(q.y - 20.0).max(0.0);
        let d = (dx * dx + dy * dy).sqrt();
        assert!((d - off).abs() < 1e-5, "{q:?}: {d}");
    }
    // Climb: clockwise around the part; arcs around its four corners.
    assert!(area(chain) < 0.0);
    let arcs = chain
        .bends
        .iter()
        .filter(|b| matches!(b, Bend::Arc { ccw: false, .. }))
        .count();
    assert_eq!(arcs, 4);
    assert_eq!(chain.waste, Some(Side::Left));
    assert_eq!(chain.material_top, 0.0);
    // The flank at the height w above the bevel's lower end has the radius 1.5 + w: at the top
    // (w = 2) it ends 2 mm inside the edge, less the margins (0.001 off the wall, 0.001 up).
    let cut = |x: f64, y: f64| path_distance(&p.toolpath.chains, v(x, y)) - (off - 1.5);
    let reach_top = 1.5 + 2.0 - WALL_MARGIN;
    assert!((cut(20.0, 2.0) - 3.5).abs() < 1e-9);
    assert!(cut(20.0, 2.0) > reach_top, "the bevel is not passed");
    assert!(
        cut(20.0, 1.99) < reach_top,
        "the bevel is cut to within 0.01 mm"
    );
    // A convex corner comes out mitred: the point 0.01 mm short of the mitre line's end, on
    // the corner's bisector, is cut by the straight passes.
    let s = (2.0 - 0.01) * 2.0_f64.sqrt();
    let on_bisector = v(s / 2.0_f64.sqrt(), s / 2.0_f64.sqrt());
    assert!(cut(on_bisector.x, on_bisector.y) < reach_top);
    assert!(cut(2.0, 2.0) > reach_top);
    // Conventional: the other way round.
    let conv = plan(
        &kind(Chamfer {
            direction: CutDirection::Conventional,
            ..chamfer(2.0, 0.5)
        }),
        &c,
    )
    .unwrap();
    assert!(area(&conv.toolpath.chains[0]) > 0.0);
    assert_eq!(conv.toolpath.chains[0].waste, Some(Side::Right));
}

#[test]
fn the_depth_follows_the_angle_and_a_sharp_v_bit_runs_on_the_edge() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.tool = tool(Cutter::Vbit {
        d: 6.0,
        angle: 60.0,
        tip_d: 0.0,
    });
    let p = plan(&kind(chamfer(1.0, 0.0)), &c).unwrap();
    let chain = &p.toolpath.chains[0];
    // 1 mm wide at a half angle of 30°: 1 / tan 30° = √3 deep.
    let z = chain.points[0].z;
    assert!((z - (-3.0_f64.sqrt() + WALL_MARGIN)).abs() < 1e-12, "{z}");
    // A sharp tip with no offset: the centre follows the edge, the margin off it.
    for q in dense(chain) {
        let dx = (0.0 - q.x).max(q.x - 40.0).max(0.0);
        let dy = (0.0 - q.y).max(q.y - 20.0).max(0.0);
        let d = (dx * dx + dy * dy).sqrt();
        // (Arcs of 0.001 mm are too small to post: the corners are mitred, further out.)
        assert!(
            (WALL_MARGIN - 1e-9..1.5 * WALL_MARGIN).contains(&d),
            "{q:?}: {d}"
        );
    }
    // With an offset the tip runs lower and further out: 0.6 · tan 30°.
    let p = plan(&kind(chamfer(1.0, 0.6)), &c).unwrap();
    let chain = &p.toolpath.chains[0];
    assert!((chain.points[0].z - (-3.0_f64.sqrt() - 0.6 + WALL_MARGIN)).abs() < 1e-12);
    let out = 0.6 * m::tan(m::deg_to_rad(30.0)) + WALL_MARGIN;
    assert!((path_distance(&p.toolpath.chains, v(20.0, 0.0)) - out).abs() < 1e-9);
}

#[test]
fn the_edge_height_passes_allowances_and_the_floor() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    // The edge at the stock top -3, three passes of at most 1 mm of bevel; `heights.top`
    // may name the stock top.
    c.stock.max.z = -3.0;
    c.heights = Heights {
        top: Some(-3.0),
        step_down: Some(0.8),
        ..Heights::default()
    };
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    let z: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    assert_eq!(z.len(), 3);
    for (got, want) in z.iter().zip([-3.0 - 2.0 / 3.0, -3.0 - 4.0 / 3.0, -5.0]) {
        assert!((got - (want - 0.5 + WALL_MARGIN)).abs() < 1e-12, "{z:?}");
    }
    // One loop, one group, the same path on every pass, out to the stock top.
    assert!(p.toolpath.chains.iter().all(|c| c.group == 0));
    assert!(p.toolpath.chains.iter().all(|c| c.material_top == -3.0));
    let xy = |c: &Chain| c.points.iter().map(|q| q.xy()).collect::<Vec<_>>();
    assert_eq!(xy(&p.toolpath.chains[0]), xy(&p.toolpath.chains[2]));
    c.stock.max.z = 0.0;
    // Allowances leave stock on the bevel: the centre further out, the tip higher.
    c.heights = Heights {
        allowance_xy: Some(0.2),
        allowance_z: Some(0.1),
        ..Heights::default()
    };
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    let chain = &p.toolpath.chains[0];
    assert!((chain.points[0].z - (-2.5 + 0.1 + WALL_MARGIN)).abs() < 1e-12);
    let d = path_distance(&p.toolpath.chains, v(20.0, 0.0));
    assert!((d - (1.5 + 0.2 + WALL_MARGIN)).abs() < 1e-9, "{d}");
    // A floor beside the edge that the tip would pass is an error; one it clears is not.
    c.heights = Heights {
        bottom: Some(-2.4),
        ..Heights::default()
    };
    let e = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom");
    assert!(e.message.contains("below the floor -2.4"), "{}", e.message);
    c.heights.bottom = Some(-2.5);
    assert!(plan(&kind(chamfer(2.0, 0.5)), &c).is_ok());
}

#[test]
fn inside_bevels_the_material_around_the_regions() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(
        &kind(Chamfer {
            side: ChamferSide::Inside,
            ..chamfer(2.0, 0.5)
        }),
        &c,
    )
    .unwrap();
    // The pocket's four sharp corners are tighter than the cone is wide: each is reported.
    assert_eq!(p.diagnostics.len(), 4, "{:?}", p.diagnostics);
    for d in &p.diagnostics {
        assert_eq!((d.severity, d.code), (Severity::Warning, code::UNREACHABLE));
        let at = place(&d.message);
        let corner = v(
            if at.x < 20.0 { 0.0 } else { 40.0 },
            if at.y < 10.0 { 0.0 } else { 20.0 },
        );
        assert!((at - corner).length() < 0.6, "{}", d.message);
    }
    assert_eq!(p.toolpath.chains.len(), 1);
    let chain = &p.toolpath.chains[0];
    // Inside the pocket, 1.5 mm and the margin off its walls, counter-clockwise for climb,
    // with sharp corners (the cone rounds the bevel there).
    assert!(area(chain) > 0.0);
    for q in dense(chain) {
        let d = q.x.min(40.0 - q.x).min(q.y).min(20.0 - q.y);
        assert!((d - (1.5 + WALL_MARGIN)).abs() < 1e-9, "{q:?}");
    }
    assert!(chain.bends.iter().all(|b| *b == Bend::Straight));
    // The tool comes down inside the stock: into material, as far as the strategy knows.
    assert!(chain.enters_material);
}

/// The proof of the module docs, measured: on a part with an inside corner, a hole, a narrow
/// slot and a neighbouring island, no point of the path is nearer to the material than the
/// cone is wide at the bevel's lower end. With that, the flank (c + w wide at w above it) never
/// passes the part shrunk by w.
#[test]
fn the_cone_never_enters_the_part_beside_corners_slots_holes_and_neighbours() {
    // An L with a slot 2 mm wide cut into its long leg, a hole of 4 mm, and an island 2.5 mm
    // beside it.
    let curves = vec![
        poly(&[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 8.0),
            (16.0, 8.0),
            (16.0, 2.0),
            (14.0, 2.0),
            (14.0, 8.0),
            (8.0, 8.0),
            (8.0, 20.0),
            (0.0, 20.0),
        ]),
        circle(4.0, 14.0, 2.0),
        rect(32.5, 0.0, 38.0, 8.0),
    ];
    let bounds = boundaries(&curves);
    let c = ctx(curves.clone());
    for (cutter, width, under) in [
        (mill(), 2.0, 0.5),
        (mill(), 0.5, 0.0),
        (
            Cutter::Vbit {
                d: 8.0,
                angle: 60.0,
                tip_d: 0.0,
            },
            1.0,
            1.5,
        ),
        (
            Cutter::Vbit {
                d: 6.0,
                angle: 120.0,
                tip_d: 0.2,
            },
            1.0,
            0.3,
        ),
    ] {
        let mut c = c.clone();
        c.tool = tool(cutter);
        let half = m::deg_to_rad(cutter.included_angle().unwrap() / 2.0);
        let wide = cutter.tip_diameter().unwrap() / 2.0 + under * m::tan(half);
        let p = plan(&kind(chamfer(width, under)), &c).unwrap();
        assert!(!p.toolpath.chains.is_empty());
        let mut nearest = f64::INFINITY;
        for chain in &p.toolpath.chains {
            for q in dense(chain) {
                let d = material_distance(&curves, &bounds, q.xy());
                assert!(d >= wide + WALL_MARGIN - 1e-6, "{cutter:?}: {q:?} is {d}");
                nearest = nearest.min(d);
            }
            // The tip is the bevel's depth and the offset below the edge, never lower.
            let low = -(width / m::tan(half) + under) + WALL_MARGIN;
            assert!(chain.points.iter().all(|q| q.z >= low - 1e-12));
        }
        assert!(nearest < wide + WALL_MARGIN + 1e-5, "{cutter:?}: {nearest}");
    }
}

#[test]
fn places_the_tool_does_not_fit_are_unreachable_warnings_with_their_location() {
    // The slot is 2 mm wide and 6 mm long: the mill, 3 mm wide at its tip offset, stays out.
    let slotted = vec![poly(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 8.0),
        (16.0, 8.0),
        (16.0, 2.0),
        (14.0, 2.0),
        (14.0, 8.0),
        (0.0, 8.0),
    ])];
    let p = plan(&kind(chamfer(2.0, 0.5)), &ctx(slotted.clone())).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.code, code::UNREACHABLE);
    assert_eq!(d.pointer, "/setups/0/operations/0/geometry");
    assert_eq!(
        d.message.split(" near (").next().unwrap(),
        "the tool, 3.000 mm wide at its tip offset, does not fit beside 14.0 mm of edge"
    );
    assert!(
        d.message.ends_with(
            ") (an inside corner, a gap, a hole or a pocket tighter than that); the edge there is not \
             bevelled, or only in part"
        ),
        "{}",
        d.message
    );
    // The location lies in the slot.
    let at = place(&d.message);
    assert!(
        (14.0..=16.0).contains(&at.x) && (2.0..=8.0).contains(&at.y),
        "{at:?}"
    );
    // One loop around the part, which passes the slot's mouth.
    assert_eq!(p.toolpath.chains.len(), 1);
    // A sharp V-bit on the edge fits everywhere: no warning.
    let mut sharp = ctx(slotted);
    sharp.tool = tool(Cutter::Vbit {
        d: 6.0,
        angle: 90.0,
        tip_d: 0.0,
    });
    let p = plan(&kind(chamfer(0.5, 0.0)), &sharp).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);

    // A hole smaller than the tool is wide: its edge is not bevelled, the outline is.
    let holed = vec![rect(0.0, 0.0, 40.0, 20.0), circle(20.0, 10.0, 1.2)];
    let p = plan(&kind(chamfer(2.0, 0.5)), &ctx(holed)).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(p.diagnostics[0].code, code::UNREACHABLE);
    // All of the hole's edge, 2π · 1.2 mm.
    assert!(
        p.diagnostics[0].message.contains("beside 7.5 mm of edge"),
        "{:?}",
        p.diagnostics
    );
    assert!((place(&p.diagnostics[0].message) - v(20.0, 10.0)).length() < 1.21);

    // A pocket narrower than the tool, bevelled from inside: a warning for it, the round one
    // beside it cut.
    let pockets = vec![rect(0.0, 0.0, 2.5, 20.0), circle(20.0, 10.0, 8.0)];
    let inside = Chamfer {
        side: ChamferSide::Inside,
        ..chamfer(2.0, 0.5)
    };
    let p = plan(&kind(inside.clone()), &ctx(pockets)).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(p.diagnostics[0].code, code::UNREACHABLE);
    assert!(
        p.diagnostics[0].message.contains("beside 45.0 mm of edge"),
        "{}",
        p.diagnostics[0].message
    );
    assert!(place(&p.diagnostics[0].message).x <= 2.5);
    // The wide pocket's sharp corners are tight too; with corners rounded to the cone's width
    // the tool follows all of the edge.
    let q = m::tan(m::PI / 8.0);
    let rounded = Polyline::new(
        vec![
            Vertex::line(v(2.0, 0.0)),
            Vertex::arc(v(18.0, 0.0), q),
            Vertex::line(v(20.0, 2.0)),
            Vertex::arc(v(20.0, 18.0), q),
            Vertex::line(v(18.0, 20.0)),
            Vertex::arc(v(2.0, 20.0), q),
            Vertex::line(v(0.0, 18.0)),
            Vertex::arc(v(0.0, 2.0), q),
        ],
        true,
    )
    .unwrap();
    let p = plan(&kind(inside.clone()), &ctx(vec![rounded])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    // Nothing the tool fits beside: an error, not an empty plan.
    let e = plan(&kind(inside), &ctx(vec![rect(0.0, 0.0, 2.5, 20.0)])).unwrap_err();
    assert_eq!(e.code, code::NOTHING_TO_CUT);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry");
}

#[test]
fn a_bevel_the_flank_cannot_cut_is_an_error_at_its_field() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let op = "/setups/0/operations/0";
    // The flank is 5 mm high: 4.5 mm of bevel above 0.5 mm of offset fit, 4.6 do not.
    assert!(plan(&kind(chamfer(4.5, 0.5)), &c).is_ok());
    let e = plan(&kind(chamfer(4.6, 0.5)), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, format!("{op}/kind/chamfer/width"));
    assert_eq!(
        e.message,
        "a bevel 4.6 mm wide with the tip 0.5 mm below it needs 5.100 mm of flank, and the \
         flank of tool T3 (bevel) is 5.000 mm high; with this tip offset it bevels at most \
         4.500 mm"
    );
    // An offset that uses up the whole flank.
    let e = plan(&kind(chamfer(1.0, 5.0)), &c).unwrap_err();
    assert_eq!(e.pointer, format!("{op}/kind/chamfer/tip_offset"));
    // Flutes shorter than the cone.
    let mut short = c.clone();
    short.tool.flute_length = 2.0;
    let e = plan(&kind(chamfer(2.0, 0.5)), &short).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, format!("{op}/kind/chamfer/width"));
    assert!(
        e.message.contains("more than the flute length 2 mm"),
        "{}",
        e.message
    );
    // Hostile numbers (a job that did not pass validation).
    for (width, under, field) in [
        (f64::NAN, 0.5, "width"),
        (0.0, 0.5, "width"),
        (-1.0, 0.5, "width"),
        (f64::INFINITY, 0.5, "width"),
        (1.0, f64::NAN, "tip_offset"),
        (1.0, -0.5, "tip_offset"),
        (1.0, f64::INFINITY, "tip_offset"),
    ] {
        let e = plan(&kind(chamfer(width, under)), &c).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{width} {under}");
        assert_eq!(
            e.pointer,
            format!("{op}/kind/chamfer/{field}"),
            "{width} {under}"
        );
    }
    for (heights, field, want) in [
        (
            Heights {
                step_down: Some(1e-9),
                ..Heights::default()
            },
            "step_down",
            code::TOO_LARGE,
        ),
        (
            Heights {
                step_down: Some(f64::NAN),
                ..Heights::default()
            },
            "step_down",
            code::INVALID_VALUE,
        ),
        (
            Heights {
                step_down: Some(0.0),
                ..Heights::default()
            },
            "step_down",
            code::INVALID_VALUE,
        ),
        (
            Heights {
                top: Some(f64::NAN),
                ..Heights::default()
            },
            "top",
            code::INVALID_VALUE,
        ),
        (
            Heights {
                allowance_xy: Some(-1.0),
                ..Heights::default()
            },
            "allowance_xy",
            code::INVALID_VALUE,
        ),
        (
            Heights {
                allowance_z: Some(f64::NAN),
                ..Heights::default()
            },
            "allowance_z",
            code::INVALID_VALUE,
        ),
    ] {
        let mut c = c.clone();
        c.heights = heights;
        let e = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap_err();
        assert_eq!(e.code, want, "{field}: {e}");
        assert_eq!(e.pointer, format!("{op}/heights/{field}"));
    }
}

#[test]
fn only_a_chamfer_mill_or_a_v_bit_bevels() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let k = kind(chamfer(1.0, 0.5));
    for cutter in [
        mill(),
        Cutter::Vbit {
            d: 6.0,
            angle: 90.0,
            tip_d: 0.0,
        },
    ] {
        let mut c = c.clone();
        c.tool = tool(cutter);
        assert!(plan(&k, &c).is_ok(), "{cutter:?}");
    }
    for cutter in [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
        Cutter::Engraver {
            d: 3.0,
            angle: 30.0,
            tip_flat: 0.2,
        },
    ] {
        let mut c = c.clone();
        c.tool = tool(cutter);
        let e = plan(&k, &c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{cutter:?}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool");
        assert_eq!(
            e.message,
            format!(
                "chamfer does not cut with {}s, and tool T3 (bevel) is one (cutter kind `{}`); \
                 chamfer cuts with chamfer mills and V-bits",
                cutter.kind_name(),
                cutter.kind()
            )
        );
        // The strategy itself refuses it too.
        let e = chamfer(1.0, 0.5).plan(&c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{cutter:?}");
        assert_eq!(e.pointer, "/setups/0/operations/0/tool");
        assert!(
            e.message
                .starts_with("chamfer cuts with the flank of a chamfer mill or V-bit"),
            "{}",
            e.message
        );
    }
    // A cone that is none (a job that did not pass validation) is an error, never a path.
    let mut none = c.clone();
    none.tool = tool(Cutter::Vbit {
        d: 6.0,
        angle: 180.0,
        tip_d: 0.0,
    });
    let e = plan(&k, &none).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
}

/// Rule 7: every tool-axis policy is matched; only fixed +Z is machined.
#[test]
fn other_tool_axes_are_unsupported_axis_modes() {
    let c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    // An indexed context is in its operation frame (M6.11): planned as +Z.
    let mut indexed = c.clone();
    indexed.tool_axis = ToolAxis::Indexed {
        joints: [("A".to_owned(), 90.0)].into(),
    };
    assert_eq!(
        plan(&kind(chamfer(1.0, 0.5)), &indexed).unwrap().toolpath,
        plan(&kind(chamfer(1.0, 0.5)), &c).unwrap().toolpath
    );
    for (axis, field) in [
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
        let mut c = c.clone();
        c.tool_axis = axis;
        let e = plan(&kind(chamfer(1.0, 0.5)), &c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE);
        assert_eq!(
            e.pointer,
            format!("/setups/0/operations/0/tool_axis/{field}")
        );
    }
}

#[test]
fn the_selection_is_regions_of_closed_curves() {
    let open = Polyline::new(
        vec![Vertex::line(v(0.0, 25.0)), Vertex::line(v(40.0, 25.0))],
        false,
    )
    .unwrap();
    let curves = vec![
        rect(0.0, 0.0, 40.0, 20.0),
        open,
        rect(45.0, 0.0, 49.0, 20.0),
    ];
    // An open curve picked by index has no inside to bevel around.
    let mut c = ctx(curves.clone());
    c.select = Selection::Curves(vec![1]);
    let e = plan(&kind(chamfer(1.0, 0.5)), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/curves/0");
    // One region picked: one loop.
    c.select = Selection::Regions(vec![1]);
    let p = plan(&kind(chamfer(1.0, 0.5)), &c).unwrap();
    assert_eq!(p.toolpath.chains.len(), 1);
    assert!(p.toolpath.chains[0].points.iter().all(|q| q.x > 40.0));
    // Faces and edges select 3D parts; no drawing is an error at the part.
    c.select = Selection::Edges(vec![0]);
    let e = plan(&kind(chamfer(1.0, 0.5)), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select");
    let mut none = ctx(curves);
    none.planar = None;
    let e = plan(&kind(chamfer(1.0, 0.5)), &none).unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/part");
    // Every loop of the selection: two parts 5 mm apart, both bevelled, each its own group.
    let both = ctx(vec![
        rect(0.0, 0.0, 40.0, 20.0),
        rect(45.0, 0.0, 49.0, 20.0),
    ]);
    let p = plan(&kind(chamfer(1.0, 0.5)), &both).unwrap();
    let groups: Vec<usize> = p.toolpath.chains.iter().map(|c| c.group).collect();
    assert_eq!(groups, [0, 1]);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
}

#[test]
fn the_entry_is_into_material_only_where_the_cone_meets_the_stock() {
    // The part fills its stock: the tool comes down beside the stock, the cone clear of it at
    // the stock's top only when it is narrower there than it stands off.
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.stock = Aabb3 {
        min: Vec3::new(0.0, 0.0, -12.0),
        max: Vec3::new(40.0, 20.0, 0.0),
    };
    // The flank that cuts the bevel reaches over the edge: it meets the stock.
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    assert!(p.toolpath.chains[0].enters_material);
    // An edge 4 mm below the stock top of a part 5 mm inside a stock that is ... still met.
    // A stock the part stands clear of: an edge far outside the stock box is entered in air.
    c.stock = Aabb3 {
        min: Vec3::new(100.0, 100.0, -12.0),
        max: Vec3::new(140.0, 120.0, 0.0),
    };
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    assert!(!p.toolpath.chains[0].enters_material);
}

#[test]
fn edges_below_or_above_the_stock_top_are_unsupported() {
    // Above a lower edge the cone widens into whatever stands higher beside it (a
    // counterbore's wall around a hole at its floor): the edges are at the stock top.
    let op = "/setups/0/operations/0";
    for t in [-3.0, 3.0] {
        let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
        c.heights.top = Some(t);
        let e = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap_err();
        assert_eq!(e.code, code::UNSUPPORTED, "{e}");
        assert_eq!(e.pointer, format!("{op}/heights/top"));
        assert!(e.message.contains("stock top (0)"), "{e}");
    }
}

#[test]
fn a_tip_below_the_stock_bottom_is_an_error_at_the_width() {
    // Stock 3 mm thick, a 60° V-bit, a bevel 2 mm wide: 3.46 mm deep and the tip 0.5 below.
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    c.stock.min.z = -3.0;
    c.tool = tool(Cutter::Vbit {
        d: 8.0,
        angle: 60.0,
        tip_d: 0.0,
    });
    let e = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/chamfer/width");
    assert!(e.message.contains("-3.963"), "{e}");
    assert!(e.message.contains("stock's bottom -3"), "{e}");
    // A bevel that keeps the tip in the stock is planned.
    assert!(plan(&kind(chamfer(1.0, 0.5)), &c).is_ok());
}

/// The wall's width and the drop a `bevels_meet` warning names.
fn wall(message: &str) -> (f64, f64) {
    let num = |after: &str| -> f64 {
        let rest = message.split_once(after).unwrap().1;
        rest.split_once(" mm").unwrap().0.parse().unwrap()
    };
    (num("it is "), num("drops by up to "))
}

fn meets(p: &Plan) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| d.code == code::BEVELS_MEET)
        .collect()
}

#[test]
fn bevels_that_meet_across_a_thin_wall_are_warnings_with_the_drop() {
    // A plate with a rib 1 mm wide and 12 mm long, bevelled 2 mm wide with the 90° mill
    // (2 mm deep): the bevels meet over the rib, whose top drops by 2 · (1 − 1 / 4) = 1.5 mm.
    let rib = poly(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 10.0),
        (15.5, 10.0),
        (15.5, 22.0),
        (14.5, 22.0),
        (14.5, 10.0),
        (0.0, 10.0),
    ]);
    let c = ctx(vec![rib]);
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    let met = meets(&p);
    assert_eq!(met.len(), 1, "{:?}", p.diagnostics);
    let d = met[0];
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.pointer, "/setups/0/operations/0/geometry");
    assert_eq!(wall(&d.message), (1.0, 1.5), "{}", d.message);
    let at = place(&d.message);
    assert!(
        (14.0..=16.0).contains(&at.x) && (10.0..=22.0).contains(&at.y),
        "{at:?}"
    );
    // A rib as wide as both bevels keeps its top: no warning, nor on plain corners.
    let wide = poly(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 10.0),
        (17.0, 10.0),
        (17.0, 22.0),
        (13.0, 22.0),
        (13.0, 10.0),
        (0.0, 10.0),
    ]);
    let p = plan(&kind(chamfer(2.0, 0.5)), &ctx(vec![wide])).unwrap();
    assert!(meets(&p).is_empty(), "{:?}", p.diagnostics);
    let p = plan(
        &kind(chamfer(2.0, 0.5)),
        &ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]),
    )
    .unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    // A slot 1 mm wide, too narrow for the tool, ends 1 mm from the outer edge: only the
    // outer edge is bevelled, and its 2 mm bevel takes the wall's top, 2 · (1 − 1 / 2) = 1 mm
    // down. 2 mm from the edge the one bevel just reaches the slot: no warning.
    for (gap, want) in [(1.0, Some((1.0, 1.0))), (2.0, None)] {
        let slotted = poly(&[
            (0.0, 0.0),
            (30.0, 0.0),
            (30.0, 20.0),
            (15.5, 20.0),
            (15.5, gap),
            (14.5, gap),
            (14.5, 20.0),
            (0.0, 20.0),
        ]);
        let p = plan(&kind(chamfer(2.0, 0.5)), &ctx(vec![slotted])).unwrap();
        let met = meets(&p);
        match want {
            Some(w) => {
                assert_eq!(met.len(), 1, "{:?}", p.diagnostics);
                assert_eq!(wall(&met[0].message), w, "{}", met[0].message);
            }
            None => assert!(met.is_empty(), "{:?}", p.diagnostics),
        }
    }
    // A thin ring (a tube's wall 1.5 mm thick) meets all around.
    let c = ctx(vec![circle(20.0, 10.0, 8.0), circle(20.0, 10.0, 6.5)]);
    let p = plan(&kind(chamfer(1.0, 0.5)), &c).unwrap();
    let met = meets(&p);
    assert_eq!(met.len(), 1, "{:?}", p.diagnostics);
    // Measured on the circles' linearisation.
    let (w, drop) = wall(&met[0].message);
    assert!(
        (w - 1.5).abs() < 0.01 && (drop - 0.25).abs() < 0.01,
        "{}",
        met[0].message
    );
}

#[test]
fn inside_bevels_meet_on_a_thin_wall_between_two_pockets() {
    // Two pockets 1.2 mm apart, bevelled 1 mm wide from inside: the wall between them loses
    // its top by 1 · (1 − 1.2 / 2) = 0.4 mm; their other edges stand in open material.
    let mut c = ctx(vec![
        rect(0.0, 0.0, 14.4, 20.0),
        rect(15.6, 0.0, 30.0, 20.0),
    ]);
    c.tool = tool(mill());
    let mut ch = chamfer(1.0, 0.5);
    ch.side = ChamferSide::Inside;
    let p = plan(&kind(ch.clone()), &c).unwrap();
    let met = meets(&p);
    assert_eq!(met.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(wall(&met[0].message), (1.2, 0.4), "{}", met[0].message);
    let at = place(&met[0].message);
    assert!((14.0..=16.0).contains(&at.x), "{at:?}");
    // 3 mm apart: the wall keeps its top.
    let c = ctx(vec![
        rect(0.0, 0.0, 13.5, 20.0),
        rect(16.5, 0.0, 30.0, 20.0),
    ]);
    let p = plan(&kind(ch), &c).unwrap();
    assert!(meets(&p).is_empty(), "{:?}", p.diagnostics);
}

#[test]
fn rooms_for_leads_are_measured_when_the_operation_asks_for_them() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].lead_room, [0.0, 0.0]);
    assert_eq!(p.toolpath.chains[0].line_room, [0.0, 0.0]);
    c.wants_leads = true;
    let p = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap();
    let chain = &p.toolpath.chains[0];
    // Outside a lone part there is room all around.
    assert!(
        chain.lead_room.iter().all(|&r| r >= 10.0),
        "{:?}",
        chain.lead_room
    );
    assert!(
        chain.line_room.iter().all(|&r| r > 0.0),
        "{:?}",
        chain.line_room
    );
    // Inside a pocket the lead must stay in the tool-centre area.
    let p = plan(
        &kind(Chamfer {
            side: ChamferSide::Inside,
            ..chamfer(2.0, 0.5)
        }),
        &c,
    )
    .unwrap();
    let chain = &p.toolpath.chains[0];
    assert!(
        chain.lead_room.iter().all(|&r| r > 1.0 && r < 8.6),
        "{:?}",
        chain.lead_room
    );
}

#[test]
fn a_cancelled_plan_stops() {
    let mut c = ctx(vec![rect(0.0, 0.0, 40.0, 20.0)]);
    let cancel = pathcraft_geom::Cancel::new();
    cancel.set();
    c.cancel = cancel;
    let e = plan(&kind(chamfer(2.0, 0.5)), &c).unwrap_err();
    assert_eq!(e.code, code::CANCELLED);
}
