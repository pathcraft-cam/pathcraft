//! PathCraft's icon set, drawn in code with egui shapes (AGENTS.md rule 8: original, no vendor
//! artwork, no icon font, no image files).
//!
//! Every icon is a few strokes on a 16 × 16 grid, scaled to the rectangle it is painted in and
//! drawn in one colour, so it follows the text colour of the widget that holds it (dimmed when
//! the widget is disabled). The designs are PathCraft's own: simple line drawings of what the
//! action works on (a stock block, an end mill, a pocket's offset rings), not copies or
//! redrawings of another program's icons.
//!
//! [`Icon::paint`] draws one into any painter; the theme's buttons ([`crate::theme`]) put them
//! beside or above their text.

use egui::Color32;
use egui::Painter;
use egui::Pos2;
use egui::Rect;
use egui::Shape;
use egui::Stroke;
use egui::Vec2;
use egui::pos2;
use pathcraft_geom::m;
use std::f32::consts::PI;

/// Every icon of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    // Job and files.
    NewJob,
    // Close job: a sheet with a cross on it.
    CloseJob,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    // What a job holds.
    Machine,
    Setup,
    AddSetup,
    Tool,
    Part,
    Import,
    // The job tree's nodes (M2b.17): the user's tool library, a setup's stock, coordinate
    // origin, workholding and clearance, and its program.
    Library,
    Stock,
    Origin,
    Workholding,
    Clearance,
    Program,
    // Operations.
    Facing,
    Profile,
    Pocket,
    // Adaptive clearing (M4.11): a pocket's wall and a looping pass inside it.
    Adaptive,
    // Chamfer (M5.5): an edge's bevel and the cone whose flank cuts it.
    Chamfer,
    Drill,
    // Thread milling (M5.45): a tapped hole, its thread's flanks, and the thread mill's tooth.
    Thread,
    // Engraving (M5.3): a pointed cutter on the line it cuts.
    Engrave,
    // V-carving (M5.8): a V-bit over the V-groove it cuts in the stock's top.
    Vcarve,
    // Laser operations (M5.13): a laser head and its beam on the curve it burns, and on raster
    // lines it fills.
    LaserLine,
    LaserFill,
    // The 3D operations (M3.10): Z-level roughing, raster finishing, waterline.
    ZLevel,
    Raster,
    Waterline,
    RotaryRough,
    RotaryFinish,
    Operation,
    Remove,
    Add,
    Calculate,
    Export,
    // The 3D view.
    Fit,
    ViewTop,
    ViewFront,
    ViewRight,
    ViewIso,
    Reload,
    Simulate,
    /// The verification report.
    Report,
    // Playback.
    Start,
    Back,
    Play,
    Pause,
    Step,
    End,
    // Findings, messages and status.
    Verified,
    Warning,
    Error,
    Info,
    OutOfDate,
    Disabled,
    // An operation's or a part's eye in the job tree (M2g.2): shown in the 3D view, an open eye;
    // hidden, a struck one.
    Shown,
    Hidden,
    Locate,
    Copy,
    Close,
    // Disclosure of a collapsible section, and a panel's collapse and expand buttons
    // (M2b.9).
    ChevronRight,
    ChevronDown,
    ChevronLeft,
    ChevronUp,
    // The panels on their collapsed strips (M2b.9): the job tree and the inspector.
    Tree,
    Inspector,
    // The Preferences (M2c.4): three sliders.
    Preferences,
    // A job tool's link to the user's tool library (M2d.8): two links of a chain, the same
    // with a dot beside them (changed since), and the chain broken (not in the library).
    Linked,
    LinkChanged,
    Unlinked,
    // The Geometry tab's Arrange group (M2e.6): a quarter turn about X, Y or Z (an axis with an
    // arrow around it), a mirror in X or Y (a shape and its outline beyond a dashed line), and
    // Lay flat (a tilted block, the face to lay down drawn twice, an arrow down to the table).
    TurnX,
    TurnY,
    TurnZ,
    MirrorX,
    MirrorY,
    LayFlat,
    // Move / turn (M2e.7): arrows four ways from a point, and an arc with a head around them.
    MoveTurn,
    // Nest parts (M5.20): a sheet with three shapes packed on it, a square, a disc and a bar.
    Nest,
    // The view cube's options (M2g.12): three dots in a row.
    Menu,
}

impl Icon {
    pub const ALL: [Icon; 84] = [
        Icon::NewJob,
        Icon::CloseJob,
        Icon::Open,
        Icon::Save,
        Icon::SaveAs,
        Icon::Undo,
        Icon::Redo,
        Icon::Machine,
        Icon::Setup,
        Icon::AddSetup,
        Icon::Tool,
        Icon::Part,
        Icon::Import,
        Icon::Library,
        Icon::Stock,
        Icon::Origin,
        Icon::Workholding,
        Icon::Clearance,
        Icon::Program,
        Icon::Facing,
        Icon::Profile,
        Icon::Pocket,
        Icon::Adaptive,
        Icon::Chamfer,
        Icon::Drill,
        Icon::Thread,
        Icon::Engrave,
        Icon::Vcarve,
        Icon::LaserLine,
        Icon::LaserFill,
        Icon::ZLevel,
        Icon::Raster,
        Icon::Waterline,
        Icon::RotaryRough,
        Icon::RotaryFinish,
        Icon::Operation,
        Icon::Remove,
        Icon::Add,
        Icon::Calculate,
        Icon::Export,
        Icon::Fit,
        Icon::ViewTop,
        Icon::ViewFront,
        Icon::ViewRight,
        Icon::ViewIso,
        Icon::Reload,
        Icon::Simulate,
        Icon::Report,
        Icon::Start,
        Icon::Back,
        Icon::Play,
        Icon::Pause,
        Icon::Step,
        Icon::End,
        Icon::Verified,
        Icon::Warning,
        Icon::Error,
        Icon::Info,
        Icon::OutOfDate,
        Icon::Disabled,
        Icon::Shown,
        Icon::Hidden,
        Icon::Locate,
        Icon::Copy,
        Icon::Close,
        Icon::ChevronRight,
        Icon::ChevronDown,
        Icon::ChevronLeft,
        Icon::ChevronUp,
        Icon::Tree,
        Icon::Inspector,
        Icon::Preferences,
        Icon::Linked,
        Icon::LinkChanged,
        Icon::Unlinked,
        Icon::TurnX,
        Icon::TurnY,
        Icon::TurnZ,
        Icon::MirrorX,
        Icon::MirrorY,
        Icon::LayFlat,
        Icon::MoveTurn,
        Icon::Nest,
        Icon::Menu,
    ];

    /// The shapes of the icon in `rect` (a square is best; a wider or taller one centres the
    /// largest square that fits) in `color`. An empty or non-finite rectangle gives no shapes.
    pub fn shapes(self, rect: Rect, color: Color32) -> Vec<Shape> {
        let (w, h) = (rect.width(), rect.height());
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return Vec::new();
        }
        let side = w.min(h);
        let mut g = Grid {
            origin: rect.center() - Vec2::splat(side / 2.0),
            unit: side / 16.0,
            stroke: Stroke::new((side / 16.0 * 1.35).max(1.0), color),
            color,
            out: Vec::new(),
        };
        self.draw(&mut g);
        g.out
    }

    /// Paints the icon into `rect` (see [`Icon::shapes`]).
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        painter.extend(self.shapes(rect, color));
    }

    fn draw(self, g: &mut Grid) {
        match self {
            Icon::NewJob => {
                g.page();
                g.plus(8.0, 10.0, 2.5);
            }
            Icon::CloseJob => {
                g.page();
                g.line((5.5, 7.5), (10.5, 12.5));
                g.line((10.5, 7.5), (5.5, 12.5));
            }
            Icon::Open => {
                // A folder, its flap open towards the viewer.
                g.poly(&[
                    (1.5, 13.5),
                    (1.5, 3.0),
                    (6.0, 3.0),
                    (7.5, 4.5),
                    (13.0, 4.5),
                    (13.0, 7.0),
                ]);
                g.closed(&[(1.5, 13.5), (4.0, 7.0), (15.0, 7.0), (12.5, 13.5)]);
            }
            Icon::Save => {
                g.tray();
                g.arrow_down(8.0, 1.5, 9.5);
            }
            Icon::SaveAs => {
                g.tray();
                g.arrow_down(6.0, 1.5, 9.5);
                g.line((10.0, 8.0), (14.5, 3.5));
                g.line((10.0, 8.0), (9.5, 9.0));
            }
            Icon::Undo => g.turn(false),
            Icon::Redo => g.turn(true),
            Icon::Machine => {
                // A gantry: two uprights, the beam, the spindle above the table.
                g.line((1.5, 14.5), (14.5, 14.5));
                g.line((3.0, 14.5), (3.0, 3.0));
                g.line((13.0, 14.5), (13.0, 3.0));
                g.line((3.0, 3.0), (13.0, 3.0));
                g.closed(&[(6.5, 3.0), (9.5, 3.0), (9.5, 8.5), (6.5, 8.5)]);
                g.line((8.0, 8.5), (8.0, 11.0));
            }
            Icon::Setup => g.block(0.0),
            Icon::AddSetup => {
                g.block(-2.0);
                g.badge_plus();
            }
            Icon::Tool => {
                // An end mill: shank, then the fluted body with its helix.
                g.closed(&[(6.0, 1.0), (10.0, 1.0), (10.0, 6.5), (6.0, 6.5)]);
                g.closed(&[
                    (5.5, 6.5),
                    (10.5, 6.5),
                    (10.5, 14.0),
                    (8.0, 15.0),
                    (5.5, 14.0),
                ]);
                g.line((5.5, 9.0), (10.5, 7.5));
                g.line((5.5, 11.5), (10.5, 10.0));
                g.line((5.5, 14.0), (10.5, 12.5));
            }
            Icon::Part => {
                // A plate with a step cut out.
                g.closed(&[
                    (1.5, 4.0),
                    (14.5, 4.0),
                    (14.5, 12.0),
                    (8.0, 12.0),
                    (8.0, 8.5),
                    (1.5, 8.5),
                ]);
                g.circle(11.5, 7.5, 1.5);
            }
            Icon::Import => {
                g.poly(&[(1.5, 9.0), (1.5, 14.5), (14.5, 14.5), (14.5, 9.0)]);
                g.arrow_down(8.0, 1.0, 11.5);
            }
            Icon::Library => {
                // A rack of tools kept from job to job: three cutters standing on a shelf.
                g.line((1.0, 14.5), (15.0, 14.5));
                for x in [3.5, 8.0, 12.5] {
                    g.closed(&[
                        (x - 1.5, 3.0),
                        (x + 1.5, 3.0),
                        (x + 1.5, 12.0),
                        (x - 1.5, 12.0),
                    ]);
                    g.line((x - 1.5, 8.0), (x + 1.5, 6.5));
                }
            }
            Icon::Stock => {
                // The raw block, its top face shaded.
                g.block(0.0);
                let top = [(8.0, 2.0), (14.0, 5.0), (8.0, 8.0), (2.0, 5.0)];
                let pts: Vec<Pos2> = top.iter().map(|p| g.at(*p)).collect();
                let fill = g.color.gamma_multiply(0.4);
                g.out.push(Shape::convex_polygon(pts, fill, Stroke::NONE));
            }
            Icon::Origin => {
                // The work zero: a dot with its X and Y axes and Z up from it.
                g.dot(4.0, 12.0);
                g.line((4.0, 12.0), (14.5, 12.0));
                g.poly(&[(12.0, 10.0), (14.5, 12.0), (12.0, 14.0)]);
                g.line((4.0, 12.0), (4.0, 1.5));
                g.poly(&[(2.0, 4.0), (4.0, 1.5), (6.0, 4.0)]);
                g.line((4.0, 12.0), (10.0, 6.0));
            }
            Icon::Workholding => {
                // A vise: fixed and moving jaw with the block clamped between them.
                g.line((1.0, 14.5), (15.0, 14.5));
                g.closed(&[(1.5, 6.0), (4.0, 6.0), (4.0, 14.5), (1.5, 14.5)]);
                g.closed(&[(12.0, 6.0), (14.5, 6.0), (14.5, 14.5), (12.0, 14.5)]);
                g.closed(&[(4.0, 8.0), (12.0, 8.0), (12.0, 14.5), (4.0, 14.5)]);
                g.line((13.25, 6.0), (13.25, 2.0));
            }
            Icon::Clearance => {
                // The safe height: a dashed level over the stock, the tool kept above it.
                g.closed(&[(2.0, 11.0), (14.0, 11.0), (14.0, 15.0), (2.0, 15.0)]);
                for x in [1.0, 5.0, 9.0, 13.0] {
                    g.line((x, 7.0), (x + 2.0, 7.0));
                }
                g.arrow_up(8.0, 1.0, 5.5);
            }
            Icon::Program => {
                // A sheet of G-code lines.
                g.page();
                g.line((5.0, 6.0), (8.0, 6.0));
                g.line((5.0, 8.5), (11.0, 8.5));
                g.line((5.0, 11.0), (10.0, 11.0));
            }
            Icon::Facing => {
                // A flat top surface and the zigzag passes over it.
                g.poly(&[
                    (2.0, 3.0),
                    (14.0, 3.0),
                    (14.0, 6.0),
                    (2.0, 6.0),
                    (2.0, 9.0),
                    (14.0, 9.0),
                ]);
                g.line((1.0, 13.0), (15.0, 13.0));
                g.line((1.0, 13.0), (1.0, 15.0));
                g.line((15.0, 13.0), (15.0, 15.0));
            }
            Icon::Profile => {
                // A part outline and the tool's path around it.
                g.closed(&[(4.5, 5.0), (11.5, 5.0), (11.5, 11.0), (4.5, 11.0)]);
                g.rounded(1.5, 2.0, 14.5, 14.0, 3.0);
            }
            Icon::Pocket => {
                // Offset rings inside a pocket's wall.
                g.rounded(1.5, 2.5, 14.5, 13.5, 3.0);
                g.rounded(4.0, 5.0, 12.0, 11.0, 1.8);
                g.line((6.5, 8.0), (9.5, 8.0));
            }
            Icon::Adaptive => {
                // A pocket's wall and a pass that loops along it (a prolate cycloid: three
                // loops across the middle).
                g.rounded(1.5, 2.5, 14.5, 13.5, 3.0);
                let n = 48;
                let turns = 3.0 * 2.0 * PI;
                let pts: Vec<P> = (0..=n)
                    .map(|i| {
                        let t = turns * i as f32 / n as f32;
                        let (s, c) = (m::sin(f64::from(t)) as f32, m::cos(f64::from(t)) as f32);
                        (3.8 + 8.4 * t / turns - 1.6 * s, 8.0 - 1.9 * c)
                    })
                    .collect();
                g.poly(&pts);
            }
            Icon::Chamfer => {
                // A part's edge in section, bevelled, and the cone whose flank lies on the
                // bevel with its tip below it.
                g.poly(&[(1.0, 8.0), (6.0, 8.0), (9.0, 11.0), (9.0, 15.0)]);
                g.poly(&[
                    (5.0, 2.0),
                    (5.0, 7.0),
                    (10.0, 12.0),
                    (15.0, 7.0),
                    (15.0, 2.0),
                ]);
            }
            Icon::Drill => {
                // A hole's centre mark and the drill coming down into it.
                g.circle(8.0, 11.0, 3.5);
                g.line((3.0, 11.0), (13.0, 11.0));
                g.arrow_down(8.0, 1.0, 9.5);
            }
            Icon::Thread => {
                // A hole's walls with the thread's flanks between them, and the thread mill's
                // tooth on its neck reaching into them.
                g.line((3.0, 2.0), (3.0, 14.0));
                g.line((13.0, 2.0), (13.0, 14.0));
                g.poly(&[(3.0, 4.0), (5.5, 5.5), (3.0, 7.0), (5.5, 8.5), (3.0, 10.0)]);
                g.poly(&[
                    (13.0, 5.5),
                    (10.5, 7.0),
                    (13.0, 8.5),
                    (10.5, 10.0),
                    (13.0, 11.5),
                ]);
                g.line((8.0, 1.0), (8.0, 8.0));
                g.poly(&[(6.0, 8.0), (8.0, 9.5), (10.0, 8.0)]);
            }
            Icon::Engrave => {
                // A pointed cutter standing on the curved line it engraves.
                g.poly(&[
                    (5.0, 1.5),
                    (5.0, 4.5),
                    (8.0, 10.5),
                    (11.0, 4.5),
                    (11.0, 1.5),
                ]);
                g.poly(&[
                    (1.5, 12.0),
                    (4.0, 10.8),
                    (8.0, 10.5),
                    (11.5, 11.6),
                    (14.5, 14.0),
                ]);
            }
            Icon::Vcarve => {
                // The stock's top with a V-groove in it, and the V-bit above the groove.
                g.poly(&[
                    (1.5, 8.0),
                    (5.0, 8.0),
                    (8.0, 14.0),
                    (11.0, 8.0),
                    (14.5, 8.0),
                ]);
                g.closed(&[(6.5, 1.0), (9.5, 1.0), (9.5, 3.5), (8.0, 6.5), (6.5, 3.5)]);
            }
            Icon::LaserLine => {
                // The head, its beam down to the focus, and the curve it burns there.
                g.closed(&[(5.5, 1.0), (10.5, 1.0), (10.5, 4.5), (5.5, 4.5)]);
                g.line((8.0, 4.5), (8.0, 10.5));
                g.poly(&[
                    (1.5, 13.5),
                    (4.5, 11.5),
                    (8.0, 10.5),
                    (11.5, 11.5),
                    (14.5, 13.5),
                ]);
            }
            Icon::LaserFill => {
                // The head and its beam over three raster lines.
                g.closed(&[(5.5, 1.0), (10.5, 1.0), (10.5, 4.5), (5.5, 4.5)]);
                g.line((8.0, 4.5), (8.0, 9.0));
                g.line((2.0, 9.0), (14.0, 9.0));
                g.line((2.0, 11.5), (14.0, 11.5));
                g.line((2.0, 14.0), (14.0, 14.0));
            }
            Icon::ZLevel => {
                // Roughing level by level: the stock left as terraces.
                g.closed(&[
                    (1.5, 14.0),
                    (1.5, 11.0),
                    (4.0, 11.0),
                    (4.0, 8.0),
                    (6.5, 8.0),
                    (6.5, 5.0),
                    (9.5, 5.0),
                    (9.5, 8.0),
                    (12.0, 8.0),
                    (12.0, 11.0),
                    (14.5, 11.0),
                    (14.5, 14.0),
                ]);
                g.line((8.0, 1.5), (8.0, 3.5));
            }
            Icon::Raster => {
                // A curved surface and parallel passes across it, seen from the side.
                g.dome();
                g.line((4.5, 14.0), (4.5, 8.5));
                g.line((8.0, 14.0), (8.0, 7.5));
                g.line((11.5, 14.0), (11.5, 8.5));
            }
            Icon::Waterline => {
                // The same surface with level contours around it.
                g.dome();
                g.line((2.2, 11.0), (13.8, 11.0));
                g.line((4.5, 8.5), (11.5, 8.5));
            }
            Icon::RotaryRough => {
                // A bar on its axis seen from the side, cut down in radial levels: a step at
                // each end, the tool above it pointing at the axis.
                g.line((1.5, 9.0), (14.5, 9.0));
                g.closed(&[(3.0, 6.0), (13.0, 6.0), (13.0, 12.0), (3.0, 12.0)]);
                g.poly(&[(3.0, 7.5), (5.0, 7.5), (5.0, 6.0)]);
                g.poly(&[(13.0, 7.5), (11.0, 7.5), (11.0, 6.0)]);
                g.line((8.0, 1.0), (8.0, 4.5));
            }
            Icon::RotaryFinish => {
                // The bar's end seen along its axis, a pass round it and the tool above,
                // pointing at the centre.
                g.circle(8.0, 9.5, 4.5);
                g.arc(8.0, 9.5, 6.0, 0.6 * PI, 2.4 * PI);
                g.dot(8.0, 9.5);
                g.line((8.0, 0.8), (8.0, 3.0));
            }
            Icon::Operation => {
                // A generic toolpath: a run of passes ending in an arrow.
                g.poly(&[
                    (2.0, 4.0),
                    (13.0, 4.0),
                    (13.0, 8.0),
                    (3.0, 8.0),
                    (3.0, 12.0),
                    (12.0, 12.0),
                ]);
                g.poly(&[(10.0, 10.0), (12.5, 12.0), (10.0, 14.0)]);
            }
            Icon::Remove => {
                // A bin.
                g.line((2.0, 4.0), (14.0, 4.0));
                g.poly(&[(6.0, 4.0), (6.5, 1.8), (9.5, 1.8), (10.0, 4.0)]);
                g.closed(&[(3.5, 4.0), (12.5, 4.0), (11.5, 14.5), (4.5, 14.5)]);
                g.line((6.5, 7.0), (6.8, 12.0));
                g.line((9.5, 7.0), (9.2, 12.0));
            }
            Icon::Add => g.plus(8.0, 8.0, 6.0),
            Icon::Calculate => {
                // Passes generated, then checked: a zigzag ending in a tick.
                g.poly(&[(1.5, 3.0), (9.5, 3.0), (1.5, 8.0), (9.5, 8.0)]);
                g.poly(&[(7.5, 12.0), (10.0, 14.5), (14.5, 9.0)]);
            }
            Icon::Export => {
                // A program sheet with the arrow leaving it.
                g.poly(&[
                    (9.0, 4.0),
                    (9.0, 1.5),
                    (2.0, 1.5),
                    (2.0, 14.5),
                    (9.0, 14.5),
                    (9.0, 12.0),
                ]);
                g.line((4.5, 5.0), (6.5, 5.0));
                g.line((4.5, 11.0), (6.5, 11.0));
                g.line((5.5, 8.0), (14.5, 8.0));
                g.poly(&[(11.5, 5.0), (14.5, 8.0), (11.5, 11.0)]);
            }
            Icon::Fit => {
                // Four corners around the part.
                for (x, y, dx, dy) in [
                    (1.5, 1.5, 1.0, 1.0),
                    (14.5, 1.5, -1.0, 1.0),
                    (1.5, 14.5, 1.0, -1.0),
                    (14.5, 14.5, -1.0, -1.0),
                ] {
                    g.poly(&[(x, y + 4.0 * dy), (x, y), (x + 4.0 * dx, y)]);
                }
                g.closed(&[(5.5, 5.5), (10.5, 5.5), (10.5, 10.5), (5.5, 10.5)]);
            }
            Icon::ViewTop => g.cube_face(Face::Top),
            Icon::ViewFront => g.cube_face(Face::Front),
            Icon::ViewRight => g.cube_face(Face::Right),
            Icon::ViewIso => g.cube_face(Face::None),
            Icon::Reload => {
                g.arc(8.0, 8.0, 5.5, -0.35 * PI, 1.25 * PI);
                let tip = g.on_circle(8.0, 8.0, 5.5, -0.35 * PI);
                g.poly(&[(tip.0 - 3.2, tip.1 - 0.6), tip, (tip.0 - 0.2, tip.1 + 3.2)]);
            }
            Icon::Simulate => {
                // The stock with the tool cutting into it.
                g.closed(&[(1.5, 9.0), (14.5, 9.0), (14.5, 14.5), (1.5, 14.5)]);
                g.closed(&[(6.0, 1.0), (10.0, 1.0), (10.0, 11.0), (6.0, 11.0)]);
            }
            Icon::Report => {
                // A sheet of findings, ticked.
                g.closed(&[(2.5, 1.5), (13.5, 1.5), (13.5, 14.5), (2.5, 14.5)]);
                g.line((5.0, 4.5), (11.0, 4.5));
                g.line((5.0, 7.5), (11.0, 7.5));
                g.poly(&[(5.0, 11.0), (7.0, 12.8), (11.0, 9.5)]);
            }
            Icon::Start => {
                g.line((3.5, 3.0), (3.5, 13.0));
                g.fill(&[(13.0, 3.0), (13.0, 13.0), (5.5, 8.0)]);
            }
            Icon::Back => {
                g.fill(&[(8.0, 3.0), (8.0, 13.0), (1.5, 8.0)]);
                g.fill(&[(14.5, 3.0), (14.5, 13.0), (8.0, 8.0)]);
            }
            Icon::Play => g.fill(&[(4.0, 2.5), (13.5, 8.0), (4.0, 13.5)]),
            Icon::Pause => {
                g.fill(&[(3.5, 3.0), (6.5, 3.0), (6.5, 13.0), (3.5, 13.0)]);
                g.fill(&[(9.5, 3.0), (12.5, 3.0), (12.5, 13.0), (9.5, 13.0)]);
            }
            Icon::Step => {
                g.fill(&[(1.5, 3.0), (8.0, 8.0), (1.5, 13.0)]);
                g.fill(&[(8.0, 3.0), (14.5, 8.0), (8.0, 13.0)]);
            }
            Icon::End => {
                g.fill(&[(3.0, 3.0), (10.5, 8.0), (3.0, 13.0)]);
                g.line((12.5, 3.0), (12.5, 13.0));
            }
            Icon::Verified => {
                g.circle(8.0, 8.0, 6.5);
                g.poly(&[(4.8, 8.2), (7.0, 10.5), (11.3, 5.6)]);
            }
            Icon::Warning => {
                g.closed(&[(8.0, 1.5), (15.0, 14.0), (1.0, 14.0)]);
                g.line((8.0, 6.0), (8.0, 9.8));
                g.dot(8.0, 11.9);
            }
            Icon::Error => {
                g.closed(&[
                    (5.3, 1.5),
                    (10.7, 1.5),
                    (14.5, 5.3),
                    (14.5, 10.7),
                    (10.7, 14.5),
                    (5.3, 14.5),
                    (1.5, 10.7),
                    (1.5, 5.3),
                ]);
                g.line((5.5, 5.5), (10.5, 10.5));
                g.line((10.5, 5.5), (5.5, 10.5));
            }
            Icon::Info => {
                g.circle(8.0, 8.0, 6.5);
                g.line((8.0, 7.0), (8.0, 11.5));
                g.dot(8.0, 4.8);
            }
            Icon::OutOfDate => {
                // A clock: calculated before the last change.
                g.circle(8.0, 8.0, 6.5);
                g.poly(&[(8.0, 4.0), (8.0, 8.0), (11.0, 9.5)]);
            }
            Icon::Disabled => {
                g.circle(8.0, 8.0, 6.5);
                g.line((3.4, 12.6), (12.6, 3.4));
            }
            Icon::Shown => {
                // An open eye: its lids, and the pupil.
                g.eye();
                g.circle(8.0, 8.0, 2.2);
            }
            Icon::Hidden => {
                // The eye struck through: hidden in the 3D view.
                g.eye();
                g.line((2.5, 14.0), (13.5, 2.0));
            }
            Icon::Locate => {
                g.circle(8.0, 8.0, 4.5);
                g.line((8.0, 0.5), (8.0, 4.5));
                g.line((8.0, 11.5), (8.0, 15.5));
                g.line((0.5, 8.0), (4.5, 8.0));
                g.line((11.5, 8.0), (15.5, 8.0));
                g.dot(8.0, 8.0);
            }
            Icon::Copy => {
                g.closed(&[(5.5, 5.0), (14.0, 5.0), (14.0, 14.5), (5.5, 14.5)]);
                g.poly(&[
                    (10.5, 5.0),
                    (10.5, 1.5),
                    (2.0, 1.5),
                    (2.0, 11.0),
                    (5.5, 11.0),
                ]);
            }
            Icon::Linked => {
                g.link(5.5, 10.5);
                g.link(10.5, 5.5);
            }
            Icon::LinkChanged => {
                // The links smaller, towards the bottom left; the dot at the top right.
                g.link_scaled(5.0, 11.0, 0.8);
                g.link_scaled(9.0, 7.0, 0.8);
                g.circle_filled(13.5, 2.5, 2.0);
            }
            Icon::Unlinked => {
                // The two links apart, a gap and two short strokes between them.
                g.link_scaled(4.0, 12.0, 0.85);
                g.link_scaled(12.0, 4.0, 0.85);
                g.line((6.5, 4.0), (6.5, 6.0));
                g.line((10.0, 9.5), (12.0, 9.5));
            }
            Icon::Close => {
                g.line((3.5, 3.5), (12.5, 12.5));
                g.line((12.5, 3.5), (3.5, 12.5));
            }
            Icon::ChevronRight => g.poly(&[(6.0, 3.0), (11.0, 8.0), (6.0, 13.0)]),
            Icon::ChevronDown => g.poly(&[(3.0, 6.0), (8.0, 11.0), (13.0, 6.0)]),
            Icon::ChevronLeft => g.poly(&[(10.0, 3.0), (5.0, 8.0), (10.0, 13.0)]),
            Icon::ChevronUp => g.poly(&[(3.0, 10.0), (8.0, 5.0), (13.0, 10.0)]),
            Icon::Tree => {
                // A root and two children hanging from it on an elbow line.
                g.closed(&[(1.5, 1.5), (7.0, 1.5), (7.0, 5.0), (1.5, 5.0)]);
                g.poly(&[(4.0, 5.0), (4.0, 12.5), (8.0, 12.5)]);
                g.line((4.0, 8.0), (8.0, 8.0));
                g.closed(&[(8.0, 6.5), (14.5, 6.5), (14.5, 9.5), (8.0, 9.5)]);
                g.closed(&[(8.0, 11.0), (14.5, 11.0), (14.5, 14.0), (8.0, 14.0)]);
            }
            Icon::Inspector => {
                // A sheet of properties: a name and a value box on each row.
                g.closed(&[(1.5, 1.5), (14.5, 1.5), (14.5, 14.5), (1.5, 14.5)]);
                for y in [5.0, 8.5, 12.0] {
                    g.line((3.5, y), (6.5, y));
                    g.closed(&[
                        (8.0, y - 1.2),
                        (12.5, y - 1.2),
                        (12.5, y + 1.2),
                        (8.0, y + 1.2),
                    ]);
                }
            }
            // The axes as the 3D view's triad draws them: X across, Y back to the right, Z up.
            Icon::TurnX => g.spin((1.0, 0.0)),
            Icon::TurnY => g.spin((
                std::f32::consts::FRAC_1_SQRT_2,
                -std::f32::consts::FRAC_1_SQRT_2,
            )),
            Icon::TurnZ => g.spin((0.0, -1.0)),
            Icon::MirrorX => {
                g.dashed((8.0, 1.0), (8.0, 15.0));
                g.fill(&[(1.5, 12.5), (6.5, 12.5), (6.5, 3.5)]);
                g.closed(&[(9.5, 12.5), (14.5, 12.5), (9.5, 3.5)]);
            }
            Icon::MirrorY => {
                g.dashed((1.0, 8.0), (15.0, 8.0));
                g.fill(&[(3.5, 1.5), (3.5, 6.5), (12.5, 6.5)]);
                g.closed(&[(3.5, 9.5), (3.5, 14.5), (12.5, 9.5)]);
            }
            Icon::LayFlat => {
                // A block turned 30°, its lower left face drawn twice: the face that goes down.
                g.closed(&[(10.03, 8.98), (12.03, 5.52), (5.97, 2.02), (3.97, 5.48)]);
                g.line((3.47, 6.35), (9.53, 9.85));
                g.arrow_down(7.0, 9.3, 13.5);
                g.line((1.0, 14.5), (15.0, 14.5));
            }
            Icon::MoveTurn => {
                // Four arrows from a point (the moves), and a turn about it.
                let (x, y, half, head) = (6.5, 9.5, 5.0, 1.8);
                g.line((x - half, y), (x + half, y));
                g.line((x, y - half), (x, y + half));
                for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    let tip = (x + dx * half, y + dy * half);
                    let back = (tip.0 - dx * head, tip.1 - dy * head);
                    g.poly(&[
                        (back.0 - dy * head, back.1 - dx * head),
                        tip,
                        (back.0 + dy * head, back.1 + dx * head),
                    ]);
                }
                let (r, a0, a1) = (7.5, -0.45 * PI, 0.1 * PI);
                g.arc(x, y, r, a0, a1);
                let end = g.on_circle(x, y, r, a1);
                let (s1, c1) = (m::sin(f64::from(a1)) as f32, m::cos(f64::from(a1)) as f32);
                // Along the arc's tangent at its end, and across it.
                let (ux, uy) = (-s1, c1);
                let side = |k: f32| {
                    (
                        end.0 - ux * 2.2 - uy * 1.6 * k,
                        end.1 - uy * 2.2 + ux * 1.6 * k,
                    )
                };
                g.poly(&[side(1.0), end, side(-1.0)]);
            }
            Icon::Nest => {
                // The sheet, and on it a square, a disc and a bar, apart from each other.
                g.closed(&[(1.0, 2.0), (15.0, 2.0), (15.0, 14.0), (1.0, 14.0)]);
                g.closed(&[(3.0, 4.0), (7.5, 4.0), (7.5, 8.5), (3.0, 8.5)]);
                g.circle(11.5, 6.25, 2.25);
                g.closed(&[(3.0, 10.5), (13.0, 10.5), (13.0, 12.0), (3.0, 12.0)]);
            }
            Icon::Menu => {
                for x in [3.5, 8.0, 12.5] {
                    g.circle_filled(x, 8.0, 1.6);
                }
            }
            Icon::Preferences => {
                // Three sliders, each knob at another place on its track.
                for (y, x) in [(3.5, 10.5), (8.0, 5.0), (12.5, 9.0)] {
                    g.line((1.5, y), (x - 2.0, y));
                    g.line((x + 2.0, y), (14.5, y));
                    g.circle(x, y, 2.0);
                }
            }
        }
    }
}

/// Which face of the view cube is filled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    Top,
    Front,
    Right,
    None,
}

/// Drawing on the 16 × 16 grid of one icon.
struct Grid {
    origin: Pos2,
    unit: f32,
    stroke: Stroke,
    color: Color32,
    out: Vec<Shape>,
}

type P = (f32, f32);

impl Grid {
    fn at(&self, (x, y): P) -> Pos2 {
        pos2(self.origin.x + x * self.unit, self.origin.y + y * self.unit)
    }

    fn line(&mut self, a: P, b: P) {
        let s = Shape::line_segment([self.at(a), self.at(b)], self.stroke);
        self.out.push(s);
    }

    fn poly(&mut self, pts: &[P]) {
        let pts: Vec<Pos2> = pts.iter().map(|p| self.at(*p)).collect();
        self.out.push(Shape::line(pts, self.stroke));
    }

    fn closed(&mut self, pts: &[P]) {
        let pts: Vec<Pos2> = pts.iter().map(|p| self.at(*p)).collect();
        self.out.push(Shape::closed_line(pts, self.stroke));
    }

    /// A filled convex polygon.
    fn fill(&mut self, pts: &[P]) {
        let pts: Vec<Pos2> = pts.iter().map(|p| self.at(*p)).collect();
        self.out
            .push(Shape::convex_polygon(pts, self.color, Stroke::NONE));
    }

    fn circle(&mut self, x: f32, y: f32, r: f32) {
        let c = self.at((x, y));
        self.out
            .push(Shape::circle_stroke(c, r * self.unit, self.stroke));
    }

    fn dot(&mut self, x: f32, y: f32) {
        let c = self.at((x, y));
        let r = (self.stroke.width * 0.7).max(0.8);
        self.out.push(Shape::circle_filled(c, r, self.color));
    }

    fn on_circle(&self, x: f32, y: f32, r: f32, a: f32) -> P {
        let a = f64::from(a);
        (x + r * m::cos(a) as f32, y + r * m::sin(a) as f32)
    }

    /// An arc from angle `a0` to `a1` (radians, y down), as a polyline.
    fn arc(&mut self, x: f32, y: f32, r: f32, a0: f32, a1: f32) {
        let n = 16;
        let pts: Vec<P> = (0..=n)
            .map(|i| {
                let t = a0 + (a1 - a0) * i as f32 / n as f32;
                self.on_circle(x, y, r, t)
            })
            .collect();
        self.poly(&pts);
    }

    fn rounded(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let mut pts = Vec::new();
        let corners = [
            (x1 - r, y0 + r, -0.5 * PI),
            (x1 - r, y1 - r, 0.0),
            (x0 + r, y1 - r, 0.5 * PI),
            (x0 + r, y0 + r, PI),
        ];
        for (cx, cy, a) in corners {
            for i in 0..=4 {
                pts.push(self.on_circle(cx, cy, r, a + 0.5 * PI * i as f32 / 4.0));
            }
        }
        self.closed(&pts);
    }

    fn plus(&mut self, x: f32, y: f32, half: f32) {
        self.line((x - half, y), (x + half, y));
        self.line((x, y - half), (x, y + half));
    }

    fn arrow_down(&mut self, x: f32, top: f32, tip: f32) {
        self.line((x, top), (x, tip));
        self.poly(&[(x - 3.0, tip - 3.0), (x, tip), (x + 3.0, tip - 3.0)]);
    }

    fn arrow_up(&mut self, x: f32, tip: f32, bottom: f32) {
        self.line((x, tip), (x, bottom));
        self.poly(&[(x - 3.0, tip + 3.0), (x, tip), (x + 3.0, tip + 3.0)]);
    }

    /// A sheet with a folded corner.
    fn page(&mut self) {
        self.closed(&[
            (3.0, 1.5),
            (10.0, 1.5),
            (13.0, 4.5),
            (13.0, 14.5),
            (3.0, 14.5),
        ]);
        self.poly(&[(10.0, 1.5), (10.0, 4.5), (13.0, 4.5)]);
    }

    /// A curved part surface on its base line, seen from the side (the 3D operations).
    fn dome(&mut self) {
        self.line((1.0, 14.0), (15.0, 14.0));
        self.arc(8.0, 14.0, 6.5, PI, 2.0 * PI);
    }

    /// An open tray to save into.
    fn tray(&mut self) {
        self.poly(&[(1.5, 10.0), (1.5, 14.5), (14.5, 14.5), (14.5, 10.0)]);
    }

    /// A bent arrow: undo turns back to the left, redo forward to the right.
    fn turn(&mut self, forward: bool) {
        let m = |x: f32| if forward { 16.0 - x } else { x };
        self.arc(m(8.5), 9.5, 4.5, -0.5 * PI, 0.5 * PI);
        let pts = [(m(8.5), 5.0), (m(2.5), 5.0)];
        self.poly(&pts);
        self.poly(&[(m(5.0), 2.5), (m(2.5), 5.0), (m(5.0), 7.5)]);
        self.line((m(8.5), 14.0), (m(5.0), 14.0));
    }

    /// One link of a chain at 45°, centred on (`x`, `y`): a stadium 9 long and 4.5 wide.
    fn link(&mut self, x: f32, y: f32) {
        self.link_scaled(x, y, 1.0);
    }

    /// [`Grid::link`] scaled by `k`.
    fn link_scaled(&mut self, x: f32, y: f32, k: f32) {
        // Along the diagonal from the bottom left to the top right (y down).
        let (dx, dy) = (
            std::f32::consts::FRAC_1_SQRT_2,
            -std::f32::consts::FRAC_1_SQRT_2,
        );
        let (half, r) = (2.25 * k, 2.25 * k);
        let a = -0.25 * PI;
        let (c1, c2) = (
            (x - dx * half, y - dy * half),
            (x + dx * half, y + dy * half),
        );
        // The two ends' half circles, joined by the sides.
        self.arc(c2.0, c2.1, r, a - 0.5 * PI, a + 0.5 * PI);
        self.arc(c1.0, c1.1, r, a + 0.5 * PI, a + 1.5 * PI);
        let (nx, ny) = (-dy * r, dx * r);
        self.line((c1.0 + nx, c1.1 + ny), (c2.0 + nx, c2.1 + ny));
        self.line((c1.0 - nx, c1.1 - ny), (c2.0 - nx, c2.1 - ny));
    }

    /// A turn about an axis along the unit screen direction `a` (y down): the axis through the
    /// middle, and an ellipse around it, its long side across the axis, as an arrow most of the
    /// way round.
    fn spin(&mut self, a: (f32, f32)) {
        let (c, half) = ((8.0, 8.0), 6.5);
        self.line(
            (c.0 - a.0 * half, c.1 - a.1 * half),
            (c.0 + a.0 * half, c.1 + a.1 * half),
        );
        let across = (-a.1, a.0);
        let (big, small) = (6.0, 2.5);
        let at = |t: f32| {
            let (ct, st) = (m::cos(f64::from(t)) as f32, m::sin(f64::from(t)) as f32);
            (
                c.0 + across.0 * big * ct + a.0 * small * st,
                c.1 + across.1 * big * ct + a.1 * small * st,
            )
        };
        let (t0, t1) = (0.3 * PI, 1.8 * PI);
        let n = 20;
        let pts: Vec<P> = (0..=n)
            .map(|i| at(t0 + (t1 - t0) * i as f32 / n as f32))
            .collect();
        self.poly(&pts);
        // The arrowhead at the end, along the ellipse's tangent there.
        let end = at(t1);
        let before = at(t1 - 0.05);
        let (dx, dy) = (end.0 - before.0, end.1 - before.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (ux, uy) = (dx / len, dy / len);
        let head = 2.5;
        let side = |k: f32| {
            (
                end.0 - ux * head + -uy * head * k,
                end.1 - uy * head + ux * head * k,
            )
        };
        self.poly(&[side(0.7), end, side(-0.7)]);
    }

    /// A dashed line from `a` to `b`: five dashes with gaps between.
    fn dashed(&mut self, a: P, b: P) {
        let n = 5;
        let lerp = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        for i in 0..n {
            let t0 = i as f32 / n as f32;
            let t1 = t0 + 0.6 / n as f32;
            self.line(lerp(t0), lerp(t1));
        }
    }

    /// A filled circle of radius `r`.
    fn circle_filled(&mut self, x: f32, y: f32, r: f32) {
        let c = self.at((x, y));
        self.out
            .push(Shape::circle_filled(c, r * self.unit, self.color));
    }

    /// An eye's outline (M2d.4): two arcs meeting at its corners, (1.5, 8) and (14.5, 8), the
    /// lids 5 units above and below the middle.
    fn eye(&mut self) {
        // A chord of 13 with a sagitta of 5: radius 6.725, the corners 0.2595 rad from the
        // horizontal as seen from the centre.
        let (r, a) = (6.725, 0.2595);
        self.arc(8.0, 3.0 + r, r, -PI + a, -a);
        self.arc(8.0, 13.0 - r, r, a, PI - a);
    }

    /// A stock block in isometric view, shifted by `dx`.
    fn block(&mut self, dx: f32) {
        let p = |x: f32, y: f32| (x + dx, y);
        self.closed(&[p(8.0, 2.0), p(14.0, 5.0), p(8.0, 8.0), p(2.0, 5.0)]);
        self.poly(&[
            p(2.0, 5.0),
            p(2.0, 11.0),
            p(8.0, 14.0),
            p(14.0, 11.0),
            p(14.0, 5.0),
        ]);
        self.line(p(8.0, 8.0), p(8.0, 14.0));
    }

    /// A small plus beside a shape shifted left.
    fn badge_plus(&mut self) {
        self.plus(13.0, 12.5, 2.5);
    }

    /// A cube with one face filled: the side the standard view looks at.
    fn cube_face(&mut self, face: Face) {
        let top = [(8.0, 1.5), (14.5, 4.5), (8.0, 7.5), (1.5, 4.5)];
        let front = [(1.5, 4.5), (8.0, 7.5), (8.0, 14.5), (1.5, 11.5)];
        let right = [(8.0, 7.5), (14.5, 4.5), (14.5, 11.5), (8.0, 14.5)];
        let filled = match face {
            Face::Top => Some(top),
            Face::Front => Some(front),
            Face::Right => Some(right),
            Face::None => None,
        };
        if let Some(f) = filled {
            let pts: Vec<Pos2> = f.iter().map(|p| self.at(*p)).collect();
            let fill = self.color.gamma_multiply(0.55);
            self.out
                .push(Shape::convex_polygon(pts, fill, Stroke::NONE));
        }
        self.closed(&top);
        self.closed(&front);
        self.closed(&right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_icon_draws_inside_its_square() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), Vec2::splat(32.0));
        let mut seen = BTreeSet::new();
        for icon in Icon::ALL {
            seen.insert(format!("{icon:?}"));
            let shapes = icon.shapes(rect, Color32::WHITE);
            assert!(!shapes.is_empty(), "{icon:?} draws nothing");
            for s in &shapes {
                let b = s.visual_bounding_rect();
                assert!(
                    b.is_finite() && rect.expand(2.0).contains_rect(b),
                    "{icon:?}: {b:?} outside {rect:?}"
                );
            }
        }
        // Every icon is listed once.
        assert_eq!(seen.len(), Icon::ALL.len());
    }

    #[test]
    fn degenerate_rectangles_draw_nothing() {
        for rect in [
            Rect::NOTHING,
            Rect::from_min_size(Pos2::ZERO, Vec2::ZERO),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(f32::NAN, 4.0)),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(f32::INFINITY, 4.0)),
        ] {
            for icon in Icon::ALL {
                assert!(icon.shapes(rect, Color32::WHITE).is_empty(), "{icon:?}");
            }
        }
    }

    #[test]
    fn a_wide_rectangle_centres_the_icon() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 20.0));
        for s in Icon::Verified.shapes(rect, Color32::WHITE) {
            let b = s.visual_bounding_rect();
            assert!(b.min.x >= 39.0 && b.max.x <= 61.0, "{b:?}");
        }
    }
}
