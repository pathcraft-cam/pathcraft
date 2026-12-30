//! The anchor of a part's pose in its inspector (D87, M2g.15): the point of the part its
//! *Position* is typed for, chosen in a small picker.
//!
//! The part's form edits a view of the part ([`Shell::part_view`]) whose move column is the
//! anchor's position, `M a + t` (`pathcraft_engine::pose`); applying it turns the view back
//! into the transform with `t = p − M' a` ([`Shell::part_from_view`]). So a typed position puts
//! the anchor there, and a typed linear map (*Rotate, scale, mirror*) turns the part about the
//! anchor, both in one `job.edit` of the transform as before. With the default anchor, file
//! zero, the view is the part itself.
//!
//! The anchor's point is in the part's own frame and is read with `part.pose` ([`POSE`]): once
//! per part file, units and anchor, kept in [`Anchors`]; file zero needs no call. While it is
//! not known (the call failed: the file cannot be read), the editor says why and its *Position*
//! is the file zero's, as the transform's move column is.
//!
//! The picker: a 3 × 3 grid (the part's own box seen from above, its back at the top), three
//! levels (seen from the front) and *File zero*. Each is a toggle button labelled `Anchor: …`,
//! one `job.edit` of `/parts/<i>/anchor`, one undo step; it never moves the part. A drawing is
//! flat, so it has no levels; its grid is of its box or, with *On the page* ([`PAGE`], M2m.13),
//! of the page its file names (an SVG's size, a DXF's extents), so that *Align with stock*
//! puts the page where the stock is. Like the placement presets the picker waits while the
//! editor holds values not applied.

use crate::Shell;
use crate::theme;
use egui::Ui;
use egui::vec2;
use serde_json::Value;
use serde_json::json;

/// The read of a part's pose (the anchor's point in its own frame).
pub const POSE: &str = "part.pose";

/// Where along one of the part's own axes: its low side, middle or high side.
pub const ALONG: [&str; 3] = ["min", "mid", "max"];

/// The grid's labels, `[y][x]`, low to high (the file's front is Y min, its left X min).
pub const GRID: [[&str; 3]; 3] = [
    [
        "Anchor: front left",
        "Anchor: middle of the front",
        "Anchor: front right",
    ],
    [
        "Anchor: middle of the left side",
        "Anchor: centre",
        "Anchor: middle of the right side",
    ],
    [
        "Anchor: back left",
        "Anchor: middle of the back",
        "Anchor: back right",
    ],
];
/// The levels' labels, low to high.
pub const LEVELS: [&str; 3] = ["Anchor: bottom", "Anchor: half height", "Anchor: top"];
pub const FILE_ZERO: &str = "Anchor: file zero";
/// A drawing's toggle between its box and its page (M2m.13).
pub const PAGE: &str = "Anchor: on the page";

/// Every label of the picker (*On the page* for a drawing only).
pub fn labels() -> impl Iterator<Item = &'static str> {
    GRID.into_iter()
        .flatten()
        .chain(LEVELS)
        .chain([FILE_ZERO, PAGE])
}

/// The anchor's place in the part's own box (or a drawing's page, [`on_page`]), `[x, y, z]` as
/// indices into [`ALONG`]; `None` for file zero (absent, `"file_zero"`) and for a value that
/// does not read.
pub fn box_point(anchor: &Value) -> Option<[usize; 3]> {
    let b = anchor.get("box").or_else(|| anchor.get("page"))?;
    let at = |k: &str| {
        ALONG
            .iter()
            .position(|a| b.get(k).and_then(Value::as_str) == Some(*a))
    };
    Some([at("x")?, at("y")?, at("z")?])
}

/// Whether the anchor is a point of a drawing's page (M2m.13).
pub fn on_page(anchor: &Value) -> bool {
    anchor.get("page").is_some()
}

/// The anchor of `[x, y, z]` of the box.
pub fn anchor_value(p: [usize; 3]) -> Value {
    anchor_in(p, false)
}

/// The anchor of `[x, y, z]` of the box, or of the page with `page`.
pub fn anchor_in(p: [usize; 3], page: bool) -> Value {
    let a = |i: usize| ALONG.get(i).copied().unwrap_or("mid");
    let point = json!({ "x": a(p[0]), "y": a(p[1]), "z": a(p[2]) });
    if page {
        json!({ "page": point })
    } else {
        json!({ "box": point })
    }
}

/// The anchor a picker click gives, from the anchor now: a grid cell keeps the level (the
/// bottom for a drawing or from file zero) and the box or page, a level keeps the cell (the
/// centre from file zero), *On the page* turns between the box and the page keeping the cell
/// (the centre from file zero).
pub fn clicked(label: &str, now: &Value) -> Value {
    if label == FILE_ZERO {
        return json!("file_zero");
    }
    let cur = box_point(now);
    let page = on_page(now);
    if label == PAGE {
        return anchor_in(cur.unwrap_or([1, 1, 0]), !page);
    }
    for (y, row) in GRID.iter().enumerate() {
        if let Some(x) = row.iter().position(|l| *l == label) {
            return anchor_in([x, y, cur.map_or(0, |c| c[2])], page);
        }
    }
    let z = LEVELS.iter().position(|l| *l == label).unwrap_or(0);
    let [x, y] = cur.map_or([1, 1], |c| [c[0], c[1]]);
    anchor_value([x, y, z])
}

/// What a label does, for its tooltip; `page`: the anchor is on the drawing's page.
pub fn what(label: &str, drawing: bool, page: bool) -> String {
    if label == PAGE {
        return "Takes the grid's points from the page the drawing's file names (an SVG's size, \
                a DXF's extents) instead of the box of its curves, so that Align with stock \
                puts the page where the stock is. The part does not move."
            .to_owned();
    }
    if label == FILE_ZERO {
        return "Types the part's Position for its own zero (0, 0, 0 in its file); the part \
                does not move."
            .to_owned();
    }
    let place = label.trim_start_matches("Anchor: ");
    let of = if LEVELS.contains(&label) {
        "of the part's own box, seen from the front (in its file's Z)"
    } else if drawing && page {
        "of the drawing's page, seen from above"
    } else if drawing {
        "of the drawing's box, seen from above"
    } else {
        "of the part's own box, seen from above (in its file's X and Y)"
    };
    format!(
        "Types the part's Position for the {place} {of}; Rotate, scale and mirror turn it about \
         that point. The part does not move."
    )
}

/// The anchor points `part.pose` gave, by the part's file, units and anchor (the anchor's point
/// in the part's own frame depends on nothing else); few are kept.
#[derive(Debug, Default)]
pub struct Anchors {
    known: std::collections::VecDeque<(Value, Result<[f64; 3], String>)>,
}

/// How many anchor points are kept.
const KEPT: usize = 16;

/// What the anchor's point of `part` depends on.
fn key_of(part: &Value) -> Value {
    json!([part["source"], part["units_in_file"], part["anchor"]])
}

impl Anchors {
    fn get(&self, part: &Value) -> Option<&Result<[f64; 3], String>> {
        let k = key_of(part);
        self.known.iter().find(|(key, _)| *key == k).map(|(_, r)| r)
    }

    fn insert(&mut self, part: &Value, r: Result<[f64; 3], String>) {
        let k = key_of(part);
        self.known.retain(|(key, _)| *key != k);
        while self.known.len() >= KEPT {
            self.known.pop_front();
        }
        self.known.push_back((k, r));
    }
}

/// `t` read from a part's transform (absent is the identity).
fn transform(part: &Value) -> Option<[[f64; 4]; 3]> {
    crate::placement::transform_of(part).ok()
}

impl Shell {
    /// The anchor's point of `part` in its own frame, as far as it is known: file zero's
    /// without a call, a box point's once `part.pose` gave it ([`Shell::read_anchor`]).
    pub(crate) fn anchor_point(&self, part: &Value) -> Option<Result<[f64; 3], String>> {
        if box_point(&part["anchor"]).is_none() {
            return Some(Ok([0.0; 3]));
        }
        self.anchors.get(part).cloned()
    }

    /// Reads the anchor's point of part `id` with `part.pose` unless it is known.
    pub(crate) fn read_anchor(&mut self, id: &str, part: &Value) {
        if self.anchor_point(part).is_some() {
            return;
        }
        let r = match self.call(POSE, json!({ "part": id })) {
            Ok(v) => serde_json::from_value::<[f64; 3]>(v["value"]["point"].clone())
                .map_err(|e| format!("part.pose: {e}")),
            Err(e) => Err(e.message.clone()),
        };
        self.anchors.insert(part, r);
    }

    /// The part as its form shows it: its move column the anchor's position (the part itself
    /// for file zero, or while the anchor's point is not known).
    pub(crate) fn part_view(&self, part: &Value) -> Value {
        let (Some(Ok(a)), Some(t)) = (self.anchor_point(part), transform(part)) else {
            return part.clone();
        };
        if a == [0.0; 3] {
            return part.clone();
        }
        let p = pathcraft_engine::pose::position(&t, a);
        let mut view = part.clone();
        let mut shown = t;
        for (row, v) in shown.iter_mut().zip(p) {
            row[3] = round(v);
        }
        view["transform"] = json!(shown);
        view
    }

    /// The part a form's `view` stands for: its move column back from the anchor's position,
    /// `t = p − M' a` for the view's linear map `M'`.
    pub(crate) fn part_from_view(&self, part: &Value, view: &Value) -> Value {
        let (Some(Ok(a)), Some(t)) = (self.anchor_point(part), transform(view)) else {
            return view.clone();
        };
        if a == [0.0; 3] || view.get("transform").is_none() {
            return view.clone();
        }
        let p = [t[0][3], t[1][3], t[2][3]];
        let real = pathcraft_engine::pose::with_position(&t, a, p);
        let mut out = view.clone();
        out["transform"] = json!(real.map(|r| r.map(round)));
        out
    }

    /// The part's editor's anchor: why it is not known, and the picker (one `job.edit` per
    /// click). `dirty`: the form holds values not applied, which a new anchor would misread.
    pub(crate) fn anchor_ui(&mut self, ui: &mut Ui, index: usize, part: &Value, dirty: bool) {
        let id = part["id"].as_str().unwrap_or_default().to_owned();
        let drawing = part["source"]["format"]
            .as_str()
            .is_some_and(|f| matches!(f, "dxf" | "svg"));
        let now = part["anchor"].clone();
        let at = box_point(&now);
        let page = on_page(&now);
        let why = dirty.then_some("Apply the part's changed fields first (Apply part)");
        let mut clicked = None;
        theme::group_about(
            ui,
            None,
            "Anchor",
            Some(
                "The point of the part its Position is typed for, and that Rotate, scale and \
                 mirror turn about. It is a point of the part itself (its file's own box), so \
                 it moves and turns with the part; choosing another never moves the part.",
            ),
            |ui| {
                if let Some(Err(e)) = self.anchor_point(part) {
                    theme::status(
                        ui,
                        theme::Severity::Warning,
                        format!("Where the anchor is cannot be read: {e}"),
                    );
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                    // The grid, its back row at the top.
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                        for (y, row) in GRID.iter().enumerate().rev() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                                for (x, &label) in row.iter().enumerate() {
                                    let on = at.is_some_and(|p| p[0] == x && p[1] == y);
                                    if cell(ui, label, on, why, &what(label, drawing, page)) {
                                        clicked = Some(label);
                                    }
                                }
                            });
                        }
                    });
                    if !drawing {
                        ui.add_space(theme::space::S);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                            for (z, &label) in LEVELS.iter().enumerate().rev() {
                                let on = at.is_some_and(|p| p[2] == z);
                                if cell(ui, label, on, why, &what(label, drawing, page)) {
                                    clicked = Some(label);
                                }
                            }
                        });
                    }
                    ui.add_space(theme::space::S);
                    let r = ui.add_enabled(
                        why.is_none(),
                        egui::Button::selectable(at.is_none(), "File zero"),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            why.is_none(),
                            at.is_none(),
                            FILE_ZERO,
                        )
                    });
                    let tip = what(FILE_ZERO, drawing, page);
                    let r = match why {
                        None => r.on_hover_text(tip),
                        Some(w) => r.on_disabled_hover_text(format!("{tip}\n{w}")),
                    };
                    if r.clicked() {
                        clicked = Some(FILE_ZERO);
                    }
                    if drawing {
                        ui.add_space(theme::space::S);
                        let r = ui.add_enabled(
                            why.is_none(),
                            egui::Button::selectable(page, "On the page"),
                        );
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                why.is_none(),
                                page,
                                PAGE,
                            )
                        });
                        let tip = what(PAGE, drawing, page);
                        let r = match why {
                            None => r.on_hover_text(tip),
                            Some(w) => r.on_disabled_hover_text(format!("{tip}\n{w}")),
                        };
                        if r.clicked() {
                            clicked = Some(PAGE);
                        }
                    }
                });
            },
        );
        let Some(label) = clicked else { return };
        let mut new = clicked_anchor(label, &now);
        if drawing && let Some(p) = box_point(&new) {
            new = anchor_in([p[0], p[1], 0], on_page(&new));
        }
        self.begin(crate::messages::Scope::Edit(format!("part:{id}")));
        if new == now || (box_point(&new).is_none() && box_point(&now).is_none()) {
            self.msgs.push(
                pathcraft_engine::Severity::Info,
                crate::messages::code::NOTHING_CHANGED,
                format!("Part {id} is already anchored there; no command was sent"),
                None,
                None,
            );
            return;
        }
        self.edit(
            "job.edit",
            json!({
                "patch": [{
                    "op": "add",
                    "path": format!("/parts/{index}/anchor"),
                    "value": new,
                }],
                "summary": format!(
                    "anchor part {id}: {}",
                    label.trim_start_matches("Anchor: ")
                ),
            }),
        );
    }
}

/// [`clicked`], named apart from the egui response's method.
fn clicked_anchor(label: &str, now: &Value) -> Value {
    clicked(label, now)
}

/// `x` on the 0.0001 mm grid the transform is kept on, never `-0`.
fn round(x: f64) -> f64 {
    let r = (x * 1e4).round() / 1e4;
    if r == 0.0 { 0.0 } else { r }
}

/// One square of the picker: a toggle button, set where the anchor is. True when clicked.
fn cell(ui: &mut Ui, label: &str, on: bool, why: Option<&str>, tip: &str) -> bool {
    let size = vec2(18.0, 18.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let enabled = why.is_none();
    let r = if enabled {
        r
    } else {
        r.on_disabled_hover_text(format!("{tip}\n{}", why.unwrap_or_default()))
    };
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label));
    let r = if enabled { r.on_hover_text(tip) } else { r };
    if ui.is_rect_visible(rect) {
        let hovered = enabled && (r.hovered() || r.has_focus());
        let fill = if on {
            theme::color::ACCENT
        } else if hovered {
            theme::color::ACCENT.gamma_multiply(0.5)
        } else {
            theme::color::FIELD
        };
        let fill = if enabled {
            fill
        } else {
            fill.gamma_multiply(0.45)
        };
        ui.painter().rect(
            rect.shrink(1.0),
            2.0,
            fill,
            egui::Stroke::new(1.0, theme::color::LABEL),
            egui::StrokeKind::Middle,
        );
        if r.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                3.0,
                egui::Stroke::new(1.0, theme::color::FOCUS),
                egui::StrokeKind::Outside,
            );
        }
    }
    enabled && r.clicked()
}

impl Shell {
    /// Marks the selected part's anchor in the 3D view while its point is known and the view
    /// shows the frame it is worked out for: the job frame, or the selected setup's workpiece
    /// frame (`R (p − o)`, rule 7: through the setup's orientation, never assuming its axes).
    pub(crate) fn sync_anchor_mark(&mut self) {
        let mark = self.anchor_mark();
        self.view.set_anchor_mark(mark);
    }

    fn anchor_mark(&self) -> Option<[f64; 3]> {
        let crate::workspace::Selection::Part(id) = &self.ws.selection else {
            return None;
        };
        let j = self.ws.job.as_ref()?;
        let part = j.job["parts"].get(j.position("parts", id)?)?;
        let a = self.anchor_point(part)?.ok()?;
        let p = pathcraft_engine::pose::position(&transform(part)?, a);
        let crate::view3d::ViewState::Ready(l) = self.view.state() else {
            return None;
        };
        match l.frame {
            crate::view3d::scene::Frame::Job => Some(p),
            // The part turned to an operation's index angle (M6.16): no anchor is shown there.
            crate::view3d::scene::Frame::Operation => None,
            crate::view3d::scene::Frame::Workpiece => {
                let o = l.wcs_origin?;
                let s = j.setups().get(j.setup_index(&l.setup)?)?;
                let r = crate::placement::orientation_of(s).ok()?;
                let d = [0, 1, 2].map(|k| p[k] - o[k]);
                Some([0, 1, 2].map(|i| (0..3).map(|k| r[i][k] * d[k]).sum::<f64>()))
            }
        }
    }
}
