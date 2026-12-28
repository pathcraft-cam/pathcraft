//! Test-only: a small G-code writer for the tests that run the oracle on linked pose chains,
//! since the post writes no `Simultaneous` block before M7.10. It is no post: it writes the
//! joint values `kin::ik` gives each move's pose and hints, on a machine with linear joints X,
//! Y, Z and the rotary joint A, and nothing outside the tests uses it.

use pathcraft_geom::m;
use pathcraft_ir::Item;
use pathcraft_ir::JointHint;
use pathcraft_ir::MoveKind;
use pathcraft_ir::Shape;
use pathcraft_kin::Chain;
use pathcraft_kin::Joints;
use pathcraft_strategy::PosePoint;

pub fn f3(x: f64) -> String {
    let s = format!("{x:.3}");
    if s == "-0.000" { "0.000".to_owned() } else { s }
}

/// The joint values of every move, written as G-code: G0 for rapids, G1 in units per minute
/// for moves that turn no joint, G93 inverse time (`F = f / L`, L the IR path's length) for
/// those that do. An arc that turns the joint is one line, which the controller's joint
/// interpolation follows exactly (architecture §12.1); this writer takes no other turning
/// move. `from` must stand at Z 30 with A at 0, where the program's preamble leaves it.
/// Returns the lines and the 1-based line of every item.
pub fn write(items: &[Item], from: &PosePoint, kin: &Chain) -> (Vec<String>, Vec<usize>) {
    let mut lines: Vec<String> = [
        "(PathCraft pose linking test)",
        "G21",
        "G17 G90 G91.1 G94",
        "G40 G80 G49",
        "G54",
        "G0 Z30",
        "G0 A0",
        "M3 S18000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let a = kin.index("A").expect("A");
    let (x, y, z) = (
        kin.index("X").expect("X"),
        kin.index("Y").expect("Y"),
        kin.index("Z").expect("Z"),
    );
    let n = kin.joints().len();
    let hints = |h: &[JointHint]| -> Vec<(usize, f64)> {
        h.iter().map(|h| (a, h.deg * m::PI / 180.0)).collect()
    };
    let mut q = pathcraft_kin::ik(kin, from.pose, &Joints(vec![0.0; n]), &hints(&from.hint))
        .expect("the start");
    let mut at = from.pose.p;
    let mut inverse = false;
    // The program's first rapid sets X and Y at the start's height (Z 30, above the
    // clearance cylinder), so the machine is known everywhere before the tool moves down.
    lines.push(format!("G0 X{} Y{}", f3(q.0[x]), f3(q.0[y])));
    let mut written: [Option<String>; 4] = [
        Some(f3(q.0[x])),
        Some(f3(q.0[y])),
        Some(f3(30.0)),
        Some(f3(0.0)),
    ];
    let mut item_lines = Vec::new();
    for item in items {
        let Item::Move(mv) = item else {
            item_lines.push(0);
            continue;
        };
        let next = pathcraft_kin::ik(kin, mv.to, &q, &hints(&mv.hint)).expect("a reachable pose");
        let turning = q.0[a] != next.0[a];
        match mv.shape {
            Shape::Line => assert!(
                !turning || mv.kind == MoveKind::Rapid && (q.0[a] - next.0[a]).abs() < 1e-6,
                "this writer takes no straight turning move"
            ),
            Shape::Arc { normal, .. } => assert!(
                turning
                    && kin.joints().get(a).is_some_and(
                        |j| normal.approx_eq(j.dir, 0.0) || normal.approx_eq(-j.dir, 0.0)
                    ),
                "this writer takes arcs about the joint's line only"
            ),
        }
        // Only the words that change, as a post writes them; X and Y are unknown until written
        // (the program's start sets only Z and A).
        let values = [
            ('X', next.0[x]),
            ('Y', next.0[y]),
            ('Z', next.0[z]),
            ('A', next.0[a] * 180.0 / m::PI),
        ];
        let words: Vec<String> = values
            .iter()
            .zip(written.iter_mut())
            .filter_map(|(&(l, x), w)| {
                let text = f3(x);
                (w.as_deref() != Some(text.as_str())).then(|| {
                    *w = Some(text.clone());
                    format!("{l}{text}")
                })
            })
            .collect();
        let words = words.join(" ");
        let line = match mv.kind {
            MoveKind::Rapid => format!("G0 {words}"),
            MoveKind::Feed { f, .. } if turning => {
                let length = match mv.shape {
                    Shape::Line => (mv.to.p - at).length(),
                    Shape::Arc { center, normal, .. } => {
                        let n = normal.get();
                        let w = at - center;
                        let r = (w - n * w.dot(n)).length();
                        let sweep = (next.0[a] - q.0[a]).abs();
                        let rise = (mv.to.p - at).dot(n);
                        (sweep * r * sweep * r + rise * rise).sqrt()
                    }
                };
                let mode = if inverse { "" } else { "G93 " };
                inverse = true;
                format!("{mode}G1 {words} F{}", f3(f / length))
            }
            MoveKind::Feed { f, .. } => {
                let mode = if inverse { "G94 " } else { "" };
                inverse = false;
                format!("{mode}G1 {words} F{}", f3(f))
            }
            MoveKind::Beam { .. } => panic!("no beam here"),
        };
        if inverse && mv.kind == MoveKind::Rapid {
            lines.push("G94".to_owned());
            inverse = false;
        }
        lines.push(line);
        item_lines.push(lines.len());
        q = next;
        at = mv.to.p;
    }
    if inverse {
        lines.push("G94".to_owned());
    }
    lines.extend(["M5", "M9", "M30"].iter().map(|s| s.to_string()));
    (lines, item_lines)
}
