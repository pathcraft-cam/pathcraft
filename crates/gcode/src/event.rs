//! Canonical events in joint space (architecture §7, §12).

use pathcraft_geom::UnitVec3;
use pathcraft_geom::Vec3;

/// A machine position: X/Y/Z in absolute WCS millimetres, and A/B/C in degrees for the rotary
/// axes the machine has (`None` = no such axis). Rotary values are as programmed, unwrapped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joints {
    pub xyz: Vec3,
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub c: Option<f64>,
}

impl Joints {
    /// A position on a machine without rotary axes.
    pub fn xyz(p: Vec3) -> Self {
        Joints {
            xyz: p,
            a: None,
            b: None,
            c: None,
        }
    }

    pub(crate) fn is_finite(&self) -> bool {
        self.xyz.is_finite()
            && [self.a, self.b, self.c]
                .iter()
                .flatten()
                .all(|v| v.is_finite())
    }
}

/// G17 / G18 / G19. The arc normal is +Z, +Y and +X respectively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plane {
    Xy,
    Zx,
    Yz,
}

/// G90 / G91 (axis words), or G90.1 / G91.1 (arc centre words).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distance {
    Absolute,
    Incremental,
}

/// G94 / G93 / G95.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedMode {
    /// `f` in mm/min.
    PerMinute,
    /// `f` in 1/min: the move takes `1/f` minutes.
    InverseTime,
    /// `f` in mm per spindle revolution.
    PerRevolution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpindleDir {
    Cw,
    Ccw,
    Off,
}

/// G61 / G61.1 / G64 (with its optional P tolerance in mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathControl {
    ExactPath,
    ExactStop,
    Blend { p: Option<f64> },
}

/// M0 / M1 / M60.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopKind {
    Pause,
    OptionalPause,
    PalletChange,
}

/// M2 / M30.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndKind {
    M2,
    M30,
}

/// A modal setting stated explicitly in the program (emitted each time its word appears, so the
/// oracle can check that the preamble sets it, oracle.md §2 step 2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Units(crate::Units),
    Plane(Plane),
    Distance(Distance),
    ArcDistance(Distance),
    FeedMode(FeedMode),
    /// 1 = G54 … 6 = G59, 7–9 = G59.1–G59.3.
    Wcs(u8),
    PathControl(PathControl),
    /// G40.
    CutterCompOff,
    /// `G43 H<h>`, h the loaded tool (the only G43 the reader reads, and only with a tool
    /// table): positions are the tool tip's as the controller's tool table measures it.
    ToolLengthOffset {
        h: u32,
    },
    /// G49.
    ToolLengthOffsetOff,
    /// G80.
    MotionCancel,
    /// G98 (`true`, retract to the initial level) / G99.
    ReturnToInitial(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum EventKind {
    Rapid {
        from: Joints,
        to: Joints,
    },
    Linear {
        from: Joints,
        to: Joints,
        f: f64,
        feed_mode: FeedMode,
    },
    /// A circular or helical arc. `center` lies in the arc plane through `from`; `ccw` is a
    /// positive (right-handed) turn about `normal`; the sweep from `from` to `to` is in
    /// (0°, 360°], a full turn when they coincide in the plane, plus `turns` extra full turns.
    /// Rotary joints do not move (an arc block with a rotary word is an error).
    Arc {
        from: Joints,
        to: Joints,
        center: Vec3,
        normal: UnitVec3,
        ccw: bool,
        turns: u32,
        f: f64,
        feed_mode: FeedMode,
    },
    Dwell {
        seconds: f64,
    },
    Spindle {
        rpm: f64,
        dir: SpindleDir,
    },
    ToolChange {
        t: u32,
    },
    Coolant {
        flood: bool,
        mist: bool,
    },
    Stop(StopKind),
    End(EndKind),
    Mode(Mode),
    /// `(MSG, …)` text.
    Message(String),
    /// G28 (`28`) / G30 (`30`): a rapid to the position stored in the controller (W-G28). Any
    /// intermediate point comes first as a `Rapid`; the position after this event is unknown, and
    /// later motion is `E-REFPOS`.
    ReferenceMove {
        slot: u8,
    },
    /// G28.1 (`28`) / G30.1 (`30`): the controller stores its position.
    StoreReference {
        slot: u8,
    },
}

/// An event and the 1-based line and column of the word that caused it.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: EventKind,
    pub line: usize,
    pub column: usize,
}
