//! M2l.19: the chip-load helper (D154).

use super::*;

const LIMITS: Limits = Limits {
    min_rpm: 8000.0,
    max_rpm: 24000.0,
    max_cut: 3000.0,
};

#[test]
fn the_feed_is_chip_load_times_flutes_times_rpm() {
    let e = estimate(0.05, 2, 10000.0, Some(LIMITS)).unwrap();
    assert_eq!(
        e,
        Estimate {
            rpm: 10000.0,
            rpm_capped: false,
            feed: 1000.0,
            feed_capped: false
        }
    );
    // Without a machine nothing is capped.
    let e = estimate(0.1, 4, 30000.0, None).unwrap();
    assert_eq!(
        (e.rpm, e.feed, e.rpm_capped, e.feed_capped),
        (30000.0, 12000.0, false, false)
    );
}

#[test]
fn the_machine_holds_the_speed_and_the_feed() {
    // Above the range: held at its top; the feed follows the speed used.
    let e = estimate(0.01, 2, 30000.0, Some(LIMITS)).unwrap();
    assert_eq!((e.rpm, e.rpm_capped), (24000.0, true));
    assert_eq!((e.feed, e.feed_capped), (480.0, false));
    // Below it: held at its bottom.
    let e = estimate(0.01, 2, 1000.0, Some(LIMITS)).unwrap();
    assert_eq!((e.rpm, e.rpm_capped), (8000.0, true));
    // A feed above the machine's cutting feed is lowered to it.
    let e = estimate(0.2, 3, 20000.0, Some(LIMITS)).unwrap();
    assert_eq!((e.feed, e.feed_capped), (3000.0, true));
    let lines = estimate_lines(&e, Some(LIMITS), Units::Mm);
    assert!(
        lines[0].starts_with("Estimate: cut feed 3000 mm/min"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("highest cutting feed")),
        "{lines:?}"
    );
    let lines = estimate_lines(&e, None, Units::Mm);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Not checked against a machine"))
    );
}

#[test]
fn what_is_no_estimate_says_why() {
    for (chip, flutes, rpm, why) in [
        (0.0, 2, 10000.0, "chip load"),
        (f64::NAN, 2, 10000.0, "chip load"),
        (-0.1, 2, 10000.0, "chip load"),
        (0.05, 0, 10000.0, "flutes"),
        (0.05, 2, f64::NAN, "spindle speed"),
        (0.05, 2, 0.0, "spindle speed"),
        (1e308, 4, 1e308, "no feed"),
    ] {
        let e = estimate(chip, flutes, rpm, None).expect_err(why);
        assert!(e.contains(why), "{chip} {flutes} {rpm}: {e}");
    }
}

#[test]
fn the_limits_read_a_summary_and_an_inline_machine() {
    let summary =
        serde_json::json!({ "id": "m", "min_rpm": 8000, "max_rpm": 24000, "max_cut": 3000 });
    assert_eq!(Limits::of(&summary), Some(LIMITS));
    let inline = serde_json::json!({
        "spindle": { "min_rpm": 8000, "max_rpm": 24000 },
        "feeds": { "max_cut": 3000 },
    });
    assert_eq!(Limits::of(&inline), Some(LIMITS));
    assert_eq!(Limits::of(&serde_json::json!({ "id": "old" })), None);
    let upside = serde_json::json!({ "min_rpm": 9, "max_rpm": 1, "max_cut": 3 });
    assert_eq!(Limits::of(&upside), None);
}

mod editor {
    use super::super::*;
    use crate::harness::EngineDispatch;
    use crate::harness::Harness;
    use crate::harness::NodeT;
    use crate::harness::Queryable;
    use crate::harness::Script;
    use crate::harness::SharedHost;
    use crate::harness::TALL;
    use crate::harness::harness_sized;
    use crate::harness::library;
    use serde_json::json;

    const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
    const POCKET_JOB: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/job.json");
    const JOB: &str = crate::abs!("/w/07/job.json");

    /// The corpus pocket (flat6, two flutes, 18000 rpm, on generic-grbl-300x300: 8000 to 24000
    /// rpm, cutting at most 4000 mm/min), its editor shown.
    fn pocket() -> Harness<'static, Shell> {
        let files = SharedHost::with(&[
            (JOB, POCKET_JOB),
            (crate::abs!("/w/07/part.dxf"), POCKET_DXF),
        ]);
        let engine = EngineDispatch::over(Box::new(files), library());
        let mut h = harness_sized(Shell::new(Box::new(engine)), TALL);
        h.run();
        let r = h
            .state_mut()
            .call("job.open", json!({ "path": JOB, "discard": true }));
        assert!(r.is_ok(), "{r:?}");
        h.state_mut().refresh();
        h.run();
        Script::new(&mut h).click("Operation pocket");
        h
    }

    fn value(h: &Harness<'_, Shell>, key: &str) -> String {
        h.state().ws.forms["op:pocket"].values[key].clone()
    }

    /// The prompt shows the estimate from the chip load typed and the form's speed, capped by
    /// the machine and marked as an estimate; *Use the estimate* puts it into the fields as a
    /// pending change that *Apply* sends; *Close* changes nothing.
    #[test]
    fn the_estimate_goes_into_the_fields_and_apply_sends_it() {
        let mut h = pocket();
        let label = format!("{CHIP_LOAD} (mm per tooth)");
        let mut s = Script::new(&mut h);
        s.click(OPEN);
        assert!(s.h.get_by_label(USE).accesskit_node().is_disabled());
        s.type_into(&label, "0.05");
        let e = s.shell().chip_load_estimate().unwrap().unwrap();
        assert_eq!((e.feed, e.rpm), (1800.0, 18000.0));
        s.h.get_by_label_contains("Estimate: cut feed 1800 mm/min at 18000 rpm");
        // Above the machine's cutting feed: lowered to it, and said so.
        s.type_into(&label, "0.2");
        s.h.get_by_label_contains("Estimate: cut feed 4000 mm/min");
        s.h.get_by_label_contains("highest cutting feed, 4000 mm/min");
        // Close: the fields stay.
        s.click(CLOSE);
        assert_eq!(value(s.h, "/feeds/cut"), "1000");
        assert!(s.h.query_by_label(USE).is_none());

        // A speed above the spindle range is held at its top, and goes in with the feed.
        s.type_into("Spindle (rpm)", "30000");
        s.click(OPEN);
        s.type_into(&label, "0.02");
        s.h.get_by_label_contains("held within the machine's spindle range, 8000 to 24000 rpm");
        s.click(USE);
        assert_eq!(value(s.h, "/feeds/cut"), "960");
        assert_eq!(value(s.h, "/feeds/rpm"), "24000");
        let before = s.shell().job().cloned().unwrap();
        assert_eq!(
            before["setups"][0]["operations"][0]["feeds"]["cut"],
            json!(1000.0),
            "nothing written before Apply"
        );
        s.click("Apply operation");
        let job = s.shell().job().cloned().unwrap();
        let feeds = &job["setups"][0]["operations"][0]["feeds"];
        assert_eq!(
            (feeds["cut"].as_f64(), feeds["rpm"].as_f64()),
            (Some(960.0), Some(24000.0))
        );
    }
}
