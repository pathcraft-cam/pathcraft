//! The start depth (M5.38): the walls meet the outline `start_depth` below the stock top and
//! go on at the bit's angle above it. Proved, as the carving from the top is, against the
//! distance to the outline: on a plug (D79), the background of a mirrored design whose shapes
//! are islands of the region, and against the pocket of the same design.

use super::*;
use std::sync::Arc;

/// The design (pocket side): a triangle with an acute point and an L with a concave corner.
fn design() -> Vec<Polyline> {
    vec![
        poly(&[(2.0, 2.0), (14.0, 4.0), (4.0, 9.0)]),
        poly(&[
            (3.0, 12.0),
            (13.0, 12.0),
            (13.0, 15.0),
            (7.0, 15.0),
            (7.0, 20.0),
            (3.0, 20.0),
        ]),
    ]
}

/// The mirror image about the y axis, where the plug carries the design.
fn mirror(p: Vec2) -> Vec2 {
    v(-p.x, p.y)
}

/// The plug's curves: a margin around the mirrored design, whose shapes are its islands.
fn plug_curves() -> Vec<Polyline> {
    let mut out = vec![rect(-17.0, -1.0, 1.0, 23.0)];
    for c in design() {
        let pts: Vec<(f64, f64)> = c.vertices().iter().rev().map(|q| (-q.p.x, q.p.y)).collect();
        out.push(poly(&pts));
    }
    out
}

fn carve_from(c: &Context, start_depth: f64) -> Result<Plan, StrategyError> {
    plan(
        &OpKind::Vcarve(Vcarve {
            start_depth,
            ..Vcarve::default()
        }),
        c,
    )
}

/// Signed distance to the outline: positive inside the regions, negative outside.
fn signed(walls: &[(Vec2, Vec2)], regions: &[Region], q: Vec2) -> f64 {
    let d = clearance(walls, q);
    if regions.iter().any(|r| r.contains(q)) {
        d
    } else {
        -d
    }
}

/// How far a carving falls short of the analytic surface at most (mm of depth): the wall
/// margin and the axis tolerance, and the 0.01 mm between two sampled tool positions.
fn short(t: f64) -> f64 {
    (margin(t) + 2.0 * AXIS_TOL) / t + 0.005
}

const S: f64 = 1.0;

/// The tip: at an axis point of clearance r it runs S + (r − margin − a) / tan θ deep, on every
/// point and along every move, into every corner (no point rises to the stock top).
#[test]
fn the_tip_runs_the_start_depth_deeper_than_from_the_top() {
    for (angle, tip_d) in [(90.0, 0.0), (60.0, 0.0), (60.0, 0.4)] {
        let c = ctx(plug_curves(), vbit(angle, tip_d));
        let p = carve_from(&c, S).unwrap();
        let walls = walls(&c);
        let (t, a) = cone(&c);
        let want = |q: Vec2| S + (clearance(&walls, q) - margin(t) - a) / t;
        let mut corners = 0;
        for ch in &p.toolpath.chains {
            assert_eq!(ch.material_top, 0.0);
            for (k, q) in cut(ch).iter().enumerate() {
                assert!(
                    (-q.z - want(q.xy())).abs() <= 1e-6,
                    "{angle}° tip {tip_d}: point {k} at {q:?} is {} deep, the walls ask for {}",
                    -q.z,
                    want(q.xy())
                );
                assert!(-q.z > 0.0, "{q:?}");
                corners += usize::from(clearance(&walls, q.xy()) < 1e-9);
            }
            for w in cut(ch).windows(2) {
                let mid = (w[0] + w[1]) * 0.5;
                assert!(
                    (-mid.z - want(mid.xy())).abs() <= 2.0 * AXIS_TOL / t,
                    "{angle}°: the move {:?} to {:?}",
                    w[0],
                    w[1]
                );
            }
        }
        // The trails start and end in the region's convex corners (the margin's four and the
        // L's concave corner), S − (margin + a) / tan θ deep there.
        assert_eq!(corners, 5, "{angle}°");
    }
}

/// The surface: at a point at the signed distance d from the outline (d < 0 outside the
/// region, in the islands and around the margin) the carving is S + d / tan θ deep, never
/// deeper, and nothing beyond S · tan θ from the region is cut: every wall point at depth z
/// lies (z − S) · tan θ from the outline, inside it below S and outside it above.
#[test]
fn the_walls_cross_the_outline_at_the_start_depth() {
    for angle in [90.0, 60.0] {
        let c = ctx(plug_curves(), vbit(angle, 0.0));
        let p = carve_from(&c, S).unwrap();
        let walls = walls(&c);
        let regions = regions(&c);
        let (t, a) = cone(&c);
        let tips = positions(&p, 0.01);
        let (mut above, mut below, mut uncut) = (0, 0, 0);
        for (x, y) in scatter(1500) {
            let q = v(-19.0 + 22.0 * x, -3.0 + 28.0 * y);
            let d = signed(&walls, &regions, q);
            let got = carved(&tips, t, a, q);
            let want = (S + d / t).max(0.0);
            assert!(got <= want + 1e-9, "{angle}° at {q} ({d}): {got} > {want}");
            assert!(
                got >= want - short(t),
                "{angle}° at {q} ({d}): {got} of {want}"
            );
            if d < 0.0 && want > 0.0 {
                above += 1;
            } else if d > 0.0 {
                below += 1;
            } else {
                uncut += 1;
                assert_eq!(got, 0.0, "{angle}° at {q}");
            }
        }
        assert!(
            above > 30 && below > 300 && uncut > 100,
            "{above} {below} {uncut}"
        );
    }
}

/// The design's corners, in the plug's frame: each vertex with its interior angle in the
/// design, the unit bisector into the design and the edges' directions from it.
fn design_corners() -> Vec<(Vec2, f64, Vec2, [Vec2; 2])> {
    let mut out = Vec::new();
    for c in design() {
        let pts: Vec<Vec2> = c.vertices().iter().map(|q| mirror(q.p)).collect();
        let n = pts.len();
        // The mirror turns the counter-clockwise design clockwise.
        for i in 0..n {
            let (prev, w, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let unit = |d: Vec2| d * (1.0 / d.length());
            let (e1, e2) = (unit(prev - w), unit(next - w));
            let mut angle = m::atan2(e1.cross(e2), e1.dot(e2));
            if angle < 0.0 {
                angle += 2.0 * m::PI;
            }
            // Clockwise outline: the design lies on the right, from e1 round to e2.
            let interior = angle;
            let mid = m::atan2(e1.y, e1.x) + interior / 2.0;
            out.push((w, interior, v(m::cos(mid), m::sin(mid)), [e1, e2]));
        }
    }
    out
}

/// A sharp convex corner of the design stays sharp on the plug at every depth z above S: the
/// plug's material there is the design shrunk by ρ = (S − z) · tan θ, whose corner lies
/// ρ / sin(α/2) in along the bisector, and the carving at that point and along both shrunk
/// edges right up to it is z deep (the material stands to the corner). A corner rounded with
/// a radius R would be cut R · (1 / sin(α/2) − 1) / tan θ deeper at that point.
#[test]
fn the_plugs_convex_corners_stay_sharp() {
    for angle in [90.0, 60.0] {
        let c = ctx(plug_curves(), vbit(angle, 0.0));
        let p = carve_from(&c, S).unwrap();
        let walls = walls(&c);
        let (t, a) = cone(&c);
        let tips = positions(&p, 0.01);
        let mut checked = 0;
        for (w, alpha, u, edges) in design_corners() {
            if alpha >= m::PI {
                continue;
            }
            let half = m::sin(alpha / 2.0);
            for z in [0.2 * S, 0.5 * S, 0.8 * S] {
                let rho = (S - z) * t;
                let corner = w + u * (rho / half);
                let mut pts = vec![corner];
                for e in edges {
                    for s in [0.05, 0.2, 0.5] {
                        pts.push(corner + e * s);
                    }
                }
                for q in pts {
                    assert!((clearance(&walls, q) - rho).abs() < 1e-9, "{q}");
                    let got = carved(&tips, t, a, q);
                    assert!(
                        got <= z + 1e-9 && got >= z - short(t),
                        "{angle}°: at {q} near the corner {w} ({}°) the carving is {got} deep, \
                         the material stands at {z}",
                        alpha.to_degrees()
                    );
                    checked += 1;
                }
            }
        }
        // The triangle's three corners and the L's five convex ones.
        assert_eq!(checked, 8 * 3 * 7, "{angle}°");
    }
}

/// A concave corner of the design is rounded on the plug with the radius ρ = (S − z) · tan θ
/// about the drawn corner at the depth z: z deep on that arc, and at the point where two
/// shrunk edges would meet in a sharp corner (ρ·√2 from it, the corner being square) the
/// material stands higher, S − ρ·√2 / tan θ.
#[test]
fn the_plugs_concave_corners_are_rounded_about_the_drawn_corner() {
    let corner = mirror(v(7.0, 15.0));
    for angle in [90.0, 60.0] {
        let c = ctx(plug_curves(), vbit(angle, 0.0));
        let p = carve_from(&c, S).unwrap();
        let (t, a) = cone(&c);
        let tips = positions(&p, 0.01);
        for z in [0.2 * S, 0.5 * S, 0.8 * S] {
            let rho = (S - z) * t;
            // The design lies all round the corner but for the quadrant up and to the left (in
            // the plug's frame); the arc spans the opposite quadrant.
            for k in 0..=8 {
                let phi = -m::PI / 2.0 + (m::PI / 2.0) * (k as f64 / 8.0);
                let q = corner + v(m::cos(phi), m::sin(phi)) * rho;
                let got = carved(&tips, t, a, q);
                assert!(
                    got <= z + 1e-9 && got >= z - short(t),
                    "{angle}° z {z}: on the arc at {q} the carving is {got} deep"
                );
            }
            let sharp = corner + v(1.0, -1.0) * rho;
            let got = carved(&tips, t, a, sharp);
            let want = (S - 2f64.sqrt() * rho / t).max(0.0);
            assert!(
                got <= want + 1e-9 && got >= want - short(t),
                "{angle}° z {z}: {got} at the sharp corner's place, {want} wanted"
            );
            assert!(want < z - 0.05);
        }
    }
}

/// The pocket of the design (D79): a flat-bottom carving from the top with its floor `df`
/// deep (nothing cleared the floor yet: only the walls matter here), as tool positions at most
/// 0.01 mm apart.
fn pocket(angle: f64, tip_d: f64, df: f64) -> Vec<Vec3> {
    let mut c = ctx(design(), vbit(angle, tip_d));
    c.heights.bottom = Some(-df);
    c.material = Some(Arc::new(crate::material::InProcess::new(
        OP,
        c.stock,
        vec![],
    )));
    let kind = OpKind::Vcarve(Vcarve {
        flat_bottom: true,
        ..Vcarve::default()
    });
    super::flat::positions_on_arcs(&plan(&kind, &c).unwrap(), 0.01)
}

/// Pocket and plug (D79): the pocket carves the design from the top, its walls down to the
/// floor Df; the plug the background of the mirrored design with S = Df − g. Turned over into
/// the pocket with its face S deep, the plug's material in the column over a point reaches S −
/// G (G its carving's depth at the mirrored point) and the pocket is open down to P: the gap is
/// P + G − S. With a sharp bit it is 0 along every wall and corner within the carvings'
/// tolerances (the walls meet everywhere: no gap and, but for the wall margins that keep each
/// part on its own side of the drawing, no interference); g stays under the plug's face.
#[test]
fn a_plug_and_its_pocket_meet_along_every_wall() {
    const DF: f64 = 1.5;
    const G: f64 = 0.5;
    for angle in [90.0, 60.0] {
        let pc = ctx(design(), vbit(angle, 0.0));
        let plug = carve_from(&ctx(plug_curves(), vbit(angle, 0.0)), DF - G).unwrap();
        let (t, a) = cone(&pc);
        let (pt, gt) = (pocket(angle, 0.0, DF), positions(&plug, 0.01));
        let dwalls = walls(&pc);
        let dregions = regions(&pc);
        let (mut walls_met, mut worst) = (0, 0.0f64);
        for (x, y) in scatter(1500) {
            let q = v(1.0 + 14.0 * x, 1.0 + 20.0 * y);
            let d = signed(&dwalls, &dregions, q);
            // The floor beyond the walls is the clearing pockets' (`flat_bottom`), down to Df.
            let pd = if d / t >= DF {
                DF
            } else {
                carved(&pt, t, a, q)
            };
            let gd = carved(&gt, t, a, mirror(q));
            let gap = pd + gd - (DF - G);
            worst = worst.min(gap);
            // Each carving is at most `short` shallow of its analytic surface.
            assert!(
                gap >= -2.0 * short(t),
                "{angle}° at {q}: interference {gap}"
            );
            // A wall column: the pocket's wall above its floor, the plug's above its face.
            if d > 0.0 && d / t < DF - 0.02 && (DF - G) - d / t > 0.02 {
                walls_met += 1;
                assert!(gap <= 1e-9, "{angle}° at {q}: a gap of {gap} on the wall");
            }
        }
        assert!(walls_met > 100, "{walls_met}");
        assert!(worst < 0.0, "{worst}");
    }
}

/// With a tip flat the pocket's convex corners are rounded with its radius at every depth while
/// the plug's stay sharp: the two meet there before the walls do (the interference exceeds
/// the carvings' tolerances).
#[test]
fn a_tip_flat_makes_pocket_and_plug_meet_at_the_corners_first() {
    const DF: f64 = 1.5;
    let (angle, tip_d) = (60.0, 0.4);
    let pc = ctx(design(), vbit(angle, tip_d));
    let plug = carve_from(&ctx(plug_curves(), vbit(angle, tip_d)), DF - 0.5).unwrap();
    let (t, a) = cone(&pc);
    let (pt, gt) = (pocket(angle, tip_d, DF), positions(&plug, 0.01));
    // Just inside the triangle's acute point.
    let (w, _, u, _) = design_corners()[1];
    let q = mirror(w + u * 0.3);
    let gap = carved(&pt, t, a, q) + carved(&gt, t, a, mirror(q)) - (DF - 0.5);
    assert!(gap < -2.0 * short(t) - 0.05, "{gap}");
}

/// The depth limits count from the stock top: walls that ask for more than the bit cuts are
/// `depth_limited` with the deepest place, and the strips they leave a located warning.
#[test]
fn a_start_depth_past_the_bits_depth_is_depth_limited_with_its_place() {
    let c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    let p = carve_from(&c, 4.0).unwrap();
    assert_eq!(p.diagnostics.len(), 2, "{:#?}", p.diagnostics);
    let (info, warn) = (&p.diagnostics[0], &p.diagnostics[1]);
    assert_eq!(
        (info.severity, info.code),
        (Severity::Info, code::DEPTH_LIMITED)
    );
    // The ridge asks for 4 + 4 − margin; the cone is 6.35 high.
    let want = 4.0 + (4.0 - margin(1.0));
    assert!(
        info.message.starts_with(&format!(
            "region 0: carving to its walls would take the bit {want:.3} mm deep at ("
        )) && info
            .message
            .contains("the depth is limited to 6.350 mm by the cutting depth of tool T3"),
        "{}",
        info.message
    );
    assert_eq!(
        (warn.severity, warn.code),
        (Severity::Warning, code::UNREACHABLE)
    );
    assert!(
        warn.message.contains(&format!(
            "a strip up to {:.3} mm wide is left uncut",
            want - 6.35
        )) && warn.message.contains("the widest at the wall near ("),
        "{}",
        warn.message
    );
    assert!(
        p.toolpath
            .chains
            .iter()
            .flat_map(cut)
            .all(|q| q.z >= -6.35 - 1e-9)
    );
}

/// A tip flat with a start depth still cuts into the corners, above the start depth, and says
/// that its walls do not reach the outline there.
#[test]
fn a_tip_flat_with_a_start_depth_says_where_the_walls_miss_the_outline() {
    let c = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.5));
    let p = carve_from(&c, S).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!((d.severity, d.code), (Severity::Warning, code::UNREACHABLE));
    assert!(
        d.message
            .contains("narrower than the bit's tip flat (0.5 mm)")
            && d.message.contains(
                "the walls do not reach the outline at the start depth there (a tip flat \
                 leaves every sharp corner so)"
            ),
        "{}",
        d.message
    );
    // Into the corner, S − (0.25 + margin) deep.
    let corner = p
        .toolpath
        .chains
        .iter()
        .flat_map(cut)
        .find(|q| q.xy() == v(0.0, 0.0))
        .expect("a point in the corner");
    assert!(
        (-corner.z - (S - 0.25 - margin(1.0))).abs() < 1e-9,
        "{corner:?}"
    );
}

/// Flat-bottom mode with a start depth: the floor stays F below the stock top, the outline
/// passes run a + (F − S) · tan θ (and the margin) inside the outline with the tip on the
/// floor, and the floor left uncut is the region shrunk by (F − S) · tan θ.
#[test]
fn a_flat_floor_stays_put_and_its_walls_move_with_the_start_depth() {
    const F: f64 = 2.5;
    let mut c = ctx(vec![rect(0.0, 0.0, 30.0, 16.0)], vbit(60.0, 0.0));
    c.heights.bottom = Some(-F);
    c.material = Some(Arc::new(crate::material::InProcess::new(
        OP,
        c.stock,
        vec![],
    )));
    let kind = OpKind::Vcarve(Vcarve {
        flat_bottom: true,
        start_depth: S,
        inlay: None,
    });
    let p = plan(&kind, &c).unwrap();
    let (t, _) = cone(&c);
    let walls = walls(&c);
    let inset = (F - S) * t;
    let loops: Vec<&Chain> = p
        .toolpath
        .chains
        .iter()
        .filter(|ch| cut(ch).len() > 2 && cut(ch).first() == cut(ch).last())
        .collect();
    assert_eq!(loops.len(), 1);
    // On the floor, less the corner branches cut from the loop's corners (`flat::splice`):
    // above it, and their ends at most `FIT` further from the walls.
    let fit = super::super::flat::FIT;
    for q in cut(loops[0]) {
        assert!(q.z >= -F - 1e-9, "{q:?}");
        if q.z > -F + 1e-9 {
            continue;
        }
        let r = clearance(&walls, q.xy()) - inset - margin(t);
        assert!((-1e-9..fit + 1e-9).contains(&r), "{q:?}: {r}");
    }
    let area = (30.0 - 2.0 * inset) * (16.0 - 2.0 * inset);
    // In passes half a step apart, the levels above S run outside the outline, as far out as
    // the walls are at their depth: (S − L) · tan θ, less the margin.
    let mut stepped = c.clone();
    stepped.heights.step_down = Some(1.0);
    let sp = plan(&kind, &stepped).unwrap();
    let regions = regions(&c);
    let mut outside = 0;
    for ch in &sp.toolpath.chains {
        let pts = cut(ch);
        assert!(pts.iter().all(|q| q.z >= -F - 1e-9));
        if pts.len() > 2 && pts.first() == pts.last() && pts[0].z == -0.5 {
            for q in pts.iter().filter(|q| q.z == -0.5) {
                assert!(!regions[0].contains(q.xy()), "{q:?}");
                let e = clearance(&walls, q.xy()) - (0.5 * t - margin(t));
                assert!((-1e-9..fit + 1e-9).contains(&e.abs()), "{q:?}: {e}");
                outside += 1;
            }
        }
    }
    assert!(outside >= 4, "{outside}");
    assert_eq!(p.diagnostics.len(), 1, "{:#?}", p.diagnostics);
    assert!(
        p.diagnostics[0]
            .message
            .contains(&format!("about {area:.2} mm²")),
        "{}",
        p.diagnostics[0].message
    );
}

/// The start depth 0 is the carving from the top, and is left out of the saved job.
#[test]
fn a_start_depth_of_zero_is_the_carving_from_the_top() {
    for (name, curves) in shapes() {
        let c = ctx(curves, vbit(60.0, 0.2));
        assert_eq!(carve_from(&c, 0.0), carve(&c), "{name}");
    }
    let kind = OpKind::Vcarve(Vcarve::default());
    assert_eq!(
        serde_json::to_value(&kind).unwrap(),
        serde_json::json!({ "vcarve": {} })
    );
}

/// A start depth that is negative, not finite or at or below the depth limit or the floor
/// leaves nothing to carve: an error at the field.
#[test]
fn a_start_depth_with_nothing_left_to_carve_is_an_error_at_its_field() {
    let at = format!("{OP}/kind/vcarve/start_depth");
    let base = ctx(vec![rect(0.0, 0.0, 20.0, 8.0)], vbit(90.0, 0.0));
    let refused = |c: &Context, kind: Vcarve| {
        let e = plan(&OpKind::Vcarve(kind), c).unwrap_err();
        assert_eq!(
            (e.code, e.pointer.as_str()),
            (code::INVALID_VALUE, at.as_str())
        );
        e.message
    };
    let vc = |start_depth| Vcarve {
        start_depth,
        ..Vcarve::default()
    };
    for s in [-0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let msg = refused(&base, vc(s));
        assert!(msg.starts_with("must not be negative, is "), "{msg}");
    }
    // The cone of the 90° bit is 6.35 high.
    for s in [6.35, 7.0] {
        let msg = refused(&base, vc(s));
        assert!(
            msg.contains("at or below the cutting depth of tool T3 (V, the height of its cone)")
                && msg.contains("nothing is left to carve"),
            "{msg}"
        );
    }
    assert!(carve_from(&base, 6.3).is_ok());
    let mut limited = base.clone();
    limited.heights.bottom = Some(-2.0);
    let msg = refused(&limited, vc(2.0));
    assert!(
        msg.contains("the operation's maximum depth (`heights.bottom`), 2.000 mm below it"),
        "{msg}"
    );
    let mut floor = limited.clone();
    floor.material = Some(Arc::new(crate::material::InProcess::new(
        OP,
        floor.stock,
        vec![],
    )));
    let msg = refused(
        &floor,
        Vcarve {
            flat_bottom: true,
            start_depth: 2.5,
            inlay: None,
        },
    );
    assert!(msg.contains("the flat floor (`heights.bottom`)"), "{msg}");
}

/// An inlay's plug (D79) carves what its link to the pocket resolves to (the engine's work): a
/// plug that reaches the strategy with the link unresolved is refused at the link, never carved
/// from its own unset values (golden rule 2).
#[test]
fn an_unresolved_inlay_link_is_refused_at_the_link() {
    let c = ctx(plug_curves(), vbit(60.0, 0.0));
    let kind = OpKind::Vcarve(Vcarve {
        inlay: Some(pathcraft_job::Inlay {
            of: "pocket".into(),
            glue_gap: 0.5,
            depth: 4.0,
            margin: 5.0,
        }),
        ..Vcarve::default()
    });
    let e = plan(&kind, &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            code::UNSUPPORTED,
            format!("{OP}/kind/vcarve/inlay").as_str()
        )
    );
}
