//! Closed curves of a drawing that cross (`crossing_curves`, issue 467), in the shell: the
//! message shows them in the 3D view, and where the engine says the selected regions' outer
//! curves are clear of them (`select_outer_curves`), the message offers to select those
//! instead.
//!
//! * **Shown.** The error's problems each carry the curves and the point as data
//!   (`Location::Curves`). The error's *Show in 3D view* draws every crossing curve in the
//!   error's colour and marks every place ([`crate::view3d::shown`]); a problem's own button
//!   shows its two curves and its place.
//! * **The other selection is never applied silently.** Its button opens a prompt that says
//!   which operation changes, its selection before and after, and what the operation then
//!   leaves out. Only the prompt's confirm button changes the job: one `job.edit` of the
//!   operation's `geometry.select`, one undo step. The prompt is offered only while the
//!   operation still selects the regions the message was about.
//! * **Numbers.** The job file and the engine's messages count curves and regions from 0, the
//!   app from 1 and calls curves contours ([`crate::labels::contour_number`]). A card and the
//!   prompt show the app's numbers ([`in_app_numbers`]); the details keep the message as
//!   reported.

use crate::Shell;
use crate::icons::Icon;
use crate::messages::Message;
use crate::messages::Scope;
use crate::theme;
use crate::theme::ActionButton;
use crate::view3d::shown::ShownCurves;
use pathcraft_engine::Location;
use pathcraft_engine::code::CROSSING_CURVES;
use pathcraft_engine::code::SELECT_OUTER_CURVES;
use serde_json::Value;
use serde_json::json;

/// The button of the message that offers the outer curves.
pub const SELECT_OUTER: &str = "Select the outer contour…";
/// The prompt's heading and its two buttons.
pub const QUESTION: &str = "Select the outer contour alone?";
pub const CHANGE: &str = "Change the selection";
pub const KEEP: &str = "Keep the selection";

/// An operation's region selection and the curves offered in its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Reselect {
    /// The operation: its setup's and its own index in the job, and its id.
    pub setup: usize,
    pub op: usize,
    pub op_id: String,
    /// The operation's kind (`profile`), for what the change means.
    pub kind: String,
    /// The regions it selects (the job's indices, from 0).
    pub regions: Vec<u64>,
    /// The curves offered (the job's indices, from 0).
    pub curves: Vec<usize>,
}

impl Reselect {
    /// The selection before and after, as the operation's editor words them.
    pub fn before(&self) -> String {
        let list: Vec<String> = self
            .regions
            .iter()
            .map(|r| r.saturating_add(1).to_string())
            .collect();
        crate::labels::chosen_summary(&list.join(", "), "region", "regions")
    }

    pub fn after(&self) -> String {
        crate::labels::chosen_summary(
            &crate::labels::contour_list(&self.curves),
            "contour",
            "contours",
        )
    }

    /// What the operation does differently with the contours alone.
    pub fn consequence(&self) -> &'static str {
        match self.kind.as_str() {
            "profile" => {
                "The operation then cuts along the outer contour only. The shapes inside it \
                 are no longer cut around."
            }
            "pocket" | "adaptive" | "laser_fill" => {
                "The operation then covers everything inside the outer contour. The shapes \
                 inside it are no longer left standing: it cuts or burns over them."
            }
            _ => {
                "The operation then reads the outer contour only. The shapes inside it are \
                 left out of it."
            }
        }
    }

    fn select_pointer(&self) -> String {
        format!(
            "/setups/{}/operations/{}/geometry/select",
            self.setup, self.op
        )
    }
}

/// The prompt's state.
#[derive(Debug, Clone, Default)]
pub struct Crossings {
    /// The change being asked about.
    pub ask: Option<Reselect>,
}

/// A message's text with curves and regions as the app numbers and names them: `curves 1 and
/// 2` reads `contours 2 and 3`, `region 0` reads `region 1`. Only the whole numbers that
/// directly follow one of the words (with `,` and `and` between them) change.
pub fn in_app_numbers(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut counting = false;
    for word in text.split(' ') {
        let bare = word.trim_end_matches([',', ';', ':', '.']);
        let tail = word.get(bare.len()..).unwrap_or("");
        let renamed = match bare {
            "curve" => Some("contour"),
            "curves" => Some("contours"),
            "Curve" => Some("Contour"),
            "Curves" => Some("Contours"),
            "region" | "regions" | "Region" | "Regions" => Some(bare),
            _ => None,
        };
        if let Some(name) = renamed {
            counting = tail.is_empty();
            out.push(format!("{name}{tail}"));
            continue;
        }
        if counting {
            if let Ok(n) = bare.parse::<u64>() {
                // A sentence's full stop ends the list; a comma goes on.
                counting = tail.is_empty() || tail == ",";
                out.push(format!("{}{tail}", n.saturating_add(1)));
                continue;
            }
            counting = bare == "and" && tail.is_empty();
        }
        out.push(word.to_owned());
    }
    out.join(" ")
}

/// Whether `m` is one of this module's messages, whose card shows the app's numbers.
pub fn is_about_curves(m: &Message) -> bool {
    m.code == CROSSING_CURVES || m.code == SELECT_OUTER_CURVES
}

/// The pointer into the job of a location in the open job (`job.get`) or in its file.
fn job_pointer<'a>(l: &'a Location, job_path: Option<&str>) -> Option<&'a str> {
    match l {
        Location::Job { pointer } => Some(pointer),
        Location::File {
            path,
            pointer: Some(p),
            ..
        } if job_path == Some(path.as_str()) => Some(p),
        _ => None,
    }
}

/// The setup and operation indices of a pointer at or under `/setups/i/operations/j`.
fn op_indices(pointer: &str) -> Option<(usize, usize)> {
    let mut parts = pointer.strip_prefix('/')?.split('/');
    let setup = match (parts.next()?, parts.next()?) {
        ("setups", i) => i.parse().ok()?,
        _ => return None,
    };
    match (parts.next()?, parts.next()?) {
        ("operations", j) => Some((setup, j.parse().ok()?)),
        _ => None,
    }
}

impl Shell {
    /// What a `crossing_curves` message shows in the 3D view: a problem its own curves and
    /// place, the error every curve and place of its problems. `None` for any other message,
    /// and for one without curves as data.
    pub(crate) fn curves_of_message(&self, m: &Message) -> Option<ShownCurves> {
        if m.code != CROSSING_CURVES {
            return None;
        }
        let mut shown = ShownCurves::default();
        let mut found = false;
        let own = std::iter::once(m);
        let problems = self
            .msgs
            .all()
            .filter(|c| c.part_of == Some(m.seq) && c.code == CROSSING_CURVES);
        for x in own.chain(problems) {
            let Some(Location::Curves { part, curves, at }) = &x.location else {
                continue;
            };
            found = true;
            if shown.part.is_none() {
                shown.part = part.clone();
            }
            for &c in curves {
                let c = c as usize;
                if !shown.curves.contains(&c) {
                    shown.curves.push(c);
                }
            }
            shown
                .points
                .extend(at.filter(|p| p.iter().all(|c| c.is_finite())));
        }
        found.then_some(shown)
    }

    /// The change a `select_outer_curves` message offers, while the open job's operation
    /// still selects regions: the operation of the error the message came with, its regions as
    /// the job has them, and the message's curves. `None` otherwise (the job changed, the
    /// error points at no operation of the open job).
    pub(crate) fn reselect_of_message(&self, m: &Message) -> Option<Reselect> {
        if m.code != SELECT_OUTER_CURVES {
            return None;
        }
        let Some(Location::Curves { curves, .. }) = &m.location else {
            return None;
        };
        if curves.is_empty() {
            return None;
        }
        let parent = self.msgs.find(m.part_of?)?;
        let j = self.ws.job.as_ref()?;
        let pointer = job_pointer(parent.location.as_ref()?, j.path.as_deref())?;
        let (setup, op) = op_indices(pointer)?;
        let operation = j
            .job
            .get("setups")?
            .get(setup)?
            .get("operations")?
            .get(op)?;
        let regions: Vec<u64> = operation
            .get("geometry")?
            .get("select")?
            .get("regions")?
            .as_array()?
            .iter()
            .map(Value::as_u64)
            .collect::<Option<_>>()?;
        if regions.len() != curves.len() {
            return None;
        }
        Some(Reselect {
            setup,
            op,
            op_id: operation.get("id")?.as_str()?.to_owned(),
            kind: operation
                .get("kind")
                .and_then(Value::as_object)
                .and_then(|k| k.keys().next().cloned())
                .unwrap_or_default(),
            regions,
            curves: curves.iter().map(|&c| c as usize).collect(),
        })
    }

    /// Shows `curves` in the 3D view, on the scene of the job as it is.
    pub(crate) fn show_curves(&mut self, curves: ShownCurves) -> bool {
        if self.ws.job.is_some()
            && self.setup.is_some()
            && (self.view_stale || self.view_setup != self.setup)
        {
            self.refresh_view();
        }
        self.view.show_curves(curves)
    }

    /// Opens the prompt for `change`. Nothing changes until it is confirmed.
    pub(crate) fn ask_reselect(&mut self, change: Reselect) -> bool {
        self.crossings.ask = Some(change);
        self.repaint = true;
        true
    }

    /// The change the prompt asks about, while it is open.
    pub fn reselect_asked(&self) -> Option<&Reselect> {
        self.crossings.ask.as_ref()
    }

    /// The prompt, while it is open: modal, over the whole window.
    pub(crate) fn reselect_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.crossings.ask.clone() else {
            return;
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("reselect_prompt"))
            .frame(
                egui::Frame::new()
                    .fill(theme::color::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::color::GROUP_STROKE))
                    .corner_radius(egui::CornerRadius::same(theme::GROUP_RADIUS))
                    .inner_margin(egui::Margin::same(theme::space::L as i8)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                theme::heading(ui, QUESTION);
                ui.add_space(theme::space::S);
                ui.label(format!(
                    "Operation {}: its geometry changes.",
                    crate::labels::op_name(&ask.op_id, &ask.kind)
                ));
                egui::Grid::new("reselect_before_after")
                    .num_columns(2)
                    .show(ui, |ui| {
                        theme::hint(ui, "Now");
                        ui.label(ask.before());
                        ui.end_row();
                        theme::hint(ui, "After");
                        ui.label(ask.after());
                        ui.end_row();
                    });
                ui.add_space(theme::space::S);
                ui.label(ask.consequence());
                theme::hint(
                    ui,
                    "The drawing stays as it is. This is one change to the job, which Undo \
                     takes back; calculate again afterwards.",
                );
                ui.add_space(theme::space::M);
                ui.horizontal(|ui| {
                    if ui
                        .add(ActionButton::new(CHANGE).icon(Icon::Operation).primary())
                        .on_hover_text(
                            "Sets the operation's geometry to these contours (job.edit, one \
                             undo step)",
                        )
                        .clicked()
                    {
                        answer = Some(true);
                    }
                    if theme::button(ui, KEEP)
                        .on_hover_text("Changes nothing; nothing runs")
                        .clicked()
                    {
                        answer = Some(false);
                    }
                });
            });
        if answer.is_none() && modal.should_close() {
            answer = Some(false);
        }
        let Some(answer) = answer else {
            return;
        };
        self.crossings.ask = None;
        self.repaint = true;
        if answer {
            self.reselect(&ask);
        }
    }

    /// Applies `change`: one `job.edit` of the operation's selection (one undo step). The job
    /// must still select the regions the prompt showed; otherwise nothing is sent and a
    /// message says so.
    pub(crate) fn reselect(&mut self, change: &Reselect) -> bool {
        self.begin(Scope::Edit(format!("op:{}", change.op_id)));
        let now = self
            .ws
            .job
            .as_ref()
            .and_then(|j| j.job.pointer(&change.select_pointer()).cloned());
        if now != Some(json!({ "regions": change.regions })) {
            self.msgs.push(
                pathcraft_engine::Severity::Warning,
                crate::messages::code::NOTHING_CHANGED,
                format!(
                    "The geometry of operation {} changed in the meantime; its selection was \
                     left as it is and no command was sent",
                    change.op_id
                ),
                Some(Location::Job {
                    pointer: change.select_pointer(),
                }),
                None,
            );
            return false;
        }
        self.edit(
            "job.edit",
            json!({
                "patch": [{
                    "op": "add",
                    "path": change.select_pointer(),
                    "value": { "curves": change.curves },
                }],
                "summary": format!(
                    "select {} in place of {} for operation {}",
                    change.after().to_lowercase(),
                    change.before().to_lowercase(),
                    change.op_id
                ),
            }),
        )
        .is_some()
    }
}
