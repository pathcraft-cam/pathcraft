//! The eyes on the stock's and the groups' rows (M2g.2, the owner's UI testing): the setup's
//! stock row and every group with something drawn under it (the parts, a setup, its
//! properties, its operations) have the same view-only eye as an operation's row. A group's
//! eye hides everything under it in the 3D view whatever their own eyes say; each keeps its
//! own state, so showing the group again shows exactly what was shown before. A row hidden by
//! its group is muted and says "Hidden by <group>". No command, no undo step, no status
//! change. The 3D view's header has no *Part* and *Stock* checkboxes: these eyes replace them.

use super::*;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::view3d::playback_tests::shell_with;
use crate::view3d::playback_tests::two_ops_job;
use crate::view3d::readability_tests::drawn;
use egui::accesskit::Role;
use egui::accesskit::Toggled;

/// The two facing passes calculated; the segments of each operation as drawn.
fn calculated() -> (Harness<'static, Shell>, usize, usize, usize) {
    let mut h = shell_with(two_ops_job());
    h.get_by_label("Calculate all").click();
    h.run();
    let ops = h.state().view().operations().to_vec();
    let (n1, n2) = (ops[0].segments, ops[1].segments);
    let crate::view3d::ViewState::Ready(l) = h.state().view().state().clone() else {
        panic!("{:?}", h.state().view().state());
    };
    let free = l.segments - n1 - n2;
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [n2, 0, 0]]);
    (h, free, n1, n2)
}

fn toggled(h: &Harness<'_, Shell>, label: &str) -> Option<Toggled> {
    h.get_by_label(label).accesskit_node().toggled()
}

/// Clicks `label` and returns how many commands ran, the reads aside.
fn click(h: &mut Harness<'_, Shell>, label: &str) -> usize {
    let from = h.state().log().len();
    Script::new(h).click(label);
    h.state().log()[from..]
        .iter()
        .filter(|r| !crate::actions::READS.contains(&r.id.as_str()))
        .count()
}

/// The job, the program and the undo history are as they were: the eyes are the view's.
fn unchanged(h: &Harness<'_, Shell>, job: &serde_json::Value) {
    assert_eq!(h.state().job().unwrap(), job);
    assert!(h.state().calc_current("top"));
    assert!(matches!(
        h.state().program_state("top"),
        ProgramState::Judged(_)
    ));
    assert!(!h.state().view().out_of_date());
    assert!(h.state().ws.job.as_ref().unwrap().undo.is_empty());
}

/// The 3D view's header has no *Part* and *Stock* checkboxes: the eyes on the Parts group's
/// and the stock's rows do what they did.
#[test]
fn the_header_has_no_part_and_stock_checkboxes() {
    let (h, ..) = calculated();
    for gone in ["Part", "Stock"] {
        assert!(
            h.query_by_role_and_label(Role::CheckBox, gone).is_none(),
            "{gone}"
        );
    }
    // Simulate stays in the header.
    h.get_by_label(crate::view3d::SIMULATE);
    // The eyes are there instead, open: everything is shown.
    assert_eq!(toggled(&h, HIDE_PARTS), Some(Toggled::True));
    assert_eq!(h.state().view().shown(), (true, true));
}

/// The stock's row (under the folded Properties) has an eye: it hides the setup's stock in the
/// 3D view and runs nothing.
#[test]
fn the_stock_eye_hides_the_stock() {
    let (mut h, ..) = calculated();
    let job = h.state().job().unwrap().clone();
    Script::new(&mut h).click("Unfold Properties of top");
    assert_eq!(toggled(&h, "Hide stock of top"), Some(Toggled::True));
    assert_eq!(click(&mut h, "Hide stock of top"), 0);
    assert_eq!(h.state().view().shown(), (true, false));
    assert!(h.state().tree_row("Stock of top").unwrap().hidden);
    assert_eq!(toggled(&h, "Show stock of top"), Some(Toggled::False));
    unchanged(&h, &job);
    assert_eq!(click(&mut h, "Show stock of top"), 0);
    assert_eq!(h.state().view().shown(), (true, true));
    assert!(!h.state().tree_row("Stock of top").unwrap().hidden);
}

/// The Parts group's eye hides every part's body, overriding each part's own eye, which keeps
/// its state: the part's row is muted ("Hidden by Parts") and its eye still reads open, and
/// showing the group again shows the parts as before. The same for a part hidden by its own
/// eye first: it stays hidden after the group is shown.
#[test]
fn the_parts_eye_hides_every_part_and_restores_them() {
    let (mut h, ..) = calculated();
    let job = h.state().job().unwrap().clone();
    assert_eq!(click(&mut h, HIDE_PARTS), 0);
    assert_eq!(h.state().view().shown(), (false, true));
    assert_eq!(toggled(&h, SHOW_PARTS), Some(Toggled::False));
    let row = h.state().tree_row("Part block").unwrap();
    assert!(!row.hidden);
    assert_eq!(row.hidden_by.as_deref(), Some("Parts"));
    // Its own eye still reads open.
    assert_eq!(toggled(&h, "Hide part block"), Some(Toggled::True));
    unchanged(&h, &job);
    // Shown again: as before.
    assert_eq!(click(&mut h, SHOW_PARTS), 0);
    assert_eq!(h.state().view().shown(), (true, true));
    assert!(h.state().view().parts_hidden().is_empty());
    assert_eq!(h.state().tree_row("Part block").unwrap().hidden_by, None);

    // The part hidden by its own eye, then the group hidden and shown: the part stays hidden.
    click(&mut h, "Hide part block");
    click(&mut h, HIDE_PARTS);
    let row = h.state().tree_row("Part block").unwrap();
    assert!(row.hidden);
    assert_eq!(row.hidden_by.as_deref(), Some("Parts"));
    assert_eq!(toggled(&h, "Show part block"), Some(Toggled::False));
    click(&mut h, SHOW_PARTS);
    assert_eq!(h.state().view().shown(), (true, true));
    assert_eq!(h.state().view().parts_hidden(), ["block"]);
    let row = h.state().tree_row("Part block").unwrap();
    assert!(row.hidden && row.hidden_by.is_none());
    unchanged(&h, &job);
}

/// The Operations group's eye hides every toolpath under it; each operation keeps its own eye,
/// so the group shown again shows exactly the toolpaths that were shown. The Properties group's
/// eye hides the stock under it the same way.
#[test]
fn a_groups_eye_overrides_its_childrens_and_restores_them() {
    let (mut h, free, n1, n2) = calculated();
    let job = h.state().job().unwrap().clone();
    // op-2 hidden by its own eye first.
    click(&mut h, "Hide operation op-2");
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [0, 0, n2]]);
    assert_eq!(toggled(&h, "Hide Operations of top"), Some(Toggled::True));
    assert_eq!(click(&mut h, "Hide Operations of top"), 0);
    assert_eq!(drawn(&h), [[free, 0, 0], [0, 0, n1], [0, 0, n2]]);
    assert_eq!(toggled(&h, "Show Operations of top"), Some(Toggled::False));
    // Both rows muted, their own eyes as they were.
    let (r1, r2) = (
        h.state().tree_row("Operation op-1").unwrap(),
        h.state().tree_row("Operation op-2").unwrap(),
    );
    assert_eq!(r1.hidden_by.as_deref(), Some("Operations"));
    assert_eq!(r2.hidden_by.as_deref(), Some("Operations"));
    assert!(!r1.hidden && r2.hidden);
    assert_eq!(toggled(&h, "Hide operation op-1"), Some(Toggled::True));
    assert_eq!(toggled(&h, "Show operation op-2"), Some(Toggled::False));
    // A child's eye still works under a hidden group: its own state changes, the view not.
    click(&mut h, "Hide operation op-1");
    assert_eq!(drawn(&h), [[free, 0, 0], [0, 0, n1], [0, 0, n2]]);
    click(&mut h, "Show operation op-1");
    unchanged(&h, &job);
    // Shown again: exactly what was shown before.
    assert_eq!(click(&mut h, "Show Operations of top"), 0);
    assert_eq!(drawn(&h), [[free, 0, 0], [n1, 0, 0], [0, 0, n2]]);
    assert_eq!(h.state().view().ops_hidden(), ["op-2"]);
    assert_eq!(
        h.state().tree_row("Operation op-1").unwrap().hidden_by,
        None
    );

    // The Properties group's eye hides the stock, the stock's own eye open.
    assert_eq!(toggled(&h, "Hide Properties of top"), Some(Toggled::True));
    assert_eq!(click(&mut h, "Hide Properties of top"), 0);
    assert_eq!(h.state().view().shown(), (true, false));
    Script::new(&mut h).click("Unfold Properties of top");
    let stock = h.state().tree_row("Stock of top").unwrap();
    assert!(!stock.hidden);
    assert_eq!(stock.hidden_by.as_deref(), Some("Properties"));
    assert_eq!(toggled(&h, "Hide stock of top"), Some(Toggled::True));
    click(&mut h, "Show Properties of top");
    assert_eq!(h.state().view().shown(), (true, true));
    unchanged(&h, &job);
}

/// The eyes' accessible names say what a click does, "Hide Parts" while shown and "Show Parts"
/// while hidden, for every kind of row; nodes with nothing drawn have none. The menus of the
/// Parts and the Operations group offer their eye; *H* on a selected group does the same; a job
/// opened starts with every group shown.
#[test]
fn the_eyes_names_menus_and_key() {
    use crate::workspace::Selection;
    use crate::workspace::SetupGroup;
    let names = |node: &Selection| {
        [false, true].map(|hidden| eye_label(node, hidden).map(|(s, n, _)| format!("{s}{n}")))
    };
    let some = |a: &str, b: &str| [Some(a.to_owned()), Some(b.to_owned())];
    assert_eq!(names(&Selection::Parts), some("Hide Parts", "Show Parts"));
    assert_eq!(
        names(&Selection::Group("top".into(), SetupGroup::Operations)),
        some("Hide Operations of top", "Show Operations of top")
    );
    assert_eq!(
        names(&Selection::Group("top".into(), SetupGroup::Properties)),
        some("Hide Properties of top", "Show Properties of top")
    );
    assert_eq!(
        names(&Selection::Setup("second".into())),
        some("Hide Setup second", "Show Setup second")
    );
    assert_eq!(
        names(&Selection::SetupItem(
            "top".into(),
            crate::workspace::SetupItem::Stock
        )),
        some("Hide stock of top", "Show stock of top")
    );
    for none in [
        Selection::None,
        Selection::Machine,
        Selection::Tools,
        Selection::Tool("t".into()),
        Selection::Program("top".into()),
        Selection::SetupItem("top".into(), crate::workspace::SetupItem::Origin),
    ] {
        assert_eq!(eye_label(&none, false), None, "{none:?}");
    }
    // Every eye's start is a local action (no command) with the H key.
    for &eye in EYES {
        assert!(crate::actions::LOCAL_PREFIXES.contains(&eye), "{eye}");
    }

    let (mut h, ..) = calculated();
    let menu = |h: &Harness<'_, Shell>, node: &Selection| -> Vec<String> {
        h.state()
            .menu_entries(node)
            .into_iter()
            .map(|e| e.label)
            .collect()
    };
    assert!(menu(&h, &Selection::Parts).contains(&"Hide Parts".to_owned()));
    let ops = Selection::Group("top".into(), SetupGroup::Operations);
    assert!(menu(&h, &ops).contains(&"Hide Operations of top".to_owned()));
    // H on the selected Parts row hides them.
    click(&mut h, PARTS);
    Script::new(&mut h).key(HIDE_PARTS, egui::Modifiers::NONE, egui::Key::H);
    assert_eq!(h.state().view().shown(), (false, true));
    assert!(menu(&h, &Selection::Parts).contains(&"Show Parts".to_owned()));
    // A job opened starts with everything shown.
    assert!(h.state_mut().open_job(
        "job.open",
        serde_json::json!({ "job": two_ops_job(), "discard": true })
    ));
    h.run();
    assert_eq!(h.state().view().shown(), (true, true));
    assert!(h.state().ws.hidden_rows.is_empty());
}
