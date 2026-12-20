//! Chamfers on picked slopes (M2j.6) of synthetic solids: rectangles stacked along +Z, each
//! segment between two of them four planar faces, as a STEP part's.

use super::faces::WIDTH_TOL;
use super::*;
use crate::dense;
use crate::plan;
use pathcraft_geom::Aabb3;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_job::Heights;
use pathcraft_job::OpKind;
use pathcraft_job::ToolAxis;
use pathcraft_mesh::Mesh;
use pathcraft_tool::Tool;
use std::sync::Arc;

/// A rectangle `[x0, y0, x1, y1]` at height `z`; one of no size is a point (a cap).
type Ring = ([f64; 4], f64);

/// A closed solid with each triangle's face.
struct Solid {
    mesh: Mesh,
    face_of: Vec<u32>,
}

/// A closed solid through the rectangles in order: the four sides of segment `s` (between rings
/// `s` and `s + 1`) are faces `4s .. 4s + 3` (low y, high x, high y, low x), a segment to a
/// point one face `4s`.
fn solid(rings: &[Ring]) -> Solid {
    let loops: Vec<Vec<Vec3>> = rings
        .iter()
        .map(|&([x0, y0, x1, y1], z)| {
            if x0 == x1 && y0 == y1 {
                vec![Vec3::new(x0, y0, z)]
            } else {
                vec![
                    Vec3::new(x0, y0, z),
                    Vec3::new(x1, y0, z),
                    Vec3::new(x1, y1, z),
                    Vec3::new(x0, y1, z),
                ]
            }
        })
        .collect();
    stack(&loops, false, |k| k, 4)
}

/// A closed solid through the loops in order (and from the last back to the first when
/// `closed`), each loop of one point (a cap's centre) or of the same count of points: edge `k`
/// of segment `s` (from point `k` to `k + 1`) belongs to face `groups · s + group(k)`, a
/// segment to a point to face `groups · s`.
fn stack(
    loops: &[Vec<Vec3>],
    closed: bool,
    group: impl Fn(usize) -> usize,
    groups: usize,
) -> Solid {
    let n = loops.iter().map(Vec::len).max().unwrap();
    let mut pairs: Vec<(&Vec<Vec3>, &Vec<Vec3>)> =
        loops.windows(2).map(|w| (&w[0], &w[1])).collect();
    if closed {
        pairs.push((loops.last().unwrap(), &loops[0]));
    }
    let mut tris: Vec<[Vec3; 3]> = Vec::new();
    let mut face_of = Vec::new();
    for (s, (a, b)) in pairs.into_iter().enumerate() {
        for k in 0..n {
            let id = if a.len() == 1 || b.len() == 1 {
                groups * s
            } else {
                groups * s + group(k)
            } as u32;
            let at = |l: &Vec<Vec3>, i: usize| l[i % n % l.len()];
            let (a0, a1, b0, b1) = (at(a, k), at(a, k + 1), at(b, k), at(b, k + 1));
            if a0 != a1 {
                tris.push([a0, a1, b1]);
                face_of.push(id);
            }
            if b0 != b1 {
                tris.push([a0, b1, b0]);
                face_of.push(id);
            }
        }
    }
    let volume: f64 = tris.iter().map(|[a, b, c]| a.dot(b.cross(*c))).sum();
    if volume < 0.0 {
        for t in &mut tris {
            t.swap(1, 2);
        }
    }
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut triangles = Vec::new();
    for t in &tris {
        let mut idx = [0u32; 3];
        for (j, v) in t.iter().enumerate() {
            idx[j] = match vertices.iter().position(|w| w == v) {
                Some(i) => i as u32,
                None => {
                    vertices.push(*v);
                    (vertices.len() - 1) as u32
                }
            };
        }
        triangles.push(idx);
    }
    Solid {
        mesh: Mesh::new(vertices, triangles).unwrap(),
        face_of,
    }
}

/// Points of the circle of radius `r` round the axis at height `z`, `n` of them.
fn circle(r: f64, z: f64, n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|k| {
            let t = 2.0 * m::PI * k as f64 / n as f64;
            Vec3::new(r * m::cos(t), r * m::sin(t), z)
        })
        .collect()
}

/// How many edges the fillet of an L plate's loop has.
const L_ARC: usize = 12;

fn l_loop(r: f64, d: f64, z: f64) -> Vec<Vec3> {
    let mut pts = vec![
        Vec3::new(d, d, z),
        Vec3::new(40.0 - d, d, z),
        Vec3::new(40.0 - d, 20.0 - d, z),
    ];
    let (c, rr) = (20.0 + r, r + d);
    for k in 0..=L_ARC {
        let t = -0.5 * m::PI - 0.5 * m::PI * k as f64 / L_ARC as f64;
        pts.push(Vec3::new(c + rr * m::cos(t), c + rr * m::sin(t), z));
    }
    pts.push(Vec3::new(20.0 - d, 40.0 - d, z));
    pts.push(Vec3::new(d, 40.0 - d, z));
    pts
}

/// The face group of edge `k` of an L loop: each straight side its own (0–2, 4–6), the
/// fillet's edges one (3: a cylinder, a cone).
fn l_group(k: usize) -> usize {
    if k < 3 {
        k
    } else if k < 3 + L_ARC {
        3
    } else {
        k - L_ARC + 1
    }
}

/// An L plate 10 high with a 2 mm × 45° chamfer round its top, its inside corner filleted R5: the
/// chamfer's faces are 14–20, six planar strips and the cone round the fillet (17).
fn l_plate() -> Solid {
    let centre = |z: f64| vec![Vec3::new(10.0, 10.0, z)];
    stack(
        &[
            centre(0.0),
            l_loop(5.0, 0.0, 0.0),
            l_loop(5.0, 0.0, 8.0),
            l_loop(5.0, 2.0, 10.0),
            centre(10.0),
        ],
        false,
        l_group,
        7,
    )
}

/// A round plate R20 × 10 with a hole R5 through it, countersunk 1 mm × 45° at the top: faces 0
/// the bottom, 1 the outside, 2 the top, 3 the countersink (a cone), 4 the hole's wall.
fn countersunk() -> Solid {
    let n = 48;
    stack(
        &[
            circle(5.0, 0.0, n),
            circle(20.0, 0.0, n),
            circle(20.0, 10.0, n),
            circle(6.0, 10.0, n),
            circle(5.0, 9.0, n),
        ],
        true,
        |_| 0,
        1,
    )
}

fn square(a: f64, z: f64) -> Ring {
    ([-a, -a, a, a], z)
}

/// A plate 40 x 40 x 10 with a 2 mm x 45° chamfer round its top: segments 0 bottom, 1 walls,
/// 2 the chamfer (faces 8–11), 3 top.
fn plate() -> Solid {
    solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 8.0),
        square(18.0, 10.0),
        square(0.0, 10.0),
    ])
}

/// A plate 40 x 40 x 10 with a pocket 16 x 16, 6 deep, whose rim has a 1 mm x 45° chamfer
/// (faces 12–15).
fn rim() -> Solid {
    solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 10.0),
        square(9.0, 10.0),
        square(8.0, 9.0),
        square(8.0, 4.0),
        square(0.0, 4.0),
    ])
}

/// A 90° chamfer mill of 12 mm with a 2 mm tip flat: a = 1, tan θ = 1, flank 5 mm high.
fn mill() -> Cutter {
    Cutter::Chamfer {
        d: 12.0,
        angle: 90.0,
        tip_d: 2.0,
    }
}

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

/// The faces `entries` of `s` picked, on a stock as large as the plate, the 90° chamfer mill.
fn ctx(s: &Solid, entries: &[u32]) -> Context {
    let of: Vec<Option<u32>> = s
        .face_of
        .iter()
        .map(|f| entries.contains(f).then_some(*f))
        .collect();
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(mill()),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(-20.0, -20.0, 0.0),
            max: Vec3::new(20.0, 20.0, 10.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(10.0),
        heights: Heights::default(),
        safe_z: 15.0,
        planar: None,
        solid: Some(Arc::new(s.mesh.clone())),
        select: Selection::Faces(entries.to_vec()),
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: Some(Arc::from(of)),
    }
}

fn chamfer(width: f64, side: ChamferSide) -> OpKind {
    OpKind::Chamfer(Chamfer {
        width,
        tip_offset: 0.5,
        side,
        direction: CutDirection::Climb,
    })
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The distance across the axis from `(x, y)` to the square of half side `a` (0 inside).
fn off_square(a: f64, x: f64, y: f64) -> f64 {
    let dx = (x.abs() - a).max(0.0);
    let dy = (y.abs() - a).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// The band's lower loop is the edge: the tip runs 0.5 mm below the bevel's lower end at 8, the
/// centre the cone's 1.5 mm off the walls, and the faces' values agree with the operation's.
#[test]
fn the_band_gives_the_edge_and_its_height() {
    let s = plate();
    let p = plan(
        &chamfer(2.0, ChamferSide::Outside),
        &ctx(&s, &[8, 9, 10, 11]),
    )
    .unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.toolpath.chains.len(), 1);
    let chain = &p.toolpath.chains[0];
    let (exit, cut) = chain.points.split_last().unwrap();
    assert!(cut.iter().all(|q| near(q.z, 7.5 + WALL_MARGIN)), "{cut:?}");
    // The way out: up to the stock's top, which is the bevel's.
    assert_eq!(exit.z, 10.0);
    assert_eq!(chain.material_top, 10.0);
    for q in dense(chain) {
        let d = off_square(20.0, q.x, q.y);
        assert!((d - (1.5 + WALL_MARGIN)).abs() < 1e-5, "{q:?}: {d}");
    }
    // The flank then passes the band's upper loop: 2 mm further out, 2 mm higher.
}

/// In passes: each pass one step deeper on the same path.
#[test]
fn passes_step_down_to_the_band() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.heights.step_down = Some(1.0);
    let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
    let z: Vec<f64> = p.toolpath.chains.iter().map(|c| c.points[0].z).collect();
    assert_eq!(z.len(), 2);
    assert!(
        near(z[0], 8.5 + WALL_MARGIN) && near(z[1], 7.5 + WALL_MARGIN),
        "{z:?}"
    );
}

/// A chamfer at a pocket's rim lies inside its edge; the tool runs inside the cavity.
#[test]
fn a_rim_band_is_bevelled_from_inside() {
    let s = rim();
    let p = plan(
        &chamfer(1.0, ChamferSide::Inside),
        &ctx(&s, &[12, 13, 14, 15]),
    )
    .unwrap();
    // The cone, 3 mm wide at its tip offset, rounds the pocket's four corners.
    assert_eq!(p.diagnostics.len(), 4, "{:?}", p.diagnostics);
    assert!(
        p.diagnostics.iter().all(|d| d.code == code::UNREACHABLE),
        "{:?}",
        p.diagnostics
    );
    assert_eq!(p.toolpath.chains.len(), 1);
    let chain = &p.toolpath.chains[0];
    let (_, cut) = chain.points.split_last().unwrap();
    assert!(cut.iter().all(|q| near(q.z, 8.5 + WALL_MARGIN)), "{cut:?}");
    for q in dense(chain) {
        // 1.5 mm inside the 16 x 16 edge.
        let d = 8.0 - q.x.abs().max(q.y.abs());
        assert!(d >= 1.5 + WALL_MARGIN - 1e-5, "{q:?}: {d}");
    }
}

/// D132: each value the faces contradict is a warning naming the faces' value, and the
/// operation runs with its own.
#[test]
fn values_the_faces_contradict_are_warnings() {
    let s = plate();
    let faces = [8, 9, 10, 11];
    // The width.
    let p = plan(&chamfer(3.0, ChamferSide::Outside), &ctx(&s, &faces)).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!(d.code, code::FACES_DIFFER);
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.pointer, "/setups/0/operations/0/kind/chamfer/width");
    assert!(d.message.contains("2.000 mm wide"), "{}", d.message);
    assert!(d.message.contains("the width is 3 mm"), "{}", d.message);
    // It cuts 3 mm deep from the band's lower end.
    let z = p.toolpath.chains[0].points[0].z;
    assert!(near(z, 7.5 + WALL_MARGIN), "{z}");
    assert_eq!(p.toolpath.chains[0].material_top, 11.0);
    // Within the tolerance it agrees.
    let p = plan(
        &chamfer(2.0 + 0.5 * WIDTH_TOL, ChamferSide::Outside),
        &ctx(&s, &faces),
    )
    .unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    // The side.
    let p = plan(&chamfer(2.0, ChamferSide::Inside), &ctx(&s, &faces)).unwrap();
    let d = &p.diagnostics[0];
    assert_eq!(d.code, code::FACES_DIFFER);
    assert_eq!(d.pointer, "/setups/0/operations/0/kind/chamfer/side");
    assert!(d.message.contains("lies outside"), "{}", d.message);
    assert!(d.message.contains("`inside`"), "{}", d.message);
    // The tool's angle: a 60° V-bit's half angle is 30°, the faces' 45°.
    let mut c = ctx(&s, &faces);
    c.tool = tool(Cutter::Vbit {
        d: 12.0,
        angle: 60.0,
        tip_d: 0.0,
    });
    let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!(d.code, code::FACES_DIFFER);
    assert_eq!(d.pointer, "/setups/0/operations/0/tool");
    assert!(d.message.contains("30.0°"), "{}", d.message);
    assert!(d.message.contains("45.0°"), "{}", d.message);
}

/// A band whose faces are of two widths is an error at the wider face, naming both.
#[test]
fn a_band_of_varying_width_is_an_error_at_its_place() {
    // The sides facing ±x bevelled 2 mm, those facing ±y 1 mm, both 2 mm high.
    let s = solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 8.0),
        ([-18.0, -19.0, 18.0, 19.0], 10.0),
        square(0.0, 10.0),
    ]);
    let e = plan(
        &chamfer(2.0, ChamferSide::Outside),
        &ctx(&s, &[8, 9, 10, 11]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(
        e.pointer
            .starts_with("/setups/0/operations/0/geometry/select/faces/"),
        "{e}"
    );
    assert!(e.message.contains("not one width"), "{e}");
    assert!(
        e.message.contains("2.000 mm") && e.message.contains("1.000 mm"),
        "{e}"
    );
}

/// A chamfer takes slopes only; a face turned away needs another tool axis.
#[test]
fn faces_other_than_slopes_are_refused() {
    let s = plate();
    // A wall among the slopes.
    let e = plan(
        &chamfer(2.0, ChamferSide::Outside),
        &ctx(&s, &[8, 9, 10, 11, 4]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/4");
    assert!(e.message.contains("is a wall"), "{e}");
    // The bottom faces away from the tool.
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &ctx(&s, &[0])).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED_AXIS_MODE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/0");
}

/// A band below the stock top is not bevelled yet (D136, after a facing).
#[test]
fn a_band_below_the_stock_top_is_unsupported() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.stock.max.z = 12.0;
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED, "{e}");
    assert!(e.message.contains("stock top 12"), "{e}");
}

/// The tip's floor and the stock's bottom bound a band's chamfer as a drawing's.
#[test]
fn the_tip_stays_above_the_floor() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.heights.bottom = Some(8.0);
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/bottom");
}

/// Picked faces need the part's mesh; a drawing's chamfer is unchanged without one.
#[test]
fn picked_faces_without_the_mesh_are_an_error() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.faces = None;
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("mesh"), "{e}");
}

/// A cone is a slope of one angle: an outline's band of planar strips and the cone round a
/// filleted inside corner is one edge, bevelled round the fillet at the cone's distance.
#[test]
fn a_band_of_strips_and_a_cone_round_a_fillet_is_one_edge() {
    let s = l_plate();
    let mut c = ctx(&s, &[14, 15, 16, 17, 18, 19, 20]);
    c.stock.min = Vec3::new(0.0, 0.0, 0.0);
    c.stock.max = Vec3::new(40.0, 40.0, 10.0);
    let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.toolpath.chains.len(), 1);
    let chain = &p.toolpath.chains[0];
    let (_, cut) = chain.points.split_last().unwrap();
    assert!(cut.iter().all(|q| near(q.z, 7.5 + WALL_MARGIN)), "{cut:?}");
    // Round the fillet the centre runs 1.5 mm off it, on the radius 5 − 1.5 (within the
    // facets' chord).
    let fillet = Vec2::new(25.0, 25.0);
    let round: Vec<f64> = dense(chain)
        .iter()
        .map(|q| (q.xy() - fillet).length())
        .filter(|&d| d < 4.0)
        .collect();
    assert!(!round.is_empty());
    for d in round {
        assert!((d - (3.5 - WALL_MARGIN)).abs() < 0.05, "{d}");
    }
}

/// A hole's countersink is a cone: an inside band, bevelled from inside the hole.
#[test]
fn a_countersink_cone_is_bevelled_inside_its_hole() {
    let s = countersunk();
    let p = plan(&chamfer(1.0, ChamferSide::Inside), &ctx(&s, &[3])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.toolpath.chains.len(), 1);
    let chain = &p.toolpath.chains[0];
    let (_, cut) = chain.points.split_last().unwrap();
    assert!(cut.iter().all(|q| near(q.z, 8.5 + WALL_MARGIN)), "{cut:?}");
    for q in dense(chain) {
        // 1.5 mm inside the hole's R5 edge (its facets lie within 0.06 mm inside the circle).
        let r = q.xy().length();
        assert!(r < 3.5 && r > 3.4, "{q:?}: {r}");
    }
}

/// A face whose angle to the axis varies is curved, not a chamfer's: refused, naming it.
#[test]
fn a_face_of_varying_angle_is_refused_naming_it() {
    // The fillet's top edge pushed out by a seventh: the cone is steeper there, and the strips
    // beside it, warped to meet it, turn from one angle to another along them.
    let centre = |z: f64| vec![Vec3::new(10.0, 10.0, z)];
    let mut top = l_loop(5.0, 2.0, 10.0);
    for q in &mut top[3..4 + L_ARC] {
        let (dx, dy) = (q.x - 25.0, q.y - 25.0);
        *q = Vec3::new(25.0 + dx * 8.0 / 7.0, 25.0 + dy * 8.0 / 7.0, q.z);
    }
    let s = stack(
        &[
            centre(0.0),
            l_loop(5.0, 0.0, 0.0),
            l_loop(5.0, 0.0, 8.0),
            top,
            centre(10.0),
        ],
        false,
        l_group,
        7,
    );
    let mut c = ctx(&s, &[14, 15, 16, 17, 18, 19, 20]);
    c.stock.min = Vec3::new(0.0, 0.0, 0.0);
    c.stock.max = Vec3::new(40.0, 40.0, 10.0);
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/geometry/select/faces/2");
    assert!(e.message.contains("face 16 is curved"), "{e}");
    assert!(e.message.contains("one angle"), "{e}");
}
