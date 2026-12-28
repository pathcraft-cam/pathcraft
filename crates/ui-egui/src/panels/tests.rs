//! M2b.9: collapsible panels.

use super::*;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::MemSettings;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::SharedHost;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use egui::Modifiers;

const POCKET_DXF: &[u8] = include_bytes!("../../../../corpus/07-pocket-rect/part.dxf");
const BLOCK_STL: &[u8] = include_bytes!("../../../../corpus/01-block/part.stl");
const PART_PATH: &str = crate::abs!("/w/plate.dxf");
const BLOCK_PATH: &str = crate::abs!("/w/block.stl");
const WINDOW: [f32; 2] = [1280.0, 800.0];

fn host() -> MemHost {
    let mut host = MemHost::default();
    host.files.insert(PART_PATH.to_owned(), POCKET_DXF.to_vec());
    host.files.insert(BLOCK_PATH.to_owned(), BLOCK_STL.to_vec());
    host
}

/// A shell over the pocket's files with a settings store holding `stored` as [`UI_NAME`];
/// the store is returned to read what the shell wrote.
fn with_store<'a>(stored: Option<&[u8]>) -> (Harness<'a, Shell>, MemSettings) {
    let settings = MemSettings::over(&SharedHost::default());
    if let Some(bytes) = stored {
        settings
            .store
            .borrow_mut()
            .insert(UI_NAME.to_owned(), bytes.to_vec());
    }
    let shell = shell_with(host()).with_settings(Box::new(settings.clone()));
    (harness_sized(shell, WINDOW), settings)
}

fn stored(settings: &MemSettings) -> Option<PanelLayout> {
    let bytes = settings.store.borrow().get(UI_NAME).cloned()?;
    let (layout, problems) = PanelLayout::parse(&bytes);
    assert!(problems.is_empty(), "{problems:?}");
    Some(layout)
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

#[test]
fn each_panel_collapses_and_expands_by_click() {
    let (mut h, _) = with_store(None);
    let open = h.state().regions();
    // The job tree: a strip at the left edge, the 3D view wider by what it freed.
    click(&mut h, COLLAPSE_TREE);
    assert!(h.state().is_collapsed(Pane::Tree));
    let r = h.state().regions();
    assert!((r.left.width() - STRIP).abs() < 0.5, "{:?}", r.left);
    assert!((r.view.width() - (open.view.width() + open.left.width() - STRIP)).abs() < 1.0);
    assert!(h.query_by_label(COLLAPSE_TREE).is_none());
    click(&mut h, EXPAND_TREE);
    assert!(!h.state().is_collapsed(Pane::Tree));
    assert_eq!(h.state().regions().left, open.left);
    h.get_by_label("Job tree");

    // The inspector: the same at the right edge.
    click(&mut h, COLLAPSE_INSPECTOR);
    let r = h.state().regions();
    assert!(
        (r.inspector.width() - STRIP).abs() < 0.5,
        "{:?}",
        r.inspector
    );
    assert!(r.inspector.right() >= r.view.right());
    click(&mut h, EXPAND_INSPECTOR);
    assert_eq!(h.state().regions().inspector, open.inspector);

    // The bottom panel: its row of tabs, with the view taller.
    click(&mut h, COLLAPSE_BOTTOM);
    assert!(h.state().is_collapsed(Pane::Bottom));
    let r = h.state().regions();
    assert!(
        (r.bottom.height() - BOTTOM_COLLAPSED).abs() < 0.5,
        "{:?}",
        r.bottom
    );
    // Taller by what the panel freed: its line above its row of tabs (M2l.2).
    assert!(
        r.view.height() >= open.view.height() + open.bottom.height() - BOTTOM_COLLAPSED - 0.5,
        "{:?} {:?}",
        r.view,
        open.view
    );
    for tab in BottomTab::ALL {
        h.get_by_label(tab.label());
    }
    click(&mut h, EXPAND_BOTTOM);
    assert!(!h.state().is_collapsed(Pane::Bottom));
    assert_eq!(h.state().regions().bottom, open.bottom);
    assert_eq!(h.state().regions().view, open.view);
}

/// A click on a tab of the collapsed bottom panel opens it on that tab.
#[test]
fn a_tab_click_opens_the_bottom_panel_on_it() {
    let (mut h, _) = with_store(None);
    assert_eq!(h.state().bottom_tab(), BottomTab::Verify);
    click(&mut h, COLLAPSE_BOTTOM);
    click(&mut h, "Commands");
    assert!(!h.state().is_collapsed(Pane::Bottom));
    assert_eq!(h.state().bottom_tab(), BottomTab::Commands);
    // A tab of the open panel only switches.
    click(&mut h, "G-code");
    assert!(!h.state().is_collapsed(Pane::Bottom));
}

/// Each panel's key collapses it and expands it again (Ctrl+B, Ctrl+I, Ctrl+J), also while a
/// text field has focus.
#[test]
fn each_panel_toggles_by_its_key() {
    let (mut h, _) = with_store(None);
    for (pane, key) in [
        (Pane::Tree, egui::Key::B),
        (Pane::Inspector, egui::Key::I),
        (Pane::Bottom, egui::Key::J),
    ] {
        h.key_press_modifiers(Modifiers::COMMAND, key);
        h.run();
        assert!(h.state().is_collapsed(pane), "{pane:?}");
        h.key_press_modifiers(Modifiers::COMMAND, key);
        h.run();
        assert!(!h.state().is_collapsed(pane), "{pane:?}");
    }
    // A text field with the focus: the job's name (nothing selected).
    click(&mut h, "New job");
    h.get_by_label("Job name").click();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, egui::Key::J);
    h.run();
    assert!(h.state().is_collapsed(Pane::Bottom));
}

/// D55: the collapsed bottom panel opens by itself on a new error, on the Messages tab, which
/// takes the toast's place over the 3D view.
#[test]
fn a_new_error_opens_the_bottom_panel_on_messages() {
    let (mut h, _) = with_store(None);
    let mut s = Script::new(&mut h);
    s.click("New job");
    s.click(COLLAPSE_BOTTOM);
    s.click("Geometry");
    s.pick_file("Import part…", crate::abs!("/w/missing.stl"));
    assert!(s.shell().messages().newest_error().is_some());
    assert!(!s.shell().is_collapsed(Pane::Bottom));
    assert_eq!(s.shell().bottom_tab(), BottomTab::Messages);
    assert!(s.shell().messages().toast().is_none());
    // The same error does not open it again once it is collapsed.
    s.click(COLLAPSE_BOTTOM);
    s.wait(3);
    assert!(s.shell().is_collapsed(Pane::Bottom));
}

/// D55: a calculation of the active setup that ends with a blocking finding opens the
/// collapsed bottom panel on the Verify tab; one that passes leaves it as it is.
#[test]
fn a_blocking_finding_opens_the_bottom_panel_on_verify() {
    let (mut h, _) = with_store(None);
    let mut s = Script::new(&mut h);
    if let Err(e) = crate::harness::build_pocket_job(&mut s, PART_PATH) {
        panic!("{e}");
    }
    s.click(COLLAPSE_BOTTOM);
    s.click("Calculate all");
    assert!(s.shell().verify_report().is_some());
    assert!(
        s.shell().is_collapsed(Pane::Bottom),
        "a pass leaves it collapsed"
    );

    // The pocket verified against a 100 × 60 × 20 mm block it cuts into (as the snapshot's
    // failed verification).
    s.choose("Geometry part", "plate");
    s.click("Apply operation");
    s.click("Geometry");
    s.pick_file("Import part…", BLOCK_PATH);
    s.click("Properties of top");
    s.click("Advanced setup fields");
    s.choose("Verify against part", "block");
    s.click(crate::editors::APPLY_PROPERTIES);
    assert!(
        s.shell().is_collapsed(Pane::Bottom),
        "edits leave it collapsed"
    );
    s.click("Calculate all");
    let blocking = s
        .shell()
        .verify_report()
        .map_or(0, |r| r.count(crate::findings::Level::Block));
    assert!(blocking > 0, "the calculation has no blocking finding");
    assert!(!s.shell().is_collapsed(Pane::Bottom));
    assert_eq!(s.shell().bottom_tab(), BottomTab::Verify);
}

/// Explicit requests to show something open the panel it is shown in: a tab of the bottom
/// panel opens it, *Add tool* (a new item's editor) the inspector; the job tree stays as it
/// is (the ribbon has no button that only selects a node of it, M2d.3, or only opens a tab,
/// D62).
#[test]
fn show_buttons_open_their_panel() {
    let (mut h, _) = with_store(None);
    let mut s = Script::new(&mut h);
    s.click("New job");
    for label in [COLLAPSE_TREE, COLLAPSE_INSPECTOR, COLLAPSE_BOTTOM] {
        s.click(label);
    }
    s.click("Verify");
    assert!(!s.shell().is_collapsed(Pane::Bottom));
    assert_eq!(s.shell().bottom_tab(), BottomTab::Verify);
    s.click("Job");
    s.click("Add tool");
    assert!(!s.shell().is_collapsed(Pane::Inspector));
    assert!(s.shell().is_collapsed(Pane::Tree));
    s.click("Geometry");
    s.pick_file("Import part…", PART_PATH);
    assert!(s.shell().is_collapsed(Pane::Tree));
}

/// The layout is stored when a panel collapses, and the next start shows it so, with the
/// size the panel had.
#[test]
fn the_layout_round_trips_through_the_settings_store() {
    let (mut h, settings) = with_store(None);
    assert_eq!(
        stored(&settings),
        None,
        "nothing is written before a change"
    );
    let widths = (
        h.state().regions().left.width(),
        h.state().regions().inspector.width(),
    );
    click(&mut h, COLLAPSE_TREE);
    click(&mut h, COLLAPSE_BOTTOM);
    let layout = stored(&settings).unwrap_or_default();
    assert!(layout.tree.collapsed && layout.bottom.collapsed);
    assert!(!layout.inspector.collapsed);
    assert_eq!(layout.tree.size, Some(widths.0.round()));
    assert_eq!(h.state().panel_layout(), layout);

    // The next start: collapsed as left, and the tree opens at its width.
    let bytes = settings.store.borrow().get(UI_NAME).cloned();
    let (mut h, _) = with_store(bytes.as_deref());
    assert!(h.state().notices().is_empty(), "{:?}", h.state().notices());
    assert!(h.state().is_collapsed(Pane::Tree));
    assert!(h.state().is_collapsed(Pane::Bottom));
    assert!((h.state().regions().left.width() - STRIP).abs() < 0.5);
    click(&mut h, EXPAND_TREE);
    assert!((h.state().regions().left.width() - widths.0).abs() <= 0.5);
    assert!((h.state().regions().inspector.width() - widths.1).abs() < 0.5);

    // A stored width and height are what the panels start at.
    let layout = PanelLayout {
        tree: PaneState {
            collapsed: false,
            size: Some(250.0),
        },
        inspector: PaneState {
            collapsed: false,
            size: Some(380.0),
        },
        bottom: PaneState {
            collapsed: false,
            size: Some(150.0),
        },
    };
    let (mut h, _) = with_store(Some(&layout.to_bytes()));
    // The stored height is the panel's on a tab with more than a line (M2l.2).
    click(&mut h, "Commands");
    let r = h.state().regions();
    assert!((r.left.width() - 250.0).abs() < 0.5, "{:?}", r.left);
    assert!(
        (r.inspector.width() - 380.0).abs() < 0.5,
        "{:?}",
        r.inspector
    );
    assert!((r.bottom.height() - 150.0).abs() < 0.5, "{:?}", r.bottom);
}

/// A width the user drags a panel to is stored once the pointer is released; a size the
/// window forces is not.
#[test]
fn a_dragged_width_is_remembered() {
    let (mut h, settings) = with_store(None);
    let before = h.state().regions().inspector;
    let from = egui::pos2(before.left(), before.center().y);
    let to = from - egui::vec2(60.0, 0.0);
    h.hover_at(from);
    h.run();
    h.drag_at(from);
    h.run();
    for i in 1..=6 {
        h.hover_at(from - egui::vec2(10.0 * i as f32, 0.0));
        h.run();
    }
    h.drop_at(to);
    h.run();
    let width = h.state().regions().inspector.width();
    assert!(
        (width - (before.width() + 60.0)).abs() < 2.0,
        "{width} after a drag from {}",
        before.width()
    );
    let layout = stored(&settings).unwrap_or_default();
    assert_eq!(layout.inspector.size, Some(width.round()));

    // A smaller window narrows the panel to the room it leaves; nothing is stored for it.
    h.set_size(egui::vec2(800.0, 600.0));
    h.run();
    assert!(h.state().regions().inspector.width() < width);
    assert_eq!(
        stored(&settings).unwrap_or_default().inspector.size,
        Some(width.round())
    );
}

/// Rule 3: a panel layout that cannot be read is a start-up notice, and the panels start as
/// they do by default (or as much as could be read); nothing panics.
#[test]
fn a_malformed_layout_is_a_notice_and_the_defaults() {
    let cases: [(&[u8], &str); 5] = [
        (b"{ not json", "not valid JSON"),
        (
            br#"{"schema": "pathcraft.recent/1"}"#,
            "not a pathcraft.ui/1 file",
        ),
        (
            br#"{"schema": "pathcraft.ui/1", "panels": [1]}"#,
            "not an object",
        ),
        (&[0xff, 0xfe, 0x00], "not valid JSON"),
        (&[b' '; MAX_UI_BYTES + 1], "larger than"),
    ];
    for (bytes, why) in cases {
        let (h, _) = with_store(Some(bytes));
        let notices = h.state().notices();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].contains(why), "{notices:?}");
        assert_eq!(h.state().panel_layout(), PanelLayout::default());
        for pane in Pane::ALL {
            assert!(!h.state().is_collapsed(pane));
        }
    }

    // Values that are not what their keys hold are left at their defaults, each reported;
    // the rest is read.
    let text = br#"{"schema": "pathcraft.ui/1", "panels": {
        "tree": {"collapsed": "yes", "width": -5},
        "inspector": {"collapsed": true, "width": 1e9},
        "bottom": {"collapsed": true, "height": "tall"},
        "future": {"collapsed": true}
    }}"#;
    let (layout, problems) = PanelLayout::parse(text);
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert!(!layout.tree.collapsed);
    assert_eq!(layout.tree.size, None);
    assert!(layout.inspector.collapsed);
    assert_eq!(layout.inspector.size, None);
    assert!(layout.bottom.collapsed);
    assert_eq!(layout.bottom.size, None);
    let (h, _) = with_store(Some(text));
    assert_eq!(h.state().notices().len(), 4);
    assert!(h.state().is_collapsed(Pane::Inspector));
    assert!(!h.state().is_collapsed(Pane::Tree));

    // A number too large for a float is no JSON serde_json reads; neither panics.
    let (_, problems) = PanelLayout::parse(
        br#"{"schema": "pathcraft.ui/1", "panels": {"tree": {"width": 1e400}}}"#,
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
    // Empty or missing entries are the defaults, without a notice.
    for text in [
        &br#"{"schema": "pathcraft.ui/1"}"#[..],
        br#"{"schema": "pathcraft.ui/1", "panels": {}}"#,
        br#"{"schema": "pathcraft.ui/1", "panels": {"tree": {}}}"#,
    ] {
        assert_eq!(
            PanelLayout::parse(text),
            (PanelLayout::default(), Vec::new())
        );
    }
}

/// A store that cannot be written is a warning (`layout_not_saved`), once for the layout,
/// and the panel collapses all the same.
#[test]
fn a_layout_that_cannot_be_stored_is_a_warning() {
    let (mut h, settings) = with_store(None);
    *settings.fail.borrow_mut() = Some("disk full".to_owned());
    click(&mut h, COLLAPSE_TREE);
    assert!(h.state().is_collapsed(Pane::Tree));
    let count = |h: &Harness<'_, Shell>| {
        h.state()
            .messages()
            .current()
            .iter()
            .filter(|m| m.code == code::LAYOUT_NOT_SAVED)
            .count()
    };
    assert_eq!(count(&h), 1);
    h.run_steps(3);
    assert_eq!(count(&h), 1);
}

/// The review's target (L1): with the panels collapsed, the 3D view takes at least 55 % of a
/// 1280 × 800 window.
#[test]
fn collapsed_panels_give_the_view_most_of_the_window() {
    let (mut h, _) = with_store(None);
    for label in [COLLAPSE_TREE, COLLAPSE_INSPECTOR, COLLAPSE_BOTTOM] {
        click(&mut h, label);
    }
    let view = h.state().regions().view;
    let share = view.area() / (WINDOW[0] * WINDOW[1]);
    assert!(share >= 0.55, "{share}");
}

#[test]
fn layout_bytes_round_trip() {
    let layout = PanelLayout {
        tree: PaneState {
            collapsed: true,
            size: Some(301.0),
        },
        inspector: PaneState::default(),
        bottom: PaneState {
            collapsed: true,
            size: None,
        },
    };
    assert_eq!(PanelLayout::parse(&layout.to_bytes()), (layout, Vec::new()));
    for pane in Pane::ALL {
        assert_eq!(Pane::of_label(pane.collapse_label()), Some((pane, true)));
        assert_eq!(Pane::of_label(pane.expand_label()), Some((pane, false)));
    }
    assert_eq!(Pane::of_label("Collapse"), None);
}

/// The bottom panel keeps its height whichever tab it shows (the owner's UI review): on the
/// start screen and the pocket job at each stage, the last one calculated, at every window size
/// of the layout tests, once there is a verification. Before, it is as high as the tab's
/// content (M2l.2): Verify and G-code are one line high, the Commands list gets the height.
#[test]
fn the_bottom_panel_keeps_its_height_across_tabs() {
    use crate::harness::PocketStage;
    fn heights(h: &mut Harness<'_, Shell>, state: &str, out: &mut Vec<(String, f32)>) {
        for tab in BottomTab::ALL {
            click(h, tab.label());
            let y = h.state().regions().bottom.height();
            out.push((format!("{state}, {}", tab.label()), y));
        }
    }
    let stages = [
        None,
        Some(PocketStage::Job),
        Some(PocketStage::Setup),
        Some(PocketStage::Operation),
    ];
    for size in [[800.0, 600.0], WINDOW, [1920.0, 1080.0]] {
        let mut seen = Vec::new();
        for (i, stage) in stages.into_iter().enumerate() {
            let settings = MemSettings::over(&SharedHost::default());
            let shell = shell_with(host()).with_settings(Box::new(settings));
            let mut h = harness_sized(shell, size);
            if let Some(stage) = stage {
                let mut s = Script::new(&mut h);
                if let Err(e) = crate::harness::build_pocket_job_to(&mut s, PART_PATH, stage) {
                    panic!("{e}");
                }
            }
            heights(&mut h, &format!("{stage:?}"), &mut seen);
            if i + 1 == stages.len() {
                click(&mut h, "Calculate all");
                heights(&mut h, "calculated", &mut seen);
            }
        }
        let line = crate::BOTTOM_MIN;
        for (state, y) in &seen {
            if state.starts_with("calculated") {
                continue;
            }
            if state.ends_with("Verify") || state.ends_with("G-code") {
                assert!((y - line).abs() < 0.5, "{size:?}: {state} {y}");
            }
            if state.ends_with("Commands") && !state.starts_with("None") {
                assert!(*y > line + 0.5, "{size:?}: {state} {y}");
            }
        }
        let calculated: Vec<f32> = seen
            .iter()
            .filter(|(state, _)| state.starts_with("calculated"))
            .map(|(_, y)| *y)
            .collect();
        assert!(
            calculated
                .iter()
                .all(|y| (y - calculated[0]).abs() < 0.5 && *y > line + 0.5),
            "{size:?}: {seen:?}"
        );
    }
}
