//! Isolation passes (roadmap M5.9): loops around the copper at the cut's width at the depth,
//! further passes a step apart, gaps narrower than the width reported, the width reported with
//! its depth, a cone's chains leaving their cut at feed; and the errors.

use super::tests::ctx;
use super::tests::rect;
use super::*;
use crate::plan;
use pathcraft_geom::Vec3;
use pathcraft_job::Isolation;
use pathcraft_job::OpKind;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

/// A 30° V-bit with a 0.1 mm tip on a 3.175 mm body.
fn vbit() -> Tool {
    Tool {
        number: 1,
        name: "30° V-bit".into(),
        cutter: Cutter::Vbit {
            d: 3.175,
            angle: 30.0,
            tip_d: 0.1,
        },
        measured_d: None,
        flute_length: 6.0,
        shank_d: 3.175,
        stickout: 20.0,
        gauge_length: 50.0,
        flutes: 1,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

fn isolation(passes: u32, overlap: f64) -> OpKind {
    OpKind::Profile(Profile {
        isolation: Some(Isolation { passes, overlap }),
        ..Profile::default()
    })
}

/// `curves` cut 0.1 mm deep with `tool`.
fn board(curves: Vec<Polyline>, tool: Tool) -> Context {
    let mut c = ctx(curves);
    c.tool = tool;
    c.heights.bottom = Some(-0.1);
    c
}

/// How far `p` lies outside the rectangle `[x0, x1] x [y0, y1]`.
fn outside(p: Vec3, [x0, y0, x1, y1]: [f64; 4]) -> f64 {
    let dx = (x0 - p.x).max(p.x - x1).max(0.0);
    let dy = (y0 - p.y).max(p.y - y1).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// The width a 30° V-bit with a 0.1 mm tip cuts 0.1 mm deep.
fn width() -> f64 {
    0.1 + 2.0 * 0.1 * pathcraft_geom::m::tan(pathcraft_geom::m::deg_to_rad(15.0))
}

/// Two passes with 40 % overlap around one pad: the first loop's centre half the width from
/// the pad, the second 0.6 of a width further out; each chain at the depth, ending straight up
/// to the top (a cone in its cut); the width and its depth reported.
#[test]
fn passes_run_a_step_apart_around_the_copper() {
    let pad = [10.0, 5.0, 14.0, 9.0];
    let c = board(vec![rect(10.0, 5.0, 14.0, 9.0)], vbit());
    let p = plan(&isolation(2, 0.4), &c).unwrap();
    let w = width();
    let chains = &p.toolpath.chains;
    assert_eq!(chains.len(), 2, "one level, two loops");
    for (k, ch) in chains.iter().enumerate() {
        let want = w / 2.0 + crate::WALL_MARGIN + k as f64 * 0.6 * w;
        let (last, cut) = ch.points.split_last().unwrap();
        // Straight up out of the cut, at feed, to the top.
        assert!((last.z - 0.0).abs() < 1e-9, "{last:?}");
        for q in cut {
            assert!((q.z + 0.1).abs() < 1e-9, "{q:?}");
            assert!((outside(*q, pad) - want).abs() < 1e-6, "pass {k}: {q:?}");
        }
    }
    let note = p
        .diagnostics
        .iter()
        .find(|d| d.code == code::CUT_WIDTH)
        .unwrap();
    assert_eq!(
        note.pointer,
        "/setups/0/operations/0/kind/profile/isolation"
    );
    assert!(note.message.contains("0.1 mm deep"), "{}", note.message);
    assert!(
        note.message
            .contains(&format!("{} mm wide", crate::engrave::mm(w))),
        "{}",
        note.message
    );
    assert!(note.message.contains("2 passes"), "{}", note.message);
}

/// A gap between two pads narrower than the cut is not cut: an `unreachable` warning with its
/// place, never dropped silently; a wide gap gives none.
#[test]
fn a_gap_narrower_than_the_cut_is_reported() {
    let w = width();
    let narrow = board(
        vec![rect(0.0, 0.0, 4.0, 4.0), rect(4.0 + w / 2.0, 0.0, 8.0, 4.0)],
        vbit(),
    );
    let p = plan(&isolation(1, 0.0), &narrow).unwrap();
    let gap = p
        .diagnostics
        .iter()
        .find(|d| d.code == code::UNREACHABLE)
        .unwrap_or_else(|| panic!("{:?}", p.diagnostics));
    assert_eq!(gap.severity, Severity::Warning);
    assert!(gap.message.contains('('), "a place: {}", gap.message);

    let wide = board(
        vec![rect(0.0, 0.0, 4.0, 4.0), rect(4.0 + 3.0 * w, 0.0, 8.0, 4.0)],
        vbit(),
    );
    let p = plan(&isolation(1, 0.0), &wide).unwrap();
    assert!(
        !p.diagnostics.iter().any(|d| d.code == code::UNREACHABLE),
        "{:?}",
        p.diagnostics
    );
}

/// A flat end mill isolates at its diameter and leaves its chains at the depth; without
/// `isolation` profile still cuts with a flat end mill only.
#[test]
fn a_flat_end_mill_isolates_at_its_diameter() {
    let c = board(vec![rect(10.0, 5.0, 14.0, 9.0)], super::tests::tool(0.8));
    let p = plan(&isolation(1, 0.0), &c).unwrap();
    for q in &p.toolpath.chains[0].points {
        assert!((q.z + 0.1).abs() < 1e-9, "no lift-out: {q:?}");
        let d = outside(*q, [10.0, 5.0, 14.0, 9.0]);
        assert!((d - 0.4 - crate::WALL_MARGIN).abs() < 1e-6, "{q:?}");
    }
    let plain = OpKind::Profile(Profile::default());
    let e = plan(&plain, &board(vec![rect(0.0, 0.0, 4.0, 4.0)], vbit())).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/tool");
}

/// Each wrong field is an error at it: an inside or on profile, a pass count or overlap out of
/// range, a ball end mill.
#[test]
fn wrong_isolation_fields_are_errors_at_them() {
    let c = || board(vec![rect(0.0, 0.0, 4.0, 4.0)], vbit());
    let at = "/setups/0/operations/0/kind/profile/isolation";
    for side in [ProfileSide::Inside, ProfileSide::On] {
        let k = OpKind::Profile(Profile {
            side,
            isolation: Some(Isolation {
                passes: 1,
                overlap: 0.0,
            }),
            ..Profile::default()
        });
        let e = plan(&k, &c()).unwrap_err();
        assert_eq!((e.code, e.pointer.as_str()), (code::INVALID_VALUE, at));
    }
    for (passes, overlap, field) in [
        (0, 0.0, "/passes"),
        (17, 0.0, "/passes"),
        (2, 1.0, "/overlap"),
        (2, -0.1, "/overlap"),
        (2, f64::NAN, "/overlap"),
    ] {
        let e = plan(&isolation(passes, overlap), &c()).unwrap_err();
        assert_eq!(e.code, code::INVALID_VALUE);
        assert_eq!(e.pointer, format!("{at}{field}"));
    }
    let mut ball = c();
    ball.tool.cutter = Cutter::Ball { d: 1.0 };
    let e = plan(&isolation(1, 0.0), &ball).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
}

/// The lead's review of M5.9 (B2): with `heights.top` below the stock top, a cone's width was
/// taken there, narrower than where it meets the copper at the stock top, and it cut 0.0124 mm
/// into the pad. Such a top is `unsupported` for a V-bit (and an engraver); the stock top
/// itself, given, is fine, and a flat end mill, as wide at any height, may have another top.
#[test]
fn a_cone_isolates_only_from_the_stock_top() {
    let mut c = board(vec![rect(10.0, 5.0, 14.0, 9.0)], vbit());
    c.heights.top = Some(-0.05);
    c.heights.bottom = Some(-0.15);
    let e = plan(&isolation(1, 0.0), &c).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert_eq!(e.pointer, "/setups/0/operations/0/heights/top");
    c.heights.top = Some(0.0);
    plan(&isolation(1, 0.0), &c).unwrap();
    let mut flat = board(vec![rect(10.0, 5.0, 14.0, 9.0)], super::tests::tool(0.8));
    flat.heights.top = Some(-0.05);
    flat.heights.bottom = Some(-0.15);
    plan(&isolation(1, 0.0), &flat).unwrap();
}
