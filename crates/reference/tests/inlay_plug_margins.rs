//! Issue #143 (D142): the plug of an inlay derived at every margin. The plug carves the design
//! grown by the margin, less the design, with a start depth; the margin's arcs are centred on
//! the design's corners, so the cells of the derived surface meet there in features a few
//! 1e-8 mm wide, which the reference refused at most margins ("faces of the derived part
//! overlap") until it snap rounded its cell arrangement (`terrain`).
//!
//! The design is the issue's: a block letter A with a triangular counter and a four-pointed
//! star, mirrored as a plug is, carved with a sharp 60° V-bit, a start depth of 1.5 mm and a
//! flat floor 2.5 mm deep. Each margin from 3 to 7 mm in steps of 0.1 mm derives into a closed
//! solid, for the whole design and for the letter and the star alone. Judged against the part
//! at margin 5, a program that carves along the derived surface at the letter's corner, where
//! the arcs meet, passes; the same 0.02 mm deeper is a gouge at its line.
//!
//! The regions are built as the engine resolves a plug, with `pathcraft_geom::offset_regions`:
//! test input, not a call of the reference's own code.

#[path = "../../../oracle/tests/common/mod.rs"]
mod common;

use common::*;
use pathcraft_geom::Aabb3;
use pathcraft_geom::OffsetLimits;
use pathcraft_geom::Polyline;
use pathcraft_geom::Region;
use pathcraft_geom::Vec2;
use pathcraft_geom::Vertex;
use pathcraft_job::Job;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::code;
use pathcraft_reference::PartView;
use std::collections::BTreeMap;

const MACHINE: &str = include_str!("../../../machines/generic-grbl-300x300.json");

/// The start depth (mm) and the bit's `1 / tan(angle / 2)` for 60°.
const START: f64 = 1.5;
const K: f64 = 1.732_050_807_568_877_2;

fn job() -> Job {
    job_with(60)
}

/// The job with a sharp V-bit of `angle` degrees.
fn job_with(angle: u32) -> Job {
    let m = pathcraft_job::Machine::from_json(MACHINE).unwrap();
    let machines = BTreeMap::from([(m.id.clone(), m)]);
    let text = format!(
        r#"{{
        "schema": "pathcraft.job/1",
        "meta": {{ "name": "plug" }},
        "machine": {{ "ref": {{ "id": "generic-grbl-300x300" }} }},
        "tools": [{{
            "id": "v60",
            "tool": {{
                "number": 1, "name": "60 degree V-bit", "cutter": {{ "kind": "vbit", "d": 12.7, "angle": {angle}, "tip_d": 0 }},
                "flute_length": 10, "shank_d": 6.35, "stickout": 25, "gauge_length": 65,
                "flutes": 2, "center_cutting": true
            }}
        }}],
        "parts": [{{
            "id": "p",
            "source": {{ "path": "drawing.dxf", "sha256": "{}", "format": "dxf" }}
        }}],
        "setups": [{{
            "id": "top",
            "stock": {{
                "shape": {{ "box": {{ "min": [0, 0, -10], "max": [64, 40, 0] }} }},
                "material": {{ "wood": {{ "kind": "maple" }} }}
            }},
            "wcs": {{ "register": "G54", "origin": {{ "stock_corner": {{ "x": "min", "y": "min", "z": "top" }} }} }},
            "operations": [{{
                "id": "v", "tool": "v60", "kind": {{ "vcarve": {{ "flat_bottom": true, "start_depth": {START} }} }},
                "heights": {{ "bottom": -2.5 }},
                "feeds": {{ "rpm": 18000, "cut": 600, "plunge": 200 }}
            }}]
        }}]
    }}"#,
        "0".repeat(64)
    );
    Job::from_json(&text, &machines).unwrap()
}

fn stock() -> Aabb3 {
    Aabb3 {
        min: v(0.0, 0.0, -10.0),
        max: v(64.0, 40.0, 0.0),
    }
}

fn ring(pts: &[(f64, f64)]) -> Polyline {
    let v: Vec<Vertex> = pts
        .iter()
        .map(|&(x, y)| Vertex::line(Vec2::new(x, y)))
        .collect();
    Polyline::new(v, true).unwrap()
}

fn star(cx: f64, cy: f64, n: usize, ro: f64, ri: f64) -> Vec<(f64, f64)> {
    (0..2 * n)
        .map(|k| {
            let (s, c) = pathcraft_geom::m::sin_cos_deg(90.0 + 180.0 * k as f64 / n as f64);
            let r = if k % 2 == 0 { ro } else { ri };
            (cx + r * c, cy + r * s)
        })
        .collect()
}

/// The letter A's outline before it is placed: its bottom left corner is the origin.
const LETTER: [(f64, f64); 8] = [
    (0.0, 0.0),
    (4.0, 0.0),
    (5.0, 4.0),
    (11.0, 4.0),
    (12.0, 0.0),
    (16.0, 0.0),
    (10.0, 20.0),
    (6.0, 20.0),
];

/// Where a point of the letter lies on the plug: scaled by 1.25, placed and mirrored
/// (x' = 60.5 − x).
fn placed((x, y): (f64, f64)) -> (f64, f64) {
    (60.5 - (6.0 + 1.25 * x), 2.0 + 5.5 + 1.25 * y)
}

/// The mirrored design: the letter A with its counter, the star, or both, moved by `shift` in
/// x and y.
fn design(letter: bool, with_star: bool, shift: f64) -> Vec<Region> {
    let at = |pts: &[(f64, f64)]| -> Vec<(f64, f64)> {
        pts.iter()
            .map(|&p| placed(p))
            .map(|(x, y)| (x + shift, y + shift))
            .collect()
    };
    let mirror = |pts: &[(f64, f64)]| -> Vec<(f64, f64)> {
        pts.iter()
            .map(|&(x, y)| (60.5 - x + shift, 2.0 + y + shift))
            .collect()
    };
    let mut out = Vec::new();
    if letter {
        let hole = at(&[(6.2, 7.0), (9.8, 7.0), (8.0, 13.0)]);
        out.push(Region::new(ring(&at(&LETTER)), vec![ring(&hole)]).unwrap());
    }
    if with_star {
        out.push(Region::new(ring(&mirror(&star(42.0, 18.0, 4, 11.0, 4.5))), vec![]).unwrap());
    }
    out
}

/// The plug's curves at `margin`: the design and the design grown by the margin, whose
/// regions (even-odd) are the band the plug carves.
fn curves(letter: bool, with_star: bool, margin: f64, shift: f64) -> Vec<Polyline> {
    let d = design(letter, with_star, shift);
    let grown = pathcraft_geom::offset_regions(&d, margin, OffsetLimits::default()).unwrap();
    let mut out: Vec<Polyline> = Vec::new();
    for r in d.iter().chain(&grown) {
        out.push(r.outer().clone());
        out.extend(r.holes().iter().cloned());
    }
    out
}

fn derive(letter: bool, with_star: bool, margin: f64, shift: f64) -> Result<Mesh, String> {
    derive_with(60, letter, with_star, margin, shift)
}

/// [`derive`] with a V-bit of `angle` degrees.
fn derive_with(
    angle: u32,
    letter: bool,
    with_star: bool,
    margin: f64,
    shift: f64,
) -> Result<Mesh, String> {
    let curves = curves(letter, with_star, margin, shift);
    let view = |_: &str| {
        Some(PartView {
            curves: Some(curves.as_slice()),
            top: 0.0,
            solid: None,
        })
    };
    let cuts = pathcraft_reference::setup_cuts(&job_with(angle), 0, &view)
        .map_err(|e| format!("{e:?}"))?;
    pathcraft_reference::derive::derived_part(stock(), &cuts)
}

fn volume(mesh: &Mesh) -> f64 {
    mesh.iter_triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

/// Every case `(letter, star, margin, shift)` that does not derive into a closed solid inside
/// the stock with a V-bit of `angle` degrees, with why; the cases run side by side.
fn refused(angle: u32, cases: &[(bool, bool, f64, f64)]) -> Vec<String> {
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut failed = Vec::new();
                    while let Some(&(l, st, m, sh)) =
                        cases.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        let what = format!("letter {l}, star {st}, margin {m:.1}, shift {sh}");
                        match derive_with(angle, l, st, m, sh) {
                            Err(e) => failed.push(format!("{what}: {e}")),
                            Ok(mesh) => {
                                let open = pathcraft_oracle::solid::first_open_edge(&mesh);
                                let vol = volume(&mesh);
                                // The stock less at least the band carved to the start depth.
                                if open.is_some() || !(vol > 0.0 && vol < 64.0 * 40.0 * 10.0) {
                                    failed.push(format!("{what}: open {open:?}, volume {vol}"));
                                }
                            }
                        }
                    }
                    failed
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    })
}

#[test]
fn the_plug_derives_at_every_margin_from_3_to_7_mm() {
    // Refused before the fix at 25 of these 41 margins for the whole design.
    let cases: Vec<(bool, bool, f64, f64)> = [(true, true), (true, false), (false, true)]
        .into_iter()
        .flat_map(|(l, s)| (30..=70).map(move |k| (l, s, f64::from(k) * 0.1, 0.0)))
        .collect();
    let failed = refused(60, &cases);
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The same sweep with a 90° V-bit, whose cone meets the margin's arcs at other angles:
/// refused 55 of 123 before the fix, and still at margin 4.2 wherever the star is ("the derived
/// part has a gap … faces touching at a point?"). A refusal, never an unsafe pass; pinned so
/// that a change is seen. Open in #143.
#[test]
fn the_plug_with_a_90_degree_bit_derives_at_every_margin_but_two() {
    let cases: Vec<(bool, bool, f64, f64)> = [(true, true), (true, false), (false, true)]
        .into_iter()
        .flat_map(|(l, s)| (30..=70).map(move |k| (l, s, f64::from(k) * 0.1, 0.0)))
        .collect();
    let failed = refused(90, &cases);
    let mut what: Vec<&str> = failed
        .iter()
        .map(|f| f.split(": ").next().unwrap_or_default())
        .collect();
    what.sort_unstable();
    let want = [
        "letter false, star true, margin 4.2, shift 0",
        "letter true, star true, margin 4.2, shift 0",
    ];
    assert_eq!(what, want, "{failed:#?}");
    assert!(
        failed.iter().all(|f| f.contains("has a gap")),
        "{failed:#?}"
    );
}

/// Review of #246: the design moved by odd multiples of 1/256 mm and of 1/256 in, which put its
/// corners and the margin's on the borders of a 1e-7 mm grid's pixels (odd multiples of
/// 5e-8 mm), where float noise picks a pixel: refused 27 of 27 on that grid, which is why the
/// grid is 2⁻²³ (D170). Moved by half a pixel of the 2⁻²³ grid, onto its own borders, the plug
/// is refused (9 of 9 measured): that is the limit `terrain` states, which designs drawn in
/// decimal or binary fractions do not meet.
#[test]
fn the_plug_derives_moved_onto_pixel_borders() {
    let shifts = [1.0 / 256.0, 3.0 / 256.0, 25.4 / 256.0];
    let cases: Vec<(bool, bool, f64, f64)> = shifts
        .into_iter()
        .flat_map(|sh| (6..=14).map(move |k| (true, true, f64::from(k) * 0.5, sh)))
        .collect();
    let failed = refused(60, &cases);
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The verify input with the part derived at margin 5 (refused before the fix).
fn input_at_margin_5() -> pathcraft_oracle::VerifyInput {
    let part = derive(true, true, 5.0, 0.0).unwrap();
    let s = stock();
    let mut inp = input(part, s.min, s.max);
    inp.tools = BTreeMap::from([(1, job().tools[0].tool.clone())]);
    inp
}

fn g(x: f64) -> String {
    format!("{x:.4}")
}

/// A groove `extra` deeper than the derived surface from the letter's bottom left corner,
/// where the margin's arcs are centred, up its bisector into the letter: the surface rises
/// there from the start depth at the bit's slope times the distance to the outline (the bit
/// cuts the letter above the start depth), up to the top, and the groove goes on 0.5 mm along
/// the top. Returns the program and the groove's first line.
fn groove(extra: f64) -> (Vec<String>, String) {
    let (vx, vy) = placed(LETTER[0]);
    // The corner's two edges, to the next corner and from the last one.
    let unit = |(x, y): (f64, f64)| {
        let (dx, dy) = (x - vx, y - vy);
        let l = (dx * dx + dy * dy).sqrt();
        (dx / l, dy / l)
    };
    let (a, b) = (unit(placed(LETTER[1])), unit(placed(LETTER[7])));
    let (bx, by) = (a.0 + b.0, a.1 + b.1);
    let bl = (bx * bx + by * by).sqrt();
    let dir = (bx / bl, by / bl);
    // The distance to the outline per mm along the bisector: sin of half the corner's angle.
    let rate = (a.0 * dir.1 - a.1 * dir.0).abs();
    let top = START / (K * rate);
    let at = |t: f64| (vx + dir.0 * t, vy + dir.1 * t);
    let (p1, p2) = (at(top), at(top + 0.5));
    let first = format!("G1 X{} Y{} Z{} F600", g(p1.0), g(p1.1), g(-extra));
    let body = vec![
        format!("G0 X{} Y{}", g(vx), g(vy)),
        "G0 Z1".to_owned(),
        format!("G1 Z{} F200", g(-START - extra)),
        first.clone(),
        format!("G1 X{} Y{} Z{}", g(p2.0), g(p2.1), g(-extra)),
        "G1 Z5 F600".to_owned(),
    ];
    (program(&body), first)
}

#[test]
fn a_groove_at_a_snapped_corner_passes_and_one_just_past_the_gouge_tolerance_does_not() {
    let inp = input_at_margin_5();
    // Along the surface, and 0.005 mm below it (within the oracle's 0.01 mm): no gouge.
    for extra in [0.0, 0.005] {
        let (lines, _) = groove(extra);
        let r = pathcraft_oracle::verify(&text(&lines), &inp);
        assert_eq!(r.count(code::GOUGE), 0, "{extra}: {:?}", blocks(&r));
    }
    // 0.02 mm below it: a gouge, first at the groove's line up the bisector from the corner.
    let (lines, first) = groove(0.02);
    let r = pathcraft_oracle::verify(&text(&lines), &inp);
    assert!(!r.pass);
    let at = line_of(&lines, &first);
    let first_gouge = r.with_code(code::GOUGE).map(|g| g.line).min();
    assert_eq!(first_gouge, Some(at), "{:?}", blocks(&r));
}
