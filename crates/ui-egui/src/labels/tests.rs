use super::*;
use serde_json::json;
use std::collections::BTreeSet;

/// The job schema, generated from the job crate's types (the format itself).
fn schema() -> Value {
    serde_json::from_str(&pathcraft_job::schema::job()).unwrap_or(Value::Null)
}

/// The names of the variants of `$defs/<def>`: a string enum's values and consts, an externally
/// tagged variant's key, an internally tagged one's `kind`.
fn variants(schema: &Value, def: &str) -> BTreeSet<String> {
    let d = &schema["$defs"][def];
    let alts: Vec<&Value> = match d["oneOf"].as_array() {
        Some(a) => a.iter().collect(),
        None => vec![d],
    };
    let mut out = BTreeSet::new();
    for a in alts {
        if let Some(e) = a["enum"].as_array() {
            out.extend(e.iter().filter_map(Value::as_str).map(str::to_owned));
        } else if let Some(c) = a["const"].as_str() {
            out.insert(c.to_owned());
        } else if let Some(k) = a["properties"]["kind"]["const"].as_str() {
            out.insert(k.to_owned());
        } else if let Some(r) = a["required"].as_array() {
            out.extend(r.iter().filter_map(Value::as_str).map(str::to_owned));
        }
    }
    out
}

/// One test per enum the editors and lists show: every variant of the format has words, and
/// the table names no variant the format lacks. A variant added to the format fails here
/// until it has a label, so it never shows raw.
fn covers(table: &Table) {
    let s = schema();
    let want = variants(&s, table.def);
    assert!(
        !want.is_empty(),
        "{}: no such enum in the schema",
        table.def
    );
    let have: BTreeSet<String> = table.rows.iter().map(|(v, _)| (*v).to_owned()).collect();
    let missing: Vec<_> = want.difference(&have).collect();
    let extra: Vec<_> = have.difference(&want).collect();
    assert!(
        missing.is_empty(),
        "{}: no words for {missing:?}",
        table.def
    );
    assert!(
        extra.is_empty(),
        "{}: not in the format: {extra:?}",
        table.def
    );
    for (v, l) in table.rows {
        assert!(!l.trim().is_empty(), "{}: {v} has empty words", table.def);
        assert!(!l.contains('_'), "{}: {v} reads as a value: {l}", table.def);
    }
}

#[test]
fn every_operation_kind_has_words() {
    covers(&OP_KIND);
}

#[test]
fn every_coordinate_origin_has_words() {
    covers(&ORIGIN);
    covers(&CORNER_X);
    covers(&CORNER_Y);
    covers(&CORNER_Z);
}

#[test]
fn every_fixture_frame_has_words() {
    covers(&FIXTURE_FRAME);
}

#[test]
fn every_work_offset_has_words() {
    covers(&REGISTER);
}

#[test]
fn every_pattern_has_words() {
    covers(&PASS_PATTERN);
    covers(&AREA_PATTERN);
}

#[test]
fn every_cut_direction_and_profile_side_has_words() {
    covers(&DIRECTION);
    covers(&PROFILE_SIDE);
}

#[test]
fn every_drill_cycle_has_words() {
    covers(&CYCLE);
}

#[test]
fn every_entry_lead_and_retract_has_words() {
    covers(&ENTRY);
    covers(&LEAD);
    covers(&RETRACT);
}

#[test]
fn every_geometry_selection_has_words() {
    covers(&SELECTION);
}

#[test]
fn every_material_has_words() {
    covers(&MATERIAL);
}

#[test]
fn every_stock_shape_workholding_and_clearance_has_words() {
    covers(&STOCK_SHAPE);
    covers(&WORKHOLDING);
    covers(&CLEARANCE);
}

#[test]
fn every_cutter_has_words() {
    covers(&CUTTER);
}

#[test]
fn every_unit_and_part_format_has_words() {
    covers(&UNITS);
    covers(&PART_FORMAT);
}

#[test]
fn every_tool_axis_kind_has_words() {
    covers(&TOOL_AXIS);
}

/// Every table is in [`ALL`] once, so the list the editors draw from is the list tested.
#[test]
fn the_table_list_holds_every_table_once() {
    let names: BTreeSet<*const Table> = ALL.iter().map(|t| *t as *const Table).collect();
    assert_eq!(names.len(), ALL.len());
    for t in ALL {
        covers(t);
    }
}

/// The operation kinds read as the ribbon's Add buttons name them.
#[test]
fn operation_kinds_match_the_ribbons_names() {
    for (kind, button) in crate::ribbon::OP_KINDS {
        let words = op_kind(kind);
        let add = button.strip_prefix("Add ").unwrap_or(button);
        assert!(
            words.eq_ignore_ascii_case(add),
            "{kind}: {words} vs the ribbon's {button}"
        );
    }
    assert_eq!(op_kind("dropcutter"), "Raster finishing");
    assert_eq!(op_kind("zlevel"), "Z-level roughing");
    assert_eq!(op_name("finish", "dropcutter"), "finish · Raster finishing");
    // A kind from a newer file is shown as it is.
    assert_eq!(op_kind("broach"), "broach");
}

#[test]
fn a_value_without_words_is_shown_as_it_is() {
    assert_eq!(ORIGIN.text("stock_corner"), "Stock corner");
    assert_eq!(ORIGIN.text("somewhere_new"), "somewhere_new");
}

#[test]
fn the_tool_axis_reads_in_words_and_assumes_no_axis() {
    let t = |v: Value| tool_axis(Some(&v));
    assert_eq!(t(json!({ "fixed": [0.0, 0.0, 1.0] })), "Vertical (+Z)");
    assert_eq!(t(json!({ "fixed": [0, 0, -1] })), "Pointing down (−Z)");
    assert_eq!(t(json!({ "fixed": [1, 0, 0] })), "Horizontal (+X)");
    assert_eq!(t(json!({ "fixed": [0, -1, 0] })), "Horizontal (−Y)");
    assert_eq!(
        t(json!({ "fixed": [0.0, 0.6, 0.8] })),
        "Tilted along (0, 0.6, 0.8)"
    );
    assert_eq!(
        t(json!({ "indexed": { "joints": { "A": 90.0, "B": 0.0 } } })),
        "Indexed: A 90°, B 0°"
    );
    assert_eq!(
        t(json!({ "wrapped": { "joint": "A" } })),
        "Wrapped around joint A"
    );
    assert_eq!(
        t(json!({ "simultaneous": { "policy": "lead" } })),
        "Simultaneous (lead)"
    );
    // Absent: the format's default, said as such.
    assert_eq!(tool_axis(None), "Vertical (+Z), the default");
    // What no rule reads is shown as its JSON, never hidden.
    assert_eq!(t(json!({ "fixed": [0, 0] })), r#"{"fixed":[0,0]}"#);
    assert_eq!(t(json!({ "tilted": 3 })), r#"{"tilted":3}"#);
    // No JSON in the words of an axis the format defines.
    for v in [
        json!({ "fixed": [0.0, 0.0, 1.0] }),
        json!({ "fixed": [0.3, 0.4, 0.866] }),
    ] {
        assert!(!t(v.clone()).contains('{'), "{v}");
    }
}

#[test]
fn contours_are_numbered_from_one() {
    assert_eq!(contours(&[0]), "Contour 1");
    assert_eq!(contours(&[0, 3, 4]), "Contours 1, 4, 5");
    assert_eq!(contour_list(&[2]), "3");
    assert_eq!(contour_number(usize::MAX), usize::MAX);
}

#[test]
fn a_corner_reads_in_words() {
    assert_eq!(corner("min", "min", "top"), "top front left corner");
    assert_eq!(corner("max", "max", "bottom"), "bottom back right corner");
}
