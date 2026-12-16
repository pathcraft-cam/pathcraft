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
    h.get_by_label("Job status: no job open");
    // The left panel is the job tree (M2b.17); the strip has no setup selector any more.
    h.get_by_label("Job tree");
    assert!(h.query_by_label("Active setup").is_none());
    h.get_by_label("3D view");
    h.get_by_label("Inspector");
    for tab in BottomTab::ALL {
        h.get_by_label(tab.label());
    }
    for item in [
        "Units: mm",
        "Part: none",
        "Stock: none",
        "Machine: none",
        "Dialect: none",
        "Axes: none",
    ] {
        h.get_by_label(item);
    }
    // The export state is the program bar's (M2g.10), which shows while a job has a setup.
    assert!(h.query_by_label("Export locked: no job open").is_none());

    // Ribbon above the 3D view, the bottom panel below it, the status bar at the bottom; left
    // panel, 3D view and inspector from left to right.
    let ribbon = h.get_by_label("Job").rect();
    let view = h.get_by_label("3D view").rect();
    let bottom = h.get_by_label("Verify").rect();
    let status = h.get_by_label("Units: mm").rect();
    let left = h.get_by_label("Job tree").rect();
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
fn tabs_switch() {
    let mut h = harness(shell());
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Job);
    for tab in RibbonTab::ALL {
        h.get_by_label(tab.label()).click();
        h.run();
        assert_eq!(h.state().ribbon_tab(), tab);
        // No strip beside the tabs: calculating is the program bar's (M2g.10).
        assert!(h.query_by_label("Calculate all").is_none());
    }
    h.get_by_label("No job open: create or open one in the Job tab");
    h.get_by_label("G-code").click();
    h.run();
    assert_eq!(h.state().bottom_tab(), BottomTab::Gcode);
    h.get_by_label("No program yet: open a job with a setup and Calculate it");
}

/// Without a job there is no program and no program bar (M2g.10).
#[test]
fn no_program_bar_without_a_job() {
    let h = harness(shell());
    assert!(h.state().program_bar().is_none());
    assert_eq!(h.state().regions().program_bar, egui::Rect::NOTHING);
    assert!(h.query_by_label("Calculate all").is_none());
}

/// The shell reaches the engine only through its dispatch, and the Commands tab shows each
/// command it ran as the CLI call.
#[test]
fn commands_go_through_the_registry_and_are_shown() {
    let mut h = harness(shell());
    let n = Registry::new().entries().count();
    assert_eq!(h.state().command_count(), Some(n));
    let started: Vec<&str> = h.state().log().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(started, crate::actions::START, "on start");
    let err = h
        .state_mut()
        .call("job.validate", json!({ "path": "missing.json" }))
        .unwrap_err();
    assert_eq!(h.state().log()[3].error.as_ref().unwrap().0, err.code);
    h.get_by_label("Commands").click();
    h.run();
    h.get_by_label(&format!("{n} registry commands available"));
    h.get_by_label("pathcraft-cli call command.list '{}'");
    h.get_by_label(r#"pathcraft-cli call job.validate '{"path":"missing.json"}'"#);
    h.get_by_label_contains(&format!("{}: ", err.code));
    h.get_by_label("pathcraft-cli call machine.list '{}'");
    assert_eq!(h.get_all_by_label("Copy").count(), 4);
}

use pathcraft_engine::Registry;

#[test]
fn a_cli_line_quotes_single_quotes() {
    let r = CommandRecord {
        id: "job.validate".into(),
        params: json!({ "path": "it's.json" }),
        error: None,
        count: 1,
    };
    assert_eq!(
        r.cli_line(),
        r#"pathcraft-cli call job.validate '{"path":"it'\''s.json"}'"#
    );
}

#[test]
fn startup_notices_stay_visible_in_the_messages_tab() {
    let mut h = harness(shell().with_notices(vec!["machine library x: bad".into()]));
    assert_eq!(h.state().notices(), ["machine library x: bad"]);
    h.get_by_label("Messages").click();
    h.run();
    // Plain words first (M2b.11), the message as reported in the details.
    h.get_by_label("Problem at start");
    h.get_by_label("Machine library x: bad.");
    crate::harness::open_message_details(&mut h);
    h.get_by_label("start_up: machine library x: bad");
    assert_eq!(h.state().messages().counts().warnings, 1);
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
    let mut h = harness(Shell::new(Box::new(Failing)));
    assert_eq!(h.state().command_count(), None);
    h.get_by_label("Messages").click();
    h.run();
    crate::harness::open_message_details(&mut h);
    h.get_by_label("start_up: command.list failed: internal_panic: command.list broke");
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
fn the_font_check_parses_with_the_skrifa_egui_uses() {
    // `fonts::check` keeps fonts egui would panic on out (rule 3) only if it runs egui's own
    // parser: one skrifa and one read-fonts in the lock file means ui-egui and egui share them.
    let lock = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(&lock).unwrap_or_default();
    assert!(lock.contains("name = \"epaint\""), "Cargo.lock not read");
    for name in ["skrifa", "read-fonts"] {
        let entry = format!("name = \"{name}\"\n");
        assert_eq!(
            lock.matches(&entry).count(),
            1,
            "{name}: ui-egui must depend on the version egui resolves (see .github/dependabot.yml)"
        );
    }
}

#[test]
fn supplied_fonts_come_before_the_bundled_ones() {
    // A supplied font leads its family; egui's bundled fonts (D45) follow, so text never goes
    // missing. The supplied bytes only need to parse; egui's own Hack font serves as one.
    let bundled = egui::FontDefinitions::default();
    let hack = bundled
        .font_data
        .get("Hack")
        .map(|d| (*d.font).as_ref().to_vec())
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

/// A 100 × 60 × 20 mm box as binary STL (12 triangles).
pub(crate) fn box_stl() -> Vec<u8> {
    let c = |i: usize| -> [f32; 3] {
        [
            if i & 1 == 0 { 0.0 } else { 100.0 },
            if i & 2 == 0 { 0.0 } else { 60.0 },
            if i & 4 == 0 { 0.0 } else { 20.0 },
        ]
    };
    let tris = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let mut out = vec![b' '; 80];
    out.extend_from_slice(&12u32.to_le_bytes());
    for t in tris {
        out.extend_from_slice(&[0u8; 12]);
        for i in t {
            for x in c(i) {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}

/// A facing job on the box, with its machine inline (the harness has no machine library).
pub(crate) fn facing_job(stl: &[u8]) -> Value {
    let mut machine: Value =
        serde_json::from_str(include_str!("../../../machines/generic-grbl-300x300.json")).unwrap();
    machine.as_object_mut().unwrap().remove("$schema");
    json!({
        "schema": "pathcraft.job/1",
        "meta": { "name": "block" },
        "machine": { "inline": machine },
        "tools": [{
            "id": "flat6",
            "tool": {
                "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
                "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
                "flutes": 2, "center_cutting": true
            }
        }],
        "parts": [{
            "id": "block",
            "source": {
                "path": "part.stl",
                "sha256": pathcraft_engine::sha256::hex(stl),
                "format": "stl"
            }
        }],
        "setups": [{
            "id": "top",
            "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [100, 60, 21] } }, "material": "aluminium" },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
                "id": "op-1", "tool": "flat6", "kind": { "facing": {} },
                "feeds": { "rpm": 18000, "cut": 1200, "plunge": 300 }
            }]
        }]
    })
}

/// M2.4: without a job the 3D view says so and draws nothing; with one it shows the scene and
/// its legend by move class, every step a registry command in the Commands tab.
#[test]
fn the_3d_view_shows_the_job_and_hides_without_one() {
    use crate::harness::EngineDispatch;
    use crate::harness::MemHost;
    use crate::view3d::ViewState;
    use pathcraft_engine::preview::MoveClass;

    let stl = box_stl();
    let mut host = MemHost::default();
    host.files.insert("part.stl".into(), stl.clone());
    let mut h = harness(Shell::new(Box::new(EngineDispatch::new(host))));
    h.get_by_label("3D view");
    h.get_by_label("No job open");
    // No scene, no view cube and no menu (M2g.12).
    assert!(h.query_by_label(crate::view3d::VIEW_OPTIONS).is_none());
    assert!(matches!(h.state().view().state(), ViewState::NoJob));

    // Without a job there is nothing to ask the engine for, and no *Reload view* to ask with
    // (M2b.21: the view reloads by itself when the job changes).
    h.run();
    h.get_by_label("No job open");
    assert!(h.query_by_label("Reload view").is_none());
    assert!(h.state().log().iter().all(|c| c.id != "view.scene"));

    // Open the job: the part and stock show, no toolpath yet.
    h.state_mut()
        .call("job.open", json!({ "job": facing_job(&stl) }))
        .unwrap();
    h.state_mut().refresh_view();
    h.run();
    assert!(h.query_by_label("No job open").is_none());
    // No toolpath yet: no legend; the canvas's empty state says so (M2b.10,
    // `empty_state_tests`).
    assert!(h.query_by_label("No toolpath").is_none());
    assert!(
        !h.get_by_label(crate::view3d::VIEW_OPTIONS)
            .accesskit_node()
            .is_disabled()
    );
    // The harness installs no GPU renderer, and the view says so instead of a blank canvas.
    h.get_by_label("The 3D view needs the GPU renderer");

    // Generate, reload: the view counts the segments.
    h.state_mut()
        .call("toolpath.generate", json!({ "session": true }))
        .unwrap();
    h.state_mut().refresh_view();
    h.run();
    let ViewState::Ready(l) = h.state().view().state() else {
        panic!("{:?}", h.state().view().state());
    };
    assert!(l.segments > 30);
    assert!(l.has_stock && l.solids == 1);
    let cuts = l
        .totals
        .iter()
        .find(|t| t.class == MoveClass::Cut)
        .unwrap()
        .segments;
    h.get_by_label(&format!("{} segments", l.segments));
    // The colour key names each class with its count and is its switch (M2i.2,
    // `rapids_are_dashed_and_their_key_entry_hides_and_shows_them`).
    let hide_cuts = format!("{}Cut", crate::view3d::KEY_HIDE);
    let entry = h.get_by_label(&hide_cuts);
    assert_eq!(
        entry.accesskit_node().value().as_deref(),
        Some(format!("Cut ({cuts})").as_str())
    );
    for v in ["Top", "Front", "Right", "Iso"] {
        h.get_by_label(v).click();
        h.run();
    }
    h.get_by_label(crate::view3d::VIEW_OPTIONS).click();
    h.run();
    h.get_by_label(crate::view3d::FIT_ALL).click();
    h.run();
    // Dragging and scrolling over the view never panics and moves the camera.
    let before = *h.state().view().camera();
    let at = h.get_by_label("3D view").rect().center() + egui::vec2(200.0, 250.0);
    h.drag_at(at);
    h.run();
    h.hover_at(at + egui::vec2(40.0, 10.0));
    h.run();
    h.drop_at(at + egui::vec2(40.0, 10.0));
    h.run();
    assert_ne!(*h.state().view().camera(), before);

    // Commands tab: the view's command as the CLI call.
    h.get_by_label("Commands").click();
    h.run();
    // One per reload: after opening, after generating.
    assert_eq!(
        h.get_all_by_label(r#"pathcraft-cli call view.scene '{"session":true}'"#)
            .count(),
        2
    );
}
