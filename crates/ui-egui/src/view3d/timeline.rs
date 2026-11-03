//! The playback's timeline (architecture §9.1, M2b.22, review findings S1 and S2): the
//! program's steps across the bottom of the canvas, split by operation in run order, with the
//! findings' steps marked. A click or a drag on it moves the playback to that step.
//!
//! The operations' parts come from `job.run`'s `ops` (M2b.12): the lines each operation wrote,
//! by file. A step belongs to the operation whose lines hold its line; the steps of no
//! operation's lines (the moves the post-processor writes before, between and after the
//! operations) belong to none. A finding is marked at the step that runs its line
//! ([`SimData::step_of_line`], M2b.13). Nothing here judges the program or moves a finding: the
//! steps are the oracle's, the lines `job.run`'s and the findings the oracle's report.

use super::playback::SimData;
use egui::Ui;

/// The timeline's accessibility label, and its name in the tooltips.
pub const TIMELINE: &str = "Timeline";

/// The timeline's height, points.
pub const HEIGHT: f32 = 20.0;

/// The lines one operation wrote, named as the timeline shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpLines {
    /// The operation's id, then its name and kind (`rough · Pocket`).
    pub label: String,
    /// An index into the setup's `job.run` files.
    pub file: usize,
    /// The first and last line it wrote, 1-based.
    pub first: usize,
    pub last: usize,
}

/// A finding of the oracle at a line of the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingLine {
    pub file: usize,
    /// 1-based.
    pub line: usize,
    /// It blocks (the error colour); otherwise it warns (the warning colour).
    pub blocking: bool,
    /// What the timeline's tooltip says of it.
    pub text: String,
}

/// What the shell knows of a setup's last calculation for its timeline: the lines each
/// operation wrote, in program order, and the findings at lines.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineSource {
    pub setup: String,
    pub ops: Vec<OpLines>,
    pub findings: Vec<FindingLine>,
}

/// The steps `from..to` (step `i` runs between positions `i` and `i + 1`) and the operation
/// they belong to: an index into [`Timeline::labels`], `None` for steps of no operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub op: Option<usize>,
}

/// A finding marked at position `at`: after the step that runs its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepMark {
    pub at: usize,
    pub blocking: bool,
    pub text: String,
}

/// The timeline of one playback.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline {
    pub steps: usize,
    /// The operations' labels, in the order of [`TimelineSource::ops`].
    pub labels: Vec<String>,
    /// Consecutive runs of steps, together `0..steps`, in order.
    pub spans: Vec<Span>,
    /// By position; at the same position the blocking ones last (drawn on top).
    pub marks: Vec<StepMark>,
}

impl Timeline {
    /// The timeline of `data`, split by `source` when it is for the same setup; without one,
    /// the steps belong to no operation and nothing is marked.
    pub fn build(data: &SimData, source: Option<&TimelineSource>) -> Timeline {
        let steps = data.steps();
        let source = source.filter(|s| s.setup == data.setup);
        let ops = source.map_or(&[][..], |s| s.ops.as_slice());
        let mut spans: Vec<Span> = Vec::new();
        for (i, (&file, &line)) in data.step_files.iter().zip(&data.step_lines).enumerate() {
            let (file, line) = (file as usize, line as usize);
            let op = ops
                .iter()
                .position(|o| o.file == file && o.first <= line && line <= o.last);
            match spans.last_mut() {
                Some(s) if s.op == op && s.to == i => s.to = i + 1,
                _ => spans.push(Span {
                    from: i,
                    to: i + 1,
                    op,
                }),
            }
        }
        let mut marks: Vec<StepMark> = Vec::new();
        for f in source.map_or(&[][..], |s| s.findings.as_slice()) {
            let at = data.step_of_line(f.file, f.line);
            marks.push(StepMark {
                at,
                blocking: f.blocking,
                text: f.text.clone(),
            });
        }
        marks.sort_by_key(|m| (m.at, m.blocking));
        Timeline {
            steps,
            labels: ops.iter().map(|o| o.label.clone()).collect(),
            spans,
            marks,
        }
    }

    /// The operation of the last step run at position `k`; `None` before the first step and
    /// for a step of no operation.
    pub fn op_at(&self, k: usize) -> Option<&str> {
        let step = k.checked_sub(1)?;
        let s = self.spans.iter().find(|s| s.from <= step && step < s.to)?;
        self.labels.get(s.op?).map(String::as_str)
    }

    /// The marks at positions `from..=to`.
    pub fn marks_in(&self, from: usize, to: usize) -> impl Iterator<Item = &StepMark> {
        self.marks
            .iter()
            .filter(move |m| from <= m.at && m.at <= to)
    }
}

/// The position at `x` on a timeline from `left`, `width` wide, of `steps` steps: the nearest
/// one, clamped to `0..=steps`.
pub fn step_at(left: f32, width: f32, steps: usize, x: f32) -> usize {
    let t = (x - left) / width;
    if !t.is_finite() || t <= 0.0 {
        return 0;
    }
    if t >= 1.0 {
        return steps;
    }
    let k = (f64::from(t) * steps as f64).round();
    if k >= steps as f64 { steps } else { k as usize }
}

/// Where position `k` of `steps` is on a timeline from `left`, `width` wide.
pub fn x_of(left: f32, width: f32, steps: usize, k: usize) -> f32 {
    if steps == 0 {
        return left;
    }
    left + width * (k.min(steps) as f64 / steps as f64) as f32
}

/// The fills of the operations' spans, taken in turn so neighbours differ, and of the steps
/// of no operation.
const OP_FILLS: [egui::Color32; 2] = [
    egui::Color32::from_rgb(22, 128, 116),
    egui::Color32::from_rgb(52, 104, 158),
];
const NO_OP_FILL: egui::Color32 = egui::Color32::from_rgb(64, 72, 84);

/// The tooltip line of a span.
fn span_text(t: &Timeline, s: &Span) -> String {
    let what = match s.op.and_then(|i| t.labels.get(i)) {
        Some(l) => l.clone(),
        None => "Moves between the operations".to_owned(),
    };
    let steps = if s.to == s.from + 1 {
        format!("step {}", s.to)
    } else {
        format!("steps {} to {}", s.from + 1, s.to)
    };
    format!("{what}: {steps}")
}

/// Draws the timeline of `t` at position `position`, as wide as `ui` allows; returns the
/// position a click or a drag on it asks for.
pub(super) fn timeline_ui(ui: &mut Ui, t: &Timeline, position: usize) -> Option<usize> {
    let width = ui.available_width().max(32.0);
    let (rect, whole) =
        ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::click_and_drag());
    let steps = t.steps;
    whole.widget_info(|| egui::WidgetInfo::slider(steps > 0, position as f64, TIMELINE));
    let track = rect.shrink2(egui::vec2(0.0, 3.0));
    let x = |k: usize| x_of(track.left(), track.width(), steps, k);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(track, 3.0, crate::theme::color::FIELD);
    let font = egui::FontId::proportional(crate::theme::size::SMALL);
    let played = x(position);
    // The whole timeline, then each span on top of it (a widget of its own, an operation's
    // with its name as its accessibility label); a click or a drag on any of them seeks.
    let base = ui.scope_id().with("playback_timeline");
    let mut responses: Vec<(egui::Response, Option<usize>)> = vec![(whole, None)];
    let mut n_op = 0usize;
    for (i, s) in t.spans.iter().enumerate() {
        let r = egui::Rect::from_x_y_ranges(x(s.from)..=x(s.to), track.y_range());
        let fill = match s.op {
            Some(_) => {
                let f = OP_FILLS.get(n_op % OP_FILLS.len()).copied();
                n_op = n_op.wrapping_add(1);
                f.unwrap_or(NO_OP_FILL)
            }
            None => NO_OP_FILL,
        };
        // What has run in full colour, what is still to come dimmed.
        painter.rect_filled(r, 0.0, fill.gamma_multiply(0.45));
        let done =
            egui::Rect::from_x_y_ranges(r.left()..=played.clamp(r.left(), r.right()), r.y_range());
        if done.width() > 0.0 {
            painter.rect_filled(done, 0.0, fill);
        }
        // A thin gap between neighbours.
        if s.from > 0 {
            painter.vline(
                r.left(),
                r.y_range(),
                egui::Stroke::new(1.0, crate::theme::color::APP),
            );
        }
        let label = s.op.and_then(|o| t.labels.get(o));
        if let Some(l) = label {
            let color = crate::theme::color::HEADING;
            let galley = painter.layout_no_wrap(l.clone(), font.clone(), color);
            if galley.size().x + 8.0 <= r.width() {
                painter.galley(r.center() - galley.size() / 2.0, galley, color);
            }
        }
        if r.width() >= 1.0 {
            let resp = ui.interact(r, base.with(i), egui::Sense::click_and_drag());
            if let Some(l) = label {
                let l = l.clone();
                resp.widget_info(move || {
                    egui::WidgetInfo::labeled(egui::Role::Unknown, true, l.clone())
                });
            }
            responses.push((resp, Some(i)));
        }
    }
    // The findings' marks: a small triangle at the top edge at each one's step.
    for m in &t.marks {
        let c = egui::pos2(x(m.at), rect.top() + 4.0);
        let color = if m.blocking {
            crate::theme::color::ERROR
        } else {
            crate::theme::color::WARNING
        };
        painter.add(egui::Shape::convex_polygon(
            vec![
                c + egui::vec2(-4.0, -4.0),
                c + egui::vec2(4.0, -4.0),
                c + egui::vec2(0.0, 3.0),
            ],
            color,
            egui::Stroke::new(1.0, crate::theme::color::APP),
        ));
    }
    // The position.
    painter.vline(
        played,
        rect.y_range(),
        egui::Stroke::new(2.0, crate::theme::color::HEADING),
    );
    let mut seek = None;
    for (r, _) in &responses {
        if (r.clicked() || r.dragged())
            && let Some(p) = r.interact_pointer_pos()
        {
            seek = Some(step_at(track.left(), track.width(), steps, p.x));
        }
    }
    // The tooltip: the step under the pointer or its span, and the findings near it.
    let hovered = responses.iter().find(|(r, _)| r.hovered());
    if let Some((r, span)) = hovered
        && let Some(p) = r.hover_pos()
        && steps > 0
    {
        let k = step_at(track.left(), track.width(), steps, p.x);
        let mut lines = vec![match span.and_then(|i| t.spans.get(i)) {
            Some(s) => span_text(t, s),
            None => format!("Step {k} of {steps}"),
        }];
        // Four points either side of the pointer, in steps.
        let reach = (4.0 / track.width().max(1.0) * steps as f32).ceil();
        let reach = if reach.is_finite() && reach < steps as f32 {
            reach as usize
        } else {
            steps
        };
        let found: Vec<&StepMark> = t
            .marks_in(k.saturating_sub(reach), k.saturating_add(reach))
            .collect();
        for m in found.iter().take(5) {
            lines.push(format!("Step {}: {}", m.at, m.text));
        }
        if found.len() > 5 {
            lines.push(format!("and {} more", found.len() - 5));
        }
        lines.push("Click or drag to go to a step".to_owned());
        r.clone().on_hover_text_at_pointer(lines.join("\n"));
    }
    seek.filter(|_| steps > 0)
}

#[cfg(test)]
mod tests;
