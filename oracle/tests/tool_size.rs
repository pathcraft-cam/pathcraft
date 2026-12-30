//! Holes and slots of the tool's own size (D167, D168; issue #245): the achievable
//! surface must not excuse a tool-size hole drilled short, and must not flag what a correct
//! program leaves. Parts generated in code: a 20 × 20 × 10 block with a round blind hole of the
//! tool's diameter, its wall a 64-gon either around the tool's circle (its sides at the tool's
//! radius) or inside it (its corners on the circle, as a tessellated circle usually is), and a
//! block with a slot and a pocket finished exactly.

mod common;
use common::*;
use pathcraft_geom::Vec3;
use pathcraft_geom::m;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

/// The flat end mill: Ø5 mm.
const D: f64 = 5.0;
const R: f64 = D / 2.0;
const SIDES: u32 = 64;
/// The hole's axis: a corner of the 0.05 mm cells, so no placement lies on it.
const C: (f64, f64) = (10.0, 10.0);

/// How the hole's 64-gon sits on the tool's circle of radius `R`.
#[derive(Clone, Copy, Debug)]
enum Wall {
    /// Its sides at `R` (its corners about 0.003 mm outside).
    Around,
    /// Its corners at `R` (its sides about 0.003 mm inside): a tessellated circle.
    Inside,
    /// Its sides at this distance from the axis.
    Sides(f64),
}

/// A 20 × 20 × 10 block (top at 0) with a flat blind hole `depth` deep at [`C`].
fn holed_block(depth: f64, wall: Wall) -> Mesh {
    holed_block_point(depth, wall, 0.0)
}

/// [`holed_block`] with a floor whose centre lies `point` below its rim: a shallow cone, as a
/// drill's point leaves it (0 for a flat floor).
fn holed_block_point(depth: f64, wall: Wall, point: f64) -> Mesh {
    let rp = match wall {
        Wall::Around => R / m::cos(m::PI / SIDES as f64),
        Wall::Inside => R,
        Wall::Sides(d) => d / m::cos(m::PI / SIDES as f64),
    };
    let (cx, cy) = C;
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let push = |verts: &Vec<Vec3>, tris: &mut Vec<[u32; 3]>, t: [u32; 3], want: Vec3| {
        let p = |k: u32| verts[k as usize];
        let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
        tris.push(if n.dot(want) >= 0.0 {
            t
        } else {
            [t[0], t[2], t[1]]
        });
    };
    let corners = [(20.0, 20.0), (0.0, 20.0), (0.0, 0.0), (20.0, 0.0)];
    for &(x, y) in &corners {
        verts.push(v(x, y, 0.0));
    }
    for &(x, y) in &corners {
        verts.push(v(x, y, -10.0));
    }
    let n = SIDES;
    let ang = |k: u32| 2.0 * m::PI * (k % n) as f64 / n as f64;
    for z in [0.0, -depth] {
        for k in 0..n {
            verts.push(v(cx + rp * m::cos(ang(k)), cy + rp * m::sin(ang(k)), z));
        }
    }
    let centre = verts.len() as u32;
    verts.push(v(cx, cy, -depth - point));
    let rim = |k: u32| 8 + k % n;
    let foot = |k: u32| 8 + n + k % n;
    let up = v(0.0, 0.0, 1.0);
    let quarter = n / 4;
    for q in 0..4u32 {
        for k in q * quarter..(q + 1) * quarter {
            push(&verts, &mut tris, [q, rim(k), rim(k + 1)], up);
        }
        push(
            &verts,
            &mut tris,
            [q, rim((q + 1) * quarter), (q + 1) % 4],
            up,
        );
    }
    for q in 0..4u32 {
        let r = (q + 1) % 4;
        let (a, b) = (corners[q as usize], corners[r as usize]);
        let out = v((a.0 + b.0) / 2.0 - cx, (a.1 + b.1) / 2.0 - cy, 0.0);
        push(&verts, &mut tris, [q, r, 4 + r], out);
        push(&verts, &mut tris, [q, 4 + r, 4 + q], out);
    }
    push(&verts, &mut tris, [4, 5, 6], -up);
    push(&verts, &mut tris, [4, 6, 7], -up);
    for k in 0..n {
        let mid = (ang(k) + ang(k) + 2.0 * m::PI / n as f64) / 2.0;
        let inward = v(-m::cos(mid), -m::sin(mid), 0.0);
        push(&verts, &mut tris, [rim(k), rim(k + 1), foot(k + 1)], inward);
        push(&verts, &mut tris, [rim(k), foot(k + 1), foot(k)], inward);
        push(&verts, &mut tris, [centre, foot(k), foot(k + 1)], up);
    }
    Mesh::new(verts, tris).unwrap()
}

fn block_input(part: Mesh, d: f64) -> VerifyInput {
    let mut inp = input(part, v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0));
    inp.tools.clear();
    inp.tools.insert(1, flat_tool(1, d));
    inp
}

/// A plunge on the hole's axis to `depth`.
fn plunge(depth: f64) -> Report {
    plunge_into(Wall::Around, depth)
}

fn plunge_into(wall: Wall, depth: f64) -> Report {
    let body = vec![
        format!("G0 X{} Y{}", f(C.0), f(C.1)),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F100", f(-depth)),
        "G0 Z5".to_owned(),
    ];
    verify(
        &text(&program(&body)),
        &block_input(holed_block(6.0, wall), D),
    )
}

/// The reproducer of #245: the hole plunged 2 mm short leaves 2 mm on its floor, which is
/// `unexpected_leftover`. The lattice's achievable surface alone excused it.
#[test]
fn a_tool_size_hole_plunged_short_is_leftover() {
    let r = plunge(4.0);
    assert!(r.count(code::UNEXPECTED_LEFTOVER) > 0, "{}", r.to_json());
    assert!(
        r.metrics.max_leftover_mm > 1.9,
        "{}",
        r.metrics.max_leftover_mm
    );
}

/// A hole whose wall is tessellated inside the tool's circle by about 0.003 mm, less than
/// `tol.gouge`, plunged short: the tool fits within the margin of D168, so the floor is
/// leftover too.
#[test]
fn a_tessellated_tool_size_hole_plunged_short_is_leftover() {
    let r = plunge_into(Wall::Inside, 4.0);
    assert!(r.count(code::UNEXPECTED_LEFTOVER) > 0, "{}", r.to_json());
    assert!(
        r.metrics.max_leftover_mm > 1.9,
        "{}",
        r.metrics.max_leftover_mm
    );
}

/// The hole plunged to its floor passes with no leftover and no gouge: nothing a correct
/// program leaves is flagged.
#[test]
fn a_tool_size_hole_plunged_to_its_floor_passes() {
    for wall in [Wall::Around, Wall::Inside] {
        let r = plunge_into(wall, 6.0);
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{wall:?}: {}",
            r.to_json()
        );
        assert_eq!(r.count(code::GOUGE), 0, "{wall:?}: {}", r.to_json());
    }
}

/// A 20 × 20 × 10 block with an axis-parallel pocket `[x0, x1] × [y0, y1]`, 3 mm deep.
fn pocket_block(x0: f64, y0: f64, x1: f64, y1: f64) -> Mesh {
    // The block less the pocket, as boxes: the floor slab and four walls around the pocket.
    let parts = [
        box_mesh(v(0.0, 0.0, -10.0), v(20.0, 20.0, -3.0)),
        box_mesh(v(0.0, 0.0, -3.0), v(x0, 20.0, 0.0)),
        box_mesh(v(x1, 0.0, -3.0), v(20.0, 20.0, 0.0)),
        box_mesh(v(x0, 0.0, -3.0), v(x1, y0, 0.0)),
        box_mesh(v(x0, y1, -3.0), v(x1, 20.0, 0.0)),
    ];
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for p in parts {
        let base = verts.len() as u32;
        verts.extend_from_slice(p.vertices());
        tris.extend(p.triangles().iter().map(|t| t.map(|i| i + base)));
    }
    Mesh::new(verts, tris).unwrap()
}

/// A slot exactly the tool's width (6 mm, a Ø6 tool along its middle) and a 12 mm pocket
/// finished by a loop at the tool's radius from its walls and its centre: neither leaves
/// leftover the oracle reports, and both are cut to their floor.
#[test]
fn a_slot_of_the_tools_width_and_a_finished_pocket_pass() {
    let cases: [(Mesh, Vec<String>); 2] = [
        (
            pocket_block(4.0, 7.0, 16.0, 13.0),
            vec![
                "G0 X7 Y10".to_owned(),
                "G0 Z1".to_owned(),
                "G1 Z-3 F100".to_owned(),
                "G1 X13 F600".to_owned(),
                "G0 Z5".to_owned(),
            ],
        ),
        (
            pocket_block(4.0, 4.0, 16.0, 16.0),
            vec![
                "G0 X10 Y10".to_owned(),
                "G0 Z1".to_owned(),
                "G1 Z-3 F100".to_owned(),
                "G1 X7 Y7 F600".to_owned(),
                "G1 X13".to_owned(),
                "G1 Y13".to_owned(),
                "G1 X7".to_owned(),
                "G1 Y7".to_owned(),
                "G0 Z5".to_owned(),
            ],
        ),
    ];
    for (k, (part, body)) in cases.into_iter().enumerate() {
        let r = verify(&text(&program(&body)), &block_input(part, 6.0));
        assert_eq!(
            r.count(code::UNEXPECTED_LEFTOVER),
            0,
            "{k}: {}",
            r.to_json()
        );
        assert_eq!(r.count(code::GOUGE), 0, "{k}: {}", r.to_json());
        assert!(
            r.metrics.coverage_pct > 99.0,
            "{k}: {}",
            r.metrics.coverage_pct
        );
    }
}

/// The slot plunged 1 mm short along its whole length leaves 1 mm on its floor: leftover.
/// The lattice alone excused it as it did the hole: the slot's middle (y = 10) is a cell edge,
/// so no placement lies on it, and every cell-centre placement 0.025 mm off it meets a wall.
#[test]
fn a_slot_of_the_tools_width_cut_short_is_leftover() {
    let body = vec![
        "G0 X7 Y10".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-2 F100".to_owned(),
        "G1 X13 F600".to_owned(),
        "G0 Z5".to_owned(),
    ];
    let r = verify(
        &text(&program(&body)),
        &block_input(pocket_block(4.0, 7.0, 16.0, 13.0), 6.0),
    );
    assert!(r.count(code::UNEXPECTED_LEFTOVER) > 0, "{}", r.to_json());
}

/// The margin's boundary (D168): a hole whose sides stand `tol.gouge` less 2 µm inside the
/// tool's circle takes the tool within the margin, and its floor left 2 mm high is leftover;
/// one 2 µm past the margin takes no placement of the tool, and its floor stays excused.
#[test]
fn a_hole_just_past_the_margin_too_small_for_the_tool_is_excused() {
    let g = tolerances().gouge_mm;
    let within = plunge_into(Wall::Sides(R - g + 0.002), 4.0);
    assert!(
        within.count(code::UNEXPECTED_LEFTOVER) > 0,
        "{}",
        within.to_json()
    );
    let past = plunge_into(Wall::Sides(R - g - 0.002), 4.0);
    assert_eq!(
        past.count(code::UNEXPECTED_LEFTOVER),
        0,
        "{}",
        past.to_json()
    );
}

/// The leftover's boundary in the tool-size hole: a floor left `scallop_max + tol.leftover`
/// plus 5 µm high is reported, 5 µm within it is not.
#[test]
fn a_tool_size_hole_just_past_the_leftover_limit_is_reported() {
    let slack = 0.01 + tolerances().leftover_mm;
    let past = plunge(6.0 - slack - 0.005);
    assert!(
        past.count(code::UNEXPECTED_LEFTOVER) > 0,
        "{}",
        past.to_json()
    );
    let within = plunge(6.0 - slack + 0.005);
    assert_eq!(
        within.count(code::UNEXPECTED_LEFTOVER),
        0,
        "{}",
        within.to_json()
    );
}

/// A closed wedge on the block's top: from `x0` (height 0) to `x1` (height `h`) along x, over
/// y in `[y0, y1]` (a slope: no floor, every cell its own target).
fn wedge(x0: f64, x1: f64, y0: f64, y1: f64, h: f64) -> Mesh {
    let verts = vec![
        v(x0, y0, 0.0),
        v(x1, y0, 0.0),
        v(x1, y0, h),
        v(x0, y1, 0.0),
        v(x1, y1, 0.0),
        v(x1, y1, h),
    ];
    let tris = vec![
        [0, 2, 1],
        [3, 4, 5],
        [0, 1, 4],
        [0, 4, 3],
        [1, 2, 5],
        [1, 5, 4],
        [0, 3, 5],
        [0, 5, 2],
    ];
    Mesh::new(verts, tris).unwrap()
}

/// The search keeps its bite beside a part that is not all floors: with a sloped wedge on the
/// block beside it (its cells, each with its own target, start no search; the stock 3 mm above
/// the block so the wedge stands in it), the tool-size slot cut 1 mm short leaves its floor as
/// leftover: the leftover's area exceeds that of the slot cut to depth by about the slot's
/// floor (6 × 12 mm less the ends the tool cannot reach).
#[test]
fn a_tool_size_slot_cut_short_beside_a_slope_is_leftover() {
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for p in [
        pocket_block(4.0, 7.0, 16.0, 13.0),
        wedge(4.0, 16.0, 15.0, 19.0, 3.0),
    ] {
        let base = verts.len() as u32;
        verts.extend_from_slice(p.vertices());
        tris.extend(p.triangles().iter().map(|t| t.map(|i| i + base)));
    }
    let part = Mesh::new(verts, tris).unwrap();
    let mut inp = block_input(part, 6.0);
    if let pathcraft_oracle::StockShape::Box { max, .. } = &mut inp.stock {
        max.z = 3.0;
    }
    let area = |depth: f64| -> f64 {
        let body = vec![
            "G0 X7 Y10".to_owned(),
            "G0 Z4".to_owned(),
            format!("G1 Z{} F100", f(-depth)),
            "G1 X13 F600".to_owned(),
            "G0 Z5".to_owned(),
        ];
        let r = verify(&text(&program(&body)), &inp);
        r.with_code(code::UNEXPECTED_LEFTOVER)
            .filter_map(|f| {
                f.detail
                    .as_deref()?
                    .strip_prefix("area_mm2=")?
                    .parse::<f64>()
                    .ok()
            })
            .sum()
    };
    let (short, full) = (area(2.0), area(3.0));
    assert!(short - full > 40.0, "{short} against {full}");
}

/// Out of the search's scope by decision (docs/oracle.md §2 step 4, "Reach between cell
/// centres": it starts only from floors): a tool-size hole whose floor is a 0.3 mm cone, as a
/// drill's point leaves it, plunged 2 mm short with the flat end mill, stays excused as on
/// main. Changing this is a change of that scope.
#[test]
fn a_tool_size_hole_with_a_pointed_floor_plunged_short_stays_excused_by_scope() {
    let body = vec![
        format!("G0 X{} Y{}", f(C.0), f(C.1)),
        "G0 Z1".to_owned(),
        "G1 Z-4 F100".to_owned(),
        "G0 Z5".to_owned(),
    ];
    let r = verify(
        &text(&program(&body)),
        &block_input(holed_block_point(6.0, Wall::Around, 0.3), D),
    );
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{}", r.to_json());
}

/// Out of the search's scope by decision (docs/oracle.md §2 step 4, "Reach between cell
/// centres": flat end mills and cone cutters only): #245's hole plunged 2 mm short with a Ø5
/// ball end mill stays excused as on main. Changing this is a change of that scope.
#[test]
fn a_tool_size_hole_plunged_short_with_a_ball_stays_excused_by_scope() {
    let body = vec![
        format!("G0 X{} Y{}", f(C.0), f(C.1)),
        "G0 Z1".to_owned(),
        "G1 Z-4 F100".to_owned(),
        "G0 Z5".to_owned(),
    ];
    let mut inp = block_input(holed_block(6.0, Wall::Around), D);
    let mut ball = flat_tool(1, D);
    ball.cutter = pathcraft_tool::Cutter::Ball { d: D };
    inp.tools.insert(1, ball);
    let r = verify(&text(&program(&body)), &inp);
    assert_eq!(r.count(code::UNEXPECTED_LEFTOVER), 0, "{}", r.to_json());
}
