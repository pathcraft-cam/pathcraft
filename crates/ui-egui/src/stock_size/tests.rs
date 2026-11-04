//! The arithmetic of the stock by its size (M2c.3): sizes and placement to the box's sides,
//! and a loaded box back to its placement.

use super::*;

/// The pocket job's drawing in the job frame: 60 × 40 mm, moved by (10, 10, 15).
const PLATE: Bounds = Bounds {
    min: [10.0, 10.0, 15.0],
    max: [70.0, 50.0, 15.0],
};

fn part(i: usize) -> (f64, f64) {
    (PLATE.min[i], PLATE.max[i])
}

/// Each placement puts the part's side (or middle) on the stock's, exactly.
#[test]
fn a_size_and_a_placement_give_the_sides_exactly() {
    // The default (centred, the part's top on the stock's top) gives the corpus box.
    let sides: Vec<(f64, f64)> = (0..3)
        .map(|i| span([80.0, 60.0, 15.0][i], DEFAULT[i], part(i), 0.0))
        .collect();
    assert_eq!(sides, [(0.0, 80.0), (0.0, 60.0), (0.0, 15.0)]);
    assert_eq!(span(100.0, At::Min, part(0), 0.0), (10.0, 110.0));
    assert_eq!(span(100.0, At::Max, part(0), 0.0), (-30.0, 70.0));
    assert_eq!(span(15.0, At::Min, part(2), 0.0), (15.0, 30.0));
    assert_eq!(span(15.0, At::Centre, part(2), 0.0), (7.5, 22.5));
    // Custom keeps the low side.
    assert_eq!(span(12.0, At::Custom, part(0), -3.25), (-3.25, 8.75));
    // A side is on the grid: no float noise in the job file, never -0.
    assert_eq!(span(0.3, At::Centre, (0.1, 0.2), 0.0), (0.0, 0.3));
    let (lo, _) = span(10.0, At::Max, (0.0, 10.0), 0.0);
    assert!(lo == 0.0 && lo.is_sign_positive());
    // A size not above 0 leaves the high side at or below the low one: the validator's case.
    let (lo, hi) = span(-5.0, At::Max, part(2), 0.0);
    assert!(hi <= lo);
}

/// A loaded box shows the placement it has, the default first when several match, and
/// custom when it has none.
#[test]
fn a_loaded_box_shows_its_placement() {
    let at = |lo: f64, hi: f64, i: usize| placement_of((lo, hi), part(i), i);
    assert_eq!(at(0.0, 80.0, 0), At::Centre);
    assert_eq!(at(10.0, 90.0, 0), At::Min);
    assert_eq!(at(-10.0, 70.0, 0), At::Max);
    assert_eq!(at(0.0, 15.0, 2), At::Max);
    assert_eq!(at(15.0, 30.0, 2), At::Min);
    assert_eq!(at(3.0, 77.0, 0), At::Centre);
    assert_eq!(at(1.0, 90.0, 0), At::Custom);
    // Within MATCH, not past it.
    assert_eq!(at(10.0 + MATCH / 2.0, 90.0, 0), At::Min);
    assert_eq!(at(10.0 + 3.0 * MATCH, 90.0, 0), At::Custom);
    // A stock as long as the part: every placement matches, the default is shown.
    assert_eq!(at(10.0, 70.0, 0), At::Centre);
    assert_eq!(placement_of((15.0, 15.0), part(2), 2), At::Max);
}

/// Names, choices and words of the placements.
#[test]
fn placements_have_names_and_words() {
    for a in [At::Min, At::Centre, At::Max, At::Custom] {
        assert_eq!(At::from_name(a.name()), Some(a));
    }
    assert_eq!(At::from_name(""), None);
    assert_eq!(At::choices(2)[0], At::Max);
    let words: Vec<&str> = (0..3)
        .flat_map(|i| At::choices(i).map(|a| a.words(i)))
        .collect();
    assert_eq!(
        words,
        [
            "Left side",
            "Centred",
            "Right side",
            "Front side",
            "Centred",
            "Back side",
            "Top face",
            "Centred",
            "Bottom face"
        ]
    );
}

/// Sizes are shown on the grid in their shortest form; corners read only as three finite
/// numbers each.
#[test]
fn sizes_and_corners_read_and_show() {
    assert_eq!(size_text(80.0), "80");
    assert_eq!(size_text(80.000_000_000_01), "80");
    assert_eq!(size_text(12.5), "12.5");
    assert_eq!(size_text(-5.0), "-5");
    let b = serde_json::json!({ "min": [0, 0, 0], "max": [80, 60.5, 15] });
    assert_eq!(
        corners(Some(&b)),
        Some(([0.0, 0.0, 0.0], [80.0, 60.5, 15.0]))
    );
    for bad in [
        serde_json::json!({}),
        serde_json::json!({ "min": [0, 0], "max": [1, 1, 1] }),
        serde_json::json!({ "min": [0, 0, "a"], "max": [1, 1, 1] }),
    ] {
        assert_eq!(corners(Some(&bad)), None, "{bad}");
    }
    assert_eq!(corners(None), None);
}
