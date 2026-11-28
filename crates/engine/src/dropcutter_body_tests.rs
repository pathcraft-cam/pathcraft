//! Drop-cutter finishing keeps the shank and the holder off the part, end to end: a narrow slot
//! roughed by a slim end mill, then finished by a ball whose shank is wider than the slot. The
//! oracle judges the shank against the stock the rough left (oracle.md §2, "Shank/holder"):
//! a raster that drops the ball to the slot's floor runs the shank into its walls
//! (`shank_contact`); the shank lifted over the walls passes, and the strategy reports the floor
//! it leaves.

use crate::zlevel_tests::assert_passes;
use crate::zlevel_tests::check;
use crate::zlevel_tests::mesh_job;
use pathcraft_geom::Vec3;
use pathcraft_mesh::Mesh;
use serde_json::json;

/// The block `[-15, 15] × [-10, 10] × [0, 20]` with a slot `|x| < 4` along Y down to z = 5,
/// closed, faces outwards.
fn slotted_block() -> Mesh {
    // The section in XZ, counter-clockwise seen from −Y, with the slot's corners on the bottom
    // edge too, so that the end caps split into three convex pieces without T-junctions.
    let xz = [
        (-15.0, 0.0),
        (-4.0, 0.0),
        (4.0, 0.0),
        (15.0, 0.0),
        (15.0, 20.0),
        (4.0, 20.0),
        (4.0, 5.0),
        (-4.0, 5.0),
        (-4.0, 20.0),
        (-15.0, 20.0),
    ];
    let n = xz.len() as u32;
    let mut vs: Vec<Vec3> = Vec::new();
    for y in [-10.0, 10.0] {
        vs.extend(xz.iter().map(|&(x, z)| Vec3::new(x, y, z)));
    }
    let mut ts: Vec<[u32; 3]> = Vec::new();
    // Sides: front ring k (y = −10), back ring n + k.
    for k in 0..n {
        let j = (k + 1) % n;
        ts.push([k, j, n + j]);
        ts.push([k, n + j, n + k]);
    }
    // Caps: the left wall piece, the slot's floor piece and the right wall piece, as fans; the
    // front cap (y = −10) faces −Y with the section's order, the back one is reversed.
    let pieces: [&[u32]; 3] = [&[0, 1, 7, 8, 9], &[1, 2, 6, 7], &[3, 4, 5, 6, 2]];
    for piece in pieces {
        for w in 1..piece.len() - 1 {
            let (a, b, c) = (piece[0], piece[w], piece[w + 1]);
            ts.push([a, b, c]);
            ts.push([n + a, n + c, n + b]);
        }
    }
    Mesh::new(vs, ts).unwrap()
}

#[test]
fn a_shank_wider_than_the_slot_stays_above_its_walls_and_the_floor_is_reported() {
    let stl = pathcraft_mesh::stl::write_binary(&slotted_block());
    let feeds = json!({ "rpm": 18000, "cut": 1200, "plunge": 300 });
    let mut job = mesh_job(
        &stl,
        [-15.0, -10.0, 0.0],
        [15.0, 10.0, 20.0],
        json!({ "kind": "ball", "d": 4 }),
        json!([
            {
                "id": "rough", "tool": "flat6", "kind": { "zlevel": {} }, "feeds": feeds,
                "heights": { "step_down": 5 }
            },
            {
                "id": "finish", "tool": "finisher",
                "kind": { "dropcutter": { "stepover": 1.5, "pattern": "one_way" } },
                "feeds": feeds
            }
        ]),
    );
    // A ball of 4 mm on a 10 mm shank that starts 6 mm above its tip: in the 8 mm slot the
    // shank reaches the walls whenever the tip is lower than 6 mm below their top.
    let finisher = &mut job["tools"][1]["tool"];
    finisher["flute_length"] = json!(6);
    finisher["shank_d"] = json!(10);
    finisher["stickout"] = json!(30);
    let checked = check(stl, job);
    assert_passes(checked.judged.report());
    assert_eq!(checked.judged.report().count("shank_contact"), 0);
    let origin = checked.generated.context.wcs_origin;
    // No tip of the finish lower than the walls' top less the flute length, anywhere the shank
    // overlaps a wall.
    let finish = crate::rest3d_tests::cuts(&checked.generated.program, "finish");
    assert!(!finish.is_empty());
    let lowest = finish
        .iter()
        .flat_map(|&(a, b)| [a, b])
        .map(|p| p + origin)
        .filter(|p| p.x.abs() < 9.0)
        .map(|p| p.z)
        .fold(f64::INFINITY, f64::min);
    assert!(lowest >= 14.0 - 1e-6, "{lowest}");
    let lifted: Vec<_> = checked
        .generated
        .diagnostics
        .iter()
        .filter(|d| d.code == "shank_lift")
        .collect();
    assert_eq!(lifted.len(), 1, "{:#?}", checked.generated.diagnostics);
}
