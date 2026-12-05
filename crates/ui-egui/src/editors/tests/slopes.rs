//! M2g.8, slope ranges shown (UI review 4, D77): a drop-cutter or waterline operation limited
//! to slopes says its range ("steeper than 45°") in its job tree row, its inspector and the 3D
//! view's legend; an operation without a limit says none.

use super::*;
use crate::labels::slope_range;

#[test]
fn a_slope_limit_reads_as_its_range() {
    let op = |kind: Value| json!({ "id": "f", "kind": kind });
    let cases = [
        (
            json!({ "dropcutter": { "slope": { "max_deg": 45 } } }),
            Some("flatter than 45°"),
        ),
        (
            json!({ "waterline": { "slope": { "min_deg": 45 } } }),
            Some("steeper than 45°"),
        ),
        (
            json!({ "waterline": { "slope": { "min_deg": 22.5, "max_deg": 60 } } }),
            Some("slopes 22.5° to 60°"),
        ),
        // The whole range, or no limit, is no range to show.
        (
            json!({ "dropcutter": { "slope": { "min_deg": 0, "max_deg": 90 } } }),
            None,
        ),
        (json!({ "dropcutter": { "stepover": 1 } }), None),
        (json!({ "waterline": {} }), None),
        // Other kinds have no slope limit.
        (json!({ "pocket": { "slope": { "min_deg": 45 } } }), None),
        // A value that is not a number is shown as it is.
        (
            json!({ "dropcutter": { "slope": { "min_deg": "steep" } } }),
            Some("steeper than \"steep\""),
        ),
    ];
    for (kind, want) in cases {
        assert_eq!(slope_range(&op(kind.clone())).as_deref(), want, "{kind}");
    }
}

#[test]
fn the_row_the_inspector_and_the_legend_show_the_range() {
    let mut h = solid_job();
    for (id, range) in [
        ("shallow", Some("flatter than 45°")),
        ("steep", Some("steeper than 45°")),
        ("rough", None),
    ] {
        let row = h
            .get_by_label(&format!("Operation {id}"))
            .value()
            .unwrap_or_default();
        let job = h.state().job().cloned().unwrap();
        let legend = crate::failed_view::legend_label(&job, id);
        match range {
            Some(r) => {
                assert!(row.contains(r), "{id}: row {row:?}");
                assert!(legend.ends_with(&format!(" · {r}")), "{id}: {legend:?}");
            }
            None => {
                assert!(!row.contains("than"), "{id}: row {row:?}");
                assert_eq!(legend, crate::simulation::op_label(&job, id));
            }
        }
        click(&mut h, &format!("Operation {id}"));
        let line = range.map(|r| format!("{}: {r}", crate::editors::SLOPES));
        match &line {
            Some(l) => {
                h.get_by_label(l);
            }
            None => assert!(
                h.query_by_label_contains(&format!("{}:", crate::editors::SLOPES))
                    .is_none(),
                "{id}"
            ),
        }
    }
    // A changed limit, once applied, changes the row.
    click(&mut h, "Operation shallow");
    type_into(&mut h, "Greatest slope (deg)", "30");
    click(&mut h, "Apply operation");
    let row = h
        .get_by_label("Operation shallow")
        .value()
        .unwrap_or_default();
    assert!(row.contains("flatter than 30°"), "{row:?}");
    h.get_by_label(&format!("{}: flatter than 30°", crate::editors::SLOPES));
}
