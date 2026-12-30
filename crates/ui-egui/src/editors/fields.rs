//! The fields of every editor (M2b.4): the essential ones first, in titled groups, and the rest
//! under a collapsed "Advanced" section. Every field carries its unit (a quantity's, in its
//! label), a one-line hint and a tooltip, written from the job model's meaning (architecture
//! §3); an empty optional field shows the default the format gives it. A test enumerates every
//! field of every editor and fails on a missing one.
//!
//! Fields the format requires are never under Advanced, so a collapsed section never hides
//! something that must be filled in. Defaults shown here are the format's own (its
//! documented defaults, from the tool, the stock or another field); no machining number is
//! made up.
//!
//! The fields are built in mm, the job's units: a form shows them in its display units
//! (M2c.5, `crate::units::localise`). The defaults and the examples in their texts are
//! written in the display units the builders are given.

use crate::form::Absent;
use crate::form::Field;
use crate::form::Kind;
use crate::form::Variant;
use crate::labels;
use crate::labels::Table;
use crate::rotary::RotaryAxes;
use crate::stock_size::Around;
use crate::units::Units;

/// What an operation's fields show besides the operation: the job's tools and parts, the
/// operation's tool and the stock it starts from, for the defaults its empty fields stand for.
#[derive(Debug, Clone, Default)]
pub(crate) struct OpContext {
    /// The Tool choice's values: the job's tool ids, then the tools of the user's library
    /// (M2b.18, `tool_choice`).
    pub tools: Vec<String>,
    /// The words of the library's tools in the Tool choice.
    pub tool_texts: Vec<(String, String)>,
    pub parts: Vec<String>,
    /// The effective diameter of the operation's tool (its measured diameter, else its
    /// nominal one), mm.
    pub tool_d: Option<f64>,
    /// The stock top in the setup's workpiece frame, from the 3D view's scene of the setup.
    pub stock_top: Option<f64>,
    /// The operation selects regions (from a job file): the Selection offers them, shown, as
    /// a choice (M2d.1: regions are not chosen in the editor, so a new choice of them is not
    /// offered).
    pub regions: bool,
    /// Why *Select geometry* cannot start now (M2d.1): no drawing to choose from, or the
    /// choosing is on already. `None`: it can.
    pub choose: Option<String>,
    /// The row under the Feeds and speeds fields that compares them with the tool's library
    /// preset for the stock material (M2d.9, `library_feeds`); `None`: no row.
    pub library_feeds: Option<Field>,
    /// The chip-load helper's row under the Feeds and speeds fields (M2l.19,
    /// `chip_load::row`); `None`: no row (a laser).
    pub chip_load: Option<Field>,
    /// The flat-bottom V-carving's preset (M5.8, `floor_clearing`): the row whose buttons open
    /// the editors of the pockets that clear its floor; `None`: no row.
    pub floor_clearing: Option<Field>,
    /// The display units the defaults and examples are written in (M2c.5).
    pub units: Units,
    /// The Laser choice's values: the job's laser ids (a laser operation's `tool`, M5.13).
    pub lasers: Vec<String>,
    /// The job's 3D parts (STL, STEP, 3MF): what a laser line or an engraving is projected
    /// onto (M2m.4).
    pub parts_3d: Vec<String>,
    /// The operation's *Project onto* is on, in its form or as saved (M2m.4): a laser line has
    /// no focus height then, and an engraving's bottom is optional.
    pub projected: bool,
    /// The focus height (`heights.top`) the operation has as saved; with *Project onto* on,
    /// applying removes it, which a note under the switch says (M2m.4).
    pub saved_top: Option<f64>,
    /// The rotary joint of a setup held on a rotary axis (M6.16): the operation's index angle
    /// on it is a field. `None` on the table, and for an operation whose tool axis the field
    /// does not edit (`crate::rotary::index_editable`).
    pub index: Option<crate::rotary::RotaryJoint>,
    /// A V-carving's *Inlay* row (M5.40, `crate::inlay::pocket_row`); `None`: no row.
    pub inlay: Option<Field>,
    /// An inlay's plug (M5.40): its row of what it shares with its pocket
    /// (`crate::inlay::plug_row`), shown in place of the values the plug takes from it.
    pub plug: Option<Field>,
    /// A pocket linked to the carving whose floor it clears (M2n.5, `pocket.clears`): its row
    /// of what it takes from the carving (`floor_clearing::follows_row`), shown in place of the
    /// geometry, the Bottom and the Allowance XY.
    pub follows: Option<Field>,
    /// The operation reads no part (M2m.15): engraved text, or a pocket that clears a
    /// V-carving; its part choice is never required.
    pub reads_no_part: bool,
    /// The operation's part is a 3D part (STL, STEP or 3MF; M2m.2): a profile's or a pocket's
    /// bottom then defaults to the part's, as the job format has it.
    pub solid: bool,
    /// The Font choice's values (M2n.2): the single-line fonts built into the engine
    /// (`pathcraft_engine::bundled_fonts`), and the operation's own font when it is none of
    /// them (a job file's, from the fonts directory), named in `font_texts`.
    pub fonts: Vec<String>,
    /// The words of a font that is not built in.
    pub font_texts: Vec<(String, String)>,
    /// What the setup's engraved text is verified against, or why it cannot be (D75), said
    /// under the text's fields before anything is calculated; `None`: no line.
    pub text_verified: Option<String>,
}

/// The key of an engraving's *Engrave text* switch (M2n.2): on, the operation engraves its
/// `geometry.text` and reads no part and no selection.
pub(crate) const TEXT_ON: &str = "/geometry/text#";
/// The engrave editor's switch between a drawing's curves and a line of text.
pub(crate) const ENGRAVE_TEXT: &str = "Engrave text";

/// An engraving's line of text (`geometry.text`, D78; M2n.2): a switch, and under it the text,
/// its font, size, spacing, alignment and place, and what it is verified against.
fn text_field(c: &OpContext) -> Field {
    let mut fields = vec![
        Field::new("Text", "/content", Kind::Text { required: true })
            .hint("The line to engrave")
            .tooltip(
                "One line, at most 4096 characters. It is laid out with the font into curves \
                 the engraving follows as it follows a drawing's; a character the font does \
                 not have is an error when the operation is calculated.",
            ),
        Field::new("Font", "/font", Kind::Choice(c.fonts.clone()))
            .texts(c.font_texts.clone())
            .hint("A single-line font built into PathCraft")
            .tooltip(
                "Single-line fonts are drawn with one stroke of the tool along each letter's \
                 line. The Hershey and EMS fonts are built in (About PathCraft in the \
                 preferences has their notices). A job file may name a font file of the \
                 directory PATHCRAFT_FONTS_DIR instead; a font found in neither is an error \
                 when the operation is calculated.",
            ),
        Field::req("Text height (mm)", "/size")
            .hint("Height of the capital letters")
            .tooltip("The height of the font's capital letters; above 0, at most 1000 mm."),
        Field::num("Letter spacing (mm)", "/spacing")
            .default_text("0")
            .hint("Space added between letters")
            .tooltip("Added after every letter's own advance; negative moves them closer."),
        choices("Alignment", "/align", &labels::TEXT_ALIGN, "left")
            .hint("Which point of the line the position places")
            .tooltip(
                "The position is the start of the first letter (left-aligned text), the \
                 middle of the line (centred) or the end of the last letter (right-aligned).",
            ),
        Field::new(
            "Text position (mm)",
            "/at",
            Kind::Nums {
                n: 2,
                required: true,
            },
        )
        .point()
        .hint("Where the alignment point lies on the baseline")
        .tooltip(
            "X and Y in the setup's workpiece frame (from its origin). The letters stand on \
             the baseline, in the plane of the stock top; text that reaches beyond the stock \
             is a warning when the operation is calculated.",
        ),
    ];
    // How it is verified, before Calculate (D75): a line of its own, always shown.
    if let Some(note) = &c.text_verified {
        fields.push(
            Field::new(TEXT_VERIFIED, "", Kind::Buttons(Vec::new()))
                .note(note)
                .hint("What the engraved text is verified against")
                .tooltip(
                    "Every program is verified against a model of the finished part before \
                     it is written. No model can be derived for engraved text, so the setup \
                     names one: Verify against part, under the setup's Advanced setup fields.",
                ),
        );
    }
    Field::new(
        ENGRAVE_TEXT,
        "/geometry/text",
        Kind::Group {
            optional: true,
            fields,
        },
    )
    .hint("A line of text in place of a drawing's contours")
    .tooltip(
        "Ticked, the operation engraves the line of text below into the stock top and reads \
         no part and no selection; unticked, it follows the contours of a drawing.",
    )
}

/// The label of the line that says what engraved text is verified against (M2n.2).
pub(crate) const TEXT_VERIFIED: &str = "Text verification";

/// *Project onto* (M2m.4, `onto` of a laser line or an engraving, M5.14, M5.15): the curves
/// projected along the tool axis onto the surface of a 3D part of the job, with the number that
/// says how near the surface the work stays (`last`). Off (absent): the curves lie at a fixed
/// height.
fn onto_field(kind_ptr: &str, c: &OpContext, last: Field, what: &str) -> Field {
    Field::new(
        "Project onto",
        &format!("{kind_ptr}/onto"),
        Kind::Group {
            optional: true,
            fields: vec![
                Field::new("Surface part", "/part", Kind::Choice(c.parts_3d.clone()))
                    .hint("The 3D part whose surface the curves are projected onto")
                    .tooltip(
                        "One of the job's 3D parts (STL, STEP or 3MF). The operation's Geometry \
                         part stays the drawing whose curves are projected.",
                    ),
                last,
            ],
        },
    )
    .hint("Follow the surface of a 3D part under the curves")
    .tooltip(&format!(
        "Off (the default): {what} at a fixed height. On: the drawing's curves are projected \
         along the tool axis onto the surface of a 3D part, and {what} along that surface, \
         on top and on slopes alike."
    ))
}

/// The start of the note under a laser line's *Project onto* when it replaces the operation's
/// focus height (M2m.4).
pub(crate) const FOCUS_HEIGHT_REPLACED: &str =
    "The focus follows the surface in place of the focus height";

/// The format's default step down: a quarter of the effective diameter (architecture §3).
pub(crate) const STEP_DOWN_OF_D: f64 = 0.25;
/// The format's default distance of a chamfer's tip below the bevel, mm
/// (`pathcraft_job::CHAMFER_TIP_OFFSET`; the tests compare them).
pub(crate) const CHAMFER_TIP_OFFSET: f64 = 0.5;

/// The format's default overscan of a laser fill (mm), as `default_text` shows it
/// (`pathcraft_job::LASER_OVERSCAN`; a test compares them).
pub(crate) const LASER_OVERSCAN: f64 = 2.0;
/// The format's default facing overrun beyond the tool radius, mm (architecture §3).
pub(crate) const OVERRUN_PAST_RADIUS: f64 = 1.0;

/// A choice with a default in the format, shown in the words of `table`.
fn choices(label: &str, ptr: &str, table: &'static Table, default: &str) -> Field {
    let options: Vec<&str> = table.rows.iter().map(|(v, _)| *v).collect();
    Field::choice_or_default(label, ptr, &options)
        .labels(table)
        .default_text(&format!("default ({})", table.text(default)))
}

/// The operation kinds whose geometry is a 2D drawing, whose depth `heights.bottom` must give.
pub(crate) fn is_planar(kind: &str) -> bool {
    matches!(
        kind,
        "profile" | "pocket" | "adaptive" | "drill" | "thread" | "engrave"
    )
}

/// What sets the width of an engraved line (M5.3), under the Tool: with a V-bit or an engraver
/// the depth does, which a user choosing a bottom has to know.
pub(crate) const ENGRAVE_WIDTH_NOTE: &str = "The line is as wide as the cutter is at the depth \
     of the cut: with a V-bit or an engraver, deeper is wider. Calculate reports the width";

/// What adaptive clearing asks of its tool (M4.4): it makes its own entries, so a user learns
/// here, under the Tool, why a ramp or helix is not offered and when a tool cannot do.
pub(crate) const ADAPTIVE_ENTRY_NOTE: &str = "Enters with its own straight plunges (no ramp or \
     helix): needs a centre-cutting tool, or an open side or hole where it starts";

/// An operation's rest option (M4.8, M4.9): `what` says what it clears on the kind.
fn rest_field(kind_ptr: &str, what: &str) -> Field {
    Field::new("Rest machining", &format!("{kind_ptr}/rest"), Kind::Bool)
        .omit_false()
        .hint("Only the material the operations before it left")
        .tooltip(&format!(
            "Off (the default): the whole selection. On: {what}, from what the enabled \
             operations before this one cut, usually with a larger tool. It needs one before \
             it."
        ))
}

/// The slope limit of a raster or waterline (D53): the range of the part's slope it finishes,
/// optional (absent, everywhere). `split` names the usual split it serves.
fn slope_field(kind_ptr: &str, split: &str) -> Field {
    let deg = |label: &str, ptr: &str, end: &str, default: &str| {
        Field::num(label, ptr)
            .default_text(default)
            .hint(&format!(
                "The {end} slope finished, from 0 (a floor) to 90 (a wall)"
            ))
            .tooltip(&format!(
                "Degrees between a face's outward normal and the tool axis, 0 to 90. Empty: \
                 {default}. At least one of the two ends is given."
            ))
    };
    Field::new(
        "Slope limit",
        &format!("{kind_ptr}/slope"),
        Kind::Group {
            optional: true,
            fields: vec![
                deg("Least slope (deg)", "/min_deg", "least", "0"),
                deg("Greatest slope (deg)", "/max_deg", "greatest", "90"),
            ],
        },
    )
    .hint("Finish only where the part's slope lies in a range")
    .tooltip(&format!(
        "Off (the default): everywhere. On: only where the cutter's footprint covers a face \
         whose slope lies in the range, for example a {split}; two operations whose ranges \
         meet overlap along the dividing slope. Faces turned down are in no range."
    ))
}

/// The tooltip of every Name field: the rules of an id (the job validator's) and what names
/// the item by it.
fn name_tooltip(named_by: &str) -> String {
    format!(
        "The item's one name (its id in the job): 1 to 64 of A-Z, a-z, 0-9, '-', '_' and '.', \
         unique among the job's {named_by}. Renaming it renames it wherever the job names it, \
         in the same undo step."
    )
}

/// An operation's Name (its id, M2c.1); a new operation's may be left empty to be named by its
/// kind.
pub(crate) fn op_name_field(new: bool) -> Field {
    let f = Field::new("Operation name", "/id", Kind::Text { required: !new })
        .hint("A short name, unique in the job: pocket, outline");
    if new {
        f.default_text("named by its kind").tooltip(&format!(
            "{} Left empty, it is named by its kind: drill, or drill-2 where the job has a drill.",
            name_tooltip("operations")
        ))
    } else {
        f.tooltip(&name_tooltip("operations"))
    }
}

/// Makes the Name field of an operation's `fields` that of a new operation.
pub(crate) fn new_op_name(fields: &mut [Field]) {
    for field in fields.iter_mut() {
        if let Kind::Section { fields: inner, .. } = &mut field.kind {
            for x in inner.iter_mut().filter(|x| x.ptr == "/id") {
                *x = op_name_field(true);
            }
        }
    }
}

/// The note under a waterline's *Select geometry* (M2h.12, [`Field::note`]): what limiting it
/// to faces cuts, and that a face it cannot reach is said, so nobody expects a face's floor
/// to be finished by a waterline.
pub(crate) const FACES_NOTE: &str = "The waterline cuts only near the chosen faces: where its \
     cutter comes within the step down (at most the tool radius) of them, at every level. A \
     chosen face no level reaches, such as a flat top or an underside, gets a warning after \
     Calculate.";

/// The fields of an operation of `kind`.
pub(crate) fn op_fields(kind: &str, c: &OpContext) -> Vec<Field> {
    let k = format!("/kind/{kind}");
    // With several parts the validator needs the part named (M2m.15): every kind but facing,
    // and but engraved text and a pocket clearing a V-carving, which read none.
    let several = c.parts.len() > 1;
    let part_required = several && kind != "facing" && !c.reads_no_part;
    let mut part_options = if part_required {
        Vec::new()
    } else {
        vec![String::new()]
    };
    part_options.extend(c.parts.iter().cloned());

    let mut tool = Field::new("Tool", "/tool", Kind::Choice(c.tools.to_vec()))
        .texts(c.tool_texts.clone())
        .hint("A tool of the job, or one from your tool library")
        .tooltip(
            "The tool this operation cuts with; its diameter, flutes and feed presets come from \
             the job's tool (under Tools in the job tree). A tool from your tool library is \
             copied into the job when the operation is applied, in the same undo step. Facing, \
             profile, pocket, adaptive clearing and drill take flat end mills; Z-level \
             roughing, raster finishing and waterline also ball and bull-nose end mills; a \
             chamfer takes a chamfer mill or a V-bit; engraving takes end mills, V-bits and \
             engravers; V-carving a V-bit; thread milling a thread mill.",
        );
    if kind == "adaptive" {
        tool = tool.note(ADAPTIVE_ENTRY_NOTE);
    }
    if kind == "engrave" {
        tool = tool.note(ENGRAVE_WIDTH_NOTE);
    }
    let mut first = vec![op_name_field(false), tool];
    if let Some(j) = &c.index {
        first.push(crate::rotary::index_field(j));
    }
    let operation = Field::section("Operation", first);

    // The contours are chosen in the 3D view (M2d.1, *Select geometry*), never typed; the
    // field shows what is chosen. Regions are shown when the operation has them (a job file's),
    // and are not offered otherwise: nothing in the editor chooses them.
    let mut variants = vec![
        Variant::unit("all"),
        Variant::with(
            "curves",
            vec![
                Field::new(
                    "Contours",
                    "",
                    Kind::IntList {
                        first: 1,
                        one: "contour",
                        many: "contours",
                    },
                )
                .hint("Chosen in the 3D view with Select geometry")
                .tooltip(
                    "The contours (curves) of the drawing this operation works on, closed and \
                 open, numbered from 1 in the order they start in the file, as the 3D view \
                 names them (Contour 1). Select geometry chooses them in the 3D view. The job \
                 file counts them from 0.",
                ),
            ],
        ),
    ];
    if c.regions {
        variants.push(Variant::with(
            "regions",
            vec![
                Field::new(
                    "Regions",
                    "",
                    Kind::IntList {
                        first: 1,
                        one: "region",
                        many: "regions",
                    },
                )
                .hint("From the job file; Select geometry chooses contours instead")
                .tooltip(
                    "The regions the closed contours nest into (even-odd: a contour inside \
                 another is a hole), numbered from 1 in the order of their outer contours in \
                 the file. The job file counts them from 0. Select geometry replaces them with \
                 the contours chosen in the 3D view.",
                ),
            ],
        ));
    }
    // An operation that reads faces (M2h.11: the waterline) chooses faces of its 3D part in
    // the 3D view instead; with them goes the part file they count in, kept and never shown.
    // A pocket on a 3D part chooses its floor and walls the same way (M2j.9), beside the
    // contours of a drawing.
    let by_face =
        crate::view3d::filter::usable_by(kind).contains(crate::view3d::filter::PickKind::Face);
    if by_face {
        variants = vec![Variant::unit("all"), faces_variant()];
    } else if crate::view3d::filter::usable_on(kind, true)
        .contains(crate::view3d::filter::PickKind::Face)
    {
        variants.push(faces_variant());
    }
    // A chamfer on a STEP part picks its B-rep edges in the 3D view instead (M2j.17, D137),
    // with the part file they count in, kept and never shown. The job refuses edges of a
    // drawing; the geometry mode picks the kind the part has.
    if crate::view3d::filter::usable_by(kind).contains(crate::view3d::filter::PickKind::Edge) {
        variants.push(Variant::with(
            "edges",
            vec![
                Field::new(
                    "Edges",
                    "",
                    Kind::IntList {
                        first: 1,
                        one: "edge",
                        many: "edges",
                    },
                )
                .hint("Chosen in the 3D view with Select geometry")
                .tooltip(
                    "The edges of the STEP part this chamfer bevels: its B-rep edges, numbered \
                     from 1 in the file's order, as the 3D view names them (Edge 1). Select \
                     geometry picks them in the 3D view, a click taking the edge's whole chain \
                     round the flat face above it. The job file counts from 0 and records the \
                     file they were chosen in: after the part's file changes, they are chosen \
                     again.",
                ),
                Field::new(
                    "",
                    "#file",
                    Kind::Kept {
                        at: "/geometry/faces_sha256",
                    },
                )
                .hint("The part file the edges were chosen in; kept, not shown")
                .tooltip(
                    "The SHA-256 of the part file the edges count in, recorded with them (the \
                     job file's faces_sha256).",
                ),
            ],
        ));
    }
    let selection = Field::new(
        "Selection",
        "/geometry/select",
        Kind::Variant {
            absent: Absent::First,
            variants,
        },
    )
    .labels(&labels::SELECTION)
    .hint("What of the part this operation works on")
    .tooltip(
        "All of the part: every contour or region. Contours: the ones chosen in the 3D view \
         with Select geometry (open ones too). Faces: the faces of a 3D part chosen in the 3D \
         view (waterline; a pocket's floor and walls). Edges: the edges of a STEP part picked in \
         the 3D view (chamfer). Facing, Z-level roughing and raster finishing work on the whole \
         part only.",
    );
    // Profile, pocket and drill choose their contours in the 3D view (M2d.1).
    let select_geometry = Field::new(
        crate::geometry_mode::SELECT_GEOMETRY,
        "",
        Kind::Request {
            why_not: c.choose.clone(),
        },
    )
    .hint(if by_face {
        "Click faces of the part in the 3D view to add or remove them"
    } else {
        "Click contours in the 3D view to add or remove them"
    })
    .tooltip(if by_face {
        "Starts choosing in the 3D view: a click on a face of the part adds it, a click on a \
         chosen one removes it; Done puts the choice into this editor and its Apply sends it, \
         Cancel or Escape keeps what was chosen before. A STEP part has its faces; a mesh (STL, \
         3MF) offers its planar faces. The waterline then cuts only where its cutter comes within the \
         step down (at most the tool radius) of the chosen faces, as open pieces where a \
         loop leaves them; a chosen face no level reaches gets a warning that says why."
    } else {
        "Starts choosing in the 3D view: a click on a contour of the part adds it, a click on \
         a chosen one removes it; Done puts the choice into this editor and its Apply sends \
         it, Cancel or Escape keeps what was chosen before. A drill drills the full circles \
         among them."
    });
    // Said under the button, before anyone calculates (M2h.12).
    let select_geometry = if by_face {
        select_geometry.note(FACES_NOTE)
    } else {
        select_geometry
    };
    let part = Field::new(
        "Geometry part",
        "/geometry/part",
        Kind::Choice(part_options),
    )
    .default_text(if several {
        "none: choose a part"
    } else {
        "default (the only part)"
    })
    .hint("The part whose geometry is cut")
    .tooltip(
        "Needed when the job has more than one part. Profile, pocket, chamfer and drill read \
             the curves of a 2D drawing (DXF or SVG); Z-level roughing, raster finishing and \
             waterline machine a 3D part (STL, STEP or 3MF).",
    );

    // An engraving of text reads no part and no selection (D78): they give way to the text.
    let (part, selection, select_geometry) = if kind == "engrave" {
        (
            part.hidden_while(TEXT_ON),
            selection.hidden_while(TEXT_ON),
            select_geometry.hidden_while(TEXT_ON),
        )
    } else {
        (part, selection, select_geometry)
    };

    // A laser operation (M5.13) has its own form: a laser, no cutter's fields.
    if matches!(kind, "laser_line" | "laser_fill") {
        return laser_fields(kind, c, part, selection, select_geometry);
    }

    // The kind's own fields: (essential, advanced).
    let dir_at = |at: &str| {
        choices(
            "Direction",
            &format!("{at}/direction"),
            &labels::DIRECTION,
            "climb",
        )
        .hint("Which side of the tool the material is on")
        .tooltip(
            "Climb: the material stays on the right of the tool's travel (the usual choice on \
             a rigid machine; a cleaner wall). Conventional: on the left (for machines with \
             backlash).",
        )
    };
    let dir = || dir_at(&k);
    // A stepover in both units (M2b.20, review E5): a fraction of the diameter also in mm, a
    // length also as a fraction, from the operation's tool.
    let diameter = c.tool_d.filter(|d| d.is_finite() && *d > 0.0);
    let stepover_at = |at: &str, default: &str, most: &str| {
        let f = Field::num("Stepover (× Ø)", &format!("{at}/stepover"))
            .default_text(default)
            .hint("Distance between passes, as a fraction of the tool diameter")
            .tooltip(&format!(
                "Above 0 and at most {most}: 0.4 puts the passes 40 % of the tool diameter \
                 apart. Smaller values cut less per pass and leave a finer floor; a feed preset \
                 of the tool fills it in for its material."
            ));
        match diameter {
            Some(d) => f.also(d, "mm"),
            None => f,
        }
    };
    let stepover = |default: &str, most: &str| stepover_at(&k, default, most);
    let angle = |label: &str| {
        Field::num(label, &format!("{k}/angle"))
            .default_text("0")
            .hint("Direction of the passes, from +X")
            .tooltip("Degrees, counter-clockwise seen from above; 90 runs the passes along Y.")
    };
    // Feed modulation (M4.6): `default` says what the kind does without it.
    let feed_modulation_at = |at: &str, default: &str| {
        Field::new(
            "Feed modulation",
            &format!("{at}/feed_modulation"),
            Kind::Bool,
        )
        .hint("Each move's feed from how much of the tool it engages")
        .tooltip(&format!(
            "{default} With it, each cutting move's feed is scaled so that its largest chip is a \
             straight pass's at the stepover (slower in corners, faster where the tool engages \
             less), from 0.2 to 3 times the cut feed and within the machine's limits; the \
             paths stay the same."
        ))
    };
    let feed_modulation = |default: &str| feed_modulation_at(&k, default);
    // Adaptive clearing's own fields at `at` (the `adaptive` kind's body, or the `adaptive`
    // member of Z-level roughing): (essential, advanced).
    let adaptive_fields = |at: &str| -> (Vec<Field>, Vec<Field>) {
        let mm = |label: &str, field: &str, default: String| {
            Field::num(label, &format!("{at}/{field}")).default_text(&default)
        };
        let d = diameter;
        let of_d = |share: f64, least: f64, name: &str| match d {
            Some(d) => format!("{name} = {}", c.units.num((share * d).max(least))),
            None => name.to_owned(),
        };
        (
            vec![
                Field::num(
                    "Engagement target (deg)",
                    &format!("{at}/target_engagement_deg"),
                )
                .default_text("90")
                .hint("The most of the tool's edge in the material at once")
                .tooltip(
                    "Degrees of the tool's circumference in the cut, from 10 to 180 (180: \
                     a full slot). Where a pass would engage more, the tool loops instead; \
                     what it cannot reach within the target is reported.",
                ),
                stepover_at(
                    at,
                    "0.2",
                    "0.5, and a straight pass must engage 2° less than the target",
                ),
            ],
            vec![
                feed_modulation_at(
                    at,
                    "On (the default): a loop runs mostly in cleared space, and faster there.",
                )
                .absent_on(),
                mm(
                    "Smoothing radius (mm)",
                    "smoothing_radius",
                    of_d(0.5, 0.0, "tool radius"),
                )
                .hint("How round the corners of the inner passes are")
                .tooltip(
                    "0 or more; used up to the tool radius and never below the corner \
                     radius. Rounder passes need fewer loops.",
                ),
                mm(
                    "Corner radius (mm)",
                    "corner_radius",
                    of_d(0.05, 0.2, "Ø / 20, at least 0.2"),
                )
                .hint("The corners of the pass along the walls")
                .tooltip(
                    "From 0.2 mm to the tool radius. What it leaves in the walls' corners \
                     is reported for a finishing or rest operation.",
                ),
                mm("Loop radius (mm)", "loop_radius", of_d(0.25, 0.0, "Ø / 4"))
                    .hint("The size of the loops where a pass would engage too much")
                    .tooltip("From 0.2 mm to the tool radius."),
                dir_at(at),
            ],
        )
    };
    let (own, own_advanced): (Vec<Field>, Vec<Field>) = match kind {
        "facing" => (
            vec![stepover("0.6", "1")],
            vec![
                choices(
                    "Pattern",
                    &format!("{k}/pattern"),
                    &labels::PASS_PATTERN,
                    "zigzag",
                )
                .hint("How the passes join")
                .tooltip(
                    "Zigzag: alternating directions, staying down between passes. One way: \
                     every pass in the same direction, retracting between them.",
                ),
                angle("Pass angle (deg)"),
                Field::num("Overrun (mm)", &format!("{k}/overrun"))
                    .default_text(&match c.tool_d {
                        Some(d) => format!(
                            "tool radius + {} = {}",
                            c.units.num(OVERRUN_PAST_RADIUS),
                            c.units.num(d / 2.0 + OVERRUN_PAST_RADIUS)
                        ),
                        None => format!("tool radius + {}", c.units.num(OVERRUN_PAST_RADIUS)),
                    })
                    .hint("How far each pass runs past the stock edge")
                    .tooltip(
                        "With at least the tool radius the tool enters and leaves the stock \
                         from the side. Shorter, it plunges into material and needs a \
                         centre-cutting tool.",
                    ),
            ],
        ),
        "profile" => (
            vec![
                choices(
                    "Side",
                    &format!("{k}/side"),
                    &labels::PROFILE_SIDE,
                    "outside",
                )
                .hint("Where the tool runs: outside or inside the regions, or on the contours")
                .tooltip(
                    "Outside: the regions are the part that remains (outer boundaries cut \
                     outside, holes inside). Inside: the regions are cut out. On the line: the \
                     tool centre follows the contours, also open ones.",
                ),
                Field::new(
                    "Tabs",
                    &format!("{k}/tabs"),
                    Kind::Group {
                        optional: true,
                        fields: vec![
                            Field::new("Tabs per curve", "/count", Kind::Int { required: true })
                                .hint("Bridges per closed curve, spaced evenly; at least 1")
                                .tooltip(
                                    "A count. The tabs are spread evenly along each closed \
                                     tool path, so the part stays attached until they are cut \
                                     by hand.",
                                ),
                            Field::req("Tab width (mm)", "/width")
                                .hint("Length of each tab along the curve")
                                .tooltip("Measured at the tool centre; above 0."),
                            Field::req("Tab height (mm)", "/height")
                                .hint("How high a tab stands above the bottom")
                                .tooltip(
                                    "Above 0. The levels below the tab top leave the tabs \
                                     standing; above it the profile cuts all round.",
                                ),
                            choices("Tab shape", "/shape", &labels::TAB_SHAPE, "rect")
                                .hint("The tab's section along the curve")
                                .tooltip(
                                    "Rectangle: the tab height over its whole width; the \
                                     levels below the tab top stop at the tab. Triangle: \
                                     rising from the bottom at both ends to the tab height \
                                     at the middle, easier to break off; the tool climbs and \
                                     descends its flanks at feed, so they may be no steeper \
                                     than the tool may ramp (its max ramp angle; without \
                                     one, any angle if it cuts at its centre, none if not). \
                                     Flat end mills only.",
                                ),
                        ],
                    },
                )
                .hint("Bridges that keep a cut-out part attached")
                .tooltip(
                    "Tick to leave tabs standing on the last levels of every closed curve, \
                     so the part does not come loose while it is cut free.",
                ),
                // PCB isolation (M5.9): loops around the copper, with a V-bit or an engraver too.
                Field::new(
                    "Isolation",
                    &format!("{k}/isolation"),
                    Kind::Group {
                        optional: true,
                        fields: vec![
                            Field::new("Passes", "/passes", Kind::Int { required: true })
                                .hint("Loops around the regions, from 1 to 16")
                                .tooltip(
                                    "The first loop touches the regions (the copper); each \
                                     further one runs further out by the cut's width less the \
                                     overlap.",
                                ),
                            Field::num("Overlap (× Ø)", "/overlap")
                                .default_text("0")
                                .hint("Share of the cut's width each loop overlaps the last")
                                .tooltip(
                                    "A share of the cut's width (the tool's diameter at the \
                                     depth): at least 0 and below 1; 0.4 overlaps by 40 %.",
                                ),
                        ],
                    },
                )
                .hint("Isolation passes around the copper of a PCB")
                .tooltip(
                    "Tick to isolate the regions: outside only, without tabs. The cut is as \
                     wide as the tool at the depth: a flat end mill's diameter, or a V-bit's or \
                     an engraver's width there, which Calculate reports. Gaps narrower than \
                     that are not cut, and Calculate says where. A setup with isolation is \
                     verified against its verify part.",
                ),
            ],
            vec![dir()],
        ),
        // Chamfer (M5.5): the bevel's width first; its depth follows from the tool's angle.
        "chamfer" => (
            vec![
                Field::req("Bevel width (mm)", &format!("{k}/width"))
                    .hint("Width of the bevel, from the edge into the part")
                    .tooltip(
                        "Above 0, measured across the tool axis (as seen from above). The \
                         depth follows from the tool: the width divided by the tangent of half \
                         its angle, so a 90° tool cuts the bevel as deep as wide. A bevel the \
                         tool's flank cannot reach at the tip offset is an error.",
                    ),
                choices(
                    "Side",
                    &format!("{k}/side"),
                    &labels::CHAMFER_SIDE,
                    "outside",
                )
                .hint("Where the tool runs: outside or inside the regions")
                .tooltip(
                    "Outside: the regions are the part that remains; their edges are bevelled \
                     (outer boundaries from outside, holes from inside). Inside: the regions \
                     are pockets or holes; the edges of the material around them are bevelled.",
                ),
                Field::num("Tip offset (mm)", &format!("{k}/tip_offset"))
                    .default_text(&c.units.num(CHAMFER_TIP_OFFSET))
                    .hint("How far the tip runs below the bevel")
                    .tooltip(
                        "At least 0. A cone hardly cuts at its tip, so the tip runs this far \
                         below the bevel's lower end and the flank cuts the edge; the tool \
                         centre then runs as far from the wall as the cone is wide at that \
                         height. Where the cone does not fit there (inside corners, narrow \
                         gaps and holes), Calculate reports the edge as not bevelled.",
                    ),
            ],
            vec![dir()],
        ),
        "pocket" => (
            vec![
                stepover("0.4", "1"),
                choices(
                    "Pattern",
                    &format!("{k}/pattern"),
                    &labels::AREA_PATTERN,
                    "offset",
                )
                .hint("Rings along the walls, or parallel passes")
                .tooltip(
                    "Offset rings: rings offset inwards from the boundary (and outwards from \
                     islands). Zigzag: parallel passes at the pattern angle, then one pass \
                     along the boundary.",
                ),
                rest_field(&k, "only the material left inside the regions is pocketed"),
            ],
            vec![
                angle("Pattern angle (deg)"),
                dir(),
                feed_modulation(
                    "Off (the default): every move at the cut feed. With rest machining, the \
                     engagement is measured on what the earlier operations left.",
                ),
            ],
        ),
        // Adaptive clearing (M4.4, M4.11): its engagement target and stepover first; the radii
        // default to the tool's, so they are advanced.
        "adaptive" => adaptive_fields(&k),
        // The holes' diameter range in the main section: which circles a drill takes is its
        // first question (M2l.7).
        "drill" => (
            vec![
                Field::new(
                    "Cycle",
                    &format!("{k}/cycle"),
                    Kind::Variant {
                        absent: Absent::First,
                        variants: vec![
                            Variant::unit("simple"),
                            Variant::with(
                                "dwell",
                                vec![
                                    Field::req("Dwell (s)", "/seconds")
                                        .hint("Pause at the bottom of each hole")
                                        .tooltip("Seconds, above 0 (G82 semantics)."),
                                ],
                            ),
                            Variant::with(
                                "peck",
                                vec![
                                    Field::req("Peck depth (mm)", "/depth")
                                        .hint("Depth drilled before each retract")
                                        .tooltip(
                                            "Above 0. The drill retracts after each peck to clear \
                                         chips (G83 semantics).",
                                        ),
                                ],
                            ),
                        ],
                    },
                )
                .labels(&labels::CYCLE)
                .hint("How each hole is drilled")
                .tooltip(
                    "Simple: straight down and out (G81). Dwell: with a pause at the bottom \
                     (G82). Peck: in steps, retracting after each (G83). Written as plain \
                     moves.",
                ),
                Field::new(
                    "Hole diameters (mm)",
                    &format!("{k}/diameters"),
                    Kind::Nums {
                        n: 2,
                        required: false,
                    },
                )
                .hint("Only circles with a diameter in [min, max] are drilled")
                .tooltip(
                    "Leave both empty to drill every full circle of the selection. Circles \
                     outside the range are reported, never skipped silently.",
                ),
            ],
            vec![
                Field::num("R plane above top (mm)", &format!("{k}/clearance"))
                    .default_text(&c.units.num(2.0))
                    .hint("Where each hole starts at feed, above the top")
                    .tooltip("The R plane of the cycle, measured from the top height; above 0."),
            ],
        ),
        // Thread milling (M5.45): the thread's size first (an M6 is 6 and 1), then where it
        // is cut and which way it turns; the passes, the direction and the circles' range have
        // good defaults.
        "thread" => (
            vec![
                Field::req("Major diameter (mm)", &format!("{k}/major_d"))
                    .hint("The thread's nominal diameter: 6 for M6")
                    .tooltip(
                        "Above 0. The ISO 68-1 basic profile of this diameter and the pitch is \
                         cut, with 60° flanks. Internal: each selected circle is the drilled \
                         hole, at least the minor diameter and below this one. External: each \
                         circle is the boss, above the minor diameter and at most this one.",
                    ),
                Field::req("Pitch (mm)", &format!("{k}/pitch"))
                    .hint("Distance between neighbouring crests: 1 for M6 coarse")
                    .tooltip(
                        "Above 0 and below the major diameter. The thread mill's teeth must \
                         match it: a multi-form tool's pitch differs and is an error.",
                    ),
                choices(
                    "Side",
                    &format!("{k}/side"),
                    &labels::THREAD_SIDE,
                    "internal",
                )
                .hint("A tapped hole, or a thread around a boss")
                .tooltip(
                    "Internal: the tool runs inside each circle, which must be the drilled \
                     hole. External: around each circle, which must be the boss, with room \
                     around it for the tool.",
                ),
                choices("Hand", &format!("{k}/hand"), &labels::THREAD_HAND, "right")
                    .hint("Which way the thread turns")
                    .tooltip(
                        "Right-hand: tightens turning clockwise, seen from the head (the usual \
                         thread). Left-hand: the other way.",
                    ),
            ],
            vec![
                Field::new(
                    "Passes",
                    &format!("{k}/passes"),
                    Kind::Int { required: false },
                )
                .default_text("1")
                .hint("Radial passes the thread's depth is split into")
                .tooltip(
                    "1 to 100, the depth split evenly between them; each pass is one helix \
                         turn per pitch over the thread's length.",
                ),
                dir(),
                Field::new(
                    "Hole diameters (mm)",
                    &format!("{k}/diameters"),
                    Kind::Nums {
                        n: 2,
                        required: false,
                    },
                )
                .hint("Only circles with a diameter in [min, max] are threaded")
                .tooltip(
                    "Leave both empty to thread every full circle of the selection. Circles \
                     outside the range are reported, never skipped silently.",
                ),
            ],
        ),
        // The 3D operations (M3.10). Z-level roughing clears like a pocket, its stepover a
        // fraction of the diameter; a raster's stepover is in mm, chosen for the scallop it
        // leaves (architecture §3).
        "zlevel" => (
            vec![
                stepover("0.4", "0.5 (so the innermost ring leaves no island)"),
                choices(
                    "Pattern",
                    &format!("{k}/pattern"),
                    &labels::AREA_PATTERN,
                    "offset",
                )
                .hint("Rings along the part, or parallel passes, on each level")
                .tooltip(
                    "Offset rings: rings offset inwards from the stock boundary and outwards \
                     from the part's section at each level. Zigzag: parallel passes at the \
                     pattern angle, then one pass along the boundary.",
                ),
                rest_field(&k, "each level is cleared only where material remains"),
                // Adaptive passes (M4.7): the `adaptive` kind's parameters, on each level.
                Field::new(
                    "Adaptive passes",
                    &format!("{k}/adaptive"),
                    Kind::Group {
                        optional: true,
                        fields: {
                            // The offset passes' stepover and direction stand above: these
                            // are named apart from them.
                            let (first, more) = adaptive_fields("");
                            first
                                .into_iter()
                                .chain(more)
                                .map(|mut f| {
                                    if f.label == "Stepover (× Ø)" {
                                        f.label = "Adaptive stepover (× Ø)".to_owned();
                                    } else if f.label == "Direction" {
                                        f.label = "Adaptive direction".to_owned();
                                    }
                                    f
                                })
                                .collect()
                        },
                    },
                )
                .hint("Clear each level within an engagement target, with loops")
                .tooltip(
                    "Tick to clear every level with adaptive clearing's passes instead of \
                     offset rings or zigzag passes: no level move engages the tool more than \
                     the target. The stepover, pattern, pattern angle and direction above \
                     then stay at their defaults (the passes take the ones here), rest \
                     machining stays off (each level already clears only what the earlier \
                     operations left), the tool is a flat end mill, and the entry stays a \
                     plunge: closed material is entered with two vertical plunges, so the \
                     tool must cut at its centre or find an open side.",
                ),
            ],
            vec![angle("Pattern angle (deg)"), dir()],
        ),
        "dropcutter" => (
            vec![
                match diameter {
                    Some(d) => {
                        Field::req("Stepover (mm)", &format!("{k}/stepover")).also(1.0 / d, "× Ø")
                    }
                    None => Field::req("Stepover (mm)", &format!("{k}/stepover")),
                }
                .hint(&format!(
                    "Distance between passes, in {} (not a fraction of the diameter)",
                    c.units.length()
                ))
                .tooltip(
                    "Above 0 and at most the tool diameter. A finishing stepover sets the \
                         scallop it leaves, R − √(R² − (s/2)²) for a ball of radius R, so it is \
                         a length; the format gives it no default.",
                ),
                slope_field(&k, "raster up to 45°, beside a waterline from 45°"),
                rest_field(
                    &k,
                    "the passes are kept where that material stands above the finished surface",
                ),
            ],
            vec![
                choices(
                    "Pattern",
                    &format!("{k}/pattern"),
                    &labels::PASS_PATTERN,
                    "zigzag",
                )
                .hint("How the passes join")
                .tooltip(
                    "Zigzag: each pass joins the next where the move stays on the part. \
                     One way: every pass in the same direction.",
                ),
                angle("Pass angle (deg)"),
            ],
        ),
        "waterline" => (
            vec![
                slope_field(&k, "waterline from 45°, beside a raster up to 45°"),
                // M2m.9: the levels spaced by the surface's slope.
                Field::num("Stepover along surface (mm)", &format!("{k}/stepover"))
                    .default_text("from the step down")
                    .hint(&format!(
                        "Distance between levels along the surface, in {}",
                        c.units.length()
                    ))
                    .tooltip(
                        "Empty (the default): the levels lie evenly, at most the step down \
                         apart. Set: they lie closer over shallow faces, so that at most this \
                         much of the surface lies between two levels (this times the sine of \
                         the slope apart), and still at most the step down apart. Above 0 and \
                         at most the tool diameter.",
                    ),
            ],
            vec![
                dir(),
                Field::new("Flat-area levels", &format!("{k}/flat_levels"), Kind::Bool)
                    .hint("Also a level at every flat upward face of the part")
                    .tooltip(
                        "On (the default): besides the evenly spaced levels, one at the height of \
                         each horizontal upward face plus the Z allowance, so every floor keeps \
                         exactly the allowance.",
                    ),
                // M2h.14: level first (the default) or each stack of contours down to its
                // bottom before the next.
                choices(
                    "Order",
                    &format!("{k}/order"),
                    &labels::WATERLINE_ORDER,
                    "level",
                )
                .hint("Level by level, or each region down to its bottom first")
                .tooltip(
                    "Level by level (the default): every contour of a level before the next level \
                     down. Region by region: the contours stacked from one level to the next \
                     around one feature are cut down to their bottom before the next feature, \
                     which can save retracts between features.",
                ),
            ],
        ),
        // V-carving (M5.7, M5.8): its flat-bottom switch and the floor's clearing pockets.
        "vcarve" => {
            let mut own = vec![
                Field::new("Flat bottom", &format!("{k}/flat_bottom"), Kind::Bool)
                    .omit_false()
                    .hint("Walls down to a flat floor at Bottom, cleared by end mills first")
                    .tooltip(
                        "Off (the default): the bit follows the centre lines, as deep as each place \
                        is wide, so the carving is all sloped walls; Bottom only limits the depth. \
                        On: Bottom is the carving's flat floor (then required). Where a region is \
                        wider than the bit cuts at that depth, the bit follows the outline with \
                        its tip on the floor and cuts the walls down to it; the floor itself is \
                        cleared by a pocket and a rest pocket with end mills before this \
                        operation, which the buttons below add. What still stands on the floor \
                        when the bit comes is a warning with its place.",
                    ),
                Field::num("Start depth (mm)", &format!("{k}/start_depth"))
                    .default_text(&c.units.num(0.0))
                    .hint("How far below the stock top the walls meet the outline")
                    .tooltip(
                        "At least 0 (the default: at the stock top). The walls meet the drawn \
                         outline this far down and go on at the bit's angle above it, into the \
                         material beside the outline: the plug of an inlay, whose start depth is \
                         the pocket's floor depth less the glue gap. Bottom and the bit's cutting \
                         depth still count from the stock top and must lie below it.",
                    ),
            ];
            own.extend(c.floor_clearing.clone());
            own.extend(c.inlay.clone());
            // A plug takes its bit, start depth and floor from its pocket (M5.40): its own
            // values are the inlay's.
            if let Some(row) = &c.plug {
                own = vec![row.clone()];
                own.extend(crate::inlay::plug_fields(&k));
                // Its floor is cleared as a carving's is (M2n.5).
                own.extend(c.floor_clearing.clone());
            }
            (own, Vec::new())
        }
        // Into a 3D part's surface (M2m.4), its depth below the surface.
        "engrave" => {
            let depth = Field::req("Depth below surface (mm)", "/depth")
                .hint("How deep the tool cuts below the part's surface")
                .tooltip(
                    "Above 0 and at most the tool's flute length, along the tool axis, whatever \
                     the slope. With a V-bit or an engraver it also sets the line's width where \
                     the surface is level, which Calculate reports.",
                );
            (
                // Text is engraved into the stock top (the validator refuses it projected).
                vec![onto_field("/kind/engrave", c, depth, "the tool cuts").hidden_while(TEXT_ON)],
                Vec::new(),
            )
        }
        _ => (Vec::new(), Vec::new()),
    };

    let planar = is_planar(kind);
    let bottom = match kind {
        // Projected onto a part (M2m.4): the depth counts from its surface, the bottom is only
        // the lowest the tip may go.
        "engrave" if c.projected => Field::num("Bottom (mm)", "/heights/bottom")
            .default_text("stock bottom")
            .hint("The lowest the tool tip goes")
            .tooltip(
                "Default: the stock bottom. The depth below the surface is the projection's; \
                 where the surface lies lower than this, the tip rides on this height instead.",
            ),
        "engrave" => Field::req("Bottom (mm)", "/heights/bottom")
            .hint("Height of the tool tip along the lines, in the workpiece coordinates")
            .tooltip(&format!(
                "Required: a drawing has no depth of its own. The depth of the engraving is the \
                 top minus this, at most the tool's flute length; with the origin on the stock \
                 top, lines {} deep are {}. A V-bit's or an engraver's line gets wider with \
                 the depth.",
                c.units.len(0.3),
                c.units.num(-0.3)
            )),
        "thread" => Field::req("Bottom (mm)", "/heights/bottom")
            .hint("The lowest the tool tip goes: the thread's lower end")
            .tooltip(
                "Required: a drawing has no depth of its own. In the workpiece frame along the \
                 tool axis. The thread runs from the top down to where the lowest tooth \
                 reaches at this height; a blind hole must be drilled deeper.",
            ),
        // A chamfer's depth comes from its width: the bottom is only the floor it must clear.
        "chamfer" => Field::num("Floor (mm)", "/heights/bottom")
            .default_text("none")
            .hint("A floor beside the edges that the tip must stay above")
            .tooltip(
                "Empty (the default): nothing is checked. Set, in the workpiece frame along \
                 the tool axis: a bevel whose tip (its depth plus the tip offset below the \
                 edge) would run below this height is an error, as for the edge of a pocket's \
                 or a step's floor.",
            ),
        // On a 3D part the picked faces, or the part's outline, give the depth (M2m.2).
        "profile" | "pocket" if c.solid => Field::num("Bottom (mm)", "/heights/bottom")
            .default_text("part bottom")
            .hint("The lowest the tool tip goes")
            .tooltip(
                "Default: the lowest point of the picked faces, or of the part for its \
                 outline. Set, the cut stops at this height, in the workpiece frame along the \
                 tool axis.",
            ),
        _ if planar => Field::req("Bottom (mm)", "/heights/bottom")
            .hint("Depth of the cut, in the workpiece coordinates")
            .tooltip(&format!(
                "Required: a drawing has no depth of its own. Measured along the tool axis in \
                 the workpiece frame; with the origin on the stock top, a cut {} deep is {}.",
                c.units.len(4.0),
                c.units.num(-4.0)
            )),
        "zlevel" | "waterline" => Field::num("Bottom (mm)", "/heights/bottom")
            .default_text("part bottom")
            .hint("Height of the lowest level")
            .tooltip(
                "Default: the part's lowest point, never below the stock bottom. Below the \
                 stock bottom, or not below the top, is an error.",
            ),
        "vcarve" => Field::num("Bottom (mm)", "/heights/bottom")
            .default_text("none: as deep as the bit cuts")
            .hint("The deepest the bit goes; with Flat bottom, the floor")
            .tooltip(&format!(
                "Without Flat bottom: the carving's maximum depth (empty: the bit's cutting \
                 depth); wider places are cut at it and reported. With Flat bottom: the height \
                 of the flat floor, required. In the workpiece frame along the tool axis; with \
                 the origin on the stock top, a floor {} deep is {}.",
                c.units.len(2.0),
                c.units.num(-2.0)
            )),
        "dropcutter" => Field::num("Bottom (mm)", "/heights/bottom")
            .default_text("stock bottom")
            .hint("The lowest the tool tip goes")
            .tooltip(
                "Default: the stock bottom. Where the part lies lower the tip rides on this \
                 height instead, which Calculate reports. Below the stock bottom, or not \
                 below the stock top, is an error.",
            ),
        _ => Field::num("Bottom (mm)", "/heights/bottom")
            .default_text("part top + allowance Z")
            .hint("Height the facing stops at")
            .tooltip(
                "Default: the part's top plus the Z allowance. Below the part top or the stock \
                 bottom is an error.",
            ),
    };
    let step_down = Field::num("Step down (mm)", "/heights/step_down")
        .default_text(&match c.tool_d {
            _ if kind == "engrave" || kind == "chamfer" || kind == "vcarve" => {
                "one pass".to_owned()
            }
            Some(d) => format!("¼ × tool Ø = {}", c.units.num(d * STEP_DOWN_OF_D)),
            None => "¼ × tool Ø".to_owned(),
        })
        .hint(if kind == "chamfer" {
            "Most bevel depth added by each pass"
        } else {
            "Depth of each level"
        })
        .tooltip(if kind == "engrave" {
            "Default: the lines are cut to the bottom in one pass. With a step down each line \
             is cut in levels spread evenly from the top to the bottom, at most this far apart."
        } else if kind == "chamfer" {
            "Empty (the default): the bevel is cut in one pass. Set: in passes of equal depth, \
             at most this deep each, along the same path, the last at the full bevel."
        } else if kind == "vcarve" {
            "Empty (the default): one pass at the full depth. Otherwise the carving is cut in \
             levels at most this far apart, each a carving whose depth is limited to its level; \
             with Flat bottom half as far apart, so that no pass cuts deeper than this."
        } else if kind == "waterline" {
            "The levels are spread evenly from the top to the bottom, at most this far apart, \
             and at most the tool's flute length. On a steep wall it sets the scallop a ball \
             leaves between levels."
        } else {
            "The levels are spread evenly from the top to the bottom, at most this far apart, \
             and at most the tool's flute length. A feed preset of the tool fills it in for its \
             material."
        });
    let mut entry_variants = vec![
        Variant::unit("plunge"),
        Variant::with(
            "ramp",
            vec![
                Field::req("Ramp angle (deg)", "/angle")
                    .hint("Slope of the ramp down to each level")
                    .tooltip(
                        "Above 0, at most 90 and at most the tool's max ramp angle. The \
                             ramp runs along the path itself.",
                    ),
            ],
        ),
        Variant::with(
            "helix",
            vec![
                Field::req("Helix radius (mm)", "/r")
                    .hint("Radius of the spiral down to each level")
                    .tooltip(
                        "Above 0 and below the tool radius, so the helix leaves no core \
                                 standing in its middle.",
                    ),
                Field::req("Helix angle (deg)", "/angle")
                    .hint("Slope of the spiral")
                    .tooltip("Above 0, at most 90 and at most the tool's max ramp angle."),
                Field::new(
                    "Plunge where the helix does not fit",
                    "/or_plunge",
                    Kind::Bool,
                )
                .omit_false()
                .hint("Else such an area is an error")
                .tooltip(
                    "On: an area whose first cut has less room than the helix's width is \
                         entered with a plunge, and a message names it (a tool that does not \
                         cut at its centre still cannot plunge). Off: such an area is an error.",
                ),
            ],
        ),
    ];
    if kind == "engrave" {
        // An engraved line has no room for a helix beside it (the validator refuses one).
        entry_variants.retain(|v| v.name != "helix");
    }
    let entry = Field::new(
        "Entry",
        "/linking/entry",
        Kind::Variant {
            absent: Absent::First,
            variants: entry_variants,
        },
    )
    .labels(&labels::ENTRY)
    .hint("How the tool goes down into material")
    .tooltip(
        "Plunge: straight down (needs a centre-cutting tool). Ramp: down along the path. \
         Helix: down a spiral. A tool that does not cut at its centre needs a ramp or a helix.",
    );
    let mut feeds = vec![
        Field::req("Spindle (rpm)", "/feeds/rpm")
            .hint("Spindle speed")
            .tooltip(
                "Revolutions per minute, within the machine's spindle range. Take it from the \
                 tool maker's data for the stock material; a feed preset of the tool fills it \
                 in.",
            ),
        Field::req("Cut feed (mm/min)", "/feeds/cut")
            .hint("Feed while cutting")
            .tooltip(
                "At most the machine's max_cut feed. Take it from the tool maker's data (chip \
                 load × flutes × rpm); a feed preset of the tool fills it in.",
            ),
        Field::req("Plunge feed (mm/min)", "/feeds/plunge")
            .hint("Feed going down into material")
            .tooltip(
                "At most the machine's max_plunge feed; usually well below the cut feed. A feed \
                 preset of the tool fills it in.",
            ),
    ];

    let mut out = vec![operation];
    // Which of the shared fields the kind's strategy reads (architecture §3): a drill reads only
    // its top and bottom and retracts fully; facing cuts the whole stock top, from outside it,
    // so it has no wall allowance and no leads. The 3D operations machine the whole of their
    // part (selection `all` only), leave both allowances on it, and have no waste side to lead
    // into except a waterline's lead-in; a raster follows the part in one pass, so it has no
    // top and no step down (the validator refuses them).
    let solid = matches!(kind, "zlevel" | "waterline" | "dropcutter");
    // A chamfer runs along walls like a profile: an allowance across the axis, an entry and
    // leads on the waste side.
    let bevel = kind == "chamfer";
    let walls = matches!(kind, "profile" | "pocket") || bevel;
    // Adaptive clearing makes its own entries (two plunges, or a place free of material) and has
    // no waste side to lead from: no entry, leads or ramp feed (the validator refuses the first
    // two), its tool's note says why.
    let own_entries = kind == "adaptive";
    // V-carving plunges onto its centre lines, from the stock top, with the bit's flanks as the
    // walls (M5.7): no entry, leads, top, allowances or ramp feed (the validator refuses them).
    let carving = kind == "vcarve";
    // A thread mill cuts each thread in helix turns from its own leads (M5.44): no levels,
    // allowances, entry, leads or ramp and lead feeds (the validator refuses them).
    let helix = kind == "thread";
    let levels = !matches!(kind, "drill" | "dropcutter" | "thread");
    // A chamfer leaves its cut straight up at feed: a lead-in only, as a waterline.
    let (lead_in, lead_out) = (walls || kind == "waterline", walls && !bevel);
    // The entry is essential where the tool goes down into material along the cut, a pocket's,
    // a profile's or a roughing level's: a tool that cannot plunge needs a ramp or a helix.
    let entry_first = walls || kind == "zlevel";
    // The geometry: a facing's can only be all, so all of it is advanced; a 3D operation's part
    // matters (a job may hold a drawing and a mesh), its selection can only be all.
    let mut geometry_advanced = Vec::new();
    match kind {
        "facing" => geometry_advanced.extend([part, selection]),
        // Its faces are chosen in the 3D view, as a 2D operation's contours are (M2h.11).
        _ if by_face => out.push(Field::section(
            "Geometry selection",
            vec![part, selection, select_geometry],
        )),
        _ if solid => {
            out.push(Field::section("Geometry selection", vec![part]));
            geometry_advanced.push(selection);
        }
        "engrave" => out.push(Field::section(
            "Geometry selection",
            vec![text_field(c), part, selection, select_geometry],
        )),
        // A linked pocket takes its part and regions from its carving (M2n.5).
        "pocket" if c.follows.is_some() => out.push(Field::section(
            "Geometry selection",
            c.follows.iter().cloned().collect(),
        )),
        _ => out.push(Field::section(
            "Geometry selection",
            vec![part, selection, select_geometry],
        )),
    }
    if !own.is_empty() {
        out.push(Field::section(&super::kind_title(kind), own));
    }
    // A linked pocket's floor and wall allowance are its carving's.
    let follows = kind == "pocket" && c.follows.is_some();
    let mut depth = if c.plug.is_some() || follows {
        Vec::new()
    } else {
        vec![bottom]
    };
    if levels {
        depth.push(step_down);
    }
    if entry_first {
        depth.push(entry.clone());
    }
    out.push(Field::section("Depth", depth));
    // A drill only plunges (M2l.7): no cut feed of its own; the plunge feed writes it as well,
    // so the format's required `cut` holds a feed the machine takes.
    if kind == "drill" {
        feeds.retain(|f| f.ptr != "/feeds/cut");
        for f in &mut feeds {
            if f.ptr == "/feeds/plunge" {
                *f = f.clone().copy_to("/feeds/cut").tooltip(
                    "The feed each hole is drilled at, at most the machine's max_plunge feed. \
                     The operation's cut feed takes the same value: a drill does not cut \
                     sideways. A feed preset of the tool fills it in.",
                );
            }
        }
    }
    feeds.extend(c.library_feeds.clone());
    feeds.extend(c.chip_load.clone());
    out.push(Field::section("Feeds and speeds", feeds));

    // Advanced: everything with a good default.
    let mut advanced = Vec::new();
    if !geometry_advanced.is_empty() {
        advanced.push(Field::section("Geometry selection", geometry_advanced));
    }
    if !own_advanced.is_empty() {
        let title = format!("{} options", super::kind_title(kind));
        advanced.push(Field::section(&title, own_advanced));
    }
    let mut heights = Vec::new();
    match kind {
        // A raster has no top: it follows the part in one pass; a V-carving starts at the
        // stock top.
        "dropcutter" | "vcarve" => {}
        // An engraving is cut into the stock top; another top is unsupported.
        "engrave" => {}
        // A waterline's first level is one step below the part's top.
        "waterline" => heights.push(
            Field::num("Top (mm)", "/heights/top")
                .default_text("part top")
                .hint("Height the levels start one step below")
                .tooltip(
                    "Default: the part's top, at most the stock top. In the workpiece frame \
                     along the tool axis; the bottom must lie below it.",
                ),
        ),
        "thread" => heights.push(
            Field::num("Top (mm)", "/heights/top")
                .default_text(&match c.stock_top {
                    Some(z) => format!("stock top = {}", c.units.num(z)),
                    None => "stock top".to_owned(),
                })
                .hint("The thread's upper end")
                .tooltip(
                    "Default: the stock top. The thread is whole up to its top, so the top \
                     needs air above it: a top below the stock top is not supported yet, and \
                     Calculate reports it.",
                ),
        ),
        _ => heights.push(
            Field::num("Top (mm)", "/heights/top")
                .default_text(&match c.stock_top {
                    Some(z) => format!("stock top = {}", c.units.num(z)),
                    None => "stock top".to_owned(),
                })
                .hint(if bevel {
                    "Height of the edges that are bevelled"
                } else {
                    "Height the first level starts from"
                })
                .tooltip(if bevel {
                    "The stock top, the only height supported: chamfer bevels the edges at \
                     the stock top. A step's or a boss's top below it is not supported yet (the \
                     cone widens above a lower edge into the material that stands higher \
                     beside it); Calculate reports another height as an error."
                } else {
                    "Default: the stock top. In the workpiece frame along the tool axis; must \
                     not be below the bottom."
                }),
        ),
    }
    if follows {
        // The wall allowance is its carving's.
    } else if walls || own_entries {
        heights.push(
            Field::num("Allowance XY (mm)", "/heights/allowance_xy")
                .default_text("0")
                .hint(if bevel {
                    "Material left on the bevel, across the tool axis"
                } else {
                    "Material left on the walls"
                })
                .tooltip(if bevel {
                    "Not negative. The tool runs this much further from the edge, so the bevel \
                     comes out that much narrower; 0 cuts the full width."
                } else {
                    "Not negative. Leave some for a finishing pass; 0 cuts to the drawn size."
                }),
        );
    } else if solid {
        heights.push(
            Field::num("Allowance XY (mm)", "/heights/allowance_xy")
                .default_text("0")
                .hint("Material left on the part, across the tool axis")
                .tooltip(
                    "Not negative. The cutter is kept this much farther from the part sideways \
                     (exactly this much beside a vertical wall); leave some after roughing for \
                     the finishing pass, 0 cuts to the part.",
                ),
        );
    }
    if solid {
        heights.push(
            Field::num("Allowance Z (mm)", "/heights/allowance_z")
                .default_text("0")
                .hint("Material left on the part, along the tool axis")
                .tooltip(
                    "Not negative. The tool tip stays this much above the part (exactly this \
                     much above a flat floor); 0 cuts to the part.",
                ),
        );
    } else if levels && !carving && kind != "engrave" {
        // An engraving's tip runs on its lines at the bottom: no allowance (the validator
        // refuses both).
        heights.push(
            Field::num("Allowance Z (mm)", "/heights/allowance_z")
                .default_text("0")
                .hint(if bevel {
                    "Material left on the bevel, along the tool axis"
                } else {
                    "Material left on the floor"
                })
                .tooltip(if bevel {
                    "Not negative. The tool runs this much higher; 0 cuts the full depth."
                } else {
                    "Not negative. The bottom is raised by it; 0 cuts to the bottom height."
                }),
        );
    }
    if !heights.is_empty() {
        advanced.push(Field::section("Heights", heights));
    }
    let ramp = Field::num("Ramp feed (mm/min)", "/feeds/ramp")
        .default_text("the plunge feed")
        .hint("Feed along a ramp or helix entry")
        .tooltip("Above 0 and at most the machine's max_cut feed.");
    let lead_feed = Field::num("Lead feed (mm/min)", "/feeds/lead")
        .default_text("the cut feed")
        .hint("Feed along lead-ins and lead-outs")
        .tooltip("Above 0 and at most the machine's max_cut feed.");
    match kind {
        _ if kind == "drill" || helix || own_entries || carving => {}
        _ if lead_in || lead_out => advanced.push(Field::section("Feeds", vec![ramp, lead_feed])),
        _ => advanced.push(Field::section("Feeds", vec![ramp])),
    }
    let lead = |label: &str, ptr: &str, what: &str| {
        Field::new(
            label,
            ptr,
            Kind::Variant {
                absent: Absent::Omit,
                variants: vec![
                    Variant::with(
                        "arc",
                        vec![
                            Field::req(&format!("{label} radius (mm)"), "/r")
                                .hint("Radius of the tangent arc")
                                .tooltip("Above 0; it must fit in the room beside the path."),
                        ],
                    ),
                    Variant::with(
                        "line",
                        vec![
                            Field::req(&format!("{label} length (mm)"), "/length")
                                .hint("Length of the tangent line")
                                .tooltip("Above 0; it must fit in the room beside the path."),
                        ],
                    ),
                ],
            },
        )
        .labels(&labels::LEAD)
        .default_text("None")
        .hint(&format!("A tangent move {what} each cut"))
        .tooltip(
            "None: the cut starts and ends on the path. Arc or Line: a tangent move on the \
             waste side, which avoids a mark where the tool enters or leaves the wall.",
        )
    };
    let mut linking = Vec::new();
    if !entry_first && kind != "drill" && !helix && !own_entries && !carving {
        linking.push(entry);
    }
    if lead_in {
        linking.push(lead("Lead-in", "/linking/lead_in", "into"));
    }
    if lead_out {
        linking.push(lead("Lead-out", "/linking/lead_out", "out of"));
    }
    linking.push(
        choices("Retract", "/linking/retract", &labels::RETRACT, "full")
            .hint("How the tool moves between cuts")
            .tooltip(
                "Full: up to the safe height before every move across (the strict rapid \
                 policy). Keep down: raster finishing and waterline feed along the part's \
                 surface between nearby cuts instead (within three tool diameters), and a \
                 profile goes down from one level of a closed loop to the next without \
                 lifting; other moves retract fully. Minimum is part of the format but not \
                 implemented yet: Calculate reports it.",
            ),
    );
    advanced.push(Field::section("Entry and linking", linking));
    out.push(Field::advanced_for("Advanced operation fields", advanced));
    out
}

/// The form of a laser operation (`laser_line`, `laser_fill`, M5.13): the laser, the drawing's
/// curves or regions, the kind's power and its own fields (a laser line's *Project onto*,
/// M2m.4), the feeds without a spindle speed (a new laser operation starts with `rpm` 0, which
/// the form leaves as it is), and the focus height, but on a projected line. A laser has no depth, allowance, entry, lead or keep-down link (the validator refuses
/// them), so the form has none.
fn laser_fields(
    kind: &str,
    c: &OpContext,
    part: Field,
    selection: Field,
    select_geometry: Field,
) -> Vec<Field> {
    let k = format!("/kind/{kind}");
    let laser = Field::new("Laser", "/tool", Kind::Choice(c.lasers.clone()))
        .hint("A laser of the job")
        .tooltip(
            "The laser this operation burns with, one of the job's lasers (its spot diameter, \
             focus distance and power range). A setup works with one head: its operations are \
             all laser operations with one laser, or all spindle operations.",
        );
    let operation = Field::section("Operation", vec![op_name_field(false), laser]);
    let power = Field::req("Power (× full)", &format!("{k}/power"))
        .hint("Beam power while burning, a fraction of full power")
        .tooltip(
            "A fraction of full power, above 0 and at most 1 (0.5 is half power), within the \
             laser's and the machine's power range. The post \
             writes it as S = power × the machine's full-power S value (GRBL's $30), with \
             dynamic power (M4).",
        );
    let own =
        match kind {
            "laser_line" => {
                vec![
            power,
            Field::new("Passes", &format!("{k}/passes"), Kind::Int { required: false })
                .default_text("1")
                .hint("How often each curve is burnt")
                .tooltip(
                    "At least 1. Engraving burns once; cutting through thicker material burns \
                     several passes, the focus lowered by the focus step after each.",
                ),
            Field::num("Focus step (mm)", &format!("{k}/focus_step"))
                .default_text(&c.units.num(0.0))
                .hint("How far the focus goes down after each pass")
                .tooltip(
                    "At least 0, so the focus follows the cut into the material. The lowest \
                     focus stays above the stock's bottom.",
                ),
            {
                let mut f = onto_field(&k, c, Field::req("Focus tolerance (mm)", "/focus_tolerance")
                    .hint("How far the focus may lie from the surface")
                    .tooltip(
                        "Above 0: the laser's depth of focus for the line it should burn, along \
                         the tool axis. Where the focus would lie further from the surface under \
                         the curve, Calculate says the line is burnt out of focus there.",
                    ), "the beam is focused");
                // Said, never dropped silently: the projection replaces the focus height.
                if let (true, Some(z)) = (c.projected, c.saved_top) {
                    f = f.note(&format!(
                        "{FOCUS_HEIGHT_REPLACED} ({}): applying removes it",
                        c.units.len(z)
                    ));
                }
                f
            },
        ]
            }
            _ => vec![
                power,
                Field::num("Line spacing (mm)", &format!("{k}/spacing"))
                    .default_text("half the spot")
                    .hint("Distance between the raster lines")
                    .tooltip(
                        "Above 0. The default, half the laser's spot, burns every point of the \
                     region, also where its edge runs nearly along the lines. Lines further \
                     apart than the spot leave unburnt strips (a warning).",
                    ),
                Field::num("Raster angle (deg)", &format!("{k}/angle"))
                    .default_text("0")
                    .hint("Direction of the raster lines")
                    .tooltip("Degrees from +X, counter-clockwise seen from above."),
                Field::num("Overscan (mm)", &format!("{k}/overscan"))
                    .default_text(&c.units.num(LASER_OVERSCAN))
                    .hint("How far each line runs past the region, the beam off")
                    .tooltip(
                        "At least 0. The head reaches its speed before it burns, and steps over to \
                     the next line there.",
                    ),
            ],
        };
    let feeds = vec![
        Field::req("Burn feed (mm/min)", "/feeds/cut")
            .hint("Speed while burning")
            .tooltip(
                "At most the machine's max_cut feed. With dynamic power the controller scales \
                 the power with the actual speed; a feed above the machine's limits is an error, \
                 never lowered (it would burn more).",
            ),
        Field::req("Focus feed (mm/min)", "/feeds/plunge")
            .hint("Speed of the focus steps between passes")
            .tooltip("At most the machine's max_plunge feed."),
    ];
    let focus = Field::num("Focus height (mm)", "/heights/top")
        .default_text("the stock top")
        .hint("Where the beam is focused")
        .tooltip(
            "In the setup's workpiece frame, below the clearance height and above the stock's \
             bottom. Set Z zero with the laser's focus there before running.",
        );
    let mut out = vec![
        operation,
        Field::section("Geometry selection", vec![part, selection, select_geometry]),
        Field::section(&super::kind_title(kind), own),
        Field::section("Feeds", feeds),
    ];
    // Projected onto a part (M2m.4), the focus follows its surface: no focus height.
    if !(kind == "laser_line" && c.projected) {
        out.push(Field::advanced_for(
            "Advanced operation fields",
            vec![Field::section("Focus", vec![focus])],
        ));
    }
    out
}

/// What a laser line or an engraving projected onto a part (M2m.4) leaves out: its
/// `heights.top`, which does not apply to it (the focus or the depth follows the surface).
/// The editor hides the field; this removes a value the operation had before it was projected.
pub(crate) fn drop_top_when_projected(op: &mut serde_json::Value) {
    let projected = ["laser_line", "engrave"]
        .iter()
        .any(|k| op["kind"][*k]["onto"].is_object());
    if projected
        && let Some(h) = op
            .get_mut("heights")
            .and_then(serde_json::Value::as_object_mut)
    {
        h.remove("top");
    }
}

/// The stock's material field alone, for tests of its kinds (M2h.2).
#[cfg(test)]
pub(crate) fn stock_material_field() -> Field {
    material("Material", "/material", Absent::Ask)
}

/// The preset material field alone, for tests of the tool's default preset (M2h.3).
#[cfg(test)]
pub(crate) fn preset_material_field() -> Field {
    preset_material()
}

/// What the material choice of a preset shows for none: the tool's default (M2h.1).
pub(crate) const DEFAULT_PRESET: &str = "default (any material)";

/// A feed preset's material: one material, or none for the tool's default (M2h.3), which a
/// new operation takes when the tool has no preset for the stock's material.
fn preset_material() -> Field {
    material("Preset material", "/material", Absent::Omit)
        .default_text(DEFAULT_PRESET)
        .hint("The stock material these feeds are for, or the tool's default")
        .tooltip(
            "A new operation on stock of this material takes these feeds. The default (no \
             material, at most one per tool) is taken when the tool has no preset for the \
             stock's material nor a close one.",
        )
}

/// The material of a stock (no default in the format: it is chosen, `absent` [`Absent::Ask`])
/// or a feed preset (none is the tool's default, [`Absent::Omit`]).
fn material(label: &str, ptr: &str, absent: Absent) -> Field {
    let kind = |what: &str| {
        Field::new(
            &format!("{what} kind"),
            "/kind",
            Kind::Text { required: false },
        )
        .omit_empty()
        .default_text(&format!("any {}", what.to_lowercase()))
        .hint("Its name, as the tool presets name it; empty for any")
        .tooltip(
            "Free text, optional. A feed preset is found by the closest material: the preset \
             for this kind, else one for the class without a kind, else one for the class with \
             any kind (the editor names it); never one of another material.",
        )
    };
    Field::new(
        label,
        ptr,
        Kind::Variant {
            absent,
            variants: vec![
                Variant::unit("aluminium"),
                Variant::with("plastic", vec![kind("Plastic")]),
                Variant::with("wood", vec![kind("Wood")]),
                Variant::unit("pcb"),
                Variant::with(
                    "other",
                    vec![
                        Field::new("Material name", "", Kind::Text { required: true })
                            .hint("Its name, as the tool presets name it")
                            .tooltip(
                                "Free text; a feed preset applies when its material is the same.",
                            ),
                    ],
                ),
            ],
        },
    )
    .labels(&labels::MATERIAL)
}

/// The fields of a setup. `around` is what its stock is placed against when it is given by its
/// size ([`Shell::stock_around`](crate::Shell)).
#[cfg(test)]
pub(crate) fn setup_fields(parts: &[String], around: &Around) -> Vec<Field> {
    setup_fields_in(parts, around, Units::Mm, &RotaryAxes::default())
}

/// [`setup_fields`], its defaults and examples in `units` (M2c.5), the rotary workholding
/// offering the machine's rotary joints `rotary` (M6.16, `crate::rotary`).
pub(crate) fn setup_fields_in(
    parts: &[String],
    around: &Around,
    units: Units,
    rotary: &RotaryAxes,
) -> Vec<Field> {
    let point = |label: &str, ptr: &str| {
        Field::new(
            label,
            ptr,
            Kind::Nums {
                n: 3,
                required: true,
            },
        )
    };
    // The setup's one name is its id (M2c.1); the format's optional `name` is not shown.
    let general = vec![
        Field::new("Setup name", "/id", Kind::Text { required: true })
            .hint("A short name, unique in the job: top, flip")
            .tooltip(&format!(
                "{} The setup selector and the export's file name use it.",
                name_tooltip("setups")
            )),
    ];
    let stock = Field::new(
        "Stock",
        "/stock/shape",
        Kind::Variant {
            absent: Absent::Ask,
            variants: vec![
                Variant::with(
                    "box",
                    vec![
                        Field::new(
                            "Stock size (mm)",
                            "",
                            Kind::SizedBox {
                                around: around.clone(),
                            },
                        )
                        .hint("Its length along X, Y and Z, each above 0")
                        .tooltip(
                            "The block of raw material, measured along the job frame's axes. \
                             Where the part sits in it is chosen below; the status bar shows \
                             the part's box to compare.",
                        ),
                    ],
                ),
                // Retired (M2h.7): Fit to part under the size does it as a box. A file that has
                // it shows it and keeps it until the user chooses another shape.
                Variant::with(
                    "from_part",
                    vec![
                        Field::new("Stock part", "/part", Kind::Choice(parts.to_vec()))
                            .hint("The part whose bounding box the stock grows from")
                            .tooltip("The stock is this part's bounding box plus the margin."),
                        Field::req("Margin (mm)", "/offset")
                            .hint("Added on every side: X and Y each side, Z top and bottom")
                            .tooltip(
                                "One margin for every side of the part's box (the job format \
                                 has one); not negative, 0 is the part's box itself.",
                            ),
                    ],
                )
                .retired(),
                Variant::with(
                    "cylinder",
                    vec![
                        Field::new(
                            "Cylinder size (mm)",
                            "",
                            Kind::SizedCylinder {
                                around: around.clone(),
                            },
                        )
                        .hint("Its diameter and its length along the axis, each above 0")
                        .tooltip(
                            "Round stock along X, Y or Z of the job frame, its centre over the \
                             centre of the part's box. It needs rotary workholding on an axis \
                             along the same direction.",
                        ),
                    ],
                ),
            ],
        },
    )
    .labels(&labels::STOCK_SHAPE)
    .hint("The raw material before the first operation")
    .tooltip(
        "Size: a block of the sizes you give, placed around the part; Fit to part fills them \
         from the part's box plus a margin on every side. Cylinder: round stock, for a part \
         held on a rotary axis. Part plus margins, which older files use, is \
         shown for them and kept until you choose another shape.",
    );
    let material = material("Material", "/stock/material", Absent::Ask)
        .hint("What the stock is; it picks the tools' feed presets")
        .tooltip(
            "No default: choose it. A new operation takes its feeds from its tool's preset for \
             this material, if the tool has one.",
        );
    let origin = Field::new(
        "Coordinate origin",
        "/wcs/origin",
        Kind::Variant {
            absent: Absent::Ask,
            variants: vec![
                Variant::with(
                    "stock_corner",
                    vec![
                        // Drawn by the corner picker, which sets all three.
                        Field::choice("Corner X", "/x", &["min", "max"])
                            .labels(&labels::CORNER_X)
                            .hint("The stock's left (min) or right (max) side")
                            .tooltip("The origin's X: the stock's smallest or largest x."),
                        Field::choice("Corner Y", "/y", &["min", "max"])
                            .labels(&labels::CORNER_Y)
                            .hint("The stock's front (min) or back (max) side")
                            .tooltip("The origin's Y: the stock's smallest or largest y."),
                        Field::choice("Corner Z", "/z", &["top", "bottom"])
                            .labels(&labels::CORNER_Z)
                            .hint("The stock's top or bottom face")
                            .tooltip(&format!(
                                "With top, heights below the stock top are negative: a cut {} \
                                 deep has its bottom at {}.",
                                units.len(4.0),
                                units.num(-4.0)
                            )),
                    ],
                ),
                Variant::unit("stock_top_center"),
                Variant::with(
                    "part_point",
                    vec![
                        Field::new("Origin part", "/part", Kind::Choice(parts.to_vec()))
                            .hint("The part the point belongs to")
                            .tooltip("The part whose point is the origin."),
                        point("Point on the part (mm)", "/point")
                            .hint("The point, in the job frame")
                            .tooltip(
                                "x, y and z of the origin in the frame the parts are placed in.",
                            ),
                    ],
                ),
                Variant::with(
                    "explicit",
                    vec![
                        point("Origin (mm)", "")
                            .hint("The origin, in the job frame")
                            .tooltip(
                                "x, y and z of the origin in the frame the parts are placed in.",
                            ),
                    ],
                ),
            ],
        },
    )
    .labels(&labels::ORIGIN)
    .corner_picker("stock_corner", Some("stock_top_center"))
    .hint("Where the program's zero is: where you touch off on the machine")
    .tooltip(
        "No default: choose it, or click a corner of the stock (or the middle of its top) in \
         the drawing. Stock corner: a corner of the stock. Stock top centre: the middle of the \
         stock's top. Point on a part: a point of a part. Point in the job frame: any point. \
         The operations' heights are measured from it.",
    );
    let register = Field::choice(
        "Work offset",
        "/wcs/register",
        &["G54", "G55", "G56", "G57", "G58", "G59"],
    )
    .labels(&labels::REGISTER)
    .hint("The controller's work offset (WCS register) that holds this origin")
    .tooltip(
        "The program selects it; set the same offset on the machine when you touch off. G54 is \
         the controller's power-on default.",
    );
    // The machine's rotary joints that turn the part; a machine without one keeps the text
    // field, and the validator says what is wrong with the name typed.
    let joint = if rotary.joints.is_empty() {
        Field::new("Rotary joint", "/joint", Kind::Text { required: true })
    } else {
        Field::new("Rotary joint", "/joint", Kind::Choice(rotary.names()))
    }
    .hint("The machine's rotary axis that turns the part")
    .tooltip(
        "A rotary axis of the machine that turns the part, such as A. The part's operations \
         each machine at an index angle of it.",
    );
    let pivot = Field::new(
        "Measured axis position (mm)",
        "/pivot",
        Kind::Nums {
            n: 3,
            required: false,
        },
    )
    .hint("Where the axis is on this machine, if not its nominal position")
    .tooltip(
        "A point of the rotary axis in machine coordinates, as measured; it overrides the \
             machine definition's pivot. Leave it empty to use the machine's.",
    );
    let workholding = Field::new(
        "Workholding",
        "/workholding",
        Kind::Variant {
            absent: Absent::First,
            variants: vec![
                Variant::unit("table"),
                Variant::with("rotary", vec![joint, pivot]),
            ],
        },
    )
    .labels(&labels::WORKHOLDING)
    .hint("What holds the part")
    .tooltip(
        "On the table: clamped on the table (default). On a rotary axis: held on a rotary axis \
         of the machine, which turns the part to each operation's index angle; the coordinate \
         origin lies on the axis and the clearance is a cylinder about it.",
    );
    let mounted = Field::new("Rotary unit mounted", "/rotary_mounted", Kind::Bool)
        .absent_on()
        .hint("Whether the removable rotary unit is on the table for this setup")
        .tooltip(
            "On (default): the unit is on the table. With table workholding it stays at 0° and \
             its body is kept clear of; rotary workholding needs it mounted. Off: it is taken \
             off and the whole table is free.",
        );
    let clearance = Field::new(
        "Clearance",
        "/clearance",
        Kind::Variant {
            absent: Absent::First,
            variants: vec![
                Variant::with(
                    "plane",
                    vec![
                        Field::num("Safe Z (mm)", "/safe_z")
                            .default_text(&format!("stock and fixture tops + {}", units.num(5.0)))
                            .hint("Height of every move across the work")
                            .tooltip(&format!(
                                "Rapids move sideways only at or above it. Default: the highest \
                                 of the stock top and the fixture tops plus {}.",
                                units.len(5.0)
                            )),
                        Field::num("Clearance Z (mm)", "/clearance_z")
                            .default_text("safe Z")
                            .hint("Height of the clearance surface")
                            .tooltip("Default: safe Z."),
                    ],
                ),
                Variant::with(
                    "cylinder",
                    vec![
                        Field::num("Safe radius (mm)", "/safe_r")
                            .default_text(&format!(
                                "stock's farthest point from the axis + {}",
                                units.num(5.0)
                            ))
                            .hint("Distance from the rotary axis the part turns inside")
                            .tooltip(&format!(
                                "The axis turns, and rapids cross the part, only with the tool \
                                 at or outside this radius. Default: the farthest of the stock, \
                                 the fixtures turning with it and the tops of the machine's \
                                 keep-outs from the axis, plus {}.",
                                units.len(5.0)
                            )),
                        Field::num("Clearance radius (mm)", "/clearance_r")
                            .default_text("safe radius")
                            .hint("Radius of the clearance surface links travel on")
                            .tooltip("Links between cuts stay outside it. Default: safe radius."),
                    ],
                ),
            ],
        },
    )
    .labels(&labels::CLEARANCE)
    .hint("Heights the tool travels at between cuts")
    .tooltip(
        "Plane: heights along the tool axis (default on the table, derived from the stock and \
         fixtures). Cylinder: radii about the rotary axis, for a setup held on it (chosen with \
         that workholding, derived from the stock).",
    );
    // The setup's fixtures (M2l.6): boxes the tool must not touch, in the job format's
    // `fixtures`, judged by the verifier's fixture check.
    let fixtures = Field::new(
        FIXTURES,
        "/fixtures",
        Kind::List {
            item: "fixture".to_owned(),
            fields: vec![
                Field::new("Fixture name", "/name", Kind::Text { required: true })
                    .hint("What holds the stock here: clamp left, vise jaw")
                    .tooltip("Messages about the fixture name it."),
                Field::new(
                    "Fixture size (mm)",
                    "/shape/box",
                    Kind::CornerBox {
                        position: "Fixture position".to_owned(),
                    },
                )
                .hint("Position: its front left bottom corner. Size: X, Y and Z, each above 0")
                .tooltip(
                    "A box around the clamp, vise jaw or bolt: its position is its front left \
                     bottom corner in the job frame, the coordinates the stock box is given in, \
                     not from the coordinate origin (in machine coordinates for a machine-frame \
                     fixture). Verification reports every move that touches it, and the default \
                     safe height clears its top.",
                ),
                Field::choice_or_default("Fixture frame", "/frame", &["workpiece", "machine"])
                    .labels(&labels::FIXTURE_FRAME)
                    .default_text("workpiece")
                    .hint("Whether it moves with the part")
                    .tooltip(
                        "Workpiece (the default): the position is in the job frame, the stock \
                         box's coordinates, and the fixture turns with the part on a rotary \
                         axis. Machine: the position is in machine coordinates and the fixture \
                         stays on the table.",
                    ),
            ],
        },
    )
    .hint("Clamps, vise jaws and bolts the tool must stay clear of")
    .tooltip(
        "Each fixture is a box. Verification reports any move that touches one, and the safe \
         height and the links clear them. The 3D view outlines those that move with the part.",
    );
    let mut verify_options = vec![String::new()];
    verify_options.extend(parts.iter().cloned());
    let verify = Field::new(
        "Verify against part",
        "/verify_part",
        Kind::Choice(verify_options),
    )
    .default_text("default (from the operations)")
    .hint("A 3D part of the finished shape that verification compares with")
    .tooltip(
        "An STL, STEP or 3MF part. Default: the operations' part, or for 2D drawings a part \
             derived from the drawing and the operations.",
    );
    vec![
        Field::section(SETUP_GENERAL, general),
        Field::section("Stock and material", vec![stock, material]),
        // The work offset stays with the origin it holds, under Advanced (the owner's UI review
        // 2, point 4: kept for now, to be checked again).
        Field::section(
            "Origin",
            vec![
                origin,
                Field::advanced_for("Advanced origin fields", vec![register]),
            ],
        ),
        Field::section(FIXTURES, vec![fixtures]),
        Field::advanced_for(
            "Advanced setup fields",
            vec![
                Field::section("Mounting", {
                    let mut m = vec![workholding];
                    if rotary.removable {
                        m.push(mounted);
                    }
                    m
                }),
                Field::section("Safe heights", vec![clearance]),
                Field::section("Verification", vec![verify]),
            ],
        ),
    ]
}

/// The setup's fixtures (M2l.6): its section and its list.
pub(crate) const FIXTURES: &str = "Fixtures";

/// The section of a setup's fields that holds its name.
const SETUP_GENERAL: &str = "General";

/// A quiet setup's fields (M2c.10, the job's one setup shown as the job's properties): without
/// its name, which matters only once there are two; the form keeps the setup's id as it is.
pub(crate) fn without_setup_name(fields: &mut Vec<Field>) {
    fields.retain(|f| f.label != SETUP_GENERAL);
}

/// The fields of a part.
pub(crate) fn part_fields() -> Vec<Field> {
    let matrix = |label: &str, cols: std::ops::Range<usize>| {
        Field::new(
            label,
            "/transform",
            Kind::Matrix {
                rows: 3,
                width: 4,
                cols,
            },
        )
    };
    vec![
        Field::section(
            "Part",
            vec![
                Field::new("Part name", "/id", Kind::Text { required: true })
                    .hint("A short name, unique in the job: plate, bracket")
                    .tooltip(&name_tooltip("parts")),
            ],
        ),
        Field::section(
            "Units",
            vec![
                choices("Units in file", "/units_in_file", &labels::UNITS, "mm")
                    .hint("The unit of the file's coordinates")
                    .tooltip(
                        "STL has no unit of its own: an inch file read as mm comes out 25.4 \
                         times too small. DXF and SVG must agree with what the file says.",
                    ),
            ],
        ),
        Field::section(
            "Placement",
            vec![
                matrix("Position (mm)", 3..4)
                    .hint("Where the part's anchor is in the job frame")
                    .tooltip(
                        "Where the part's anchor (chosen above; its file zero by default) is in \
                         the job frame, the stock's frame too. A new position moves the part so \
                         that its anchor lands there.",
                    ),
            ],
        ),
        Field::advanced_for(
            "Advanced part fields",
            vec![
                matrix("Rotate, scale, mirror", 0..3)
                    .hint("The linear part of the transform, rows of 3; identity keeps the part as drawn (no unit)")
                    .tooltip(
                        "Row-major 3 × 3 matrix, about the part's anchor. Its determinant must \
                         not be 0; a negative one mirrors the part. A drawing may only turn \
                         about Z, mirror in its plane and scale evenly.",
                    ),
            ],
        ),
    ]
}

/// The fields of a feed preset of a tool, for one material.
fn preset_fields() -> Vec<Field> {
    vec![
        preset_material(),
        Field::req("Preset spindle (rpm)", "/rpm")
            .hint("Spindle speed for this material")
            .tooltip("From the tool maker's data; above 0."),
        Field::req("Preset cut feed (mm/min)", "/cut")
            .hint("Feed while cutting")
            .tooltip("From the tool maker's data; above 0."),
        Field::req("Preset plunge feed (mm/min)", "/plunge")
            .hint("Feed going down into material")
            .tooltip("From the tool maker's data; above 0."),
        Field::req("Preset step down (mm)", "/step_down")
            .hint("Depth of each level")
            .tooltip("Fills in a new operation's step down; above 0."),
        Field::req("Preset stepover (mm)", "/step_over")
            .hint("Distance between passes")
            .tooltip(
                "Fills in a new facing or pocket's stepover, as a fraction of the tool \
                 diameter; above 0.",
            ),
    ]
}

/// The tool's holder stack (M2n.4, `tool.holder`): its sections from the tip upwards, each a
/// cylinder or a cone between two heights above the tip, as the tool format has them. Every
/// number is typed in: a holder is measured, and none has a default. No section leaves the
/// holder out, and the tool is then one without holder data (architecture §3, "Tool"; D123).
fn holder_field() -> Field {
    Field::new(
        "Holder sections",
        "/tool/holder",
        Kind::List {
            item: "holder section".to_owned(),
            fields: vec![
                Field::req("Section bottom (mm)", "/z0")
                    .hint("Height of the section's lower end above the tool tip")
                    .tooltip(
                        "At least the stickout, and at least the top of the section before \
                         it: the sections stand one above the other.",
                    ),
                Field::req("Section top (mm)", "/z1")
                    .hint("Height of the section's upper end above the tool tip")
                    .tooltip("Above the section's bottom."),
                Field::req("Bottom diameter (mm)", "/d0")
                    .hint("The section's diameter at its lower end")
                    .tooltip("Above 0."),
                Field::req("Top diameter (mm)", "/d1")
                    .hint("The section's diameter at its upper end")
                    .tooltip(
                        "Above 0. The bottom diameter again for a cylinder (a collet nut, a \
                         holder's body), another for a cone.",
                    ),
            ],
        },
    )
    .hint("The collet nut and holder above the stickout, as measured, from the tip upwards")
    .tooltip(
        "Verification checks each section against the stock, the part and the fixtures and \
         reports a holder that would hit them. Only what is described here is checked: a tool \
         without sections has no holder to check, and neither has a gap between sections or \
         the height above the last one. Rapids that stay low (retract: minimum) keep what is \
         not described above the setup's highest stock and fixture.",
    )
}

/// The fields of a tool library entry.
#[cfg(test)]
pub(crate) fn tool_fields() -> Vec<Field> {
    tool_fields_in(Units::Mm)
}

/// [`tool_fields`], its example in `units` (M2c.5).
pub(crate) fn tool_fields_in(units: Units) -> Vec<Field> {
    let identity = vec![
        Field::new("Tool name", "/id", Kind::Text { required: true })
            .hint("A short name, unique in the job: flat6")
            .tooltip(&name_tooltip("tools")),
        Field::new(
            "Tool number (T)",
            "/tool/number",
            Kind::Int { required: true },
        )
        .hint("The T word that calls it; a number from 1")
        .tooltip("A whole number from 1, unique in the job; the program calls the tool by it."),
        Field::new(
            "Tool description",
            "/tool/name",
            Kind::Text { required: false },
        )
        .or_text_of("/id")
        .default_text("the name")
        .hint(match units {
            Units::Mm => "What the tool is: 6 mm flat end mill",
            Units::Inch => "What the tool is: 1/4 in flat end mill",
        })
        .tooltip(
            "Free text, shown in lists and written as a comment in the program. Left empty, \
             it is the tool's name.",
        ),
    ];
    let d = || {
        Field::req("Cutter diameter (mm)", "/d")
            .hint("Nominal cutting diameter")
            .tooltip("Above 0; the diameter the tool maker states.")
    };
    // The cone kinds (V-bit, chamfer mill, engraver): the body diameter shares the end mills'
    // field, so it stays across kinds; the angle is the included one, as bits are sold.
    let body_d = || {
        Field::req("Cutter diameter (mm)", "/d")
            .hint("Body diameter, where the cone's flank ends")
            .tooltip("Above 0; the widest the cone cuts.")
    };
    let angle = || {
        Field::req("Included angle (deg)", "/angle")
            .hint("The full angle between opposite flanks: 60, 90")
            .tooltip(
                "Above 0 and below 180 degrees, the angle the tool is sold by: a 90° V-bit cuts \
                 a groove as deep as half its width; a 90° chamfer mill cuts a 45° bevel.",
            )
    };
    let tip = |ptr: &str| {
        let (label, hint) = if ptr == "/tip_flat" {
            ("Tip flat (mm)", "Width of the flat ground at the tip")
        } else {
            (
                "Tip diameter (mm)",
                "Diameter of the flat at the tip; 0 for a point",
            )
        };
        Field::req(label, ptr)
            .hint(hint)
            .tooltip("At least 0 and below the cutter diameter; the narrowest line it cuts.")
    };
    let cutter = vec![
        Field::new(
            "Cutter",
            "/tool/cutter",
            Kind::Tagged {
                tag: "kind".to_owned(),
                // The diameter is one field of every kind (a pointer, not a label, keys it), so
                // it stays when the user picks another kind.
                variants: vec![
                    Variant::with("flat", vec![d()]),
                    Variant::with("ball", vec![d()]),
                    Variant::with(
                        "bull",
                        vec![
                            d(),
                            Field::req("Corner radius (mm)", "/r")
                                .hint("Radius of the rounded corner")
                                .tooltip(
                                    "Strictly between 0 and half the diameter; 0 is a flat end \
                                     mill, half the diameter a ball.",
                                ),
                        ],
                    ),
                    Variant::with("vbit", vec![body_d(), angle(), tip("/tip_d")]),
                    Variant::with("chamfer", vec![body_d(), angle(), tip("/tip_d")]),
                    Variant::with("engraver", vec![body_d(), angle(), tip("/tip_flat")]),
                    Variant::with("thread_mill", thread_mill_fields()),
                    // A twist drill (D151): its diameter and the point's included angle, which
                    // has no default.
                    Variant::with(
                        "drill",
                        vec![
                            d(),
                            Field::req("Point angle (deg)", "/point_angle")
                                .hint("The point's included angle: 118, 135")
                                .tooltip(
                                    "Above 0 and below 180 degrees, as the drill maker states \
                                     it. No operation drills with a drill yet.",
                                ),
                        ],
                    ),
                ],
            },
        )
        .labels(&labels::CUTTER)
        .hint("The shape of the cutting end")
        .tooltip(
            "Flat end mill: facing, profile, pocket and drill take these. Ball end mill: a \
             hemisphere at the tip. Bull-nose end mill: a flat end with rounded corners. Ball \
             and bull-nose cut the 3D operations. V-bit, chamfer mill and engraver: a cone from \
             a tip flat to the body. Engraving takes V-bits and engravers (and end mills), \
             V-carving takes V-bits, and chamfering takes chamfer mills and V-bits. Thread mill: form teeth on a neck narrower than them; thread \
             milling takes it, and only it.",
        ),
    ];
    let lengths = vec![
        Field::req("Flute length (mm)", "/tool/flute_length")
            .hint("Length of the cutting edges")
            .tooltip("Above 0. No level cuts deeper than this in one step."),
        Field::req("Shank diameter (mm)", "/tool/shank_d")
            .hint("Diameter of the shank above the flutes")
            .tooltip("Above 0. Checked against the walls when cutting deeper than the flutes."),
        Field::req("Stickout (mm)", "/tool/stickout")
            .hint("How far the tool stands out of the holder")
            .tooltip("At least the flute length."),
        Field::req("Gauge length (mm)", "/tool/gauge_length")
            .hint("Spindle nose to tool tip")
            .tooltip("At least the stickout; measure it on the machine. Rotary heads need it."),
    ];
    let cutting = vec![
        Field::new("Flutes", "/tool/flutes", Kind::Int { required: true })
            .hint("Number of cutting edges; a count")
            .tooltip("A whole number from 1; with the rpm it turns a chip load into a feed."),
        Field::new("Centre cutting", "/tool/center_cutting", Kind::Bool)
            .hint("Can it plunge straight down into material?")
            .tooltip(
                "Tick only if the tool maker says it cuts at its centre. Otherwise operations \
                 need a ramp or helix entry.",
            ),
    ];
    let advanced = vec![
        Field::section(
            "Wear and entry",
            vec![
                Field::num("Measured diameter (mm)", "/tool/measured_d")
                    .default_text("the cutter diameter")
                    .hint("The diameter as measured, for a worn tool")
                    .tooltip(
                        "When set, strategies, post and verification all use it instead of the \
                         nominal diameter, so a dimension holds as the tool wears.",
                    ),
                Field::num("Max ramp angle (deg)", "/tool/max_ramp_angle")
                    .default_text("90 if centre cutting, else 0")
                    .hint("The steepest ramp or helix entry the tool takes")
                    .tooltip(
                        "0 to 90, from the tool maker's data. Verification checks every entry \
                         against it.",
                    ),
            ],
        ),
        Field::section("Holder", vec![holder_field()]),
        Field::section(
            "Feeds per material",
            vec![
                Field::new(
                    "Feed presets",
                    "/presets",
                    Kind::List {
                        item: "preset".to_owned(),
                        fields: preset_fields(),
                    },
                )
                .hint("Feeds and steps for each material, from the tool maker's data")
                .tooltip(
                    "A new operation with this tool on stock of a preset's material starts \
                     with that preset's spindle speed, feeds, step down and stepover; on any \
                     other material, with the tool's default preset (one without a material), \
                     if it has one.",
                ),
            ],
        ),
    ];
    vec![
        Field::section("Identification", identity),
        Field::section("Cutter shape", cutter),
        Field::section("Lengths", lengths),
        Field::section("Cutting", cutting),
        Field::advanced_for("Advanced tool fields", advanced),
    ]
}

/// The fields of a laser of the job's `lasers` (M2m.3): its name, what it is, its beam (spot
/// and focus distance) and, under Advanced, its power range. A new laser starts with every number of its beam
/// to be typed in: none is a default.
pub(crate) fn laser_entry_fields() -> Vec<Field> {
    let identity = vec![
        Field::new("Laser name", "/id", Kind::Text { required: true })
            .hint("A short name, unique among the job's tools and lasers: diode")
            .tooltip(&name_tooltip("tools and lasers (they share their names)")),
        Field::new(
            "Laser description",
            "/laser/name",
            Kind::Text { required: false },
        )
        .or_text_of("/id")
        .default_text("the name")
        .hint("What the laser is: 5 W diode module")
        .tooltip(
            "Free text, shown in lists and written as a comment in the program. Left empty, \
             it is the laser's name.",
        ),
    ];
    let beam = vec![
        Field::req("Spot diameter (mm)", "/laser/spot_d")
            .hint("Width of the track the beam burns at its focus")
            .tooltip(
                "Above 0, from the module's data or a test burn. A laser line's track and a fill's \
                 default line spacing (half the spot) follow from it.",
            ),
        Field::req("Focus distance (mm)", "/laser/focus_distance")
            .hint("From the head's lowest point down to the focus")
            .tooltip(
                "Above 0, along the beam, from the module's data. While the beam burns, the head \
                 is this far above the focus; verification checks that it clears the part.",
            ),
    ];
    let power = vec![
        Field::num("Lowest power (× full)", "/laser/power_min")
            .default_text("0")
            .hint("The least power a burning move may have")
            .tooltip(
                "A fraction of full power from 0 to 1, at most the highest power. Below it the \
                 module marks unreliably; an operation's power below it is an error.",
            ),
        Field::num("Highest power (× full)", "/laser/power_max")
            .default_text("1")
            .hint("The most power a burning move may have")
            .tooltip(
                "A fraction of full power above 0 and at most 1. An operation's power above \
                 it is an error, never lowered.",
            ),
    ];
    vec![
        Field::section("Identification", identity),
        Field::section("Beam", beam),
        Field::advanced_for(
            "Advanced laser fields",
            vec![Field::section("Power range", power)],
        ),
    ]
}

/// The fields of a tool of the user's library in its window (M2i.5): a job tool's
/// ([`tool_fields_in`]) with the library's own. Its T number is optional (only a job's tools
/// need one), it may lie in a folder under its kind and carry notes, and its feed presets are
/// the window's table: the second value is their list field, which the form loads and builds
/// with the first's fields but the window draws itself.
pub(crate) fn library_tool_fields_in(units: Units) -> (Vec<Field>, Field) {
    let mut fields = tool_fields_in(units);
    let mut presets = None;
    for section in &mut fields {
        let Kind::Section {
            title,
            fields: inner,
            ..
        } = &mut section.kind
        else {
            continue;
        };
        for f in inner.iter_mut() {
            match f.ptr.as_str() {
                "/id" => {
                    *f = Field::new("Tool name", "/id", Kind::Text { required: true })
                        .hint("A short name, unique in the library: flat6")
                        .tooltip(&name_tooltip("tools"));
                }
                "/tool/number" => {
                    *f = Field::new(
                        "Tool number (T)",
                        "/tool/number",
                        Kind::Int { required: false },
                    )
                    .default_text("none")
                    .hint("Optional: the T word a job calls it by")
                    .tooltip(
                        "A whole number from 1, or empty. A job gives the tool this number \
                             when no other tool of the job has it, else the next free one.",
                    );
                }
                _ => {}
            }
        }
        if title == "Identification" {
            inner.push(
                Field::new("Folder", "/group", Kind::Text { required: false })
                    .omit_empty()
                    .default_text("none")
                    .hint("Your own folder under the tool's kind: roughing")
                    .tooltip(
                        "Tools with the same folder stand together under their kind in the \
                         library's tree. Empty for none.",
                    ),
            );
            inner.push(
                Field::new("Notes", "/notes", Kind::Text { required: false })
                    .omit_empty()
                    .default_text("none")
                    .hint("Anything worth remembering about the tool")
                    .tooltip("Free text, kept in the library only; a job's copy has none."),
            );
        }
        // The presets leave the advanced fields for the table.
        if let Some(at) = inner.iter().position(|f| f.label == "Feeds per material") {
            let held = inner.remove(at);
            if let Kind::Section {
                fields: mut list, ..
            } = held.kind
            {
                presets = list.pop();
            }
        }
    }
    let presets = presets.unwrap_or_else(|| {
        Field::new(
            "Feed presets",
            "/presets",
            Kind::List {
                item: "preset".to_owned(),
                fields: preset_fields(),
            },
        )
    });
    (fields, presets)
}

/// The thread mill's fields (M5.43): the crest diameter shares the other kinds' `/d`, so it
/// stays across kinds; the crest is a flat or a rounding, one of the two; a multi-form tool
/// gives its teeth's pitch.
fn thread_mill_fields() -> Vec<Field> {
    vec![
        Field::req("Cutter diameter (mm)", "/d")
            .hint("Crest diameter, across the teeth")
            .tooltip("Above 0; the widest the teeth cut."),
        Field::req("Form angle (deg)", "/form_angle")
            .hint("The full angle between a tooth's flanks: 60 for metric threads")
            .tooltip("Above 0 and below 180 degrees, the included angle of the thread's form."),
        Field::num("Crest flat (mm)", "/crest_flat")
            .hint("Width of the flat at a tooth's crest; 0 for a sharp crest")
            .tooltip("At least 0. Give this or the crest radius, not both."),
        Field::num("Crest radius (mm)", "/crest_r")
            .hint("Radius of a rounded crest")
            .tooltip(
                "Above 0 and shallower than the tooth. Give this or the crest flat, not both.",
            ),
        Field::new("Teeth", "/teeth", Kind::Int { required: true })
            .hint("1 for a single-form tool, more for a multi-form one")
            .tooltip("At least 1."),
        Field::num("Pitch (mm)", "/pitch")
            .hint("Distance between neighbouring teeth; multi-form tools only")
            .tooltip(
                "Above 0 and wider than a tooth's crest. Leave it empty for a single-form tool.",
            ),
        Field::req("Neck diameter (mm)", "/neck_d")
            .hint("Diameter of the neck above the teeth")
            .tooltip("Above 0 and below the cutter diameter: the neck is narrower than the teeth."),
        Field::req("Neck length (mm)", "/neck_len")
            .hint("From the top of the teeth to the shank")
            .tooltip("At least 0."),
    ]
}

/// The *Faces* choice of an operation's Selection: the faces of its 3D part, chosen in the 3D
/// view, with the part file they count in, kept and never shown.
fn faces_variant() -> Variant {
    Variant::with(
        "faces",
        vec![
            Field::new(
                "Faces",
                "",
                Kind::IntList {
                    first: 1,
                    one: "face",
                    many: "faces",
                },
            )
            .hint("Chosen in the 3D view with Select geometry")
            .tooltip(
                "The faces of the 3D part this operation works on: the faces of a STEP \
                 file's solid, numbered from 1 in the file's order, as the 3D view \
                 names them (Face 1), or the flat faces of an STL or 3MF mesh, each \
                 numbered by its first triangle in the file (from 1); curved surfaces \
                 of a mesh are not offered. Select geometry chooses them in the 3D \
                 view. The job file counts from 0 and records the file they were \
                 chosen in: after the part's file changes, they are chosen again.",
            ),
            Field::new(
                "",
                "#file",
                Kind::Kept {
                    at: "/geometry/faces_sha256",
                },
            )
            .hint("The part file the faces were chosen in; kept, not shown")
            .tooltip(
                "The SHA-256 of the part file the faces count in, recorded with them \
                 (the job file's faces_sha256).",
            ),
        ],
    )
}
