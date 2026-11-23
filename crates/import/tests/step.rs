//! STEP import: a box generated in code, its units, the validation (faces and edges PathCraft
//! does not read, a parser panic) and hostile input. The real CAD files are the corpus (M3.12).
#![cfg(feature = "step")]

use pathcraft_geom::Vec3;
use pathcraft_import::step::Limits;
use pathcraft_import::step::StepError;
use pathcraft_import::step::read;
use pathcraft_mesh::stl::Units;

const MM: Units = Units::Millimetres;

/// How the generated box deviates from a valid file.
#[derive(Clone, Copy, Default)]
struct Opts {
    inch: bool,
    /// Face 0's surface is an OFFSET_SURFACE, which PathCraft does not read.
    offset_surface: bool,
    /// Edge 0's curve is an OFFSET_CURVE_3D, which PathCraft does not read.
    offset_curve: bool,
    /// An entity the solid does not use holds an integer beyond `i64`, on which the parser
    /// (ruststep 0.4.0) panics.
    parser_panic: bool,
    /// Face 0 refers to itself (a cycle).
    cycle: bool,
    /// The solid's shell is used reversed (ORIENTED_CLOSED_SHELL .F.): inside out.
    inside_out: bool,
}

/// The first instance `#n=KEYWORD(…);` of a keyword: its id and its whole statement.
fn first(text: &str, keyword: &str) -> (usize, String) {
    let line = text
        .lines()
        .find(|l| {
            l.split_once('=')
                .is_some_and(|(_, r)| r.starts_with(&format!("{keyword}(")))
        })
        .unwrap_or_else(|| panic!("no {keyword}"));
    let id = line[1..line.find('=').unwrap()].parse().unwrap();
    (id, line.to_owned())
}

/// Adds instances before the end of the DATA section.
fn append(text: &str, lines: &str) -> String {
    text.replace(
        "\nENDSEC;\nEND-ISO",
        &format!("\n{lines}\nENDSEC;\nEND-ISO"),
    )
}

/// The box (0,0,0)–(10,20,30) of [`pathcraft_import::step::box_file`], with the faults of `o`.
fn box_step(o: Opts) -> String {
    let mut t = pathcraft_import::step::box_file([10.0, 20.0, 30.0], o.inch);
    if o.offset_surface {
        let (plane, _) = first(&t, "PLANE");
        let (_, face) = first(&t, "ADVANCED_FACE");
        let changed = face.replace(&format!(",#{plane},"), ",#90001,");
        t = append(
            &t.replace(&face, &changed),
            &format!("#90001=OFFSET_SURFACE('',#{plane},0.,.F.);"),
        );
    }
    if o.offset_curve {
        let (line, _) = first(&t, "LINE");
        let (dir, _) = first(&t, "DIRECTION");
        let (_, edge) = first(&t, "EDGE_CURVE");
        let changed = edge.replace(&format!(",#{line},"), ",#90002,");
        t = append(
            &t.replace(&edge, &changed),
            &format!("#90002=OFFSET_CURVE_3D('',#{line},0.,.F.,#{dir});"),
        );
    }
    if o.parser_panic {
        t = append(
            &t,
            "#90003=INTEGER_REPRESENTATION_ITEM('',99999999999999999999);",
        );
    }
    if o.cycle {
        // The face's bound list names the face itself.
        let (id, face) = first(&t, "ADVANCED_FACE");
        let changed = face.replacen("),#", &format!(",#{id}),#"), 1);
        t = t.replace(&face, &changed);
    }
    if o.inside_out {
        let (shell, _) = first(&t, "CLOSED_SHELL");
        let (_, solid) = first(&t, "MANIFOLD_SOLID_BREP");
        let changed = solid.replace(&format!("#{shell})"), "#90004)");
        t = append(
            &t.replace(&solid, &changed),
            &format!("#90004=ORIENTED_CLOSED_SHELL('',*,#{shell},.F.);"),
        );
    }
    t
}

fn err(text: &str, units: Units) -> StepError {
    match read(text.as_bytes(), units, Limits::default()) {
        Ok((m, r)) => panic!(
            "expected an error, got {r} ({} triangles)",
            m.triangle_count()
        ),
        Err(e) => {
            assert!(e.to_string().contains("STL or 3MF"), "{e}");
            e
        }
    }
}

#[test]
fn reads_a_box_as_a_closed_mesh() {
    let (mesh, report) = read(box_step(Opts::default()).as_bytes(), MM, Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(report.faces, 6);
    assert_eq!(report.solids, 1);
    assert_eq!(report.units_in_file, MM);
    assert_eq!(mesh.vertices().len(), 8);
    assert_eq!(mesh.triangle_count(), 12);
    assert_eq!(mesh.bbox().min, Vec3::new(0.0, 0.0, 0.0));
    assert_eq!(mesh.bbox().max, Vec3::new(10.0, 20.0, 30.0));
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let text = report.to_string();
    assert!(text.contains("units in file: mm"), "{text}");
    assert!(text.contains("within 0.01 mm"), "{text}");
    // Outward: the signed volume is the box's.
    let v = mesh.vertices();
    let volume: f64 = mesh
        .triangles()
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| v[i as usize]);
            a.dot(b.cross(c)) / 6.0
        })
        .sum();
    assert!((volume - 6000.0).abs() < 1e-9, "{volume}");
}

#[test]
fn the_same_file_gives_the_same_mesh() {
    let text = box_step(Opts::default());
    let a = read(text.as_bytes(), MM, Limits::default()).unwrap().0;
    let b = read(text.as_bytes(), MM, Limits::default()).unwrap().0;
    assert_eq!(a, b);
}

#[test]
fn units_come_from_the_file() {
    let text = box_step(Opts {
        inch: true,
        ..Opts::default()
    });
    let (mesh, report) = read(text.as_bytes(), Units::Inches, Limits::default()).unwrap();
    assert_eq!(report.scale, 25.4);
    assert_eq!(mesh.bbox().max, Vec3::new(254.0, 508.0, 762.0));
    // The part says mm, the file inches: an error, never a guess.
    let e = err(&text, MM);
    assert_eq!(
        e,
        StepError::UnitsMismatch {
            file: Units::Inches,
            part: MM
        }
    );
    assert!(e.to_string().contains("set units_in_file to inch"), "{e}");
    // A file without a length unit.
    let no_unit = box_step(Opts::default()).replace(
        "(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))",
        "(NAMED_UNIT(*) SOLID_ANGLE_UNIT() SI_UNIT($,.STERADIAN.))",
    );
    assert_eq!(err(&no_unit, MM), StepError::UnitsMissing);
    // Metres are metric: the scale is 1000.
    let metres =
        box_step(Opts::default()).replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT($,.METRE.)");
    let (mesh, _) = read(metres.as_bytes(), MM, Limits::default()).unwrap();
    assert_eq!(mesh.bbox().max, Vec3::new(10_000.0, 20_000.0, 30_000.0));
}

/// The M3 exit criterion "a STEP file with a face or an edge PathCraft cannot read produces an
/// import error, not a part": no OFFSET_SURFACE is read, and the face is not skipped.
#[test]
fn a_face_that_is_not_read_is_an_error() {
    let text = box_step(Opts {
        offset_surface: true,
        ..Opts::default()
    });
    let e = err(&text, MM);
    assert_eq!(
        e,
        StepError::Unsupported {
            id: Some(90001),
            what: "the face surface OFFSET_SURFACE".into()
        }
    );
    assert!(e.to_string().starts_with("#90001: "), "{e}");
}

/// The edge half of that criterion: no OFFSET_CURVE_3D is read, and the edge is not skipped.
#[test]
fn an_edge_that_is_not_read_is_an_error() {
    let text = box_step(Opts {
        offset_curve: true,
        ..Opts::default()
    });
    let e = err(&text, MM);
    assert_eq!(
        e,
        StepError::Unsupported {
            id: Some(90002),
            what: "the edge curve OFFSET_CURVE_3D".into()
        }
    );
}

/// The parser panics on an integer beyond `i64` (ruststep 0.4.0 expects it to fit); the panic is
/// caught at the import boundary, even in an entity the solid does not use.
#[test]
fn a_parser_panic_is_an_error() {
    let e = err(
        &box_step(Opts {
            parser_panic: true,
            ..Opts::default()
        }),
        MM,
    );
    assert!(matches!(e, StepError::Panicked { .. }), "{e:?}");
    assert!(e.to_string().starts_with("the STEP parser failed"), "{e}");
}

#[test]
fn an_inside_out_solid_is_an_error() {
    let e = err(
        &box_step(Opts {
            inside_out: true,
            ..Opts::default()
        }),
        MM,
    );
    assert!(matches!(e, StepError::Inverted { .. }), "{e:?}");
}

#[test]
fn a_reference_cycle_is_an_error() {
    let e = err(
        &box_step(Opts {
            cycle: true,
            ..Opts::default()
        }),
        MM,
    );
    assert!(matches!(e, StepError::Cyclic { .. }), "{e:?}");
}

/// AP242's tessellated geometry without a B-rep (as in the corpus file
/// `nist_ftc_08_asme1_ap242-e1-tg.stp`): the error names the tessellated model and says why it
/// is not read, whether or not the parser reads the instance (it rejects an empty list).
#[test]
fn a_tessellated_model_without_a_solid_is_named() {
    let no_brep =
        box_step(Opts::default()).replace("MANIFOLD_SOLID_BREP", "SHELL_BASED_SURFACE_MODEL");
    let solid = append(
        &no_brep,
        "#90006=COORDINATES_LIST('',3,((0.,0.,0.),(1.,0.,0.),(0.,1.,0.)));\n#90007=COMPLEX_TRIANGULATED_FACE('',#90006,3,((0.,0.,1.)),$,(1,2,3),((1,2,3)),());\n#90008=TESSELLATED_SHELL('',(#90007),$);\n#90005=TESSELLATED_SOLID('',(#90007),$);",
    );
    let e = err(&solid, MM);
    assert!(
        matches!(&e, StepError::Unsupported { id: Some(90005), what } if what.contains("TESSELLATED_SOLID")),
        "{e:?}"
    );
    let text = e.to_string();
    assert!(text.starts_with("#90005: a tessellated model"), "{text}");
    assert!(text.contains("no stated accuracy"), "{text}");
    assert!(text.contains("MANIFOLD_SOLID_BREP"), "{text}");
    let shell = append(&no_brep, "#90009=TESSELLATED_SHELL('',(),$);");
    let e = err(&shell, MM);
    assert!(
        matches!(&e, StepError::Unsupported { id: Some(90009), what } if what.contains("TESSELLATED_SHELL")),
        "{e:?}"
    );
}

#[test]
fn files_without_a_solid_are_errors() {
    let text =
        box_step(Opts::default()).replace("MANIFOLD_SOLID_BREP", "SHELL_BASED_SURFACE_MODEL");
    assert_eq!(err(&text, MM), StepError::NoSolid);
    let assembly = box_step(Opts::default()).replace(
        "ENDSEC;\nEND-ISO",
        "#9000=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#1,#2,$);\nENDSEC;\nEND-ISO",
    );
    assert!(matches!(err(&assembly, MM), StepError::Unsupported { .. }));
}

#[test]
fn faces_outside_the_solid_are_a_warning() {
    let text = box_step(Opts::default()).replace(
        "ENDSEC;\nEND-ISO",
        "#9000=ADVANCED_FACE('',(#1),#1,.T.);\n#9001=COMPLEX_TRIANGULATED_SURFACE_SET('',#1,0,(),(),(),());\nENDSEC;\nEND-ISO",
    );
    let (_, report) = read(text.as_bytes(), MM, Limits::default()).unwrap();
    let w: Vec<String> = report.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].contains("1 entity instances"), "{w:?}");
    assert!(w[0].contains("COMPLEX_TRIANGULATED_SURFACE_SET"), "{w:?}");
    assert!(w[1].contains("1 faces outside the solid"), "{w:?}");
}

#[test]
fn hostile_input_is_an_error_not_a_panic() {
    let good = box_step(Opts::default());
    let cases: Vec<String> = vec![
        String::new(),
        "garbage".into(),
        "ISO-10303-21;".into(),
        "ISO-10303-21;HEADER;ENDSEC;DATA;#1=A(".into(),
        format!(
            "ISO-10303-21;DATA;#1=A({}1{});ENDSEC;",
            "(".repeat(5000),
            ")".repeat(5000)
        ),
        good.replace("#1=", "#2="),
        good.replace(
            "CARTESIAN_POINT('',(0.0,0.0,0.0))",
            "CARTESIAN_POINT('',(0.0,0.0))",
        ),
        good.replace("(10.0,0.0,0.0)", "(1.0E400,0.0,0.0)"),
        good.replace(
            "DIRECTION('',(0.0,0.0,-1.0))",
            "DIRECTION('',(0.0,0.0,0.0))",
        ),
        good.replace("CLOSED_SHELL('',(#", "CLOSED_SHELL('',(#999999,#"),
        good.get(..good.len() / 2).unwrap_or_default().to_owned(),
    ];
    for (i, c) in cases.iter().enumerate() {
        let r = read(c.as_bytes(), MM, Limits::default());
        if let Err(e) = &r {
            assert!(e.to_string().contains("STL or 3MF"), "case {i}: {e}");
        }
        assert!(r.is_err(), "case {i} imported");
    }
    let tiny = Limits {
        max_bytes: 100,
        ..Limits::default()
    };
    assert!(matches!(
        read(good.as_bytes(), MM, tiny),
        Err(StepError::TooLarge { what: "bytes", .. })
    ));
    let few_faces = Limits {
        max_faces: 5,
        ..Limits::default()
    };
    assert!(matches!(
        read(good.as_bytes(), MM, few_faces),
        Err(StepError::TooLarge { what: "faces", .. })
    ));
    let few_triangles = Limits {
        max_triangles: 11,
        ..Limits::default()
    };
    assert!(matches!(
        read(good.as_bytes(), MM, few_triangles),
        Err(StepError::TooLarge {
            what: "triangles",
            ..
        })
    ));
}

/// Seeded byte mutations of a valid file never panic (AGENTS.md rule 3).
#[test]
fn mutated_files_never_panic() {
    let good = box_step(Opts::default()).into_bytes();
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut rand = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let alphabet = b"#=(),;'.$*0123456789EABCDEFGHIJKLMNOPQRSTUVWXYZ_- \n";
    for _ in 0..300 {
        let mut bytes = good.clone();
        for _ in 0..1 + rand() % 4 {
            let at = (rand() as usize) % bytes.len();
            bytes[at] = alphabet[(rand() as usize) % alphabet.len()];
        }
        let _ = read(&bytes, MM, Limits::default());
    }
}

/// Checks a seed of the fuzz corpus (`fuzz/seeds/step`, docs/workflow.md, "Fuzzing") against
/// the bytes generated here; `PATHCRAFT_BLESS=1` rewrites it.
fn fuzz_seed(name: &str, bytes: &[u8]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/seeds/step")
        .join(name);
    if std::env::var_os("PATHCRAFT_BLESS").is_some() {
        std::fs::write(&path, bytes).unwrap();
    }
    assert!(
        std::fs::read(&path).is_ok_and(|b| b == bytes),
        "{} is out of date; regenerate it with PATHCRAFT_BLESS=1",
        path.display()
    );
}

/// The seeds are the solids the tests generate in code, one per kind of surface the import
/// tessellates, small enough for the fuzzer to mutate quickly.
#[test]
fn the_fuzz_seeds_are_current() {
    use pathcraft_import::step;
    let seeds = [
        ("box-mm.step", step::box_file([10.0, 20.0, 30.0], false)),
        ("box-inch.step", step::box_file([1.0, 2.0, 3.0], true)),
        ("cylinder.step", step::cylinder_file(5.0, 10.0, true)),
        ("cone.step", step::cone_file(5.0, 10.0, true)),
        ("sphere.step", step::sphere_file(5.0)),
        ("torus.step", step::torus_file(10.0, 2.0)),
        (
            "block-fillet-hole.step",
            step::block_file([40.0, 30.0, 10.0], 2.0, &[[20.0, 15.0, 3.0]]),
        ),
        (
            "bspline-top.step",
            step::bspline_top_file([20.0, 20.0, 5.0], 1.0, true),
        ),
    ];
    for (name, text) in seeds {
        if let Err(e) = read(text.as_bytes(), MM, Limits::default()) {
            assert!(
                matches!(e, StepError::UnitsMismatch { .. }),
                "{name} does not import: {e}"
            );
        }
        fuzz_seed(name, text.as_bytes());
    }
}
