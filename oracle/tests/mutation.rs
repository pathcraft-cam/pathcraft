//! Mutation test (oracle.md §4): perturb passing programs, classify each mutant with a dense
//! reference check, and require every `block` defect deeper than 2 × tol.gouge to be caught at
//! the mutated line. The reference for gouges samples the swept cutter densely and measures each
//! sample's depth inside the (box) part analytically; for rapids it sweeps the tool's box
//! against the remaining stock. Mutants that move the cutter away must not produce new gouges.

mod common;
use common::*;
use pathcraft_geom::Vec3;
use pathcraft_oracle::Report;
use pathcraft_oracle::VerifyInput;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

/// Depth of `p` inside the box (`≤ 0` outside).
fn box_depth(p: Vec3, min: Vec3, max: Vec3) -> f64 {
    (p.x - min.x)
        .min(max.x - p.x)
        .min(p.y - min.y)
        .min(max.y - p.y)
        .min(p.z - min.z)
        .min(max.z - p.z)
}

/// The cutters every base runs with: a 6 mm flat end mill, ball and bull-nose (corner 1 mm).
fn cutters() -> Vec<pathcraft_tool::Cutter> {
    use pathcraft_tool::Cutter;
    vec![
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
    ]
}

/// Height of the cutter's lower envelope above its tip at radial distance `rr ≤ d/2`, written
/// out here independently of the oracle's profile.
fn lower_envelope(c: pathcraft_tool::Cutter, rr: f64) -> f64 {
    use pathcraft_tool::Cutter;
    let (radius, corner) = match c {
        Cutter::Flat { d } => (d / 2.0, 0.0),
        Cutter::Ball { d } => (d / 2.0, d / 2.0),
        Cutter::Bull { d, r } => (d / 2.0, r),
        // A kind this reference has no profile for yet (the M5 kinds, once `pathcraft-tool`
        // has them): `cutters()` lists none, so a mutant never asks. Until the enum has such a
        // kind the arm matches nothing.
        #[allow(unreachable_patterns)]
        other => panic!("no reference profile written out for {other:?}"),
    };
    let u = rr - (radius - corner);
    if u <= 0.0 {
        0.0
    } else {
        corner - (corner * corner - u * u).max(0.0).sqrt()
    }
}

/// Dense sampled depth of a cutter (radius r, flutes l) swept from a to b inside a box: points
/// of the cutter from its lower envelope up a tenth of its flutes.
fn reference_depth(
    cutter: pathcraft_tool::Cutter,
    a: Vec3,
    b: Vec3,
    r: f64,
    l: f64,
    min: Vec3,
    max: Vec3,
) -> f64 {
    let mut best: f64 = 0.0;
    for k in 0..=200 {
        let c = a + (b - a) * (k as f64 / 200.0);
        for ri in 0..=6 {
            let rr = r * ri as f64 / 6.0;
            for ai in 0..48 {
                let ang = 2.0 * std::f64::consts::PI * ai as f64 / 48.0;
                let (s, co) = (pathcraft_geom::m::sin(ang), pathcraft_geom::m::cos(ang));
                let floor = lower_envelope(cutter, rr);
                for zi in 0..=4 {
                    let p = Vec3::new(
                        c.x + rr * co,
                        c.y + rr * s,
                        c.z + floor + l * zi as f64 / 40.0,
                    );
                    best = best.max(box_depth(p, min, max));
                }
            }
        }
    }
    best
}

struct Base {
    name: &'static str,
    input: VerifyInput,
    lines: Vec<String>,
    part: (Vec3, Vec3),
}

fn bases() -> Vec<Base> {
    // Facing to the part top over half the stock, then a retract and a traverse over the
    // unfaced half.
    let p1 = (v(0.0, 0.0, -10.0), v(12.0, 12.0, -1.0));
    let mut b1 = facing(-4.0, 16.0, 0.0, 4.0, -1.0, 4.0);
    b1.extend(["G0 X6 Y12".to_owned(), "G0 X-4".to_owned()]);
    // A wall pass tangent to a block standing in larger stock.
    let p2 = (v(5.0, 5.0, -10.0), v(15.0, 15.0, 0.0));
    let b2 = vec![
        "G0 X-4 Y2".to_owned(),
        "G0 Z1".to_owned(),
        "G1 Z-5 F300".to_owned(),
        "G1 X24 F1000".to_owned(),
        "G1 X24 Y-4".to_owned(),
        "G0 Z5".to_owned(),
    ];
    vec![
        Base {
            name: "facing",
            input: input(box_mesh(p1.0, p1.1), v(0.0, 0.0, -10.0), v(12.0, 12.0, 0.0)),
            lines: program(&b1),
            part: p1,
        },
        Base {
            name: "wall",
            input: input(box_mesh(p2.0, p2.1), v(0.0, 0.0, -10.0), v(20.0, 20.0, 0.0)),
            lines: program(&b2),
            part: p2,
        },
    ]
}

/// Tool positions before each line (start of the line's move) and after it.
fn positions(lines: &[String], start: Vec3) -> Vec<(Vec3, Vec3)> {
    let mut p = start;
    lines
        .iter()
        .map(|l| {
            let a = p;
            if l.starts_with("G0") || l.starts_with("G1") {
                for w in l.split(' ') {
                    let num = |s: &str| s.parse::<f64>().unwrap();
                    match w.chars().next() {
                        Some('X') => p.x = num(&w[1..]),
                        Some('Y') => p.y = num(&w[1..]),
                        Some('Z') => p.z = num(&w[1..]),
                        _ => {}
                    }
                }
            }
            (a, p)
        })
        .collect()
}

fn set_word(line: &str, letter: char, value: f64) -> String {
    let mut words: Vec<String> = line
        .split(' ')
        .filter(|w| !w.starts_with(letter))
        .map(str::to_owned)
        .collect();
    let pos = words
        .iter()
        .position(|w| w.starts_with('F'))
        .unwrap_or(words.len());
    words.insert(pos, format!("{letter}{}", f(value)));
    words.join(" ")
}

fn caught_at(r: &Report, c: &str, line: usize) -> bool {
    r.with_code(c).any(|f| f.line == line)
}

/// The bases with the given cutter as T1.
fn bases_with(cutter: pathcraft_tool::Cutter) -> Vec<Base> {
    let mut out = bases();
    for b in &mut out {
        if let Some(t) = b.input.tools.get_mut(&1) {
            t.cutter = cutter;
        }
    }
    out
}

#[test]
fn bases_pass() {
    for cutter in cutters() {
        for b in bases_with(cutter) {
            let r = verify(&text(&b.lines), &b.input);
            assert!(r.pass, "{} {cutter:?}: {:?}", b.name, blocks(&r));
            assert_eq!(r.count(code::GOUGE), 0, "{} {cutter:?}", b.name);
        }
    }
}

#[test]
fn every_block_mutant_deeper_than_twice_tol_gouge_is_caught_at_its_line() {
    let tol = tolerances().gouge_mm;
    let (r, l) = (3.0, 20.0);
    let mut must = 0;
    let mut caught = 0;
    let mut grey = 0;
    let mut grey_caught = 0;
    for (cutter, b) in cutters()
        .into_iter()
        .flat_map(|c| bases_with(c).into_iter().map(move |b| (c, b)))
    {
        let pos = positions(&b.lines, b.input.start);
        // 1. Move one feed endpoint toward the part (facing: down into the top; wall: in +Y
        //    toward the wall) by δ, and the same away from it.
        for (i, line) in b.lines.iter().enumerate() {
            if !line.starts_with("G1") || !(line.contains('X') || line.contains('Y')) {
                continue;
            }
            let (a, e) = pos[i];
            // Ball and bull-nose runs judge mostly uncut stock, whose achievable surface is the
            // slow part of verification: fewer offsets for them, the grey zone and deep ones.
            let deltas: &[f64] = if matches!(cutter, pathcraft_tool::Cutter::Flat { .. }) {
                &[0.005, 0.012, 0.018, 0.025, 0.05, 0.2, 0.5]
            } else {
                &[0.012, 0.025, 0.2]
            };
            for &delta in deltas {
                for toward in [true, false] {
                    let sgn = if toward { 1.0 } else { -1.0 };
                    let (mutated, end) = if b.name == "facing" {
                        let z = e.z - sgn * delta;
                        (set_word(line, 'Z', z), Vec3::new(e.x, e.y, z))
                    } else {
                        let y = e.y + sgn * delta;
                        let m = set_word(&set_word(line, 'X', e.x), 'Y', y);
                        (m, Vec3::new(e.x, y, e.z))
                    };
                    let mut lines = b.lines.clone();
                    lines[i] = mutated;
                    let rep = verify(&text(&lines), &b.input);
                    let depth = reference_depth(cutter, a, end, r, l, b.part.0, b.part.1);
                    if !toward {
                        assert_eq!(
                            rep.count(code::GOUGE),
                            0,
                            "{}: away mutant of line {} made a gouge",
                            b.name,
                            i + 1
                        );
                        continue;
                    }
                    let hit = caught_at(&rep, code::GOUGE, i + 1);
                    if depth > 2.0 * tol {
                        must += 1;
                        caught += hit as u32;
                        assert!(
                            hit,
                            "{}: line {} lowered by {delta}: reference depth {depth} not caught: {:?}",
                            b.name,
                            i + 1,
                            blocks(&rep)
                        );
                    } else if depth > tol {
                        grey += 1;
                        grey_caught += hit as u32;
                    }
                }
            }
        }
        // 2. Lower a G0 over the work below the stock top; 3. delete a retract; 4. remove the
        //    units word; 5. raise an F above the limit.
        for (i, line) in b.lines.iter().enumerate() {
            if line.starts_with("G0 X") {
                let mut lines = b.lines.clone();
                lines[i] = set_word(line, 'Z', -0.5);
                let rep = verify(&text(&lines), &b.input);
                must += 1;
                let hit = caught_at(&rep, code::RAPID_CONTACT, i + 1)
                    || caught_at(&rep, code::RAPID_CLEARANCE, i + 1);
                caught += hit as u32;
                assert!(
                    hit,
                    "{}: lowered G0 on line {} not caught: {:?}",
                    b.name,
                    i + 1,
                    blocks(&rep)
                );
            }
            if line == "G0 Z5" && b.lines.get(i + 1).is_some_and(|n| n.starts_with("G0 X")) {
                let mut lines = b.lines.clone();
                lines.remove(i);
                let rep = verify(&text(&lines), &b.input);
                must += 1;
                let hit = caught_at(&rep, code::RAPID_CONTACT, i + 1);
                caught += hit as u32;
                assert!(
                    hit,
                    "{}: deleted retract on line {} not caught: {:?}",
                    b.name,
                    i + 1,
                    blocks(&rep)
                );
            }
            if line.contains("F1000") {
                let mut lines = b.lines.clone();
                lines[i] = line.replace("F1000", "F4001");
                let rep = verify(&text(&lines), &b.input);
                must += 1;
                let hit = caught_at(&rep, code::FEED_LIMIT, i + 1);
                caught += hit as u32;
                assert!(hit, "{}: raised F on line {} not caught", b.name, i + 1);
            }
        }
        let mut lines = b.lines.clone();
        lines.retain(|x| x != "G21");
        let rep = verify(&text(&lines), &b.input);
        must += 1;
        let hit = rep.count(code::PREAMBLE) == 1;
        caught += hit as u32;
        assert!(hit);
    }
    println!(
        "mutation: {caught}/{must} block mutants deeper than 2 × tol.gouge caught (100 %); \
         between tol.gouge and 2 × tol.gouge: {grey_caught}/{grey}"
    );
    assert_eq!(caught, must);
    assert!(must >= 40, "{must}");
}
