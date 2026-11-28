//! STEP import: a box generated in code, its units, the validation (faces and edges PathCraft
//! does not read, instances that break the grammar, numbers out of range) and hostile input. The real CAD files are the corpus (M3.12).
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
    /// An entity the solid does not use holds an integer beyond `i64`.
    huge_integer: bool,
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
    if o.huge_integer {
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

/// An integer beyond `i64` is an error of the file, even in an entity the solid does not use
/// (the parser of M3.5 to M5.35, ruststep 0.4.0, panicked on it; M5.36).
#[test]
fn an_integer_beyond_64_bits_is_an_error() {
    let text = box_step(Opts {
        huge_integer: true,
        ..Opts::default()
    });
    let line = text.lines().position(|l| l.starts_with("#90003=")).unwrap() + 1;
    let e = err(&text, MM);
    assert_eq!(
        e,
        StepError::Malformed {
            id: Some(90003),
            message: format!("line {line}: the integer 99999999999999999999 is beyond 64 bits"),
        }
    );
    assert!(
        e.to_string()
            .ends_with("export the part as STL or 3MF instead"),
        "{e}"
    );
}

/// A real beyond the range of `f64` is an error of the file, wherever it stands.
#[test]
fn a_real_beyond_f64_is_an_error() {
    let text = append(
        &box_step(Opts::default()),
        "#90010=MEASURE_REPRESENTATION_ITEM('',LENGTH_MEASURE(1.E999),#1);",
    );
    let e = err(&text, MM);
    assert!(
        matches!(&e, StepError::Malformed { id: Some(90010), message } if message.contains("beyond the range of a 64-bit float")),
        "{e:?}"
    );
}

/// An instance that breaks the grammar is an error naming it and why when the solid needs it.
#[test]
fn an_unreadable_instance_the_solid_needs_is_an_error() {
    let good = box_step(Opts::default());
    let (plane, stmt) = first(&good, "PLANE");
    let text = good.replace(&stmt, &format!("#{plane}=PLANE('',#1 #2);"));
    let e = err(&text, MM);
    assert!(
        matches!(&e, StepError::Unsupported { id: Some(id), what } if *id == plane as u64 && what.contains("breaks the grammar of ISO 10303-21 (expected `,` or `)` at `#2)`)")),
        "{e:?}"
    );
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
/// is not read, also when it holds an empty list.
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
        "#9000=ADVANCED_FACE('',(#1),#1,.T.);\n#9001=COMPLEX_TRIANGULATED_SURFACE_SET('',#1,0,(),(),(),());\n#9002=DRAUGHTING_MODEL('' #1);\nENDSEC;\nEND-ISO",
    );
    let (_, report) = read(text.as_bytes(), MM, Limits::default()).unwrap();
    let w: Vec<String> = report.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].contains("1 entity instances"), "{w:?}");
    assert!(w[0].contains("DRAUGHTING_MODEL"), "{w:?}");
    assert!(w[1].contains("1 faces outside the solid"), "{w:?}");
}

/// A header entity that breaks the grammar is a warning: the header holds no geometry.
#[test]
fn an_unreadable_header_entity_is_a_warning() {
    let text = box_step(Opts::default());
    let (start, rest) = text.split_once("HEADER;").unwrap();
    let text = format!("{start}HEADER;\nFILE_DESCRIPTION(('x') 2);{rest}");
    let (_, report) = read(text.as_bytes(), MM, Limits::default()).unwrap();
    let w: Vec<String> = report.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("1 entities of the file's header"), "{w:?}");
    assert!(w[0].contains("FILE_DESCRIPTION"), "{w:?}");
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

/// The DATA section of a generated file, every instance name raised by `by`: a second copy of
/// its solid, in a representation of its own.
fn renumbered_data(text: &str, by: u64) -> String {
    let start = text.find("DATA;\n").unwrap() + "DATA;\n".len();
    let end = text.find("\nENDSEC;\nEND-ISO").unwrap();
    let mut out = String::new();
    let mut chars = text[start..end].chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '#' {
            let mut n = String::new();
            while let Some(d) = chars.next_if(char::is_ascii_digit) {
                n.push(d);
            }
            out.push_str(&(n.parse::<u64>().unwrap() + by).to_string());
        }
    }
    out
}

fn unsupported(text: &str) -> (Option<u64>, String) {
    match err(text, MM) {
        StepError::Unsupported { id, what } => (id, what),
        e => panic!("expected unsupported, got {e:?}"),
    }
}

/// Strings coded with `\PE\\S\…` (ISO 8859-5) or holding a `\X2\` code that is no character
/// are read: an assembly, a solid with voids and a second solid named with them are seen, as
/// they were before PathCraft's own reader (a regression: the string made the instance unread,
/// and the import missed it).
#[test]
fn instances_named_in_any_iso_8859_part_are_seen() {
    let good = box_step(Opts::default());
    let (_, stmt) = first(&good, "MANIFOLD_SOLID_BREP");
    let (shell, _) = first(&good, "CLOSED_SHELL");
    let assembly = append(
        &good,
        r"#9000=NEXT_ASSEMBLY_USAGE_OCCURRENCE('\PE\\S\d\S\e','','',#1,#2,$);",
    );
    let (id, what) = unsupported(&assembly);
    assert_eq!(id, Some(9000));
    assert!(
        what.contains("an assembly (NEXT_ASSEMBLY_USAGE_OCCURRENCE)"),
        "{what}"
    );
    let voids = append(
        &good,
        &format!(r"#9000=BREP_WITH_VOIDS('\PE\\S\d',#{shell},(#{shell}));"),
    );
    let (id, what) = unsupported(&voids);
    assert_eq!(id, Some(9000));
    assert!(what.contains("BREP_WITH_VOIDS"), "{what}");

    // A single solid named in Cyrillic imports without a word.
    let named = good.replace(&stmt, &stmt.replace("'box'", r"'\PE\\S\d\S\e'"));
    let (_, report) = read(named.as_bytes(), MM, Limits::default()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    // A name with a lone surrogate imports, with a warning.
    let lossy = good.replace(&stmt, &stmt.replace("'box'", r"'b\X2\D800\X0\'"));
    let (_, report) = read(lossy.as_bytes(), MM, Limits::default()).unwrap();
    let w: Vec<String> = report.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("U+FFFD"), "{w:?}");
    // A second solid so named, in a representation of its own, is not dropped.
    let second = renumbered_data(&good, 10_000).replace("'box'", r"'b\X2\D800\X0\'");
    let (_, what) = unsupported(&append(&good, &second));
    assert!(
        what.contains("solids in separate representations"),
        "{what}"
    );
}

/// An instance the import looks for by keyword (a solid, a solid with voids, an assembly, a
/// representation that holds the solid) is an error naming it when it breaks the grammar of
/// ISO 10303-21, never a warning or "no solid".
#[test]
fn unread_instances_the_import_looks_for_are_errors() {
    let good = box_step(Opts::default());
    let (solid, stmt) = first(&good, "MANIFOLD_SOLID_BREP");
    let (shell, _) = first(&good, "CLOSED_SHELL");
    let (_, rep) = first(&good, "ADVANCED_BREP_SHAPE_REPRESENTATION");
    let ctx = &rep[rep.rfind('#').unwrap() + 1..rep.rfind(')').unwrap()];
    let broken = |s: &str| s.replace(");", ",);");

    let (id, what) = unsupported(&append(
        &good,
        "#9000=NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','','',#1,#2,$,);",
    ));
    assert_eq!(id, Some(9000));
    assert!(what.starts_with("an assembly"), "{what}");
    assert!(
        what.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE on line"),
        "{what}"
    );
    assert!(what.contains("breaks the grammar"), "{what}");

    let (id, what) = unsupported(&append(
        &good,
        &format!("#9000=BREP_WITH_VOIDS('',#{shell},(#{shell}),);"),
    ));
    assert_eq!(id, Some(9000));
    assert!(
        what.starts_with("a solid with voids (BREP_WITH_VOIDS"),
        "{what}"
    );

    // The only solid: named, not "the file has no B-rep solid".
    let (id, what) = unsupported(&good.replace(&stmt, &broken(&stmt)));
    assert_eq!(id, Some(solid as u64));
    assert!(what.starts_with("the solid (MANIFOLD_SOLID_BREP"), "{what}");

    // A second solid is not dropped.
    let second = renumbered_data(&good, 10_000);
    let (_, second_stmt) = first(&second, "MANIFOLD_SOLID_BREP");
    let two = append(&good, &second.replace(&second_stmt, &broken(&second_stmt)));
    let (id, what) = unsupported(&two);
    assert_eq!(id, Some(solid as u64 + 10_000));
    assert!(what.contains("MANIFOLD_SOLID_BREP"), "{what}");

    // A complex instance with a solid among its partial records.
    let complex = good.replace(
        &stmt,
        &format!("#{solid}=(MANIFOLD_SOLID_BREP(#{shell}) REPRESENTATION_ITEM('box'),);"),
    );
    let (id, what) = unsupported(&complex);
    assert_eq!(id, Some(solid as u64));
    assert!(what.contains("MANIFOLD_SOLID_BREP"), "{what}");

    // A second representation of the solid, which could state another unit.
    let rep = append(
        &good,
        &format!("#9000=SHAPE_REPRESENTATION('',(#{solid}),#{ctx} #1);"),
    );
    let (id, what) = unsupported(&rep);
    assert_eq!(id, Some(9000));
    assert!(
        what.starts_with("SHAPE_REPRESENTATION on line")
            && what.contains(&format!("refers to the solid #{solid}")),
        "{what}"
    );
    // An unread instance that is none of these stays a warning.
    let other = append(&good, &format!("#9000=STYLED_ITEM('',(),#{solid},);"));
    let (_, report) = read(other.as_bytes(), MM, Limits::default()).unwrap();
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}

/// A byte order mark is skipped; what follows the DATA section other than the end, and a
/// missing end, reach the import's warnings.
#[test]
fn the_brackets_of_the_file_are_checked_with_warnings() {
    let good = box_step(Opts::default());
    let with_bom = format!("\u{feff}{good}");
    let (_, report) = read(with_bom.as_bytes(), MM, Limits::default()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let after = good.replace("END-ISO-10303-21;", "#777777=GARBAGE(;\nEND-ISO-10303-21;");
    let (_, report) = read(after.as_bytes(), MM, Limits::default()).unwrap();
    let w: Vec<String> = report.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("1 statements outside the HEADER and DATA sections"),
        "{w:?}"
    );
    let no_end = good.replace("END-ISO-10303-21;", "");
    let (_, report) = read(no_end.as_bytes(), MM, Limits::default()).unwrap();
    let w: Vec<String> = report.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("END-ISO-10303-21"), "{w:?}");
}
