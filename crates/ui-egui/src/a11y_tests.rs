//! M2b.24: the keyboard. The job tree walked with the arrow keys, Home, End and Enter; the
//! ribbon reached in order with Tab and worked with Enter and Space; the focus ring on the
//! shell's widgets; and the rules that keep the tree's keys apart from the shortcuts of
//! M2b.14 (`actions::When`).

use crate::RibbonTab;
use crate::Selection;
use crate::Shell;
use crate::harness::Harness;
use crate::harness::MemHost;
use crate::harness::NodeT;
use crate::harness::Queryable;
use crate::harness::Script;
use crate::harness::TALL;
use crate::harness::egui_kittest::kittest::by;
use crate::harness::harness_sized;
use crate::harness::shell_with;
use crate::job_tree::TreeKey;
use crate::job_tree::TreeMove;
use crate::job_tree::tree_move;
use crate::theme;
use egui::Key;
use egui::Modifiers;

const POCKET_DXF: &[u8] = include_bytes!("../../../corpus/07-pocket-rect/part.dxf");
const PART: &str = crate::abs!("/w/plate.dxf");

/// The corpus 07 pocket job built through the UI, not calculated.
fn pocket() -> Harness<'static, Shell> {
    let mut host = MemHost::default();
    host.files.insert(PART.to_owned(), POCKET_DXF.to_vec());
    let mut h = harness_sized(shell_with(host), TALL);
    crate::harness::build_pocket_job(&mut Script::new(&mut h), PART).unwrap();
    h
}

fn click(h: &mut Harness<'_, Shell>, label: &str) {
    Script::new(h).click(label);
}

fn key(h: &mut Harness<'_, Shell>, k: Key) {
    Script::new(h).key("key", Modifiers::NONE, k);
}

/// The label of the widget with the keyboard focus, and its rectangle.
fn focused(h: &Harness<'_, Shell>) -> Option<(String, egui::Rect)> {
    let n = h.query_all(by().predicate(|n| n.is_focused())).next()?;
    Some((n.accesskit_node().label().unwrap_or_default(), n.rect()))
}

fn focused_label(h: &Harness<'_, Shell>) -> String {
    focused(h).map(|(l, _)| l).unwrap_or_default()
}

fn tree_labels(h: &Harness<'_, Shell>) -> Vec<String> {
    h.state().tree_rows().into_iter().map(|r| r.label).collect()
}

/// Presses Tab until a row of the job tree has the focus; the number of presses.
fn tab_into_tree(h: &mut Harness<'_, Shell>) -> usize {
    for n in 1..200 {
        h.key_press(Key::Tab);
        h.run();
        if tree_labels(h).contains(&focused_label(h)) {
            return n;
        }
    }
    panic!("Tab never reached the job tree");
}

/// What each key does on the pocket job's rows (pure: no drawing).
#[test]
fn the_tree_keys_move_fold_and_open() {
    let h = pocket();
    let rows = h.state().tree_rows();
    let at = |l: &str| rows.iter().position(|r| r.label == l).unwrap();
    // The one setup is quiet (M2c.10): its properties (M2c.6, a group, folded) and its
    // operations are headings of the job.
    let props = at("Properties of top");
    let ops = at("Operations of top");
    let pocket = at("Operation pocket");
    use TreeKey::*;
    assert_eq!(tree_move(&rows, props, Down), TreeMove::Select(ops));
    assert_eq!(tree_move(&rows, ops, Up), TreeMove::Select(props));
    assert_eq!(tree_move(&rows, 0, Up), TreeMove::Stay);
    let last = rows.len() - 1;
    assert_eq!(tree_move(&rows, last, Down), TreeMove::Stay);
    assert_eq!(tree_move(&rows, props, Home), TreeMove::Select(0));
    assert_eq!(tree_move(&rows, props, End), TreeMove::Select(last));
    // Right unfolds a folded node, then moves into it; Left folds, then moves out.
    assert_eq!(
        tree_move(&rows, props, Right),
        TreeMove::Toggle("Properties of top".into())
    );
    assert_eq!(tree_move(&rows, ops, Right), TreeMove::Select(pocket));
    assert_eq!(
        tree_move(&rows, ops, Left),
        TreeMove::Toggle("Operations of top".into())
    );
    assert_eq!(tree_move(&rows, pocket, Left), TreeMove::Select(ops));
    assert_eq!(tree_move(&rows, props, Left), TreeMove::Stay);
    // A node without rows under it: Right does nothing, Left at the top level neither.
    assert_eq!(tree_move(&rows, pocket, Right), TreeMove::Stay);
    assert_eq!(tree_move(&rows, 0, Left), TreeMove::Stay);
    assert_eq!(tree_move(&rows, pocket, Enter), TreeMove::Inspect);
    assert_eq!(tree_move(&[], 0, Down), TreeMove::Stay);
}

/// The tree is one Tab stop, its selected row; the arrow keys move the selection and the
/// focus with it, Left and Right fold and unfold, Enter moves the focus into the inspector
/// to the node's first field. None of them runs a command, and the focus is drawn.
#[test]
fn the_keyboard_walks_the_tree() {
    let mut h = pocket();
    const OPS: &str = "Operations of top";
    click(&mut h, OPS);
    tab_into_tree(&mut h);
    assert_eq!(focused_label(&h), OPS);
    let from = h.state().log().len();
    key(&mut h, Key::ArrowDown);
    // The operations' first row (M2c.6; a heading of the quiet job, M2c.10).
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    assert_eq!(focused_label(&h), "Operation pocket");
    // The ring is drawn around the focused row.
    let (_, rect) = focused(&h).unwrap();
    assert!(theme::focus_visible(&h.ctx));
    assert!(focus_ring_around(&h, rect));
    key(&mut h, Key::ArrowUp);
    assert_eq!(focused_label(&h), OPS);
    // Left folds the operations, Right unfolds them, Right again moves into them.
    key(&mut h, Key::ArrowLeft);
    assert!(!tree_labels(&h).contains(&"Operation pocket".to_owned()));
    assert_eq!(focused_label(&h), OPS);
    key(&mut h, Key::ArrowRight);
    assert!(tree_labels(&h).contains(&"Operation pocket".to_owned()));
    key(&mut h, Key::ArrowRight);
    assert_eq!(focused_label(&h), "Operation pocket");
    key(&mut h, Key::ArrowLeft);
    assert_eq!(focused_label(&h), OPS);
    // Home and End: the first and the last row; the first is the Job (M2f.3).
    key(&mut h, Key::Home);
    assert_eq!(focused_label(&h), crate::job_tree::JOB);
    assert_eq!(h.state().selection(), &Selection::None);
    key(&mut h, Key::End);
    // The last row: the placeholder for the calculation under the program (M2b.18), a row
    // of the tree like any node.
    assert_eq!(focused_label(&h), "To do: calculate top");
    assert_eq!(
        h.state().selection(),
        &Selection::Todo(crate::job_tree::Todo::Calculate("top".into()))
    );
    // The tools: Left folds them, Right unfolds them.
    while focused_label(&h) != crate::job_tree::TOOLS {
        key(&mut h, Key::ArrowUp);
    }
    assert_eq!(
        h.state().tree_row(crate::job_tree::TOOLS).unwrap().folded,
        Some(false)
    );
    key(&mut h, Key::ArrowLeft);
    assert_eq!(
        h.state().tree_row(crate::job_tree::TOOLS).unwrap().folded,
        Some(true)
    );
    key(&mut h, Key::ArrowRight);
    assert_eq!(
        h.state().tree_row(crate::job_tree::TOOLS).unwrap().folded,
        Some(false)
    );
    assert!(
        h.state().log()[from..]
            .iter()
            .all(|r| crate::actions::READS.contains(&r.id.as_str()))
    );
    // Enter on the operation: the focus goes to its editor's first field in the inspector.
    while focused_label(&h) != "Operation pocket" {
        key(&mut h, Key::ArrowDown);
    }
    let from = h.state().log().len();
    key(&mut h, Key::Enter);
    let (label, rect) = focused(&h).expect("the inspector has the focus");
    assert!(
        h.state().regions().inspector.contains_rect(rect),
        "{label} {rect:?}"
    );
    assert!(h.ctx.text_edit_focused() || !label.is_empty(), "{label}");
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    // Enter reached no field: nothing was applied.
    assert!(
        h.state().log()[from..]
            .iter()
            .all(|r| crate::actions::READS.contains(&r.id.as_str()))
    );
    // Shift+Tab goes back to the tree.
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run();
    let mut n = 0;
    while !tree_labels(&h).contains(&focused_label(&h)) && n < 40 {
        h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
        h.run();
        n += 1;
    }
    assert_eq!(focused_label(&h), "Operation pocket");
}

/// Whether the shell drew a focus ring around `rect` last frame.
fn focus_ring_around(h: &Harness<'_, Shell>, rect: egui::Rect) -> bool {
    fn walk(s: &egui::Shape, rect: egui::Rect) -> bool {
        match s {
            egui::Shape::Vec(v) => v.iter().any(|s| walk(s, rect)),
            egui::Shape::Rect(r) => {
                r.stroke.color == theme::color::FOCUS
                    && r.stroke.width >= 2.0
                    && r.rect.contains_rect(rect)
            }
            _ => false,
        }
    }
    h.output().shapes.iter().any(|c| walk(&c.shape, rect))
}

/// The ribbon from Tab: its tabs, the strip, then the selected tab's buttons and fields group by
/// group from left to right, each once, every enabled one, the focus ring around each; Enter
/// and Space work the focused one.
#[test]
fn tab_reaches_the_ribbon_in_order() {
    let mut h = pocket();
    let ribbon = h.state().regions().ribbon;
    let row_top = ribbon.top() + theme::size::TAB_ROW;
    let mut seen: Vec<(String, egui::Rect)> = Vec::new();
    for _ in 0..100 {
        h.key_press(Key::Tab);
        h.run();
        let Some((label, rect)) = focused(&h) else {
            continue;
        };
        if !ribbon.contains_rect(rect) {
            break;
        }
        assert!(focus_ring_around(&h, rect), "{label}");
        assert!(!seen.iter().any(|(l, _)| *l == label), "{label} twice");
        seen.push((label, rect));
    }
    let labels: Vec<&str> = seen.iter().map(|(l, _)| l.as_str()).collect();
    // The tabs first, in their order.
    let tabs: Vec<&str> = RibbonTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(
        labels.get(..tabs.len()),
        Some(tabs.as_slice()),
        "{labels:?}"
    );
    // The groups' row from left to right (a stack top to bottom).
    let row: Vec<&(String, egui::Rect)> = seen.iter().filter(|(_, r)| r.top() > row_top).collect();
    for w in row.windows(2) {
        assert!(
            w[1].1.left() >= w[0].1.left() - 1.0,
            "{} before {}",
            w[0].0,
            w[1].0
        );
    }
    // Every enabled button of the row is reached.
    let buttons: Vec<String> = h
        .get_all(by().role(egui::accesskit::Role::Button))
        .filter(|n| !n.accesskit_node().is_disabled())
        .filter(|n| ribbon.contains_rect(n.rect()) && n.rect().top() > row_top)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert!(buttons.len() > 5, "{buttons:?}");
    for b in &buttons {
        assert!(labels.contains(&b.as_str()), "{b} not reached: {labels:?}");
    }
    // Calculating is the program bar's (M2g.10), not the ribbon's.
    assert!(!labels.contains(&"Calculate all"), "{labels:?}");

    // Enter on a tab selects it; Space on a button presses it.
    let mut h = pocket();
    while focused_label(&h) != "Toolpaths" {
        h.key_press(Key::Tab);
        h.run();
    }
    key(&mut h, Key::Enter);
    assert_eq!(h.state().ribbon_tab(), RibbonTab::Toolpaths);
    while focused_label(&h) != "Add facing" {
        h.key_press(Key::Tab);
        h.run();
    }
    key(&mut h, Key::Space);
    assert_eq!(h.state().selection(), &Selection::NewOp("facing".into()));
}

/// The focus rules (`actions::When`): with a row of the tree focused, the arrows are the
/// tree's and the plain view keys do not fire, Delete removes the focused node and the focus
/// stays in the tree; with nothing focused the arrows move nothing and the plain keys fire.
#[test]
fn the_tree_and_the_shortcuts_keep_to_their_keys() {
    let mut h = pocket();
    click(&mut h, "Operation pocket");
    // Nothing focused: the arrows leave the selection alone.
    assert!(h.ctx.memory(|m| m.focused()).is_none());
    key(&mut h, Key::ArrowDown);
    assert_eq!(h.state().selection(), &Selection::Op("pocket".into()));
    // The tree focused: 1 (the Top view) and F do not fire.
    tab_into_tree(&mut h);
    assert_eq!(focused_label(&h), "Operation pocket");
    h.state_mut().view_mut().camera_mut().yaw = 1.0;
    h.state_mut().view_mut().camera_mut().half_height = 1.0e6;
    key(&mut h, Key::Num1);
    key(&mut h, Key::F);
    assert_eq!(h.state().view().camera().yaw, 1.0);
    assert_eq!(h.state().view().camera().half_height, 1.0e6);
    assert_eq!(focused_label(&h), "Operation pocket");
    // Delete: Remove operation, as without focus; the tree keeps the focus.
    let from = h.state().log().len();
    key(&mut h, Key::Delete);
    let ran: Vec<&str> = h.state().log()[from..]
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| !crate::actions::READS.contains(id))
        .collect();
    assert_eq!(ran, ["op.remove"]);
    assert!(!tree_labels(&h).contains(&"Operation pocket".to_owned()));
    assert!(
        tree_labels(&h).contains(&focused_label(&h)),
        "{:?}",
        focused_label(&h)
    );
    // Escape leaves the tree: the plain keys fire again, the view's with the pointer over it
    // (M2m.15).
    key(&mut h, Key::Escape);
    assert!(h.ctx.memory(|m| m.focused()).is_none());
    let canvas = h.state().view().canvas().unwrap();
    h.hover_at(canvas.center());
    h.run();
    key(&mut h, Key::Num1);
    assert_ne!(h.state().view().camera().yaw, 1.0);
}
