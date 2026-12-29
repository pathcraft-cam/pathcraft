//! Chamfers on picked slopes (M2j.6) of synthetic solids: rectangles stacked along +Z, each
//! segment between two of them four planar faces, as a STEP part's.

use super::faces::WIDTH_TOL;
use super::*;
use crate::Bend;
use crate::dense;
use crate::material::InProcess;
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
    l_loop_of(r, d, z, L_ARC)
}

/// [`l_loop`] with `arc` edges round the fillet.
fn l_loop_of(r: f64, d: f64, z: f64, arc: usize) -> Vec<Vec3> {
    let mut pts = vec![
        Vec3::new(d, d, z),
        Vec3::new(40.0 - d, d, z),
        Vec3::new(40.0 - d, 20.0 - d, z),
    ];
    let (c, rr) = (20.0 + r, r + d);
    for k in 0..=arc {
        let t = -0.5 * m::PI - 0.5 * m::PI * k as f64 / arc as f64;
        pts.push(Vec3::new(c + rr * m::cos(t), c + rr * m::sin(t), z));
    }
    pts.push(Vec3::new(20.0 - d, 40.0 - d, z));
    pts.push(Vec3::new(d, 40.0 - d, z));
    pts
}

/// The face group of edge `k` of an L loop: each straight side its own (0–2, 4–6), the
/// fillet's edges one (3: a cylinder, a cone).
fn l_group(k: usize) -> usize {
    l_group_of(k, L_ARC)
}

/// [`l_group`] with `arc` edges round the fillet.
fn l_group_of(k: usize, arc: usize) -> usize {
    if k < 3 {
        k
    } else if k < 3 + arc {
        3
    } else {
        k - arc + 1
    }
}

/// An L plate 10 high with a 2 mm × 45° chamfer round its top, its inside corner filleted R5: the
/// chamfer's faces are 14–20, six planar strips and the cone round the fillet (17).
fn l_plate() -> Solid {
    l_plate_of(L_ARC)
}

/// [`l_plate`] with `arc` facets round the fillet.
fn l_plate_of(arc: usize) -> Solid {
    let centre = |z: f64| vec![Vec3::new(10.0, 10.0, z)];
    stack(
        &[
            centre(0.0),
            l_loop_of(5.0, 0.0, 0.0, arc),
            l_loop_of(5.0, 0.0, 8.0, arc),
            l_loop_of(5.0, 2.0, 10.0, arc),
            centre(10.0),
        ],
        false,
        |k| l_group_of(k, arc),
        7,
    )
}

/// A round plate R20 × 10 with a hole R5 through it, countersunk 1 mm × 45° at the top: faces 0
/// the bottom, 1 the outside, 2 the top, 3 the countersink (a cone), 4 the hole's wall.
fn countersunk() -> Solid {
    countersunk_of(48)
}

/// [`countersunk`] with `n` facets round.
fn countersunk_of(n: usize) -> Solid {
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
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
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
        part_edges: None,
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

/// The diagnostics but the small `unreachable` warnings round a band's cone: where its strips
/// meet the cone's facets (the facet next to the junction tilts) and in the shallow valleys
/// between a concave cone's facets, which a round flank cannot fully enter. Each must be below
/// `limit` mm and name its place.
fn beyond_junctions(p: &Plan, limit: f64) -> Vec<&Diagnostic> {
    p.diagnostics
        .iter()
        .filter(|d| {
            let small = d.code == code::UNREACHABLE
                && d.at.is_some()
                && d.message
                    .split("keeps ")
                    .nth(1)
                    .and_then(|r| r.split(' ').next())
                    .and_then(|v| v.parse::<f64>().ok())
                    .is_some_and(|v| v < limit);
            !small
        })
        .collect()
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

/// Two solids side by side as one mesh, the second's faces numbered from 100.
fn merge(a: Solid, b: Solid) -> Solid {
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut triangles = Vec::new();
    for s in [&a, &b] {
        let base = vertices.len() as u32;
        vertices.extend(s.mesh.vertices().iter().copied());
        triangles.extend(s.mesh.triangles().iter().map(|t| t.map(|i| i + base)));
    }
    let mut face_of = a.face_of.clone();
    face_of.extend(b.face_of.iter().map(|f| f + 100));
    Solid {
        mesh: Mesh::new(vertices, triangles).unwrap(),
        face_of,
    }
}

/// How far the tool reaches into the plate's chamfer, faces `low`..`high` high and `width`
/// wide round the square of half side 20, at most (mm; 0 or less: never), from every point of
/// the chains on the straight runs, the cone checked every 0.01 mm of height.
fn into_plate(p: &Plan, c: &Context, low: f64, high: f64, width: f64) -> f64 {
    let cone = cone(c).unwrap();
    let g = width / (high - low);
    let mut worst = f64::NEG_INFINITY;
    for chain in &p.toolpath.chains {
        let (_, cut) = chain.points.split_last().unwrap();
        for q in dense(&Chain {
            points: cut.to_vec(),
            ..chain.clone()
        }) {
            if q.x.abs() > 20.0 && q.y.abs() > 20.0 {
                continue;
            }
            let s = off_square(20.0, q.x, q.y);
            let mut z = q.z;
            while z <= high {
                let flank = (cone.a + (z - q.z) * cone.t).min(cone.big_r) - s;
                let face = if z < low { 0.0 } else { (z - low) * g };
                worst = worst.max(flank - face);
                z += 0.01;
            }
        }
    }
    worst
}

/// The plate with the chamfer of `width` at `half` degrees from the axis (its cone's half
/// angle) round its top at 10: faces 8–11.
fn plate_at(width: f64, half: f64) -> Solid {
    let dz = width / m::tan(half.to_radians());
    solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 10.0 - dz),
        square(20.0 - width, 10.0),
        square(0.0, 10.0),
    ])
}

/// A V-bit of 12 mm of `angle` degrees.
fn vbit(angle: f64) -> Cutter {
    Cutter::Vbit {
        d: 12.0,
        angle,
        tip_d: 0.0,
    }
}

/// D132, the side: one the faces contradict would cut into the part, an error naming both.
#[test]
fn a_side_the_faces_contradict_is_an_error_naming_both() {
    let e = plan(
        &chamfer(2.0, ChamferSide::Inside),
        &ctx(&plate(), &[8, 9, 10, 11]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/chamfer/side");
    assert!(e.message.contains("lies outside"), "{e}");
    assert!(e.message.contains("`inside`"), "{e}");
    // And the other way round.
    let e = plan(
        &chamfer(1.0, ChamferSide::Outside),
        &ctx(&rim(), &[12, 13, 14, 15]),
    )
    .unwrap_err();
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/chamfer/side");
    assert!(e.message.contains("lies inside"), "{e}");
}

/// Bands of both sides in one operation are refused, naming both.
#[test]
fn bands_of_both_sides_are_refused() {
    // The plate with its outline chamfered (faces 8–11) and a pocket whose rim is (16–19).
    let s = solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 8.0),
        square(18.0, 10.0),
        square(9.0, 10.0),
        square(8.0, 9.0),
        square(8.0, 4.0),
        square(0.0, 4.0),
    ]);
    let e = plan(
        &chamfer(2.0, ChamferSide::Outside),
        &ctx(&s, &[8, 9, 10, 11, 16, 17, 18, 19]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/chamfer/side");
    assert!(e.message.contains("faces 8, 9, 10, 11 outside"), "{e}");
    assert!(e.message.contains("faces 16, 17, 18, 19 inside"), "{e}");
}

/// D132, the width, measured down from the band's top: a narrower one cuts that much and
/// leaves the rest (a warning), a wider one would cut the wall (the error), one within the
/// tolerance is the band's.
#[test]
fn a_width_is_measured_down_from_the_bands_top() {
    let s = plate();
    let faces = [8, 9, 10, 11];
    let p = plan(&chamfer(1.0, ChamferSide::Outside), &ctx(&s, &faces)).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    let d = &p.diagnostics[0];
    assert_eq!(d.code, code::FACES_DIFFER);
    assert_eq!(d.severity, Severity::Warning);
    assert_eq!(d.pointer, "/setups/0/operations/0/kind/chamfer/width");
    assert!(d.message.contains("2.000 mm wide"), "{}", d.message);
    assert!(d.message.contains("leaves 1.000 mm"), "{}", d.message);
    // The tip at the cut's lower end, 1 mm below the top, the flank on the face.
    let chain = &p.toolpath.chains[0];
    assert!(
        near(chain.points[0].z, 9.0 + WALL_MARGIN),
        "{:?}",
        chain.points[0]
    );
    assert_eq!(chain.material_top, 10.0);
    let into = into_plate(&p, &ctx(&s, &faces), 8.0, 10.0, 2.0);
    assert!(into <= 1e-9 && into > -0.01, "{into}");
    // Wider: an error naming the band's width.
    let e = plan(&chamfer(3.0, ChamferSide::Outside), &ctx(&s, &faces)).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert_eq!(e.pointer, "/setups/0/operations/0/kind/chamfer/width");
    assert!(e.message.contains("2.000 mm wide"), "{e}");
    assert!(e.message.contains("into the wall"), "{e}");
    // Within the tolerance either way: the whole band, no warning.
    for w in [2.0 + 0.5 * WIDTH_TOL, 2.0 - 0.5 * WIDTH_TOL] {
        let p = plan(&chamfer(w, ChamferSide::Outside), &ctx(&s, &faces)).unwrap();
        assert!(p.diagnostics.is_empty(), "{w}: {:?}", p.diagnostics);
    }
}

/// D132, the tool's angle: a wider tool touches the band's top edge, a narrower one the cut's
/// lower end, so neither flank crosses the face; a difference past the tolerance is a warning
/// naming both angles, and a smaller one moves the tool as well, without a warning.
#[test]
fn a_flank_never_crosses_the_face_whatever_the_tools_angle() {
    let s = plate();
    let faces = [8, 9, 10, 11];
    for (cutter, warns) in [
        // 100°: 50° against the faces' 45°.
        (vbit(100.0), Some(("50.0°", "top edge"))),
        // 60°: 30°.
        (vbit(60.0), Some(("30.0°", "lower end"))),
        // 0.1° wider and narrower than the faces: within the tolerance.
        (
            Cutter::Chamfer {
                d: 12.0,
                angle: 90.2,
                tip_d: 2.0,
            },
            None,
        ),
        (
            Cutter::Chamfer {
                d: 12.0,
                angle: 89.8,
                tip_d: 2.0,
            },
            None,
        ),
        (mill(), None),
    ] {
        let mut c = ctx(&s, &faces);
        c.tool = tool(cutter);
        let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
        match warns {
            Some((angle, touches)) => {
                assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
                let d = &p.diagnostics[0];
                assert_eq!(d.code, code::FACES_DIFFER);
                assert_eq!(d.pointer, "/setups/0/operations/0/tool");
                assert!(d.message.contains(angle), "{}", d.message);
                assert!(d.message.contains("45.0°"), "{}", d.message);
                assert!(d.message.contains(touches), "{}", d.message);
            }
            None => assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics),
        }
        let into = into_plate(&p, &c, 8.0, 10.0, 2.0);
        assert!(into <= 1e-9, "{cutter:?}: {into}");
    }
}

/// A band at another angle than 45°: 1 mm wide at 30° to the axis, √3 high, cut by a 60° V-bit
/// whose flank lies on it, and warned of with the 90° mill.
#[test]
fn a_band_at_thirty_degrees_fits_a_sixty_degree_v_bit() {
    let s = plate_at(1.0, 30.0);
    let faces = [8, 9, 10, 11];
    let dz = 3f64.sqrt();
    let mut c = ctx(&s, &faces);
    c.tool = tool(vbit(60.0));
    let p = plan(&chamfer(1.0, ChamferSide::Outside), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let chain = &p.toolpath.chains[0];
    // The tip 0.5 below the band's lower end, the centre 0.5 · tan 30° off the wall.
    assert!(
        (chain.points[0].z - (10.0 - dz - 0.5 + WALL_MARGIN)).abs() < 1e-9,
        "{:?}",
        chain.points[0]
    );
    let off = 0.5 * m::tan(30f64.to_radians()) + WALL_MARGIN;
    for q in dense(chain) {
        if q.x.abs() <= 20.0 || q.y.abs() <= 20.0 {
            let d = off_square(20.0, q.x, q.y);
            assert!((d - off).abs() < 1e-6, "{q:?}: {d}");
        }
    }
    assert!(into_plate(&p, &c, 10.0 - dz, 10.0, 1.0) <= 1e-9);
    // The 90° mill: 45° against 30°, on the free side.
    let c = ctx(&s, &faces);
    let p = plan(&chamfer(1.0, ChamferSide::Outside), &c).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert!(p.diagnostics[0].message.contains("45.0°"));
    assert!(p.diagnostics[0].message.contains("30.0°"));
    assert!(into_plate(&p, &c, 10.0 - dz, 10.0, 1.0) <= 1e-9);
}

/// Bands at several heights in one operation: each cut at its own, the narrower width cutting
/// the whole of the smaller band and the top of the larger.
#[test]
fn bands_at_several_heights_are_cut_each_at_its_own() {
    // The plate's 2 mm chamfer (faces 8–11) and a block 10 × 10 beside it with a 1 mm one
    // (faces 108–111).
    let block = solid(&[
        ([35.0, 0.0, 35.0, 0.0], 0.0),
        ([30.0, -5.0, 40.0, 5.0], 0.0),
        ([30.0, -5.0, 40.0, 5.0], 9.0),
        ([31.0, -4.0, 39.0, 4.0], 10.0),
        ([35.0, 0.0, 35.0, 0.0], 10.0),
    ]);
    let s = merge(plate(), block);
    let mut c = ctx(&s, &[8, 9, 10, 11, 108, 109, 110, 111]);
    c.stock.max.x = 45.0;
    let p = plan(&chamfer(1.0, ChamferSide::Outside), &c).unwrap();
    // The plate's band is wider than the cut: a warning.
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert!(p.diagnostics[0].message.contains("faces 8, 9, 10, 11"));
    let mut tips: Vec<f64> = p
        .toolpath
        .chains
        .iter()
        .map(|c| c.points[0].z - WALL_MARGIN)
        .collect();
    tips.sort_by(f64::total_cmp);
    assert_eq!(tips.len(), 2, "{tips:?}");
    // The block's whole band (the tip 0.5 below it), the plate's top 1 mm.
    assert!(near(tips[0], 8.5) && near(tips[1], 9.0), "{tips:?}");
}

/// A slope that ends on a floor has no wall below it: the tip would run into the floor.
#[test]
fn a_slope_ending_on_a_floor_is_refused_with_the_place() {
    // A pocket 18 × 18 whose walls are 1 mm × 45° slopes down to its floor at 9 (faces 12–15).
    let s = solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 10.0),
        square(9.0, 10.0),
        square(8.0, 9.0),
        square(0.0, 9.0),
    ]);
    let e = plan(
        &chamfer(1.0, ChamferSide::Inside),
        &ctx(&s, &[12, 13, 14, 15]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.pointer.contains("/geometry/select/faces/"), "{e}");
    assert!(e.message.contains("on a floor or a slope"), "{e}");
    assert!(e.message.contains(" near ("), "{e}");
}

/// A band whose lower loop is not level is refused, naming the corner.
#[test]
fn a_lower_edge_that_is_not_level_is_refused_with_the_place() {
    let lift = |mut l: Vec<Vec3>| {
        l[1].z += 0.005;
        l
    };
    let rect = |a: f64, z: f64| {
        vec![
            Vec3::new(-a, -a, z),
            Vec3::new(a, -a, z),
            Vec3::new(a, a, z),
            Vec3::new(-a, a, z),
        ]
    };
    let s = stack(
        &[
            vec![Vec3::new(0.0, 0.0, 0.0)],
            rect(20.0, 0.0),
            lift(rect(20.0, 8.0)),
            rect(18.0, 10.0),
            vec![Vec3::new(0.0, 0.0, 10.0)],
        ],
        false,
        |k| k,
        4,
    );
    let e = plan(
        &chamfer(2.0, ChamferSide::Outside),
        &ctx(&s, &[8, 9, 10, 11]),
    )
    .unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("not level"), "{e}");
    assert!(e.message.contains("near (20, -20)"), "{e}");
}

/// Coarse cones are measured along their generators: a fillet of 6 facets per quarter plans
/// with only the junctions' small warnings, and countersinks of 12 and 16 facets without one.
#[test]
fn coarse_cones_are_measured_on_their_surface() {
    let s = l_plate_of(6);
    let mut c = ctx(&s, &[14, 15, 16, 17, 18, 19, 20]);
    c.stock.min = Vec3::new(0.0, 0.0, 0.0);
    c.stock.max = Vec3::new(40.0, 40.0, 10.0);
    let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
    assert!(beyond_junctions(&p, 0.04).is_empty(), "{:?}", p.diagnostics);
    for n in [12, 16] {
        let p = plan(
            &chamfer(1.0, ChamferSide::Inside),
            &ctx(&countersunk_of(n), &[3]),
        )
        .unwrap();
        assert!(
            p.diagnostics.iter().all(|d| d.code != code::FACES_DIFFER),
            "{n}: {:?}",
            p.diagnostics
        );
    }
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

/// The in-process material after a 20 mm flat end mill faced the whole of `c`'s stock down to
/// `z` (a raster 10 mm apart, 10 mm beyond the stock on every side).
fn faced(c: &Context, z: f64) -> Arc<InProcess> {
    let (lo, hi) = (c.stock.min, c.stock.max);
    let mut points = Vec::new();
    let mut y = lo.y - 10.0;
    let mut forward = true;
    while y <= hi.y + 10.0 {
        let (x0, x1) = if forward {
            (lo.x - 10.0, hi.x + 10.0)
        } else {
            (hi.x + 10.0, lo.x - 10.0)
        };
        points.push(Vec3::new(x0, y, z));
        points.push(Vec3::new(x1, y, z));
        forward = !forward;
        y += 10.0;
    }
    let chain = Chain {
        bends: vec![Bend::Straight; points.len() - 1],
        points,
        material_top: hi.z,
        enters_material: true,
        dwell: None,
        group: 0,
        entry_room: 0.0,
        waste: None,
        lead_room: [0.0; 2],
        line_room: [0.0; 2],
        feed_scale: Vec::new(),
        power: Vec::new(),
    };
    let mut t = tool(Cutter::Flat { d: 20.0 });
    t.number = 1;
    Arc::new(InProcess::new(
        c.op_pointer.clone(),
        c.stock,
        vec![Arc::new(crate::material::Cut {
            op_pointer: "/setups/0/operations/0".into(),
            tool: t,
            toolpath: Toolpath {
                axis: pathcraft_geom::UnitVec3::Z,
                chains: vec![chain],
                reorder: false,
                links: Vec::new(),
            },
        })],
    ))
}

/// D136: a band below the stock top is cut once the stock above it is gone. The stock left
/// standing within the tool's reach is an error with its place, without the material (the stock
/// whole) or after a facing that stopped above the band's top.
#[test]
fn a_band_below_the_stock_top_needs_the_stock_above_it_gone() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.stock.max.z = 12.0;
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("the stock stands above"), "{e}");
    assert!(e.message.contains(" near ("), "{e}");
    c.material = Some(faced(&c, 11.0));
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert!(e.message.contains("the stock stands above"), "{e}");
    // Faced to the band's top: the chamfer as at the stock top, the way out to the stock top.
    c.material = Some(faced(&c, 10.0));
    let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let chain = &p.toolpath.chains[0];
    assert!(
        near(chain.points[0].z, 7.5 + WALL_MARGIN),
        "{:?}",
        chain.points[0]
    );
    assert_eq!(chain.material_top, 12.0);
    assert!(into_plate(&p, &c, 8.0, 10.0, 2.0) <= 1e-9);
}

/// D136: the part standing above a band within the tool's reach is an error with its place: a
/// hole chamfered at the floor of its counterbore, the counterbore's wall beside it.
#[test]
fn the_part_above_a_band_within_reach_is_an_error() {
    // A plate 40 × 40 × 10, a counterbore 16 × 16 down to 6, a hole 10 × 10 below it with a
    // 1 mm × 45° chamfer (faces 20–23) and its floor at 1.
    let s = solid(&[
        square(0.0, 0.0),
        square(20.0, 0.0),
        square(20.0, 10.0),
        square(8.0, 10.0),
        square(8.0, 6.0),
        square(6.0, 6.0),
        square(5.0, 5.0),
        square(5.0, 1.0),
        square(0.0, 1.0),
    ]);
    let mut c = ctx(&s, &[20, 21, 22, 23]);
    c.material = Some(faced(&c, 10.0));
    let e = plan(&chamfer(1.0, ChamferSide::Inside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("the part stands above"), "{e}");
    assert!(e.message.contains(" near ("), "{e}");
}

/// The shank counts: an unpicked block beside the band that only the tool's shank, wider than
/// its flutes, reaches above the flutes' end is an error with the place.
#[test]
fn a_wall_only_the_shank_reaches_is_an_error() {
    // The plate's chamfer (faces 8–11, its top at 10) and a block 10 × 20 × 20 beside it, 8.5
    // mm beyond the tool's path, which runs 1.5 mm off the plate's walls.
    let block = solid(&[
        ([35.0, 0.0, 35.0, 0.0], 0.0),
        ([30.0, -10.0, 40.0, 10.0], 0.0),
        ([30.0, -10.0, 40.0, 10.0], 20.0),
        ([35.0, 0.0, 35.0, 0.0], 20.0),
    ]);
    let s = merge(plate(), block);
    for (shank, hits) in [(20.0, true), (6.0, false)] {
        let mut c = ctx(&s, &[8, 9, 10, 11]);
        c.stock.max = Vec3::new(45.0, 20.0, 20.0);
        // Flutes 3 mm long: the cone, 4 mm wide at their end, reaches 5.5 mm from the walls;
        // the shank above them its radius.
        c.tool.flute_length = 3.0;
        c.tool.shank_d = shank;
        let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e}");
        // Without the shank's reach, only the stock above the band (no material given).
        assert_eq!(
            e.message.contains("the part stands above"),
            hits,
            "{shank}: {e}"
        );
        if hits {
            assert!(e.message.contains(" near ("), "{e}");
        }
    }
}

/// Just clear: a block beside the band that the shank, its radius just short of the block,
/// does not reach plans once the stock is faced to the band's top; a shank just wider is the
/// part error.
#[test]
fn a_wall_just_beyond_the_reach_is_clear() {
    // As in `a_wall_only_the_shank_reaches_is_an_error`: the block stands 8.5 mm beyond the
    // tool's path.
    let block = solid(&[
        ([35.0, 0.0, 35.0, 0.0], 0.0),
        ([30.0, -10.0, 40.0, 10.0], 0.0),
        ([30.0, -10.0, 40.0, 10.0], 20.0),
        ([35.0, 0.0, 35.0, 0.0], 20.0),
    ]);
    let s = merge(plate(), block);
    for (shank, hits) in [(16.9, false), (17.1, true)] {
        let mut c = ctx(&s, &[8, 9, 10, 11]);
        c.stock.max = Vec3::new(45.0, 20.0, 20.0);
        c.tool.flute_length = 3.0;
        c.tool.shank_d = shank;
        c.material = Some(faced(&c, 10.0));
        let r = plan(&chamfer(2.0, ChamferSide::Outside), &c);
        match (r, hits) {
            (Ok(p), false) => assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics),
            (Err(e), true) => {
                assert!(e.message.contains("the part stands above"), "{shank}: {e}");
                assert!(e.message.contains(" near ("), "{e}");
            }
            (r, _) => panic!("shank {shank}: {:?}", r.map(|p| p.diagnostics)),
        }
    }
}

/// A band whose top lies above the stock top is an error at its faces: the stock does not
/// hold the part there.
#[test]
fn a_band_above_the_stock_top_is_an_error() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.stock.max.z = 9.0;
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("above the stock top 9"), "{e}");
}

/// A facing that stops just above the band's top leaves stock the cone would cut: the stock
/// error, at the height the facing left.
#[test]
fn a_facing_just_above_the_band_is_not_enough() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.stock.max.z = 12.0;
    c.material = Some(faced(&c, 10.01));
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("the stock stands above"), "{e}");
    assert!(e.message.contains(" near ("), "{e}");
}

/// A lead-in on a band below the stock top would sweep the tool outside the strip checked
/// against what stands above it: an error at the field. At the stock top it stays allowed.
#[test]
fn a_lead_in_below_the_stock_top_is_refused_at_its_field() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.stock.max.z = 12.0;
    c.material = Some(faced(&c, 10.0));
    c.wants_leads = true;
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.pointer.ends_with("/linking/lead_in"), "{}", e.pointer);
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.wants_leads = true;
    assert!(plan(&chamfer(2.0, ChamferSide::Outside), &c).is_ok());
}

/// A stickout that ends below the band's top leaves nothing above it to check: an error, not a
/// silent pass.
#[test]
fn a_band_below_the_stock_top_with_no_reach_above_is_an_error() {
    let s = plate();
    let mut c = ctx(&s, &[8, 9, 10, 11]);
    c.stock.max.z = 12.0;
    c.material = Some(faced(&c, 10.0));
    c.tool.stickout = 1.0;
    let e = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap_err();
    assert_eq!(e.code, code::INVALID_VALUE, "{e}");
    assert!(e.message.contains("cannot be checked"), "{e}");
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
    assert!(beyond_junctions(&p, 0.01).is_empty(), "{:?}", p.diagnostics);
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

/// What stands beside the loop within the tool's reach is the part: a short wall over a ledge
/// and the far wall of a groove are errors with the place, not cuts into them.
#[test]
fn the_part_beside_the_loop_within_reach_is_an_error() {
    let c_of = |s: &Solid, faces: &[u32]| {
        let mut c = ctx(s, faces);
        c.stock.min = Vec3::new(-30.0, -30.0, 0.0);
        c.stock.max = Vec3::new(30.0, 30.0, 10.0);
        c
    };
    // A 0.2 mm wall over a ledge at 7.8: the tip at 7.5 runs in the ledge (faces 16–19).
    let ledge = solid(&[
        square(0.0, 0.0),
        square(30.0, 0.0),
        square(30.0, 7.8),
        square(20.0, 7.8),
        square(20.0, 8.0),
        square(18.0, 10.0),
        square(0.0, 10.0),
    ]);
    // A slope rising out of a groove 1 deep whose far wall stands at 21 (faces 16–19).
    let groove = solid(&[
        square(0.0, 0.0),
        square(30.0, 0.0),
        square(30.0, 10.0),
        square(21.0, 10.0),
        square(21.0, 9.0),
        square(20.0, 10.0),
        square(0.0, 10.0),
    ]);
    for (s, width) in [(ledge, 2.0), (groove, 1.0)] {
        let e = plan(
            &chamfer(width, ChamferSide::Outside),
            &c_of(&s, &[16, 17, 18, 19]),
        )
        .unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE, "{e}");
        assert!(e.message.contains("within the tool's reach"), "{e}");
        assert!(e.message.contains(" near ("), "{e}");
    }
}

/// How far the tool reaches into a faceted cone round `centre` at most (mm; 0 or less: never),
/// its facets `n_k` (outward from the centre: the material lies beyond them) at `ap` from the
/// centre at the lower loop's height `low`, moving out `per_z` per unit of height above it;
/// from the chain points `keep` picks, the cone checked every 0.01 mm of height up to `high`.
#[allow(clippy::too_many_arguments)]
fn into_cone(
    p: &Plan,
    c: &Context,
    centre: Vec2,
    normals: &[Vec2],
    ap: f64,
    per_z: f64,
    low: f64,
    high: f64,
    keep: impl Fn(Vec2) -> bool,
) -> f64 {
    let cone = cone(c).unwrap();
    let mut worst = f64::NEG_INFINITY;
    for chain in &p.toolpath.chains {
        let (_, cut) = chain.points.split_last().unwrap();
        for q in dense(&Chain {
            points: cut.to_vec(),
            ..chain.clone()
        }) {
            if !keep(q.xy()) {
                continue;
            }
            let mut z = q.z;
            while z <= high {
                let rho = (cone.a + (z - q.z) * cone.t).min(cone.big_r);
                let at = ap + (z - low).max(0.0) * per_z;
                for n in normals {
                    worst = worst.max(rho - (at - n.dot(q.xy() - centre)));
                }
                z += 0.01;
            }
        }
    }
    worst
}

/// Coarse cones: the tool keeps off their facets, which lie W·cos(δ/2) wide, not off the cone
/// through their corners.
#[test]
fn the_tool_keeps_off_a_coarse_cones_facets() {
    for n in [12usize, 16] {
        let c = ctx(&countersunk_of(n), &[3]);
        let p = plan(&chamfer(1.0, ChamferSide::Inside), &c).unwrap();
        let d = m::PI * 2.0 / n as f64;
        let normals: Vec<Vec2> = (0..n)
            .map(|k| {
                let t = (k as f64 + 0.5) * d;
                Vec2::new(m::cos(t), m::sin(t))
            })
            .collect();
        let half = m::cos(0.5 * d);
        let into = into_cone(
            &p,
            &c,
            Vec2::ZERO,
            &normals,
            5.0 * half,
            half,
            9.0,
            10.0,
            |_| true,
        );
        assert!(into <= 1e-9, "{n}: {into}");
    }
    for arc in [3usize, 6] {
        let s = l_plate_of(arc);
        let mut c = ctx(&s, &[14, 15, 16, 17, 18, 19, 20]);
        c.stock.min = Vec3::new(0.0, 0.0, 0.0);
        c.stock.max = Vec3::new(40.0, 40.0, 10.0);
        let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
        let d = 0.5 * m::PI / arc as f64;
        // The fillet's chords, from (25, 20) round to (20, 25); the air inside them.
        let normals: Vec<Vec2> = (0..arc)
            .map(|k| {
                let t = -0.5 * m::PI - (k as f64 + 0.5) * d;
                Vec2::new(m::cos(t), m::sin(t))
            })
            .collect();
        let half = m::cos(0.5 * d);
        let centre = Vec2::new(25.0, 25.0);
        let quarter = |q: Vec2| q.x < 25.0 && q.y < 25.0 && (q - centre).length() < 5.0;
        let into = into_cone(
            &p,
            &c,
            centre,
            &normals,
            5.0 * half,
            half,
            8.0,
            10.0,
            quarter,
        );
        assert!(into <= 1e-9, "{arc}: {into}");
    }
}

/// Bands of different widths are cut each from its own loop, even at one cut depth.
#[test]
fn bands_of_different_widths_are_cut_each_from_its_own_loop() {
    // The plate's 2 mm chamfer and a block 20 × 20 beside it with a 3 mm one (faces 108–111).
    let block = solid(&[
        ([40.0, 0.0, 40.0, 0.0], 0.0),
        ([30.0, -10.0, 50.0, 10.0], 0.0),
        ([30.0, -10.0, 50.0, 10.0], 7.0),
        ([33.0, -7.0, 47.0, 7.0], 10.0),
        ([40.0, 0.0, 40.0, 0.0], 10.0),
    ]);
    let s = merge(plate(), block);
    let mut c = ctx(&s, &[8, 9, 10, 11, 108, 109, 110, 111]);
    c.stock.max.x = 55.0;
    let p = plan(&chamfer(1.0, ChamferSide::Outside), &c).unwrap();
    // Each band is wider than the cut: a warning each, nothing unreachable.
    assert_eq!(p.diagnostics.len(), 2, "{:?}", p.diagnostics);
    assert!(
        p.diagnostics.iter().all(|d| d.code == code::FACES_DIFFER),
        "{:?}",
        p.diagnostics
    );
    // The block's cut: the top 1 mm of its band, the 90° mill's 1 mm tip flat on it, so the
    // centre runs 1 mm inside its lower loop at x 50.
    let right = p
        .toolpath
        .chains
        .iter()
        .flat_map(|c| c.points.iter())
        .map(|q| q.x)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((right - (49.0 + WALL_MARGIN)).abs() < 1e-6, "{right}");
}

/// A cut narrower than the band runs its centre over the band, inside the lower loop: no
/// false `unreachable`.
#[test]
fn a_narrower_cut_reaches_its_whole_edge() {
    let mut c = ctx(&plate(), &[8, 9, 10, 11]);
    c.tool = tool(vbit(90.0));
    let p = plan(&chamfer(1.0, ChamferSide::Outside), &c).unwrap();
    assert_eq!(p.diagnostics.len(), 1, "{:?}", p.diagnostics);
    assert_eq!(p.diagnostics[0].code, code::FACES_DIFFER);
}

/// The loop of an L plate with a sharp inside corner at (20, 20), moved `d` into the material.
fn sharp_l(d: f64, z: f64) -> Vec<Vec3> {
    [
        (d, d),
        (40.0 - d, d),
        (40.0 - d, 20.0 - d),
        (20.0 - d, 20.0 - d),
        (20.0 - d, 40.0 - d),
        (d, 40.0 - d),
    ]
    .iter()
    .map(|&(x, y)| Vec3::new(x, y, z))
    .collect()
}

/// Round a reflex corner the cone cannot follow the chamfer's crease: a cut narrower than the
/// band, whose centre runs over it, reports the corner as `unreachable` with its place, as the
/// whole band's cut does.
#[test]
fn a_reflex_corner_is_unreachable_whatever_the_width() {
    let centre = |z: f64| vec![Vec3::new(10.0, 10.0, z)];
    // The chamfer's faces: 12–17.
    let s = stack(
        &[
            centre(0.0),
            sharp_l(0.0, 0.0),
            sharp_l(0.0, 8.0),
            sharp_l(2.0, 10.0),
            centre(10.0),
        ],
        false,
        |k| k,
        6,
    );
    let mut c = ctx(&s, &[12, 13, 14, 15, 16, 17]);
    c.stock.min = Vec3::new(0.0, 0.0, 0.0);
    c.stock.max = Vec3::new(40.0, 40.0, 10.0);
    // Reported at the top of the cut, the crease at (18, 18).
    for (width, near_at) in [(1.0, Vec2::new(18.0, 18.0)), (2.0, Vec2::new(18.0, 18.0))] {
        let p = plan(&chamfer(width, ChamferSide::Outside), &c).unwrap();
        let unreached: Vec<&Diagnostic> = p
            .diagnostics
            .iter()
            .filter(|d| d.code == code::UNREACHABLE)
            .collect();
        assert_eq!(unreached.len(), 1, "{width}: {:?}", p.diagnostics);
        let at = unreached[0].message.split_once(" near (").unwrap().1;
        let xy: Vec<f64> = at
            .split_once(')')
            .unwrap()
            .0
            .split(", ")
            .map(|t| t.parse().unwrap())
            .collect();
        let d = (Vec2::new(xy[0], xy[1]) - near_at).length();
        assert!(d < 1.0, "{width}: {:?}", unreached[0].message);
    }
}

/// A band of planar strips and a coarse cone (an L plate filleted with 4 facets, each chord
/// 2·cos 11.25° wide): the strips are cut by their own width, the centre 1.5 mm off their walls
/// as on a plate of strips alone, not by the cone's narrower chords, which would leave a strip
/// of each bevel standing along its lower edge.
#[test]
fn each_stretch_of_a_band_places_the_tool_by_its_own_facets() {
    let s = l_plate_of(4);
    let mut c = ctx(&s, &[14, 15, 16, 17, 18, 19, 20]);
    c.stock.min = Vec3::new(0.0, 0.0, 0.0);
    c.stock.max = Vec3::new(40.0, 40.0, 10.0);
    let p = plan(&chamfer(2.0, ChamferSide::Outside), &c).unwrap();
    let deepest = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points.iter())
        .map(|q| q.z)
        .fold(f64::INFINITY, f64::min);
    // Along the side y = 0, away from its corners.
    let along: Vec<_> = p
        .toolpath
        .chains
        .iter()
        .flat_map(|ch| ch.points.iter())
        .filter(|q| near(q.z, deepest) && q.y < 0.0 && q.x > 5.0 && q.x < 35.0)
        .collect();
    assert!(!along.is_empty());
    for q in along {
        assert!((q.y + 1.5 + WALL_MARGIN).abs() < 1e-6, "{q:?}");
    }
    // The cone's chords keep their own, wider distance: 3.5 less the chord's width.
    let fillet: Vec<Vec3> = l_loop_of(5.0, 0.0, 8.0, 4)[3..=7].to_vec();
    let chord = 2.0 * m::cos(m::PI / 16.0);
    let need = 3.5 - chord + WALL_MARGIN;
    let seg = |p: Vec3, a: Vec3, b: Vec3| {
        let (d, w) = (b - a, p - a);
        let t = ((w.x * d.x + w.y * d.y) / (d.x * d.x + d.y * d.y)).clamp(0.0, 1.0);
        {
            let (ex, ey) = (w.x - t * d.x, w.y - t * d.y);
            (ex * ex + ey * ey).sqrt()
        }
    };
    for ch in &p.toolpath.chains {
        for q in dense(ch).into_iter().filter(|q| near(q.z, deepest)) {
            for w in fillet.windows(2) {
                let d = seg(q, w[0], w[1]);
                assert!(d >= need - 1e-6, "{q:?}: {d} from the chord {w:?}");
            }
        }
    }
}

/// A stretch next to one that needs more room is cut short where the other's capsule reaches
/// past it, and that is a warning with the largest amount and its place: on a 10 × 4 rectangle
/// whose top side needs 3 mm and the others 1 mm, each short side is measured every 0.1 mm, its
/// top corner (shared with the top) against 3 mm. Its worst place is 0.1 mm below that corner,
/// where the path's nearest point is on the top's end disc, the point of it at x = 1 beside the
/// side: √(9 + 0.01 − 0.6·√8/3) − 1 mm too far.
#[test]
fn a_stretch_pushed_out_by_its_neighbour_is_reported_with_the_amount() {
    use super::Stretch;
    let c = ctx(&plate(), &[8]);
    let v = |x: f64, y: f64| pathcraft_geom::Vertex::line(Vec2::new(x, y));
    let region = Region::new(
        Polyline::new(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 4.0), v(0.0, 4.0)],
            true,
        )
        .unwrap(),
        Vec::new(),
    )
    .unwrap();
    let st = |a: (f64, f64), b: (f64, f64), centre: f64| Stretch {
        a: Vec2::new(a.0, a.1),
        b: Vec2::new(b.0, b.1),
        centre,
    };
    let stretches = [
        st((0.0, 0.0), (10.0, 0.0), 1.0),
        st((10.0, 0.0), (10.0, 4.0), 1.0),
        st((10.0, 4.0), (0.0, 4.0), 3.0),
        st((0.0, 4.0), (0.0, 0.0), 1.0),
    ];
    let sets = super::stretched_sets(&[region], &stretches, &[], 1.0, 0.0, true, &c).unwrap();
    assert_eq!(
        sets.len(),
        1,
        "{:?}",
        sets.iter()
            .map(|r| (r.bbox(), r.area()))
            .collect::<Vec<_>>()
    );
    let pts = sets[0].outer().linearize(0.001, 1_000_000).unwrap();
    let mut edges: Vec<(Vec2, Vec2)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    edges.push((*pts.last().unwrap(), pts[0]));
    // The bottom side keeps its own distance below it.
    let bottom = edges
        .iter()
        .map(|&(a, b)| super::point_segment(Vec2::new(5.0, 0.0), a, b))
        .fold(f64::INFINITY, f64::min);
    assert!((bottom - 1.0).abs() < 1e-3, "{bottom}");
    let short = super::short_stretches(&stretches, &edges, 3.0, 0.0, &c).unwrap();
    // Both short sides, each under one end of the top's capsule.
    assert_eq!(short.len(), 2, "{short:?}");
    for (at, _) in &short {
        assert!(
            (at.x == 10.0 || at.x == 0.0) && (at.y - 3.9).abs() < 1e-9,
            "{at:?}"
        );
    }
    let expect = (9.01 - 0.6 * 8.0_f64.sqrt() / 3.0).sqrt() - 1.0;
    for (_, left) in short {
        assert!((left - expect).abs() < 1e-3, "{left} {expect}");
    }
}

/// A long stretch is measured along its whole length, not only at its middle: a 10 × 20
/// rectangle whose top side needs 3 mm and the others 1 mm is cut short on both long sides near
/// their top corners, where the top's end discs reach past their own 1 mm offset, while their
/// middles are cut at their own distance.
#[test]
fn a_long_stretch_short_near_its_end_is_reported_there() {
    use super::Stretch;
    let c = ctx(&plate(), &[8]);
    let v = |x: f64, y: f64| pathcraft_geom::Vertex::line(Vec2::new(x, y));
    let region = Region::new(
        Polyline::new(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, 20.0), v(0.0, 20.0)],
            true,
        )
        .unwrap(),
        Vec::new(),
    )
    .unwrap();
    let st = |a: (f64, f64), b: (f64, f64), centre: f64| Stretch {
        a: Vec2::new(a.0, a.1),
        b: Vec2::new(b.0, b.1),
        centre,
    };
    let stretches = [
        st((0.0, 0.0), (10.0, 0.0), 1.0),
        st((10.0, 0.0), (10.0, 20.0), 1.0),
        st((10.0, 20.0), (0.0, 20.0), 3.0),
        st((0.0, 20.0), (0.0, 0.0), 1.0),
    ];
    let sets = super::stretched_sets(&[region], &stretches, &[], 1.0, 0.0, true, &c).unwrap();
    let pts = sets[0].outer().linearize(0.001, 1_000_000).unwrap();
    let mut edges: Vec<(Vec2, Vec2)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    edges.push((*pts.last().unwrap(), pts[0]));
    let short = super::short_stretches(&stretches, &edges, 3.0, 0.0, &c).unwrap();
    assert_eq!(short.len(), 2, "{short:?}");
    for (at, left) in &short {
        // Near the top corner of a long side (x 0 or 10, y close to 20), and short by up to
        // the top disc's reach beyond the side's own 1 mm (2 mm at the corner itself).
        assert!(at.x == 0.0 || at.x == 10.0, "{at:?}");
        assert!(at.y > 17.0, "{at:?}");
        assert!(*left > 1.0 && *left <= 2.0 + 1e-6, "{left}");
    }
}

/// The end zones of a long stretch are measured every EDGE_STEP however long it is: on a
/// rectangle 10 mm wide with sides 200 mm long, whose top needs `c` and the rest 1 mm, each
/// long side is short near its top corner by its true amount at the first place 0.1 mm below
/// it, √(1 + (h − 0.1)²) − 1 with h = √(c² − 1), where the top's end disc meets the side's offset.
#[test]
fn the_ends_of_a_long_stretch_are_measured_finely() {
    use super::Stretch;
    let c = ctx(&plate(), &[8]);
    let v = |x: f64, y: f64| pathcraft_geom::Vertex::line(Vec2::new(x, y));
    for top in [1.2, 3.0] {
        let len = 200.0;
        let region = Region::new(
            Polyline::new(
                vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, len), v(0.0, len)],
                true,
            )
            .unwrap(),
            Vec::new(),
        )
        .unwrap();
        let st = |a: (f64, f64), b: (f64, f64), centre: f64| Stretch {
            a: Vec2::new(a.0, a.1),
            b: Vec2::new(b.0, b.1),
            centre,
        };
        let stretches = [
            st((0.0, 0.0), (10.0, 0.0), 1.0),
            st((10.0, 0.0), (10.0, len), 1.0),
            st((10.0, len), (0.0, len), top),
            st((0.0, len), (0.0, 0.0), 1.0),
        ];
        let sets = super::stretched_sets(&[region], &stretches, &[], 1.0, 0.0, true, &c).unwrap();
        let pts = sets[0].outer().linearize(0.001, 1_000_000).unwrap();
        let mut edges: Vec<(Vec2, Vec2)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
        edges.push((*pts.last().unwrap(), pts[0]));
        let short = super::short_stretches(&stretches, &edges, top, 0.0, &c).unwrap();
        assert_eq!(short.len(), 2, "{top}: {short:?}");
        let h = (top * top - 1.0).sqrt();
        let expect = (1.0 + (h - 0.1) * (h - 0.1)).sqrt() - 1.0;
        for (at, left) in &short {
            assert!((at.y - (len - 0.1)).abs() < 1e-9, "{top}: {at:?}");
            assert!((left - expect).abs() < 2e-3, "{top}: {left} {expect}");
        }
    }
}

/// Anything beside a stretch may push the path out, not only a neighbour at a corner: a short
/// stretch of another band 1.2 mm beside the middle of a 200 mm side, needing 1.5 mm, pushes
/// the path out there, and the side is measured every EDGE_STEP along its whole length, so the
/// place is found wherever it lies (here at y = 101.54, between where a coarser step measured).
#[test]
fn a_stretch_pushed_out_in_its_middle_is_reported() {
    use super::Stretch;
    let c = ctx(&plate(), &[8]);
    let v = |x: f64, y: f64| pathcraft_geom::Vertex::line(Vec2::new(x, y));
    let len = 200.0;
    let region = Region::new(
        Polyline::new(
            vec![v(0.0, 0.0), v(10.0, 0.0), v(10.0, len), v(0.0, len)],
            true,
        )
        .unwrap(),
        Vec::new(),
    )
    .unwrap();
    let st = |a: (f64, f64), b: (f64, f64), centre: f64| Stretch {
        a: Vec2::new(a.0, a.1),
        b: Vec2::new(b.0, b.1),
        centre,
    };
    let y0 = 101.54;
    let stretches = [
        st((0.0, 0.0), (10.0, 0.0), 1.0),
        st((10.0, 0.0), (10.0, len), 1.0),
        st((10.0, len), (0.0, len), 1.0),
        st((0.0, len), (0.0, 0.0), 1.0),
        // Another band's stretch beside the long side, 0.1 mm long.
        st((11.2, y0 - 0.05), (11.2, y0 + 0.05), 1.5),
    ];
    let sets = super::stretched_sets(&[region], &stretches, &[], 1.0, 0.0, true, &c).unwrap();
    let pts = sets[0].outer().linearize(0.001, 1_000_000).unwrap();
    let mut edges: Vec<(Vec2, Vec2)> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    edges.push((*pts.last().unwrap(), pts[0]));
    let short = super::short_stretches(&stretches, &edges, 1.5, 0.0, &c).unwrap();
    let side: Vec<_> = short.iter().filter(|(p, _)| p.x == 10.0).collect();
    assert_eq!(side.len(), 1, "{short:?}");
    let (at, left) = side[0];
    // The capsule round the other stretch meets the side's own 1 mm offset 1.537 mm either
    // side of it, so the side's place beside it is √(1 + 1.537²) from the path where it needs
    // 1: 0.834 mm short, measured within EDGE_STEP of it.
    let h = 0.05 + (1.5_f64 * 1.5 - 0.2 * 0.2).sqrt();
    let exact = (1.0 + h * h).sqrt() - 1.0;
    assert!((at.y - y0).abs() <= 0.1, "{at:?}");
    assert!(
        *left <= exact + 1e-9 && *left > exact - 0.05,
        "{left} {exact}"
    );
}

/// A tiny reach on a wide part does not allocate a cell per 0.1 mm: the grid grows its cells
/// until they are no more than the edges, and still finds each place's nearest edge exactly,
/// inside the edges' box or far outside it.
#[test]
fn the_path_grid_stays_small_on_a_wide_part_and_is_exact() {
    let v = |x: f64, y: f64| Vec2::new(x, y);
    let edges = [
        (v(0.0, 0.0), v(2000.0, 0.0)),
        (v(2000.0, 0.0), v(2000.0, 2000.0)),
        (v(2000.0, 2000.0), v(0.0, 2000.0)),
        (v(0.0, 2000.0), v(0.0, 0.0)),
    ];
    let grid = super::EdgeGrid::new(&edges, 0.1).unwrap();
    assert!(
        grid.nx * grid.ny <= edges.len(),
        "{} x {}",
        grid.nx,
        grid.ny
    );
    for p in [
        v(1000.0, 3.0),
        v(1.5, 1999.0),
        v(-500.0, 1000.0),
        v(5000.0, -7000.0),
    ] {
        let exact = edges
            .iter()
            .map(|&(a, b)| super::point_segment(p, a, b))
            .fold(f64::INFINITY, f64::min);
        assert_eq!(grid.nearest(p).0, exact, "{p:?}");
    }
}

/// A place far outside the path's grid is found exactly with a few cell visits: the rings start
/// from its cell clamped into the grid, not from its own far cell.
#[test]
fn a_place_far_from_the_path_grid_costs_few_visits() {
    let v = |x: f64, y: f64| Vec2::new(x, y);
    // A dense ring of short edges round a 20 mm square, so the grid has many cells.
    let mut edges = Vec::new();
    for k in 0..400 {
        let t = |k: usize| {
            let s = (k % 100) as f64 * 0.2;
            match k / 100 {
                0 => v(s, 0.0),
                1 => v(20.0, s),
                2 => v(20.0 - s, 20.0),
                _ => v(0.0, 20.0 - s),
            }
        };
        edges.push((t(k), t((k + 1) % 400)));
    }
    let grid = super::EdgeGrid::new(&edges, 0.1).unwrap();
    for p in [v(200.0, 10.0), v(-150.0, -150.0), v(10.0, 10.0)] {
        let exact = edges
            .iter()
            .map(|&(a, b)| super::point_segment(p, a, b))
            .fold(f64::INFINITY, f64::min);
        let (d, used) = grid.nearest(p);
        assert_eq!(d, exact, "{p:?}");
        assert!(used < 4 * edges.len(), "{p:?}: {used} visits");
    }
}
