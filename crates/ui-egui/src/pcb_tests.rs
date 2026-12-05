//! The PCB board preset (M5.9, `crate::pcb`): it fills the stock's size and material in the
//! stock editor, form-local, and a new profile on the PCB stock starts as isolation with a
//! bottom through the copper, in its fields.

use crate::Shell;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::pcb::*;
use crate::view3d::playback_tests::shell_with;
use serde_json::json;

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

#[test]
fn the_preset_reads_its_fields_and_works_out_the_depth() {
    let p = Preset {
        length: "50".into(),
        width: "30".into(),
        ..Preset::default()
    };
    assert_eq!(
        read(&p),
        Ok(([50.0, 30.0, DEFAULT_THICKNESS], DEFAULT_COPPER))
    );
    for bad in [
        Preset {
            length: "x".into(),
            ..Preset::default()
        },
        Preset {
            width: "-1".into(),
            ..Preset::default()
        },
        Preset {
            copper: "2".into(),
            ..Preset::default()
        },
        Preset {
            thickness: "inf".into(),
            ..Preset::default()
        },
    ] {
        assert!(read(&bad).is_err(), "{bad:?}");
    }
    // The bottom is measured from the stock top in the workpiece frame, whichever the
    // origin's z (the lead's review): on the top, in the middle, on the bottom of a 1.6 mm
    // board.
    assert_eq!(isolation_depth(0.035), 0.085);
    for (stock_top, bottom) in [(0.0, -0.085), (0.8, 0.715), (1.6, 1.515)] {
        assert_eq!(isolation_bottom(stock_top, 0.035), bottom);
    }
    assert_eq!(
        profile_template(&json!("aluminium"), Some(0.035), Some(0.0)),
        None
    );
    assert_eq!(profile_template(&json!("pcb"), None, Some(0.0)), None);
    let iso = json!({ "isolation": { "passes": 2, "overlap": 0.4 } });
    assert_eq!(
        profile_template(&json!("pcb"), Some(0.07), Some(0.0)),
        Some((iso.clone(), Some(json!({ "bottom": -0.12 }))))
    );
    assert_eq!(
        profile_template(&json!("pcb"), Some(0.07), Some(1.6)),
        Some((iso.clone(), Some(json!({ "bottom": 1.48 }))))
    );
    // The stock top not known: isolation, and no bottom to guess.
    assert_eq!(
        profile_template(&json!("pcb"), Some(0.07), None),
        Some((iso, None))
    );
}

/// *Use PCB board* in the job's properties fills the stock's size and material and sends
/// nothing; *Apply* sends them. A new profile then starts as isolation, its bottom through the
/// copper in its field.
#[test]
fn the_preset_fills_the_stock_and_seeds_an_isolation() {
    let stl = crate::tests::box_stl();
    let mut h = shell_with(crate::tests::facing_job(&stl));
    click(&mut h, "Properties of top");
    click(&mut h, PCB_BOARD);
    Script::new(&mut h).type_into(BOARD_LENGTH, "50");
    Script::new(&mut h).type_into(BOARD_WIDTH, "30");
    let from = h.state().log().len();
    click(&mut h, USE_PCB_BOARD);
    assert!(
        h.state().log()[from..]
            .iter()
            .all(|r| crate::actions::READS.contains(&r.id.as_str())),
        "form-local"
    );
    assert_eq!(h.state().pcb_copper(), Some(DEFAULT_COPPER));
    click(&mut h, crate::editors::APPLY_PROPERTIES);
    let job = h.state().job().unwrap().clone();
    let stock = &job["setups"][0]["stock"];
    assert_eq!(stock["material"], "pcb");
    let b = &stock["shape"]["box"];
    let size: Vec<f64> = (0..3)
        .map(|i| b["max"][i].as_f64().unwrap() - b["min"][i].as_f64().unwrap())
        .collect();
    for (got, want) in size.iter().zip([50.0, 30.0, DEFAULT_THICKNESS]) {
        assert!((got - want).abs() < 1e-9, "{size:?}");
    }

    // A new profile on the PCB stock: isolation ticked, two passes, the bottom through the
    // copper; all of it in its fields.
    click(&mut h, "Toolpaths");
    click(&mut h, "Add profile");
    let form = h.state().ws.forms.get("new-op").cloned().unwrap();
    assert_eq!(
        form.values
            .get("/kind/profile/isolation#")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        form.values
            .get("/kind/profile/isolation/passes")
            .map(String::as_str),
        Some("2")
    );
    assert_eq!(
        form.values.get("/heights/bottom").map(String::as_str),
        Some("-0.085")
    );
    h.get_by_label_contains("PCB board: isolation passes, 0.085 mm deep");
    // The Isolation group's fields are shown.
    h.get_by_label("Passes");
    assert!(
        !h.get_by_label("Overlap (× Ø)")
            .accesskit_node()
            .is_disabled()
    );
}

/// With the origin on the stock's bottom, a new isolation's bottom is the board's top less the
/// depth: 1.515 on a 1.6 mm board, not −0.085 (which would cut through it).
#[test]
fn the_seeded_bottom_follows_the_origin() {
    let stl = crate::tests::box_stl();
    let mut job = crate::tests::facing_job(&stl);
    job["setups"][0]["stock"]["material"] = json!("pcb");
    job["setups"][0]["stock"]["shape"] =
        json!({ "box": { "min": [-10, -10, 0], "max": [60, 60, 1.6] } });
    job["setups"][0]["wcs"]["origin"]["stock_corner"]["z"] = json!("bottom");
    let mut h = shell_with(job);
    h.state_mut().ws.pcb_copper = Some(0.035);
    click(&mut h, "Toolpaths");
    click(&mut h, "Add profile");
    let form = h.state().ws.forms.get("new-op").cloned().unwrap();
    let bottom = form
        .values
        .get("/heights/bottom")
        .cloned()
        .unwrap_or_default();
    assert_eq!(bottom, "1.515", "{:?}", form.values);
    h.get_by_label_contains("PCB board: isolation passes, 0.085 mm deep");
}
