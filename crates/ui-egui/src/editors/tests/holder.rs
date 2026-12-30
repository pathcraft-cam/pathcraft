//! M2n.4, the tool holder in the job's tool editor: the holder's sections are fields of the
//! tool, a tool made in the app with a holder is checked with it (the oracle's
//! `holder_contact`, D118), a tool without sections is as it was, and the validator's
//! problems land beside the section's fields when one is left.

use super::*;
use crate::units::Units;

/// The job's first tool as the job holds it.
fn tool(h: &Harness<'_, Shell>) -> Value {
    h.state().job().unwrap()["tools"][0]["tool"].clone()
}

/// How many `holder_contact` findings the selected setup's verification has.
fn holder_contacts(h: &Harness<'_, Shell>) -> usize {
    let report = h.state().verify_report().expect("the setup is calculated");
    report
        .findings
        .iter()
        .filter(|f| f.code == "holder_contact")
        .count()
}

/// Opens flat6's editor with its Advanced fields shown.
fn open_holder(h: &mut Harness<'_, Shell>) {
    click(h, "Job");
    click(h, "Tool flat6");
    if !shown(h, "Add holder section") {
        click(h, "Advanced tool fields");
    }
}

/// Leaves the field typed in; the check runs in that frame, and the next draws its marks.
fn leave(h: &mut Harness<'_, Shell>) {
    Script::new(h).leave();
    h.run();
}

/// A 20 × 16 mm rectangle, drawn in code: a pocket of a few rings, so that the oracle's holder
/// check, which costs by the holder's area along every cut, stays a matter of seconds.
const SMALL_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="16mm" viewBox="0 0 20 16"><rect x="0" y="0" width="20" height="16"/></svg>"#;
const SMALL_PATH: &str = crate::abs!("/w/small.svg");

/// The pocket job ([`crate::harness::build_pocket_job`]) over [`SMALL_SVG`].
fn small_pocket_job() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(SMALL_PATH.to_owned(), SMALL_SVG.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), SMALL_PATH).unwrap();
    h
}

/// The pocket job's tool has no holder: nothing of one is written, and its program passes
/// with no holder finding. With a short stickout and a wide holder typed into its editor, the
/// same pocket (4 mm deep) brings the holder 1 mm into the stock beside it, and verification
/// reports the holder.
#[test]
fn a_holder_made_in_the_editor_is_checked_by_verification() {
    let mut h = small_pocket_job();
    assert!(tool(&h).get("holder").is_none());
    click(&mut h, "Calculate all");
    assert_eq!(
        h.state().verify_report().unwrap().pass,
        Some(true),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(holder_contacts(&h), 0);

    // A tool without sections stays one: applying another value writes no holder.
    open_holder(&mut h);
    // (A neck narrower than the cutter: the pocket is deeper than these flutes.)
    type_into(&mut h, "Flute length (mm)", "3");
    type_into(&mut h, "Shank diameter (mm)", "4");
    type_into(&mut h, "Stickout (mm)", "3");
    click(&mut h, "Apply tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    assert!(tool(&h).get("holder").is_none());
    click(&mut h, "Calculate all");
    assert_eq!(holder_contacts(&h), 0);

    // The holder: one cylinder of 6.5 mm, just wider than the cutter from the stickout up.
    open_holder(&mut h);
    click(&mut h, "Add holder section");
    for (label, text) in [
        ("Section bottom (mm)", "3"),
        ("Section top (mm)", "15"),
        ("Bottom diameter (mm)", "6.5"),
        ("Top diameter (mm)", "6.5"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, "Apply tool");
    assert!(
        h.state().problem_lines().is_empty(),
        "{:?}",
        h.state().problem_lines()
    );
    assert_eq!(
        tool(&h)["holder"],
        json!([{ "z0": 3.0, "z1": 15.0, "d0": 6.5, "d1": 6.5 }])
    );
    click(&mut h, "Calculate all");
    let report = h.state().verify_report().unwrap();
    assert_eq!(report.pass, Some(false));
    assert!(holder_contacts(&h) > 0, "{:?}", report.findings);

    // The section removed: the tool is one without a holder again.
    open_holder(&mut h);
    click(&mut h, "Remove holder section 1");
    click(&mut h, "Apply tool");
    assert!(tool(&h).get("holder").is_none());
    click(&mut h, "Calculate all");
    assert_eq!(holder_contacts(&h), 0);
}

/// A section's numbers are required and have no default; what the tool format refuses is
/// marked beside the section's field once it is left, before anything is applied.
#[test]
fn a_bad_section_is_marked_on_leaving_its_field() {
    let mut h = pocket_job();
    open_holder(&mut h);
    click(&mut h, "Add holder section");
    for label in [
        "Section bottom (mm)",
        "Section top (mm)",
        "Bottom diameter (mm)",
        "Top diameter (mm)",
    ] {
        assert_eq!(
            h.get_by_label(label).value().as_deref(),
            Some(""),
            "{label}"
        );
    }
    // Nothing typed: Apply names the empty fields and sends nothing.
    let before = tool(&h);
    click(&mut h, "Apply tool");
    assert_eq!(tool(&h), before);
    assert_eq!(h.query_all_by_label_contains("⚠ required").count(), 4);

    // Below the stickout (30 mm): the validator's words under the field on leaving it.
    for (label, text) in [
        ("Section top (mm)", "40"),
        ("Bottom diameter (mm)", "20"),
        ("Top diameter (mm)", "20"),
        ("Section bottom (mm)", "10"),
    ] {
        // A field put right loses its mark when it is left, which moves the rows under it.
        type_into(&mut h, label, text);
        leave(&mut h);
    }
    h.get_by_label_contains("⚠ 10 lies below the previous section or the stickout 30");
    assert_eq!(tool(&h), before);
    // A top that is not above its bottom.
    type_into(&mut h, "Section bottom (mm)", "40");
    leave(&mut h);
    h.get_by_label_contains("⚠ 40 must lie above z0 40");
    // A diameter of 0.
    type_into(&mut h, "Section bottom (mm)", "30");
    leave(&mut h);
    type_into(&mut h, "Top diameter (mm)", "0");
    leave(&mut h);
    h.get_by_label_contains("⚠ must be a finite number above 0, is 0");
    // Put right, it applies.
    type_into(&mut h, "Top diameter (mm)", "25");
    leave(&mut h);
    assert_eq!(h.query_all_by_label_contains("⚠").count(), 0);
    click(&mut h, "Apply tool");
    assert_eq!(
        tool(&h)["holder"],
        json!([{ "z0": 30.0, "z1": 40.0, "d0": 20.0, "d1": 25.0 }])
    );
}

/// The sections are lengths: in inches they are shown and typed in inches and written in mm.
#[test]
fn the_sections_are_in_the_display_unit() {
    let mut h = pocket_job();
    open_holder(&mut h);
    click(&mut h, "Add holder section");
    for (label, text) in [
        ("Section bottom (mm)", "38.1"),
        ("Section top (mm)", "50.8"),
        ("Bottom diameter (mm)", "25.4"),
        ("Top diameter (mm)", "25.4"),
    ] {
        type_into(&mut h, label, text);
    }
    click(&mut h, "Apply tool");
    let mut s = Script::new(&mut h);
    s.click("Job");
    s.click(crate::prefs::PREFERENCES);
    s.click(&crate::prefs::groups::group_label(
        crate::prefs::groups::Group::Units,
    ));
    s.choose(crate::prefs::UNITS, Units::Inch.text());
    s.click(crate::prefs::APPLY);
    open_holder(&mut h);
    assert_eq!(
        h.get_by_label("Section bottom (in)").value().as_deref(),
        Some("1.5")
    );
    type_into(&mut h, "Section top (in)", "2.5");
    click(&mut h, "Apply tool");
    assert_eq!(
        tool(&h)["holder"],
        json!([{ "z0": 38.1, "z1": 63.5, "d0": 25.4, "d1": 25.4 }])
    );
}
