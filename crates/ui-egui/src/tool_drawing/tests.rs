//! Tests of the tool drawing's geometry (M2i.4): every cutter kind's outline against the tool
//! crate's shape, the dimensions and their fields, and hostile values.

use super::widget;
use super::widget::Frame;
use super::*;
use crate::units::Units;
use pathcraft_tool::HolderSection;

pub(crate) fn tool(cutter: Cutter) -> Tool {
    Tool {
        number: 1,
        name: "a tool".to_owned(),
        cutter,
        measured_d: None,
        flute_length: 20.0,
        shank_d: 6.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![HolderSection {
            z0: 30.0,
            z1: 50.0,
            d0: 20.0,
            d1: 28.0,
        }],
    }
}

fn single() -> Cutter {
    Cutter::ThreadMill {
        d: 4.8,
        form_angle: 60.0,
        crest_flat: Some(0.125),
        crest_r: None,
        teeth: 1,
        pitch: None,
        neck_d: 3.4,
        neck_len: 12.0,
    }
}

fn multi(teeth: u32) -> Cutter {
    Cutter::ThreadMill {
        d: 9.0,
        form_angle: 60.0,
        crest_flat: None,
        crest_r: Some(0.1),
        teeth,
        pitch: Some(1.5),
        neck_d: 6.0,
        neck_len: 5.0,
    }
}

/// One valid tool of every cutter kind (the cone kinds sharp and with a tip flat, the thread
/// mill single-form and multi-form), by name.
pub(crate) fn kinds() -> Vec<(&'static str, Tool)> {
    vec![
        ("flat", tool(Cutter::Flat { d: 6.0 })),
        ("ball", tool(Cutter::Ball { d: 6.0 })),
        ("bull", tool(Cutter::Bull { d: 6.0, r: 1.0 })),
        (
            "vbit",
            tool(Cutter::Vbit {
                d: 6.0,
                angle: 90.0,
                tip_d: 0.0,
            }),
        ),
        (
            "vbit with a tip flat",
            tool(Cutter::Vbit {
                d: 6.0,
                angle: 60.0,
                tip_d: 0.5,
            }),
        ),
        (
            "chamfer",
            tool(Cutter::Chamfer {
                d: 10.0,
                angle: 90.0,
                tip_d: 2.0,
            }),
        ),
        (
            "engraver",
            tool(Cutter::Engraver {
                d: 3.175,
                angle: 30.0,
                tip_flat: 0.2,
            }),
        ),
        ("thread mill", tool(single())),
        ("multi-form thread mill", tool(multi(4))),
    ]
}

#[test]
fn the_sample_tools_are_valid_and_cover_every_kind() {
    let mut seen = std::collections::BTreeSet::new();
    for (name, t) in kinds() {
        assert_eq!(t.validate(), Ok(()), "{name}");
        seen.insert(t.cutter.kind());
    }
    let all = [
        "ball",
        "bull",
        "chamfer",
        "engraver",
        "flat",
        "thread_mill",
        "vbit",
    ];
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), all);
}

#[test]
fn every_point_of_the_outline_lies_on_the_cutters_shape() {
    for (name, t) in kinds() {
        let d = drawing(&t).unwrap();
        let c = t.effective_cutter();
        assert_eq!(d.cutter.first(), Some(&[0.0, 0.0]), "{name}");
        for &[rho, h] in &d.cutter {
            let on_envelope = c.profile(rho).is_some_and(|z| (z - h).abs() < 1e-9);
            let on_side = c.section_radius(h).is_some_and(|r| (r - rho).abs() < 1e-9);
            assert!(
                on_envelope || on_side,
                "{name}: ({rho}, {h}) is off the shape"
            );
        }
    }
}

/// The heights the outline is compared with the section at: evenly over the cutter, and
/// closing in on the tip, where a rounding leaves the axis level and a coarse outline would
/// cut inside it.
fn probe_heights(top: f64) -> Vec<f64> {
    let mut heights: Vec<f64> = (0..=1000).map(|i| top * f64::from(i) / 1000.0).collect();
    let mut h = top;
    for _ in 0..400 {
        h *= 0.9;
        heights.push(h);
    }
    heights
}

#[test]
fn the_outline_follows_the_section_at_every_height() {
    let mut tools = kinds();
    // A ball whose flutes end below its full diameter, and bull-noses from a small corner to
    // nearly a ball.
    let mut short = tool(Cutter::Ball { d: 20.0 });
    short.flute_length = 5.0;
    short.shank_d = 20.0;
    tools.push(("ball cut short", short));
    for r in [0.05, 2.9, 2.999] {
        tools.push(("bull", tool(Cutter::Bull { d: 6.0, r })));
    }
    for (name, t) in tools {
        let d = drawing(&t).unwrap();
        let c = t.effective_cutter();
        let big_r = c.diameter() / 2.0;
        let tolerance = 0.001 * big_r;
        for h in probe_heights(d.cutter_top) {
            let want = c.section_radius(h).unwrap();
            let got = d.outline_radius(h).unwrap();
            // Never narrower than the tool by more than that: the drawing must not suggest a
            // smaller tool than the data says.
            assert!(
                got >= want - tolerance,
                "{name}: at h = {h} the outline at {got} lies inside the section at {want}"
            );
            assert!(
                (got - want).abs() <= tolerance,
                "{name}: at h = {h} the outline is at {got}, the section at {want}"
            );
        }
        // The middle of every segment lies on the shape: at its radius the envelope's height,
        // or at its height the section's radius.
        for w in d.cutter.windows(2) {
            let (rho, h) = ((w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0);
            let along = c.profile(rho).map(|z| (z - h).abs());
            let across = c.section_radius(h).map(|r| (r - rho).abs());
            let off = along
                .into_iter()
                .chain(across)
                .fold(f64::INFINITY, f64::min);
            assert!(
                off <= tolerance,
                "{name}: the middle ({rho}, {h}) of a segment is {off} off"
            );
        }
    }
}

#[test]
fn the_outline_rises_to_the_flute_length_and_reaches_the_diameter() {
    for (name, t) in kinds() {
        let d = drawing(&t).unwrap();
        let top = match t.cutter.thread_form() {
            Some(f) => f.neck_top(),
            None => t.flute_length,
        };
        assert_eq!(d.cutter_top, top, "{name}");
        assert_eq!(d.cutter.last().map(|p| p[1]), Some(top), "{name}");
        assert!(d.cutter.windows(2).all(|w| w[0][1] <= w[1][1]), "{name}");
        let widest = d.cutter.iter().map(|p| p[0]).fold(0.0, f64::max);
        assert_eq!(widest, t.cutter.diameter() / 2.0, "{name}");
        assert_eq!(d.shank, Some(3.0), "{name}");
        assert_eq!(d.stickout, 30.0, "{name}");
        assert_eq!((d.height, d.radius), (50.0, 14.0), "{name}");
        assert_eq!(
            d.holder,
            [Frustum {
                h0: 30.0,
                h1: 50.0,
                r0: 10.0,
                r1: 14.0
            }],
            "{name}"
        );
        assert_eq!(d.notes, Vec::<String>::new(), "{name}");
    }
}

fn dims_of(d: &Drawing) -> Vec<Dim> {
    let mut dims: Vec<Dim> = d.dims.iter().map(|x| x.dim).collect();
    dims.sort();
    dims
}

#[test]
fn every_kind_has_the_dimensions_of_its_fields() {
    let common = [
        Dim::Diameter,
        Dim::FluteLength,
        Dim::ShankDiameter,
        Dim::Stickout,
    ];
    for (name, t) in kinds() {
        let d = drawing(&t).unwrap();
        let mut want = common.to_vec();
        match t.cutter {
            Cutter::Flat { .. } | Cutter::Ball { .. } => {}
            Cutter::Bull { .. } => want.push(Dim::CornerRadius),
            Cutter::Vbit { .. } | Cutter::Chamfer { .. } | Cutter::Engraver { .. } => {
                want.extend([Dim::Angle, Dim::TipDiameter]);
            }
            // Not drawn with its own dimensions yet (roadmap M2l.23).
            Cutter::Drill { .. } => {}
            Cutter::ThreadMill { teeth, .. } => {
                want.extend([Dim::Angle, Dim::NeckDiameter, Dim::NeckLength]);
                if teeth > 1 {
                    want.push(Dim::Pitch);
                }
            }
        }
        want.sort();
        assert_eq!(dims_of(&d), want, "{name}");
        // Each belongs to a field of its own.
        let mut fields: Vec<&str> = d.dims.iter().map(|x| x.field).collect();
        fields.sort_unstable();
        fields.dedup();
        assert_eq!(fields.len(), d.dims.len(), "{name}");
        for x in &d.dims {
            assert_eq!(d.dim_of(x.field), Some(x), "{name}");
        }
    }
}

fn dim(t: &Tool, dim: Dim) -> Dimension {
    let d = drawing(t).unwrap();
    *d.dims.iter().find(|x| x.dim == dim).unwrap()
}

#[test]
fn the_common_dimensions_span_what_they_measure() {
    let t = tool(Cutter::Bull { d: 6.0, r: 1.0 });
    let d = dim(&t, Dim::Diameter);
    assert_eq!(
        (d.value, d.name, d.field),
        (6.0, "Cutter diameter", "/tool/cutter/d")
    );
    // Across the cutter where it reaches its diameter: the top of the corner's rounding.
    assert_eq!(d.span, Span::Across { r: 3.0, h: 1.0 });
    let f = dim(&t, Dim::FluteLength);
    assert_eq!(
        (f.value, f.name, f.field),
        (20.0, "Flute length", "/tool/flute_length")
    );
    assert_eq!(
        f.span,
        Span::Along {
            h0: 0.0,
            h1: 20.0,
            rho: 3.0
        }
    );
    let s = dim(&t, Dim::ShankDiameter);
    assert_eq!(
        (s.value, s.name, s.field),
        (6.0, "Shank diameter", "/tool/shank_d")
    );
    assert_eq!(s.span, Span::Across { r: 3.0, h: 25.0 });
    let o = dim(&t, Dim::Stickout);
    assert_eq!(
        (o.value, o.name, o.field),
        (30.0, "Stickout", "/tool/stickout")
    );
    assert_eq!(
        o.span,
        Span::Along {
            h0: 0.0,
            h1: 30.0,
            rho: 3.0
        }
    );
    let r = dim(&t, Dim::CornerRadius);
    assert_eq!(
        (r.value, r.name, r.field),
        (1.0, "Corner radius", "/tool/cutter/r")
    );
    assert_eq!(
        r.span,
        Span::Radius {
            centre: [2.0, 1.0],
            r: 1.0
        }
    );
}

#[test]
fn a_cones_angle_opens_from_where_its_flanks_meet() {
    // A 90° V-bit with a 2 mm tip flat on a 10 mm body: the flanks meet 1 mm under the tip and
    // end 4 mm above it.
    let t = tool(Cutter::Chamfer {
        d: 10.0,
        angle: 90.0,
        tip_d: 2.0,
    });
    let a = dim(&t, Dim::Angle);
    assert_eq!(
        (a.value, a.name, a.field),
        (90.0, "Included angle", "/tool/cutter/angle")
    );
    assert!(a.is_angle());
    let Span::Angle {
        apex,
        a: left,
        b: right,
    } = a.span
    else {
        panic!("{:?}", a.span);
    };
    assert!((apex[1] + 1.0).abs() < 1e-12 && apex[0] == 0.0, "{apex:?}");
    assert_eq!((left, right), ([-5.0, 4.0], [5.0, 4.0]));
    let tip = dim(&t, Dim::TipDiameter);
    assert_eq!(
        (tip.value, tip.name, tip.field),
        (2.0, "Tip diameter", "/tool/cutter/tip_d")
    );
    assert_eq!(tip.span, Span::Across { r: 1.0, h: 0.0 });
    // An engraver's tip is its flat.
    let e = tool(Cutter::Engraver {
        d: 3.175,
        angle: 30.0,
        tip_flat: 0.2,
    });
    let tip = dim(&e, Dim::TipDiameter);
    assert_eq!((tip.name, tip.field), ("Tip flat", "/tool/cutter/tip_flat"));
}

#[test]
fn a_thread_mills_dimensions_come_from_its_form() {
    let t = tool(multi(4));
    let form = t.cutter.thread_form().unwrap();
    let a = dim(&t, Dim::Angle);
    assert_eq!(
        (a.value, a.name, a.field),
        (60.0, "Form angle", "/tool/cutter/form_angle")
    );
    let Span::Angle {
        apex,
        a: lower,
        b: upper,
    } = a.span
    else {
        panic!("{:?}", a.span);
    };
    // The flanks leave the core at the tip and symmetrically above the first crest, and meet
    // outside the crest at its height, at the form angle.
    let c0 = form.crest_height(0);
    assert_eq!((lower, upper), ([3.0, 0.0], [3.0, 2.0 * c0]));
    assert!(apex[0] > 4.5 && apex[1] == c0, "{apex:?}");
    let half = pathcraft_geom::m::atan2(c0, apex[0] - 3.0).to_degrees();
    assert!((half - 30.0).abs() < 1e-9, "{half}");
    let p = dim(&t, Dim::Pitch);
    assert_eq!((p.value, p.field), (1.5, "/tool/cutter/pitch"));
    assert_eq!(
        p.span,
        Span::Along {
            h0: c0,
            h1: form.crest_height(1),
            rho: 4.5
        }
    );
    let n = dim(&t, Dim::NeckDiameter);
    assert_eq!((n.value, n.field), (6.0, "/tool/cutter/neck_d"));
    let l = dim(&t, Dim::NeckLength);
    assert_eq!((l.value, l.field), (5.0, "/tool/cutter/neck_len"));
    assert_eq!(
        l.span,
        Span::Along {
            h0: form.teeth_height(),
            h1: form.neck_top(),
            rho: 3.0
        }
    );
    // The shank begins at the neck's top.
    let s = dim(&t, Dim::ShankDiameter);
    assert_eq!(
        s.span,
        Span::Across {
            r: 3.0,
            h: (form.neck_top() + 30.0) / 2.0
        }
    );
}

#[test]
fn a_measured_diameter_is_the_one_drawn() {
    let mut t = tool(Cutter::Flat { d: 6.0 });
    t.measured_d = Some(5.9);
    let d = dim(&t, Dim::Diameter);
    assert_eq!(
        (d.value, d.name, d.field),
        (5.9, "Measured diameter", "/tool/measured_d")
    );
    let widest = drawing(&t)
        .unwrap()
        .cutter
        .iter()
        .map(|p| p[0])
        .fold(0.0, f64::max);
    assert_eq!(widest, 2.95);
}

#[test]
fn the_labels_are_in_the_users_units() {
    let t = tool(Cutter::Bull { d: 6.35, r: 1.0 });
    let texts = |units: Units| -> Vec<(String, String)> {
        drawing(&t)
            .unwrap()
            .dims
            .iter()
            .map(|d| (widget::label(d, units), widget::spoken(d, units)))
            .collect()
    };
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        texts(Units::Mm),
        [
            pair("D 6.35 mm", "Cutter diameter 6.35 mm"),
            pair("Flute length 20 mm", "Flute length 20 mm"),
            pair("R 1 mm", "Corner radius 1 mm"),
            pair("Shank Ø 6 mm", "Shank diameter 6 mm"),
            pair("Stickout 30 mm", "Stickout 30 mm"),
        ]
    );
    assert_eq!(
        texts(Units::Inch),
        [
            pair("D 0.25 in", "Cutter diameter 0.25 in"),
            pair("Flute length 0.7874 in", "Flute length 0.7874 in"),
            pair("R 0.0394 in", "Corner radius 0.0394 in"),
            pair("Shank Ø 0.2362 in", "Shank diameter 0.2362 in"),
            pair("Stickout 1.1811 in", "Stickout 1.1811 in"),
        ]
    );
    // An angle is in degrees in both.
    let v = tool(Cutter::Vbit {
        d: 6.0,
        angle: 60.0,
        tip_d: 0.0,
    });
    let a = dim(&v, Dim::Angle);
    for units in Units::ALL {
        assert_eq!(widget::label(&a, units), "60°");
        assert_eq!(widget::spoken(&a, units), "Included angle 60°");
        assert_eq!(
            widget::node_name(&a, units),
            "Dimension: Included angle 60°"
        );
    }
}

#[test]
fn a_value_that_leaves_no_shape_refuses_the_drawing_by_its_fields_name() {
    let base = tool(Cutter::Flat { d: 6.0 });
    let refused = |change: &dyn Fn(&mut Tool)| {
        let mut t = base.clone();
        change(&mut t);
        drawing(&t).unwrap_err()
    };
    assert_eq!(
        refused(&|t| t.flute_length = f64::NAN),
        "Flute length must be a number above 0"
    );
    assert_eq!(
        refused(&|t| t.cutter = Cutter::Flat { d: 0.0 }),
        "Cutter diameter must be a number above 0"
    );
    assert_eq!(
        refused(&|t| t.measured_d = Some(f64::INFINITY)),
        "Measured diameter must be a number above 0"
    );
    assert_eq!(
        refused(&|t| t.shank_d = -6.0),
        "Shank diameter must be a number above 0"
    );
    assert_eq!(
        refused(&|t| t.stickout = f64::NEG_INFINITY),
        "Stickout must be a number above 0"
    );
    // A cutter that is none: the field at fault by its label, without machine names or
    // values (the field shows them, in the user's units).
    let why = refused(&|t| t.cutter = Cutter::Bull { d: 6.0, r: 4.0 });
    assert_eq!(
        why,
        "Corner radius gives the bull-nose end mill no shape (see the field)"
    );
    let why = refused(&|t| {
        t.cutter = Cutter::Vbit {
            d: 6.0,
            angle: 180.0,
            tip_d: 0.0,
        };
    });
    assert_eq!(
        why,
        "Included angle gives the V-bit no shape (see the field)"
    );
    let why = refused(&|t| {
        t.cutter = Cutter::Engraver {
            d: 3.0,
            angle: 30.0,
            tip_flat: 5.0,
        };
    });
    assert_eq!(why, "Tip flat gives the engraver no shape (see the field)");
    let why = refused(&|t| {
        let mut c = single();
        if let Cutter::ThreadMill { neck_d, .. } = &mut c {
            *neck_d = 9.0;
        }
        t.cutter = c;
    });
    assert_eq!(
        why,
        "Neck diameter gives the thread mill no shape (see the field)"
    );
    // No refusal holds a number or a machine name.
    for (_, t) in kinds() {
        for x in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            for p in poisoned(&t, x) {
                if let Err(why) = drawing(&p) {
                    for part in ["cutter.", "_", "NaN", "inf", "-1", "is 0"] {
                        assert!(!why.contains(part), "{why}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_shank_shorter_than_the_flutes_is_left_out_with_a_note() {
    let mut t = tool(Cutter::Flat { d: 6.0 });
    t.stickout = 12.0;
    t.holder.clear();
    let d = drawing(&t).unwrap();
    assert_eq!(d.shank, None);
    assert_eq!(
        d.notes,
        ["The stickout is shorter than the flute length: the shank is not drawn"]
    );
    assert!(!dims_of(&d).contains(&Dim::ShankDiameter));
    assert_eq!(d.height, 20.0);
    // A thread mill's shank begins above its neck.
    let mut t = tool(single());
    t.stickout = 5.0;
    t.holder.clear();
    assert_eq!(
        drawing(&t).unwrap().notes,
        ["The stickout is shorter than the thread mill's teeth and neck: the shank is not drawn"]
    );
    // A stickout that is the flute length leaves no shank and needs no note.
    let mut t = tool(Cutter::Flat { d: 6.0 });
    t.stickout = 20.0;
    t.holder.clear();
    let d = drawing(&t).unwrap();
    assert_eq!((d.shank, d.notes.len()), (None, 0));
    assert_eq!(
        dim(&t, Dim::ShankDiameter).span,
        Span::Across { r: 3.0, h: 20.0 }
    );
}

#[test]
fn a_holder_section_that_is_none_is_left_out_with_a_note() {
    let mut t = tool(Cutter::Flat { d: 6.0 });
    let good = HolderSection {
        z0: 30.0,
        z1: 40.0,
        d0: 20.0,
        d1: 20.0,
    };
    t.holder = vec![
        good,
        HolderSection {
            z0: f64::NAN,
            ..good
        },
        HolderSection { d1: 0.0, ..good },
        HolderSection { z1: 30.0, ..good },
        HolderSection { z0: 10.0, ..good },
    ];
    let d = drawing(&t).unwrap();
    assert_eq!(d.holder.len(), 1);
    assert_eq!(
        d.notes,
        [
            "Holder section 2 is not drawn: a value is not a finite number",
            "Holder section 3 is not drawn: a diameter is not above 0",
            "Holder section 4 is not drawn: its top is not above its bottom",
            "Holder section 5 is not drawn: it starts below the stickout",
        ]
    );
    // More sections than are drawn.
    t.holder = (0..100)
        .map(|i| HolderSection {
            z0: 30.0 + f64::from(i),
            z1: 31.0 + f64::from(i),
            d0: 20.0,
            d1: 20.0,
        })
        .collect();
    let d = drawing(&t).unwrap();
    assert_eq!(d.holder.len(), MAX_HOLDER);
    assert_eq!(
        d.notes,
        ["Only the first 64 of 100 holder sections are drawn"]
    );
}

#[test]
fn more_teeth_than_are_drawn_show_as_a_block_with_a_note() {
    let mut t = tool(multi(200));
    t.flute_length = 400.0;
    t.stickout = 400.0;
    t.gauge_length = 400.0;
    t.holder.clear();
    assert_eq!(t.validate(), Ok(()));
    let d = drawing(&t).unwrap();
    assert_eq!(
        d.notes,
        [
            "200 teeth are too many to draw one by one: they are shown as a block of the cutter \
          diameter"
        ]
    );
    assert!(d.cutter.len() < 600, "{}", d.cutter.len());
    let form = t.cutter.thread_form().unwrap();
    assert_eq!(d.outline_radius(form.teeth_height() / 2.0), Some(4.5));
    assert_eq!(d.cutter.last(), Some(&[3.0, form.neck_top()]));
    // As many as are drawn one by one are.
    let t = Tool {
        cutter: multi(MAX_TEETH),
        ..t
    };
    let d = drawing(&t).unwrap();
    assert_eq!(d.notes, Vec::<String>::new());
    assert!(d.cutter.len() > 1000, "{}", d.cutter.len());
}

#[test]
fn flutes_that_end_below_the_full_diameter_are_drawn_as_far_as_they_go() {
    let mut t = tool(Cutter::Ball { d: 20.0 });
    t.flute_length = 5.0;
    t.shank_d = 20.0;
    let d = drawing(&t).unwrap();
    let want = t.cutter.section_radius(5.0).unwrap();
    assert_eq!(d.cutter.last(), Some(&[want, 5.0]));
    assert_eq!(
        d.notes,
        ["The flutes end below the height where the ball end mill reaches its diameter"]
    );
    assert_eq!(
        dim(&t, Dim::Diameter).span,
        Span::Across { r: 10.0, h: 5.0 }
    );
}

/// Every numeric value of `t` set to `x`, one at a time and all at once.
pub(crate) fn poisoned(t: &Tool, x: f64) -> Vec<Tool> {
    let mut out = Vec::new();
    let mut with = |change: &dyn Fn(&mut Tool)| {
        let mut p = t.clone();
        change(&mut p);
        out.push(p);
    };
    with(&|p| p.flute_length = x);
    with(&|p| p.shank_d = x);
    with(&|p| p.stickout = x);
    with(&|p| p.gauge_length = x);
    with(&|p| p.measured_d = Some(x));
    for i in 0..4 {
        with(&|p| {
            if let Some(s) = p.holder.first_mut() {
                *[&mut s.z0, &mut s.z1, &mut s.d0, &mut s.d1][i] = x;
            }
        });
    }
    // The cutter's own values, each in turn (a kind has at most six).
    for i in 0..6 {
        with(&|p| {
            let slots: Vec<&mut f64> = match &mut p.cutter {
                Cutter::Flat { d } | Cutter::Ball { d } => vec![d],
                Cutter::Bull { d, r } => vec![d, r],
                Cutter::Vbit { d, angle, tip_d } | Cutter::Chamfer { d, angle, tip_d } => {
                    vec![d, angle, tip_d]
                }
                Cutter::Engraver { d, angle, tip_flat } => vec![d, angle, tip_flat],
                Cutter::Drill { d, point_angle } => vec![d, point_angle],
                Cutter::ThreadMill {
                    d,
                    form_angle,
                    crest_flat,
                    crest_r,
                    pitch,
                    neck_d,
                    neck_len,
                    ..
                } => {
                    let mut v = vec![d, form_angle, neck_d, neck_len];
                    v.extend(crest_flat.as_mut());
                    v.extend(crest_r.as_mut());
                    v.extend(pitch.as_mut());
                    v
                }
            };
            if let Some(slot) = slots.into_iter().nth(i) {
                *slot = x;
            }
        });
    }
    with(&|p| {
        p.flute_length = x;
        p.shank_d = x;
        p.stickout = x;
        p.cutter = p.cutter.with_diameter(x);
    });
    out
}

#[test]
fn hostile_values_are_refused_or_drawn_finite_and_never_panic() {
    let hostile = [
        0.0,
        -0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e300,
        -1e300,
        1e-300,
        f64::MAX,
        f64::MIN_POSITIVE,
        5e-324,
        179.999_999_999_999,
        1e-9,
    ];
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(320.0, widget::HEIGHT));
    let (mut drawn, mut refused) = (0, 0);
    for (name, t) in kinds() {
        for x in hostile {
            for p in poisoned(&t, x) {
                match drawing(&p) {
                    Err(why) => {
                        assert!(!why.is_empty(), "{name} with {x}");
                        refused += 1;
                    }
                    Ok(d) => {
                        assert!(d.all_finite(), "{name} with {x}: {d:?}");
                        assert!(d.cutter.len() <= 8192, "{name} with {x}");
                        // On the screen too, where it fits a frame at all: every point of the
                        // outline and of every dimension is finite, and a dimension that is
                        // marked lies within reach of the picture.
                        if let Some(f) = Frame::fit(&d, rect) {
                            let far = f64::from(widget::REACH * rect.width().max(rect.height()));
                            let spans = d.dims.iter().flat_map(|x| x.span.points());
                            for q in d.cutter.iter().copied().chain(spans) {
                                let at = f.at(q);
                                assert!(at.x.is_finite() && at.y.is_finite(), "{name} with {x}");
                            }
                            for dim in d.dims.iter().filter(|x| f.reaches(&x.span, rect)) {
                                for q in dim.span.points() {
                                    let at = f.at(q) - rect.center();
                                    assert!(
                                        f64::from(at.x.abs().max(at.y.abs())) <= far * 1.001,
                                        "{name} with {x}: {:?} at {at:?}",
                                        dim.dim
                                    );
                                }
                            }
                        }
                        drawn += 1;
                    }
                }
            }
        }
    }
    // Both happen: a tiny tip or a huge stickout is drawn, a NaN is not.
    assert!(
        drawn > 100 && refused > 100,
        "{drawn} drawn, {refused} refused"
    );
}

#[test]
fn hostile_tooth_counts_are_refused_or_drawn_as_a_block() {
    for teeth in [0, 1, 2, MAX_TEETH, MAX_TEETH + 1, 1_000_000, u32::MAX] {
        let mut t = tool(multi(teeth));
        t.holder.clear();
        match drawing(&t) {
            Err(why) => assert!(!why.is_empty(), "{teeth}"),
            Ok(d) => {
                assert!(d.all_finite(), "{teeth}");
                assert!(d.cutter.len() <= 8192, "{teeth}: {}", d.cutter.len());
                assert_eq!(
                    d.notes.iter().any(|n| n.contains("teeth are too many")),
                    teeth > MAX_TEETH
                );
            }
        }
    }
}

#[test]
fn the_frame_has_one_scale_and_keeps_the_tool_inside_its_margins() {
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, widget::HEIGHT));
    for (name, t) in kinds() {
        let d = drawing(&t).unwrap();
        let f = Frame::fit(&d, rect).unwrap();
        // One mm is as long across as it is along.
        let (o, x, y) = (f.at([0.0, 0.0]), f.at([1.0, 0.0]), f.at([0.0, 1.0]));
        assert!(((x.x - o.x) - (o.y - y.y)).abs() < 1e-4, "{name}");
        assert_eq!((x.y, y.x), (o.y, o.x), "{name}");
        for p in [[-d.radius, 0.0], [d.radius, d.height]] {
            assert!(rect.shrink(4.0).contains(f.at(p)), "{name}: {:?}", f.at(p));
        }
    }
    // No frame in no room.
    let d = drawing(&tool(Cutter::Flat { d: 6.0 })).unwrap();
    assert_eq!(
        Frame::fit(
            &d,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 30.0))
        ),
        None
    );
}

#[test]
fn a_dimension_far_outside_the_picture_is_not_marked() {
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(320.0, widget::HEIGHT));
    // The flanks of a very slender cone with a tip flat meet far under the tip.
    for angle in [1e-300, 1e-12, 1e-9, 1e-3] {
        let mut t = tool(Cutter::Vbit {
            d: 6.0,
            angle,
            tip_d: 0.5,
        });
        t.holder.clear();
        let d = drawing(&t).unwrap();
        let f = Frame::fit(&d, rect).unwrap();
        let a = d.dims.iter().find(|x| x.dim == Dim::Angle).unwrap();
        assert!(!f.reaches(&a.span, rect), "{angle}");
        for q in a.span.points() {
            let at = f.at(q);
            assert!(at.x.is_finite() && at.y.is_finite(), "{angle}: {at:?}");
        }
        // The others are.
        for x in d.dims.iter().filter(|x| x.dim != Dim::Angle) {
            assert!(f.reaches(&x.span, rect), "{angle}: {:?}", x.dim);
        }
        assert_eq!(
            widget::far_note(a),
            "Included angle is not marked: at this scale its mark lies far outside the picture"
        );
    }
    // An ordinary cone's is.
    let t = tool(Cutter::Vbit {
        d: 6.0,
        angle: 60.0,
        tip_d: 0.5,
    });
    let d = drawing(&t).unwrap();
    let f = Frame::fit(&d, rect).unwrap();
    assert!(d.dims.iter().all(|x| f.reaches(&x.span, rect)));
    // A length that is not a number or too long is drawn nowhere far.
    assert_eq!(f.len(f64::NAN), 0.0);
    assert_eq!(f.len(f64::INFINITY), 0.0);
    assert_eq!(f.len(1e300), 1.0e6);
    assert_eq!(f.len(-1e300), -1.0e6);
}
