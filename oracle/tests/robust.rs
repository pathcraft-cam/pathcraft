//! Never crash: garbage G-code and degenerate inputs give a report, never a panic; the
//! closed-mesh check.

mod common;
use common::*;
use pathcraft_mesh::Mesh;
use pathcraft_oracle::code;
use pathcraft_oracle::verify;

fn standard() -> pathcraft_oracle::VerifyInput {
    input(
        box_mesh(v(0.0, 0.0, -10.0), v(12.0, 12.0, -1.0)),
        v(0.0, 0.0, -10.0),
        v(12.0, 12.0, 0.0),
    )
}

#[test]
fn an_open_mesh_is_part_not_closed_at_the_first_bad_edge() {
    let closed = box_mesh(v(0.0, 0.0, 0.0), v(1.0, 1.0, 1.0));
    let mut tris = closed.triangles().to_vec();
    tris.remove(3); // a top triangle: its three edges are now used once
    let open = Mesh::new(closed.vertices().to_vec(), tris).unwrap();
    let mut inp = standard();
    inp.part = open;
    let r = verify(&text(&program(&[])), &inp);
    let f: Vec<_> = r.with_code(code::PART_NOT_CLOSED).collect();
    assert_eq!(f.len(), 1);
    // Triangle 2 ([4, 5, 6]) shared its diagonal 5–6 with the removed triangle.
    assert_eq!(f[0].detail.as_deref(), Some("triangle 2"));
    assert_eq!(f[0].at, Some([0.5, 0.5, 1.0]));
    assert!(!r.pass);
    assert!(!r.metrics.part_closed);
}

#[test]
fn garbage_gcode_gives_a_report() {
    let inp = input(
        box_mesh(v(0.0, 0.0, -2.0), v(2.0, 2.0, -1.0)),
        v(0.0, 0.0, -2.0),
        v(2.0, 2.0, 0.0),
    );
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for n in 0..60 {
        let len = (n * 37) % 400;
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                // Bias towards G-code characters so the reader gets past the lexer sometimes.
                let alphabet = b"GXYZFSMT0123456789.- \n()%;/AIJK";
                alphabet[(seed % alphabet.len() as u64) as usize]
            })
            .collect();
        let r = verify(&bytes, &inp);
        let _ = r.to_json();
    }
    let r = verify(b"", &inp);
    assert!(r.pass, "an empty program moves nothing");
    let r = verify(&[0xff, 0xfe, 0x00, b'G', b'1'], &inp);
    assert!(!r.pass);
}

#[test]
fn degenerate_inputs_give_block_findings_not_panics() {
    let lines = program(&facing(-4.0, 16.0, 0.0, 12.0, -1.0, 4.0));
    let t = text(&lines);
    let base = standard();

    let mut i = base.clone();
    i.limits.max_cut_feed = f64::NAN;
    assert!(verify(&t, &i).count(code::INVALID_INPUT) > 0);

    let mut i = base.clone();
    i.stock = pathcraft_oracle::StockShape::Box {
        min: v(0.0, 0.0, 0.0),
        max: v(0.0, 10.0, 1.0),
    };
    assert!(verify(&t, &i).count(code::INVALID_INPUT) > 0);

    let mut i = base.clone();
    i.tools.get_mut(&1).unwrap().cutter = pathcraft_tool::Cutter::Flat { d: 0.0 };
    assert!(verify(&t, &i).count(code::INVALID_INPUT) > 0);

    let mut i = base.clone();
    i.resolution.cell = -1.0;
    assert!(!verify(&t, &i).pass);

    let mut i = base.clone();
    i.start = v(f64::INFINITY, 0.0, 0.0);
    assert!(!verify(&t, &i).pass);

    // A stock too large for every cell size: an explicit finding, no allocation.
    let mut i = base.clone();
    i.stock = pathcraft_oracle::StockShape::Box {
        min: v(-1e6, -1e6, -10.0),
        max: v(1e6, 1e6, 0.0),
    };
    let r = verify(&t, &i);
    assert!(r.count(code::UNSUPPORTED) > 0, "{:?}", blocks(&r));

    // Cylinder stock and clearance are rotary work (M6).
    let mut i = base.clone();
    i.stock = pathcraft_oracle::StockShape::Cylinder {
        base: v(0.0, 0.0, 0.0),
        axis: pathcraft_geom::UnitVec3::X,
        radius: 10.0,
        length: 50.0,
    };
    assert!(verify(&t, &i).count(code::UNSUPPORTED_AXIS_MODE) > 0);

    // Keep-down rapids are judged (M2h.15, `keep_down.rs`), no longer `unsupported`.
    let mut i = base.clone();
    i.expect.rapid_policy = pathcraft_oracle::RapidPolicy::KeepDown { clearance: 2.0 };
    assert_eq!(verify(&t, &i).count(code::UNSUPPORTED), 0);
}

#[test]
fn coarsening_follows_the_owner_steps_and_is_reported() {
    use pathcraft_oracle::heightmap::Heightmap;
    use pathcraft_oracle::heightmap::StockModel;
    let t = tolerances();
    let stock = pathcraft_oracle::StockShape::Box {
        min: v(0.0, 0.0, -1.0),
        max: v(20.0, 20.0, 0.0),
    };
    let res = pathcraft_oracle::Resolution::owner(&t);
    // 400 × 400 cells at 0.05 mm; with a cap of 100 000 the grid takes the 0.1 mm step.
    let hm = Heightmap::from_stock(&stock, &res, 0.0, 100_000, &t.cell_coarsening_mm).unwrap();
    assert!(hm.coarsened);
    assert_eq!(hm.grid.cell, 0.1);
    assert_eq!(hm.grid.cells(), 200 * 200);
    let hm = Heightmap::from_stock(&stock, &res, 0.0, 20_000, &t.cell_coarsening_mm).unwrap();
    assert_eq!(hm.grid.cell, 0.2);
    let e = Heightmap::from_stock(&stock, &res, 0.0, 1_000, &t.cell_coarsening_mm).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    let hm = Heightmap::from_stock(&stock, &res, 0.0, t.cell_cap, &t.cell_coarsening_mm).unwrap();
    assert!(!hm.coarsened);
    assert_eq!(hm.grid.cell, 0.05);
}

#[test]
fn report_json_is_deterministic() {
    let lines = program(&facing(-4.0, 16.0, 0.0, 12.0, -1.0, 4.0));
    let a = verify(&text(&lines), &standard()).to_json();
    let b = verify(&text(&lines), &standard()).to_json();
    assert_eq!(a, b);
    assert!(a.contains("\"pass\": true"));
}

#[test]
fn split_job_is_one_sequence() {
    // File 1 faces with T1; file 2 (T2, 2 mm) rapids at z = -0.5 where file 1 left air,
    // then a second rapid crosses unfaced stock: only the second is a contact.
    let mut inp = standard();
    inp.stock = pathcraft_oracle::StockShape::Box {
        min: v(0.0, 0.0, -10.0),
        max: v(12.0, 24.0, 0.0),
    };
    inp.part = box_mesh(v(0.0, 0.0, -10.0), v(12.0, 24.0, -1.0));
    inp.tools.insert(2, flat_tool(2, 2.0));
    let f1 = program(&facing(-4.0, 16.0, 0.0, 12.0, -1.0, 4.0));
    let f2 = program(&[
        "G0 X-4 Y6".to_owned(),
        "G0 Z-0.5".to_owned(),
        "G0 X16".to_owned(),
        "G0 Y20".to_owned(),
        "G0 X-4".to_owned(),
    ]);
    let files = [
        pathcraft_oracle::ProgramFile {
            name: "t1.nc".into(),
            text: text(&f1),
            tool: Some(1),
        },
        pathcraft_oracle::ProgramFile {
            name: "t2.nc".into(),
            text: text(&f2),
            tool: Some(2),
        },
    ];
    let r = pathcraft_oracle::verify_sequence(&files, &inp);
    let rc: Vec<_> = r.with_code(code::RAPID_CONTACT).collect();
    assert!(!rc.is_empty());
    assert!(rc.iter().all(|f| f.file == 1));
    assert!(rc.iter().any(|f| f.line == line_of(&f2, "G0 X-4")));
    assert!(!rc.iter().any(|f| f.line == line_of(&f2, "G0 X16")));
    assert!(r.files[0].pass);
    assert!(!r.files[1].pass);
}
