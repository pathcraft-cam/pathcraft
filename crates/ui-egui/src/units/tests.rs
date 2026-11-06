//! M2c.5: the display units' conversion and formatting.

use super::*;
use crate::form::Field;

#[test]
fn an_inch_is_25_4_mm_exactly() {
    assert_eq!(MM_PER_INCH, 25.4);
    assert_eq!(Units::Inch.to_mm(0.25), 6.35);
    assert_eq!(Units::Inch.to_mm(1.0), 25.4);
    assert_eq!(Units::Inch.to_mm(-0.125), -3.175);
    assert_eq!(Units::Mm.to_mm(6.35), 6.35);
    // Unrounded: a typed value is sent as × 25.4 gives it.
    assert_eq!(Units::Inch.to_mm(0.2362), 0.2362 * 25.4);
    assert_eq!(Units::Inch.from_mm(25.4), 1.0);
}

#[test]
fn lengths_show_in_three_or_four_decimals_trimmed() {
    assert_eq!(Units::Mm.num(6.0), "6");
    assert_eq!(Units::Mm.num(1.5876), "1.588");
    assert_eq!(Units::Inch.num(6.0), "0.2362");
    assert_eq!(Units::Inch.num(6.35), "0.25");
    assert_eq!(Units::Inch.num(25.4), "1");
    assert_eq!(Units::Inch.num(-0.0001), "0");
    assert_eq!(Units::Inch.num(f64::NAN), "NaN");
    assert_eq!(Units::Mm.len(4.0), "4 mm");
    assert_eq!(Units::Inch.len(4.0), "0.1575 in");
    assert_eq!(Units::Mm.feed_text(1000.0), "1000 mm/min");
    assert_eq!(Units::Inch.feed_text(1016.0), "40 in/min");
    // Whole numbers keep their zeros.
    assert_eq!(trimmed(100.0, 0), "100");
    assert_eq!(trimmed(100.0, 4), "100");
}

#[test]
fn labels_name_the_units_shown() {
    let u = Units::Inch;
    assert_eq!(u.label("Cut feed (mm/min)"), "Cut feed (in/min)");
    assert_eq!(u.label("Bottom (mm)"), "Bottom (in)");
    assert_eq!(u.label("Spindle (rpm)"), "Spindle (rpm)");
    assert_eq!(u.label("Helix angle (deg)"), "Helix angle (deg)");
    assert_eq!(u.label("Stepover (× Ø)"), "Stepover (× Ø)");
    assert_eq!(u.label("Tool name"), "Tool name");
    assert_eq!(Units::Mm.label("Bottom (mm)"), "Bottom (mm)");
    assert_eq!(to_mm_factor(Some("in")), Some(25.4));
    assert_eq!(to_mm_factor(Some("in/min")), Some(25.4));
    assert_eq!(to_mm_factor(Some("mm")), Some(1.0));
    assert_eq!(to_mm_factor(Some("rpm")), None);
    assert_eq!(to_mm_factor(None), None);
}

#[test]
fn the_preference_values_are_the_job_formats_words() {
    for u in Units::ALL {
        assert_eq!(Units::of_key(u.key()), Some(u));
    }
    assert_eq!(Units::of_key("in"), None);
    assert_eq!(Units::of_key("MM"), None);
    assert_eq!(Units::default(), Units::Mm);
}

/// Localising rewrites a length's label and its second unit, in nested fields too, and leaves
/// the other fields and the mm display alone.
#[test]
fn localise_converts_labels_and_second_units() {
    let fields = vec![
        Field::num("Stepover (× Ø)", "/a").also(6.0, "mm"),
        Field::num("Stepover (mm)", "/b").also(1.0 / 6.0, "× Ø"),
        Field::section("Feeds", vec![Field::num("Cut feed (mm/min)", "/c")]),
        Field::num("Spindle (rpm)", "/d"),
    ];
    assert_eq!(
        format!("{:?}", localise(&fields, Units::Mm)),
        format!("{fields:?}")
    );
    let inch = localise(&fields, Units::Inch);
    // 0.4 × 6 mm = 2.4 mm = 0.0945 in.
    let a = inch[0].also.unwrap();
    assert_eq!(a.unit, "in");
    assert_eq!(a.text("0.4", "× Ø").as_deref(), Some("0.4 × Ø = 0.0945 in"));
    // 0.1 in = 2.54 mm = 0.4233 × 6 mm.
    assert_eq!(inch[1].label, "Stepover (in)");
    let b = inch[1].also.unwrap();
    assert_eq!(b.unit, "× Ø");
    assert_eq!(b.text("0.1", "in").as_deref(), Some("0.1 in = 0.423 × Ø"));
    let crate::form::Kind::Section { fields: inner, .. } = &inch[2].kind else {
        panic!("a section");
    };
    assert_eq!(inner[0].label, "Cut feed (in/min)");
    assert_eq!(inch[3].label, "Spindle (rpm)");
}
