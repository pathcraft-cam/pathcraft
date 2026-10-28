use super::*;
use crate::fonts::FontFile;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::harness;
use crate::harness::shell;

/// Every region of the D42 layout is there, in its place.
#[test]
fn the_shell_shows_every_region_of_the_layout() {
    let h = harness(shell());
    for tab in RibbonTab::ALL {
        h.get_by_label(tab.label());
    }
    h.get_by_label("Active setup");
    h.get_by_label("Calculate all");
    h.get_by_label("Job status: no job open");
    for tab in LeftTab::ALL {
        h.get_by_label(tab.label());
    }
    h.get_by_label("3D view");
    h.get_by_label("Inspector");
    for tab in BottomTab::ALL {
        h.get_by_label(tab.label());
    }
    for item in [
        "Units: mm",
        "Bounding box: none",
        "Machine: none",
        "Dialect: none",
        "Axes: none",
        "Export locked: no verified program",
    ] {
        h.get_by_label(item);
    }

    // Ribbon above the 3D view, the bottom panel below it, the status bar at the bottom; left
    // panel, 3D view and inspector from left to right.
    let ribbon = h.get_by_label("Job").rect();
    let view = h.get_by_label("3D view").rect();
    let bottom = h.get_by_label("Verify").rect();
    let status = h.get_by_label("Units: mm").rect();
    let left = h.get_by_label("Setup").rect();
    let inspector = h.get_by_label("Inspector").rect();
    assert!(ribbon.top() < view.top(), "{ribbon:?} {view:?}");
    assert!(view.top() < bottom.top(), "{view:?} {bottom:?}");
    assert!(bottom.top() < status.top(), "{bottom:?} {status:?}");
    assert!(left.left() < view.left(), "{left:?} {view:?}");
    assert!(view.left() < inspector.left(), "{view:?} {inspector:?}");
    assert!(ribbon.top() < left.top() && left.top() < bottom.top());
    let [w, hgt] = harness::SIZE;
    assert!(status.bottom() <= hgt && inspector.right() <= w);
}

#[test]
fn the_theme_is_dark() {
    let h = harness(shell());
    assert!(h.ctx.global_style().visuals.dark_mode);
    assert_eq!(
        h.ctx.options(|o| o.theme_preference),
        egui::ThemePreference::Dark
    );
}

#[test]
fn tabs_switch_and_the_strip_stays() {
    let mut h = harness(shell());
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Job);
    for tab in RibbonTab::ALL {
        h.get_by_label(tab.label()).click();
        h.run();
        assert_eq!(h.state().ribbon_tab(), tab);
        // The strip beside the tabs is visible on every tab.
        h.get_by_label("Calculate all");
        h.get_by_label("Active setup");
    }
    h.get_by_label("Geometry & operations").click();
    h.run();
    assert_eq!(h.state().left_tab(), LeftTab::GeometryOps);
    h.get_by_label("No job open: create or open one in the Job tab");
    h.get_by_label("G-code").click();
    h.run();
    assert_eq!(h.state().bottom_tab(), BottomTab::Gcode);
    h.get_by_label("No program yet");
}

#[test]
fn calculate_all_is_disabled_without_a_job() {
    let h = harness(shell());
    assert!(
        h.get_by_label("Calculate all")
            .accesskit_node()
            .is_disabled()
    );
}

/// The shell reaches the engine only through its dispatch, and the Commands tab shows each
/// command it ran as the CLI call.
#[test]
fn commands_go_through_the_registry_and_are_shown() {
    let mut h = harness(shell());
    let n = Registry::new().entries().count();
    assert_eq!(h.state().command_count(), Some(n));
    let started: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(started, ["command.list", "machine.list"], "on start");
    let err = h
        .state_mut()
        .call("job.validate", json!({ "path": "missing.json" }))
        .unwrap_err();
    assert_eq!(h.state().log()[2].error.as_ref().unwrap().0, err.code);
    h.get_by_label("Commands").click();
    h.run();
    h.get_by_label(&format!("{n} registry commands available"));
    h.get_by_label("pathcraft-cli call command.list '{}'");
    h.get_by_label(r#"pathcraft-cli call job.validate '{"path":"missing.json"}'"#);
    h.get_by_label_contains(&format!("{}: ", err.code));
    h.get_by_label("pathcraft-cli call machine.list '{}'");
    assert_eq!(h.get_all_by_label("Copy").count(), 3);
}

use pathcraft_engine::Registry;

#[test]
fn a_cli_line_quotes_single_quotes() {
    let r = CommandRecord {
        id: "job.validate".into(),
        params: json!({ "path": "it's.json" }),
        error: None,
    };
    assert_eq!(
        r.cli_line(),
        r#"pathcraft-cli call job.validate '{"path":"it'\''s.json"}'"#
    );
}

#[test]
fn startup_notices_stay_visible_in_the_verify_tab() {
    let h = harness(shell().with_notices(vec!["machine library x: bad".into()]));
    h.get_by_label("warning: machine library x: bad");
}

/// A dispatch whose command.list fails: the failure is a notice, not a panic or a silent gap.
#[test]
fn a_failing_command_list_is_reported() {
    struct Failing;
    impl Dispatch for Failing {
        fn invoke(&mut self, id: &str, _: Value) -> Result<Value, CommandError> {
            Err(CommandError::new("internal_panic", format!("{id} broke")))
        }
    }
    let h = harness(Shell::new(Box::new(Failing)));
    assert_eq!(h.state().command_count(), None);
    h.get_by_label("warning: command.list failed: internal_panic: command.list broke");
}

#[test]
fn bad_font_files_are_reported_not_loaded() {
    // Regression: egui panics on a font it cannot parse; the check keeps such files out.
    let (defs, problems) = fonts::definitions(
        vec![FontFile {
            name: "broken.ttf".into(),
            bytes: b"not a font".to_vec(),
        }],
        vec![FontFile {
            name: "empty.ttf".into(),
            bytes: Vec::new(),
        }],
    );
    assert!(!defs.font_data.contains_key("broken.ttf"));
    assert!(!defs.font_data.contains_key("empty.ttf"));
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("font broken.ttf: not a TrueType or OpenType font"));
    // egui accepts the result, and its bundled fonts still draw the text.
    let mut h = crate::harness::Harness::new_ui(|ui| {
        ui.label("text with the bundled fonts");
    });
    h.ctx.set_fonts(defs);
    h.run();
    h.get_by_label("text with the bundled fonts");
}

#[test]
fn supplied_fonts_come_before_the_bundled_ones() {
    // A supplied font leads its family; egui's bundled fonts (D45) follow, so text never goes
    // missing. The supplied bytes only need to parse; egui's own Hack font serves as one.
    let bundled = egui::FontDefinitions::default();
    let hack = bundled
        .font_data
        .get("Hack")
        .map(|d| d.font.to_vec())
        .unwrap_or_default();
    let (defs, problems) = fonts::definitions(
        Vec::new(),
        vec![FontFile {
            name: "own-mono.ttf".into(),
            bytes: hack,
        }],
    );
    assert!(problems.is_empty(), "{problems:?}");
    let mono = &defs.families[&egui::FontFamily::Monospace];
    assert_eq!(mono.first().map(String::as_str), Some("own-mono.ttf"));
    assert_eq!(
        &mono[1..],
        &bundled.families[&egui::FontFamily::Monospace][..]
    );
    assert_eq!(
        defs.families[&egui::FontFamily::Proportional],
        bundled.families[&egui::FontFamily::Proportional]
    );
}
