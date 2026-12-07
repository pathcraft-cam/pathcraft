//! The thread mill (M5.43): its section radius and lower envelope against the closed forms of
//! the `thread` module docs, worked out here again tooth by tooth, the shape's
//! non-monotonic section, its validation (each error at its field) and its spelling in files.

use super::*;

const T30: f64 = 0.577_350_269_189_625_8; // tan 30°

/// A single-form tool for M6 × 1: crest Ø 4.8, a flat of P/8 at the crest, a neck Ø 3.4.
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

/// A multi-form tool with `teeth` teeth at the pitch 1.5 and a rounded crest.
fn multi(teeth: u32, crest_r: f64) -> Cutter {
    Cutter::ThreadMill {
        d: 9.0,
        form_angle: 60.0,
        crest_flat: None,
        crest_r: Some(crest_r),
        teeth,
        pitch: Some(1.5),
        neck_d: 6.0,
        neck_len: 5.0,
    }
}

fn tool_with(cutter: Cutter) -> Tool {
    Tool {
        number: 7,
        name: "thread mill".to_owned(),
        cutter,
        measured_d: None,
        flute_length: 15.0,
        shank_d: 6.0,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 3,
        center_cutting: false,
        max_ramp_angle: None,
        holder: Vec::new(),
    }
}

/// The section radius worked out from the module docs without `ThreadForm`: every tooth's
/// radius at h (crest, then flank), the core's over them.
fn brute_radius(c: &Cutter, h: f64) -> Option<f64> {
    let Cutter::ThreadMill {
        d,
        form_angle,
        crest_flat,
        crest_r,
        teeth,
        pitch,
        neck_d,
        neck_len,
    } = *c
    else {
        return None;
    };
    let (big_r, rn) = (d / 2.0, neck_d / 2.0);
    let t = m::tan(m::deg_to_rad(form_angle / 2.0));
    let beta = m::deg_to_rad(form_angle / 2.0);
    let (rc, e, half) = match (crest_flat, crest_r) {
        (Some(w), None) => (0.0, w / 2.0, w / 2.0),
        (None, Some(r)) => (r, r * (1.0 / m::cos(beta) - t), r * m::cos(beta)),
        _ => return None,
    };
    let p = pitch.unwrap_or(0.0);
    let c0 = e + (big_r - rn) * t;
    let top = c0 + f64::from(teeth - 1) * p + c0;
    if h < 0.0 || h > top + neck_len {
        return None;
    }
    let mut rho = rn;
    if h <= top {
        for k in 0..teeth {
            let s = (h - (c0 + f64::from(k) * p)).abs();
            let r = if s <= half {
                if rc > 0.0 {
                    big_r - rc + (rc * rc - s * s).sqrt()
                } else {
                    big_r
                }
            } else {
                big_r - (s - e) / t
            };
            rho = rho.max(r);
        }
    }
    Some(rho)
}

#[test]
fn a_single_form_tooth_on_its_neck() {
    let c = single();
    let f = c.thread_form().unwrap();
    let (big_r, rn) = (2.4, 1.7);
    assert_eq!(f.crest_radius(), big_r);
    assert_eq!(f.neck_radius(), rn);
    assert!((f.tan_half_angle() - T30).abs() < 1e-15);
    // The lower flank meets the core at the tip; the crest's centre plane, the top of the
    // tooth and the neck's top.
    let c0 = 0.0625 + 0.7 * T30;
    assert!((f.crest_height(0) - c0).abs() < 1e-14);
    assert!((f.teeth_height() - 2.0 * c0).abs() < 1e-14);
    assert!((f.neck_top() - (2.0 * c0 + 12.0)).abs() < 1e-14);
    // The section: the core at the tip, R across the crest's flat, the flank between, the neck
    // above the tooth, nothing above the neck or below the tip.
    assert_eq!(c.section_radius(0.0), Some(rn));
    for h in [c0 - 0.0625, c0, c0 + 0.0625] {
        assert_eq!(c.section_radius(h), Some(big_r), "h {h}");
    }
    let mid = (c0 - 0.0625) / 2.0;
    let on_flank = big_r - (c0 - mid - 0.0625) / T30;
    assert!((c.section_radius(mid).unwrap() - on_flank).abs() < 1e-12);
    assert!((on_flank - (rn + 0.35)).abs() < 1e-12);
    assert_eq!(c.section_radius(2.0 * c0 + 1.0), Some(rn));
    assert_eq!(c.section_radius(f.neck_top()), Some(rn));
    assert_eq!(c.section_radius(f.neck_top() + 1e-9), None);
    assert_eq!(c.section_radius(-1e-12), None);
    assert_eq!(c.section_radius(f64::NAN), None);
    // Not monotonic: the crest is wider than the neck above it.
    assert!(c.section_radius(c0).unwrap() > c.section_radius(2.0 * c0 + 1.0).unwrap());
    // No widest-below radius for it: `radius_at` and the tool's cutting radius refuse.
    assert!(c.is_undercut());
    assert_eq!(c.radius_at(c0), None);
    assert_eq!(tool_with(c).cutting_radius(c0), None);
    // The lower envelope: the core's flat tip, then the lower flank up to the crest's lower
    // edge at R.
    assert_eq!(c.profile(0.0), Some(0.0));
    assert_eq!(c.profile(rn), Some(0.0));
    for i in 0..=100 {
        let rho = rn + (big_r - rn) * f64::from(i) / 100.0;
        let z = c.profile(rho).unwrap();
        assert!((z - (rho - rn) * T30).abs() < 1e-14, "rho {rho}");
    }
    assert!((c.profile(big_r).unwrap() - (c0 - 0.0625)).abs() < 1e-14);
    assert_eq!(c.profile(big_r + 1e-12), None);
    assert_eq!(c.profile(-1e-12), None);
    assert_eq!(c.profile(f64::NAN), None);
}

#[test]
fn the_section_matches_the_teeth_worked_out_one_by_one() {
    for c in [
        single(),
        multi(1, 0.1),
        multi(2, 0.1),
        multi(5, 0.2),
        multi(4, 0.01),
    ] {
        // multi(1, _) carries a pitch, which a single-form tool has not: it is no shape.
        if let Cutter::ThreadMill {
            teeth: 1,
            pitch: Some(_),
            ..
        } = c
        {
            assert_eq!(c.thread_form(), None);
            assert_eq!(c.section_radius(0.5), None);
            assert_eq!(c.profile(0.5), None);
            continue;
        }
        let f = c.thread_form().unwrap();
        let top = f.neck_top();
        for i in 0..=4000 {
            let h = top * f64::from(i) / 4000.0;
            let got = c.section_radius(h).unwrap();
            let want = brute_radius(&c, h).unwrap();
            assert!((got - want).abs() < 1e-12, "{c:?} h {h}: {got} vs {want}");
            assert!(
                got >= f.neck_radius() && got <= f.crest_radius(),
                "{c:?} h {h}"
            );
        }
        // Every crest reaches R, and the section falls on both sides of it.
        for k in 0..f.teeth() {
            let ck = f.crest_height(k);
            assert_eq!(
                c.section_radius(ck),
                Some(f.crest_radius()),
                "{c:?} tooth {k}"
            );
            assert!(c.section_radius(ck + 0.3).unwrap() < f.crest_radius());
            assert!(c.section_radius(ck - 0.3).unwrap() < f.crest_radius());
        }
    }
}

#[test]
fn multi_form_teeth_stand_a_pitch_apart_with_v_roots_between() {
    let c = multi(5, 0.1);
    let f = c.thread_form().unwrap();
    assert_eq!(f.teeth(), 5);
    assert_eq!(f.pitch(), 1.5);
    for k in 0..4 {
        let gap = f.crest_height(k + 1) - f.crest_height(k);
        assert!((gap - 1.5).abs() < 1e-12);
    }
    // Midway between two crests the flanks meet: R − (p/2 − e)/t, outside the core here.
    let beta = m::deg_to_rad(30.0);
    let e = 0.1 * (1.0 / m::cos(beta) - T30);
    let root = 4.5 - (0.75 - e) / T30;
    assert!(root > 3.0);
    let mid = (f.crest_height(1) + f.crest_height(2)) / 2.0;
    assert!((c.section_radius(mid).unwrap() - root).abs() < 1e-12);
    // The top of the teeth: the top tooth's upper flank meets the neck.
    assert!((f.teeth_height() - (f.crest_height(4) + f.crest_height(0))).abs() < 1e-12);
    assert!((c.section_radius(f.teeth_height()).unwrap() - 3.0).abs() < 1e-12);
    // A coarse pitch on a slim neck shows the core between the teeth.
    let mut wide = multi(3, 0.1);
    if let Cutter::ThreadMill { pitch, neck_d, .. } = &mut wide {
        *pitch = Some(6.0);
        *neck_d = 7.0;
    }
    let f = wide.thread_form().unwrap();
    let mid = (f.crest_height(0) + f.crest_height(1)) / 2.0;
    assert_eq!(wide.section_radius(mid), Some(3.5));
}

#[test]
fn a_rounded_crest_meets_its_flanks_tangentially() {
    let r = 0.2;
    let c = multi(1, r);
    let c = match c {
        Cutter::ThreadMill {
            d,
            form_angle,
            crest_flat,
            crest_r,
            neck_d,
            neck_len,
            ..
        } => Cutter::ThreadMill {
            d,
            form_angle,
            crest_flat,
            crest_r,
            teeth: 1,
            pitch: None,
            neck_d,
            neck_len,
        },
        other => other,
    };
    let f = c.thread_form().unwrap();
    let c0 = f.crest_height(0);
    let beta = m::deg_to_rad(30.0);
    // Where the arc meets the flank: s = r cos β, ρ = R − r (1 − sin β); continuous there.
    let s = r * m::cos(beta);
    let at = 4.5 - r * (1.0 - m::sin(beta));
    for h in [c0 + s, c0 - s] {
        assert!((c.section_radius(h).unwrap() - at).abs() < 1e-12);
        let near = c.section_radius(h + 1e-9).unwrap();
        assert!((near - at).abs() < 1e-8);
    }
    // The slope just past the tangent point is the flank's, 1/t.
    let k = 1e-6;
    let slope = (c.section_radius(c0 + s).unwrap() - c.section_radius(c0 + s + k).unwrap()) / k;
    assert!((slope - 1.0 / T30).abs() < 1e-5, "{slope}");
    // The lower envelope follows the arc beyond the tangent point, down to c₀ at R.
    assert_eq!(c.profile(4.5), Some(c0));
    let z = c.profile(at).unwrap();
    assert!((z - (at - 3.0) * T30).abs() < 1e-12);
    assert!((z - (c0 - s)).abs() < 1e-12);
    // The envelope inverts the section from below: at each radius the section is that wide at
    // the envelope's height and narrower just below it.
    for i in 1..=200 {
        let rho = 3.0 + 1.5 * f64::from(i) / 200.0;
        let z = c.profile(rho).unwrap();
        assert!(c.section_radius(z).unwrap() >= rho - 1e-9, "rho {rho}");
        if z > 1e-6 {
            assert!(c.section_radius(z - 1e-6).unwrap() < rho, "rho {rho}");
        }
    }
    // Monotonic in ρ.
    let zs: Vec<f64> = (0..=300)
        .map(|i| c.profile(4.5 * f64::from(i) / 300.0).unwrap())
        .collect();
    assert!(zs.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn the_kind_is_spelled_thread_mill_and_round_trips() {
    let c = single();
    assert_eq!(c.kind(), "thread_mill");
    assert_eq!(c.kind_name(), "thread mill");
    assert_eq!(c.diameter(), 4.8);
    assert_eq!(c.corner_radius(), None);
    assert_eq!(c.included_angle(), None);
    assert_eq!(c.tip_diameter(), None);
    assert_eq!(c.cone_height(), None);
    for other in [
        Cutter::Flat { d: 6.0 },
        Cutter::Ball { d: 6.0 },
        Cutter::Bull { d: 6.0, r: 1.0 },
        Cutter::Vbit {
            d: 6.0,
            angle: 90.0,
            tip_d: 0.0,
        },
    ] {
        assert!(!other.is_undercut());
        assert_eq!(other.thread_form(), None);
        assert_eq!(other.section_radius(1.0), other.radius_at(1.0));
    }
    let json = serde_json::to_value(c).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "kind": "thread_mill", "d": 4.8, "form_angle": 60.0, "crest_flat": 0.125,
            "teeth": 1, "neck_d": 3.4, "neck_len": 12.0
        })
    );
    assert_eq!(serde_json::from_value::<Cutter>(json).unwrap(), c);
    let m = multi(3, 0.1);
    let back: Cutter = serde_json::from_value(serde_json::to_value(m).unwrap()).unwrap();
    assert_eq!(back, m);
    // An unknown field is an error, as for every kind.
    let bad = serde_json::json!({
        "kind": "thread_mill", "d": 4.8, "form_angle": 60, "crest_flat": 0.1, "teeth": 1,
        "neck_d": 3.4, "neck_len": 12, "flank": 1
    });
    assert!(serde_json::from_value::<Cutter>(bad).is_err());
    // with_diameter keeps the form.
    let Cutter::ThreadMill { d, neck_d, .. } = c.with_diameter(5.0) else {
        panic!("not a thread mill");
    };
    assert_eq!((d, neck_d), (5.0, 3.4));
}

/// The validation error of `single()` changed by `change`: its field and message.
fn error_of(change: impl FnOnce(&mut Cutter)) -> (String, String) {
    let mut c = single();
    change(&mut c);
    let e = tool_with(c).validate().unwrap_err();
    assert_eq!(c.thread_form(), None, "{c:?}");
    assert_eq!(c.profile(0.1), None);
    assert_eq!(c.section_radius(0.1), None);
    (e.field, e.message)
}

fn set(change: impl Fn(&mut f64, &mut f64, &mut u32, &mut Option<f64>)) -> impl Fn(&mut Cutter) {
    move |c| {
        if let Cutter::ThreadMill {
            form_angle,
            neck_d,
            teeth,
            pitch,
            ..
        } = c
        {
            change(form_angle, neck_d, teeth, pitch);
        }
    }
}

#[test]
fn each_invalid_shape_names_its_field() {
    assert_eq!(tool_with(single()).validate(), Ok(()));
    assert_eq!(tool_with(multi(4, 0.1)).validate(), Ok(()));
    // A neck as wide as the teeth or wider.
    for neck in [4.8, 5.0] {
        let (field, message) = error_of(set(|_, n, _, _| *n = neck));
        assert_eq!(field, "cutter.neck_d");
        assert_eq!(
            message,
            format!(
                "{neck} is not below the teeth's crest diameter cutter.d = 4.8: the neck must be \
                 narrower than the teeth"
            )
        );
    }
    for neck in [0.0, -1.0, f64::NAN] {
        assert_eq!(error_of(set(|_, n, _, _| *n = neck)).0, "cutter.neck_d");
    }
    // A form angle outside (0°, 180°).
    for angle in [0.0, -30.0, 180.0, 200.0, f64::NAN, f64::INFINITY] {
        let (field, message) = error_of(set(|a, _, _, _| *a = angle));
        assert_eq!(field, "cutter.form_angle", "{angle}");
        assert!(message.contains("above 0 and below 180"), "{message}");
    }
    // No teeth.
    let (field, message) = error_of(set(|_, _, t, _| *t = 0));
    assert_eq!(field, "cutter.teeth");
    assert!(message.starts_with("must be at least 1"), "{message}");
    // A pitch that is not positive, or none on a multi-form tool, or one on a single-form one.
    for p in [0.0, -1.5, f64::NAN, f64::INFINITY] {
        let (field, message) = error_of(set(|_, _, t, pitch| {
            *t = 3;
            *pitch = Some(p);
        }));
        assert_eq!(field, "cutter.pitch", "{p}");
        assert_eq!(message, format!("must be a finite number above 0, is {p}"));
    }
    let (field, message) = error_of(set(|_, _, t, _| *t = 3));
    assert_eq!(field, "cutter.pitch");
    assert_eq!(
        message,
        "a multi-form thread mill (3 teeth) needs the pitch of its teeth"
    );
    let (field, _) = error_of(set(|_, _, _, p| *p = Some(1.0)));
    assert_eq!(field, "cutter.pitch");
    // A pitch no wider than a crest: the teeth would merge.
    let (field, message) = error_of(set(|_, _, t, p| {
        *t = 2;
        *p = Some(0.125);
    }));
    assert_eq!(field, "cutter.pitch");
    assert!(message.contains("run into one another"), "{message}");
}

#[test]
fn the_crest_is_flat_or_rounded_and_fits_the_tooth() {
    let crest = |flat: Option<f64>, r: Option<f64>| {
        error_of(move |c| {
            if let Cutter::ThreadMill {
                crest_flat,
                crest_r,
                ..
            } = c
            {
                *crest_flat = flat;
                *crest_r = r;
            }
        })
    };
    assert_eq!(crest(None, None).0, "cutter.crest_flat");
    assert_eq!(crest(Some(0.1), Some(0.1)).0, "cutter.crest_r");
    assert_eq!(crest(Some(-0.1), None).0, "cutter.crest_flat");
    assert_eq!(crest(Some(f64::NAN), None).0, "cutter.crest_flat");
    assert_eq!(crest(None, Some(0.0)).0, "cutter.crest_r");
    // Rounded deeper than the tooth (0.7 deep): r (1 − sin 30°) = r/2 ≥ 0.7.
    let (field, message) = crest(None, Some(1.4));
    assert_eq!(field, "cutter.crest_r");
    assert!(
        message.contains("not less than the tooth's depth"),
        "{message}"
    );
    // A sharp crest is a flat of 0.
    let mut c = single();
    if let Cutter::ThreadMill { crest_flat, .. } = &mut c {
        *crest_flat = Some(0.0);
    }
    assert_eq!(tool_with(c).validate(), Ok(()));
    assert_eq!(
        c.section_radius(c.thread_form().unwrap().crest_height(0)),
        Some(2.4)
    );
}

#[test]
fn the_tool_around_a_thread_mill() {
    // A measured diameter is refused: the form sets the cut.
    let mut t = tool_with(single());
    t.measured_d = Some(4.79);
    let e = t.validate().unwrap_err();
    assert_eq!(e.field, "measured_d");
    assert!(
        e.message.starts_with("a thread mill's teeth"),
        "{}",
        e.message
    );
    // The flutes cover the teeth, the stickout the teeth and the neck.
    let f = single().thread_form().unwrap();
    let mut t = tool_with(single());
    t.flute_length = f.teeth_height() - 1e-6;
    assert_eq!(t.validate().unwrap_err().field, "flute_length");
    t.flute_length = f.teeth_height();
    t.stickout = f.neck_top() - 1e-6;
    assert_eq!(t.validate().unwrap_err().field, "stickout");
    t.stickout = f.neck_top();
    assert_eq!(t.validate(), Ok(()));
    // A huge tooth count stays finite, and an absurd one is still no panic.
    let mut c = multi(u32::MAX, 0.1);
    assert!(c.thread_form().is_some());
    assert!(c.section_radius(1e9).is_some());
    if let Cutter::ThreadMill { pitch, .. } = &mut c {
        *pitch = Some(f64::MAX);
    }
    assert_eq!(c.thread_form(), None);
    assert_eq!(tool_with(c).validate().unwrap_err().field, "cutter.teeth");
}
