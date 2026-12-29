use super::*;
use pathcraft_geom::Aabb3;
use pathcraft_job::Heights;
use pathcraft_job::ToolAxis;
use pathcraft_tool::Cutter;
use pathcraft_tool::Tool;

fn tool(d: f64) -> Tool {
    Tool {
        number: 1,
        name: "flat".into(),
        cutter: Cutter::Flat { d },
        measured_d: None,
        flute_length: 20.0,
        shank_d: d,
        stickout: 30.0,
        gauge_length: 70.0,
        flutes: 2,
        center_cutting: true,
        max_ramp_angle: None,
        holder: vec![],
    }
}

/// Stock 100 x 60, top at 0 (WCS on the stock top), part top at -1.
fn ctx() -> Context {
    Context {
        op_pointer: "/setups/0/operations/0".into(),
        setup_pointer: "/setups/0".into(),
        tool: tool(6.0),
        tool_axis: ToolAxis::default(),
        stock: Aabb3 {
            min: Vec3::new(0.0, 0.0, -21.0),
            max: Vec3::new(100.0, 60.0, 0.0),
        },
        wcs_origin: Vec3::ZERO,
        part_top: Some(-1.0),
        heights: Heights::default(),
        min_core: pathcraft_job::MIN_CORE_DEFAULT,
        safe_z: 5.0,
        planar: None,
        solid: None,
        select: Default::default(),
        wants_leads: false,
        keep_down: false,
        helix_r: None,
        material: None,
        cancel: Default::default(),
        fixtures: Vec::new(),
        feed_cap: None,
        faces: None,
        part_edges: None,
    }
}

fn facing() -> Facing {
    Facing {
        stepover: 0.6,
        pattern: FacingPattern::Zigzag,
        angle: 0.0,
        overrun: None,
    }
}

fn plan(f: &Facing, c: &Context) -> Result<Plan, StrategyError> {
    f.plan(c)
}

/// Every sample point of the stock outline lies within the tool radius of some pass at `z`.
fn covers(chains: &[Chain], stock: Aabb3, r: f64, z: f64) -> bool {
    let segs: Vec<(Vec3, Vec3)> = chains
        .iter()
        .flat_map(|c| c.points.windows(2).map(|w| (w[0], w[1])))
        .filter(|(a, b)| a.z == z && b.z == z)
        .collect();
    let dist = |p: Vec3, a: Vec3, b: Vec3| {
        let (p, a, b) = (
            Vec3::new(p.x, p.y, 0.0),
            Vec3::new(a.x, a.y, 0.0),
            Vec3::new(b.x, b.y, 0.0),
        );
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
        (p - (a + ab * t)).length()
    };
    let n = 200;
    (0..=n).all(|i| {
        (0..=n).all(|j| {
            let p = Vec3::new(
                stock.min.x + (stock.max.x - stock.min.x) * i as f64 / n as f64,
                stock.min.y + (stock.max.y - stock.min.y) * j as f64 / n as f64,
                0.0,
            );
            segs.iter().any(|(a, b)| dist(p, *a, *b) <= r + 1e-9)
        })
    })
}

#[test]
fn one_level_zigzag_down_to_the_part_top() {
    let p = plan(&facing(), &ctx()).unwrap();
    assert!(p.diagnostics.is_empty());
    assert_eq!(p.toolpath.chains.len(), 1);
    let pts = &p.toolpath.chains[0].points;
    // 60 mm wide, 6 mm tool, stepover 3.6: span 54 in 15 gaps, 16 passes.
    assert_eq!(pts.len(), 32);
    assert!(pts.iter().all(|q| q.z == -1.0));
    assert_eq!(pts[0], Vec3::new(-4.0, 3.0, -1.0));
    assert_eq!(pts[1], Vec3::new(104.0, 3.0, -1.0));
    assert_eq!(pts[2], Vec3::new(104.0, 6.6, -1.0));
    assert_eq!(pts[31], Vec3::new(-4.0, 57.0, -1.0));
    assert_eq!(p.toolpath.chains[0].material_top, 0.0);
    assert!(!p.toolpath.chains[0].enters_material);
    assert!(covers(&p.toolpath.chains, ctx().stock, 3.0, -1.0));
}

#[test]
fn several_levels_end_exactly_on_the_bottom() {
    let mut c = ctx();
    c.heights.bottom = Some(-4.0);
    c.part_top = Some(-10.0);
    let p = plan(&facing(), &c).unwrap();
    // Depth 4 at the default step down of 1.5: 3 levels.
    let zs: Vec<f64> = p.toolpath.chains.iter().map(|ch| ch.points[0].z).collect();
    assert_eq!(zs.len(), 3);
    assert!((zs[0] + 4.0 / 3.0).abs() < 1e-12 && (zs[1] + 8.0 / 3.0).abs() < 1e-12);
    assert_eq!(zs[2], -4.0);
    let tops: Vec<f64> = p.toolpath.chains.iter().map(|ch| ch.material_top).collect();
    assert_eq!(tops[0], 0.0);
    assert_eq!(tops[1], zs[0]);
    assert_eq!(tops[2], zs[1]);
}

#[test]
fn one_way_passes_are_separate_chains() {
    let f = Facing {
        pattern: FacingPattern::OneWay,
        ..facing()
    };
    let p = plan(&f, &ctx()).unwrap();
    assert_eq!(p.toolpath.chains.len(), 16);
    assert!(
        p.toolpath
            .chains
            .iter()
            .all(|c| c.points.len() == 2 && c.points[0].x < c.points[1].x)
    );
}

#[test]
fn every_angle_covers_the_stock() {
    for angle in [0.0, 30.0, 45.0, 90.0, 137.0, -60.0] {
        let f = Facing { angle, ..facing() };
        let p = plan(&f, &ctx()).unwrap();
        assert!(
            covers(&p.toolpath.chains, ctx().stock, 3.0, -1.0),
            "angle {angle}"
        );
    }
    let f = Facing {
        angle: 90.0,
        ..facing()
    };
    let pts = &plan(&f, &ctx()).unwrap().toolpath.chains[0].points;
    assert_eq!(
        (pts[0].x, pts[0].y, pts[1].x, pts[1].y),
        (97.0, -4.0, 97.0, 64.0)
    );
}

#[test]
fn a_narrow_strip_gets_one_central_pass() {
    let mut c = ctx();
    c.stock.max.y = 5.0;
    let p = plan(&facing(), &c).unwrap();
    let pts = &p.toolpath.chains[0].points;
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[0].y, 2.5);
}

#[test]
fn measured_diameter_drives_the_passes() {
    let mut c = ctx();
    c.tool.measured_d = Some(5.8);
    let p = plan(&facing(), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].points[0].y, 2.9);
    assert!(covers(&p.toolpath.chains, c.stock, 2.9, -1.0));
}

#[test]
fn nothing_to_face_is_a_warning() {
    let mut c = ctx();
    c.part_top = Some(0.0);
    let p = plan(&facing(), &c).unwrap();
    assert!(p.toolpath.chains.is_empty());
    assert_eq!(p.diagnostics[0].code, "nothing_to_cut");
    assert_eq!(p.diagnostics[0].pointer, "/setups/0/operations/0/heights");
}

#[test]
fn unsafe_or_impossible_heights_are_errors() {
    let pointer = |edit: fn(&mut Context, &mut Facing)| {
        let (mut c, mut f) = (ctx(), facing());
        edit(&mut c, &mut f);
        let e = plan(&f, &c).unwrap_err();
        (e.code, e.pointer)
    };
    let at = |s: &str| format!("/setups/0/operations/0{s}");
    assert_eq!(
        pointer(|c, _| c.heights.bottom = Some(-2.0)),
        ("invalid_value", at("/heights/bottom"))
    );
    assert_eq!(
        pointer(|c, _| {
            c.part_top = None;
            c.heights.bottom = Some(-30.0)
        }),
        ("invalid_value", at("/heights/bottom"))
    );
    assert_eq!(
        pointer(|c, _| c.part_top = None),
        ("invalid_value", at("/heights/bottom"))
    );
    assert_eq!(
        pointer(|c, _| c.heights.top = Some(-0.5)),
        ("invalid_value", at("/heights/top"))
    );
    assert_eq!(
        pointer(|c, _| c.heights.step_down = Some(25.0)),
        ("invalid_value", at("/heights/step_down"))
    );
    assert_eq!(
        pointer(|c, _| c.heights.step_down = Some(1e-12)),
        ("too_large", at("/heights/step_down"))
    );
    assert_eq!(
        pointer(|c, f| {
            c.tool.center_cutting = false;
            f.overrun = Some(1.0)
        }),
        ("invalid_value", at("/kind/facing/overrun"))
    );
    assert_eq!(
        pointer(|_, f| f.stepover = 1e-9),
        ("too_large", at("/kind/facing/stepover"))
    );
}

#[test]
fn bad_parameters_from_code_are_errors_too() {
    let mut c = ctx();
    c.heights.step_down = Some(-1.0);
    assert_eq!(
        plan(&facing(), &c).unwrap_err().pointer,
        "/setups/0/operations/0/heights/step_down"
    );
    let f = Facing {
        stepover: -0.5,
        ..facing()
    };
    assert_eq!(
        plan(&f, &ctx()).unwrap_err().pointer,
        "/setups/0/operations/0/kind/facing/stepover"
    );
}

#[test]
fn a_short_overrun_marks_the_entry_as_in_material() {
    let f = Facing {
        overrun: Some(1.0),
        ..facing()
    };
    assert!(plan(&f, &ctx()).unwrap().toolpath.chains[0].enters_material);
}

#[test]
fn allowance_raises_the_default_bottom() {
    let mut c = ctx();
    c.heights.allowance_z = Some(0.3);
    let p = plan(&facing(), &c).unwrap();
    assert_eq!(p.toolpath.chains[0].points[0].z, -0.7);
}

#[test]
fn other_tool_axes_are_unsupported() {
    let mut c = ctx();
    // An indexed operation's context is resolved in its operation frame (M6.11), where the
    // tool axis is +Z: it plans as the +Z one.
    let z = plan(&facing(), &c).unwrap();
    c.tool_axis = ToolAxis::Indexed {
        joints: [("A".to_owned(), 90.0)].into(),
    };
    assert_eq!(plan(&facing(), &c).unwrap().toolpath, z.toolpath);
    c.tool_axis = ToolAxis::Wrapped {
        joint: "A".into(),
        radius: None,
    };
    let e = plan(&facing(), &c).unwrap_err();
    assert_eq!(
        (e.code, e.pointer.as_str()),
        (
            "unsupported_axis_mode",
            "/setups/0/operations/0/tool_axis/wrapped"
        )
    );
    c.tool_axis = ToolAxis::Fixed([0.0, 1.0, 0.0]);
    assert_eq!(
        plan(&facing(), &c).unwrap_err().code,
        "unsupported_axis_mode"
    );
}

#[test]
fn ball_and_bull_nose_end_mills_are_refused() {
    let kind = pathcraft_job::OpKind::Facing(facing());
    crate::assert_refuses_round_cutters(&ctx(), &kind, "facing");
}

/// The distance (in the XY plane) from `p` to the stock outline, 0 inside.
fn to_stock(p: Vec3, stock: Aabb3) -> f64 {
    let dx = (stock.min.x - p.x).max(p.x - stock.max.x).max(0.0);
    let dy = (stock.min.y - p.y).max(p.y - stock.max.y).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// At an angle each pass ends within the radius plus the overrun of the stock: inside its chord
/// through the stock grown by r + overrun, not the turned box's full width. The stock stays
/// covered, every pass still starts and ends clear of it by the overrun less the radius, and the
/// cutting length at 30° is far below the old full-width passes.
#[test]
fn angled_passes_end_near_the_stock() {
    let c = ctx();
    let (r, overrun) = (3.0, 4.0);
    for pattern in [FacingPattern::Zigzag, FacingPattern::OneWay] {
        for angle in [30.0, 45.0, 137.0, -60.0, 0.0, 90.0] {
            let f = Facing {
                angle,
                pattern,
                ..facing()
            };
            let p = plan(&f, &c).unwrap();
            assert!(
                covers(&p.toolpath.chains, c.stock, r, -1.0),
                "{pattern:?} {angle}"
            );
            let near = |q: Vec3| to_stock(q, c.stock) <= r + overrun + 1e-9;
            for ch in &p.toolpath.chains {
                // Every point clear of the stock by more than the radius: the tool enters and
                // leaves from the side and every link runs outside the material.
                for q in &ch.points {
                    let d = to_stock(*q, c.stock);
                    assert!(d > r, "{pattern:?} {angle}: {q} at {d}");
                }
                // One way: both ends of each pass within r + overrun. Zigzag: the first and last
                // point, and of each link (the shared end of two neighbours, taken at the outer
                // of their two ends) at least one end.
                let pts = &ch.points;
                assert!(
                    near(pts[0]) && near(*pts.last().unwrap()),
                    "{pattern:?} {angle}"
                );
                for link in pts[1..pts.len() - 1].chunks(2) {
                    assert!(
                        link.iter().any(|q| near(*q)),
                        "{pattern:?} {angle}: {link:?}"
                    );
                }
            }
        }
    }
    // 30°, one way: the passes sum to much less than the passes across the turned box's width
    // (100·cos 30° + 60·sin 30° + 2·4 = 124.6 mm each).
    let f = Facing {
        angle: 30.0,
        pattern: FacingPattern::OneWay,
        ..facing()
    };
    let chains = plan(&f, &c).unwrap().toolpath.chains;
    let total: f64 = chains
        .iter()
        .map(|ch| (ch.points[1] - ch.points[0]).length())
        .sum();
    let full = chains.len() as f64 * (100.0 * 0.75f64.sqrt() + 30.0 + 8.0);
    assert!(total < 0.8 * full, "{total} vs {full}");
}
