//! The reader's grammar element by element, its limits, and hostile statements.

use super::*;
use pathcraft_geom::Cancel;
use record::Tally;
use statements::Statement;

fn limits() -> Limits {
    Limits::default()
}

/// [`super::read`] with a token nothing sets.
fn read(bytes: &[u8], l: &Limits) -> Result<Exchange, StepError> {
    super::read(bytes, l, &Cancel::never())
}

/// Reads one DATA statement (without its `;`).
fn one_with(text: &str, l: &Limits) -> Result<Result<EntityInstance, String>, StepError> {
    let s = Statement {
        text: text.to_owned(),
        line: 7,
    };
    let id = instance_id(&s).expect("an instance name");
    record::instance(id, text, 7, l, &mut Tally::new(l))
}

fn one(text: &str) -> EntityInstance {
    one_with(text, &limits())
        .unwrap()
        .unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// The reason the statement is unread.
fn unread_reason(text: &str) -> String {
    match one_with(text, &limits()) {
        Ok(Err(reason)) => reason,
        other => panic!("{text}: expected unread, got {other:?}"),
    }
}

fn fatal(text: &str, l: &Limits) -> StepError {
    match one_with(text, l) {
        Err(e) => e,
        other => panic!("{text}: expected an error of the file, got {other:?}"),
    }
}

/// The arguments of the simple instance `#1=A(<args>)`.
fn args(params: &str) -> Vec<Parameter> {
    match one(&format!("#1=A({params})")) {
        EntityInstance::Simple { record, .. } => record.args,
        other => panic!("{other:?}"),
    }
}

fn arg(param: &str) -> Parameter {
    let mut a = args(param);
    assert_eq!(a.len(), 1, "{param}");
    a.remove(0)
}

fn string(s: &str) -> String {
    match arg(s) {
        Parameter::String(s) => s,
        other => panic!("{other:?}"),
    }
}

#[test]
fn reads_simple_and_complex_instances() {
    assert_eq!(
        one("#12=CARTESIAN_POINT('',(1.,2.,3.))"),
        EntityInstance::Simple {
            id: 12,
            record: Record {
                name: "CARTESIAN_POINT".into(),
                args: vec![
                    Parameter::String(String::new()),
                    Parameter::List(vec![
                        Parameter::Real(1.0),
                        Parameter::Real(2.0),
                        Parameter::Real(3.0)
                    ]),
                ],
            },
        }
    );
    assert_eq!(
        one("#3 = ( A(1) B ( ) C2_X('x') )"),
        EntityInstance::Complex {
            id: 3,
            records: vec![
                Record {
                    name: "A".into(),
                    args: vec![Parameter::Integer(1)]
                },
                Record {
                    name: "B".into(),
                    args: vec![]
                },
                Record {
                    name: "C2_X".into(),
                    args: vec![Parameter::String("x".into())]
                },
            ],
        }
    );
    // User-defined keywords, spaces and line breaks between tokens.
    assert_eq!(
        one("#4=!MY_ENTITY ( 1 ,\n\t2 )"),
        EntityInstance::Simple {
            id: 4,
            record: Record {
                name: "!MY_ENTITY".into(),
                args: vec![Parameter::Integer(1), Parameter::Integer(2)]
            }
        }
    );
}

#[test]
fn malformed_instances_are_unread() {
    for text in [
        "#1=()",
        "#1=A",
        "#1=A(1",
        "#1=A(1,)",
        "#1=A(,1)",
        "#1=A(1 2)",
        "#1=A(1) B(2)",
        "#1=a(1)",
        "#1=A(1)x",
        "#1=(A(1)",
        "#1=A(?)",
        "#1=A(#)",
        "#1=A(B(1,2))",
        "#1=A(B())",
    ] {
        assert!(!unread_reason(text).is_empty(), "{text}");
    }
    assert_eq!(unread_reason("#1=A(1 2)"), "expected `,` or `)` at `2)`");
    assert_eq!(unread_reason("#1=A(1"), "expected `,` or `)` at the end");
}

#[test]
fn reads_integers_and_reals() {
    assert_eq!(
        args("0,+5,-12,9223372036854775807,-9223372036854775808"),
        [
            Parameter::Integer(0),
            Parameter::Integer(5),
            Parameter::Integer(-12),
            Parameter::Integer(i64::MAX),
            Parameter::Integer(i64::MIN),
        ]
    );
    assert_eq!(
        args("1.,-1.5E-3,+2.5E+2,0.,1.E-400,12.75"),
        [
            Parameter::Real(1.0),
            Parameter::Real(-0.0015),
            Parameter::Real(250.0),
            Parameter::Real(0.0),
            Parameter::Real(0.0),
            Parameter::Real(12.75),
        ]
    );
    for text in [
        "#1=A(.5)",
        "#1=A(1.e5)",
        "#1=A(1.E)",
        "#1=A(-)",
        "#1=A(1.E+)",
    ] {
        unread_reason(text);
    }
}

#[test]
fn numbers_out_of_range_are_errors_of_the_file() {
    let l = limits();
    let e = fatal("#9=A(9223372036854775808)", &l);
    assert_eq!(
        e,
        StepError::Malformed {
            id: Some(9),
            message: "line 7: the integer 9223372036854775808 is beyond 64 bits".into()
        }
    );
    let digits = "9".repeat(5000);
    let e = fatal(&format!("#9=A(({digits}))"), &l);
    assert!(e.to_string().contains("…"), "{e}");
    assert!(e.to_string().len() < 300, "{e}");
    for text in [
        "#9=A(1.E400)",
        "#9=A(-1.E99999999999999999999999999)",
        "#9=A(B(1.E309))",
    ] {
        let e = fatal(text, &l);
        assert!(
            e.to_string().contains("beyond the range of a 64-bit float"),
            "{text}: {e}"
        );
    }
    let e = fatal("#9=A(#99999999999999999999)", &l);
    assert!(e.to_string().contains("beyond 64 bits"), "{e}");
}

#[test]
fn reads_strings_and_their_control_directives() {
    assert_eq!(string("''"), "");
    assert_eq!(string("'a b'"), "a b");
    assert_eq!(string("'it''s'"), "it's");
    assert_eq!(string("'a\\\\b'"), "a\\b");
    assert_eq!(string("'caf\\X\\E9'"), "café");
    assert_eq!(string("'caf\\X\\e9'"), "café");
    assert_eq!(string("'\\X2\\00E9004C\\X0\\x'"), "éLx");
    assert_eq!(string("'\\X2\\D83DDE00\\X0\\'"), "😀");
    assert_eq!(string("'\\X4\\0001F600000000E9\\X0\\'"), "😀é");
    assert_eq!(string("'caf\\S\\i'"), "café");
    assert_eq!(string("'\\PA\\caf\\S\\i'"), "café");
    // A reverse solidus that starts no directive is itself (paths in FILE_NAME).
    assert_eq!(string("'C:\\parts\\a.stp'"), "C:\\parts\\a.stp");
    // Line breaks are not part of the string; UTF-8 and ISO 8859-1 text is kept.
    assert_eq!(string("'ab\r\ncd'"), "abcd");
    assert_eq!(string("'Größe'"), "Größe");
    // Semicolons, parentheses and comment marks inside strings are text.
    assert_eq!(string("'(;/* x */)'"), "(;/* x */)");
    unread_reason("#1=A('open)");
}

#[test]
fn reads_enumerations_binaries_names_and_omitted_values() {
    assert_eq!(
        args(".T.,.UNSPECIFIED.,.AXIS2_X.,$,*"),
        [
            Parameter::Enumeration("T".into()),
            Parameter::Enumeration("UNSPECIFIED".into()),
            Parameter::Enumeration("AXIS2_X".into()),
            Parameter::Unset,
            Parameter::Derived,
        ]
    );
    assert_eq!(
        args("#12,@3,#PI,@E2"),
        [
            Parameter::Ref(Name::Entity(12)),
            Parameter::Ref(Name::Value(3)),
            Parameter::Ref(Name::ConstantEntity("PI".into())),
            Parameter::Ref(Name::ConstantValue("E2".into())),
        ]
    );
    let bits = |s: &str| s.chars().map(|c| c == '1').collect::<Vec<bool>>();
    assert_eq!(
        args("\"0\",\"0A5\",\"3F\",\"1c\""),
        [
            Parameter::Binary(vec![]),
            Parameter::Binary(bits("10100101")),
            Parameter::Binary(bits("1")),
            Parameter::Binary(bits("100")),
        ]
    );
    for text in [
        "#1=A(.t.)",
        "#1=A(.T)",
        "#1=A(..)",
        "#1=A(\"4F\")",
        "#1=A(\"0G\")",
        "#1=A(\"1\")",
        "#1=A(\"0F)",
        "#1=A(@)",
    ] {
        unread_reason(text);
    }
}

#[test]
fn reads_lists_and_typed_parameters() {
    assert_eq!(
        args("(),((1,2),(3)),LENGTH_MEASURE(2.5),A((1.,#2)),B(C(.F.))"),
        [
            Parameter::List(vec![]),
            Parameter::List(vec![
                Parameter::List(vec![Parameter::Integer(1), Parameter::Integer(2)]),
                Parameter::List(vec![Parameter::Integer(3)]),
            ]),
            Parameter::Typed {
                keyword: "LENGTH_MEASURE".into(),
                parameter: Box::new(Parameter::Real(2.5)),
            },
            Parameter::Typed {
                keyword: "A".into(),
                parameter: Box::new(Parameter::List(vec![
                    Parameter::Real(1.0),
                    Parameter::Ref(Name::Entity(2)),
                ])),
            },
            Parameter::Typed {
                keyword: "B".into(),
                parameter: Box::new(Parameter::Typed {
                    keyword: "C".into(),
                    parameter: Box::new(Parameter::Enumeration("F".into())),
                }),
            },
        ]
    );
}

#[test]
fn limits_are_errors_of_the_file() {
    let small = Limits {
        max_nesting: 3,
        max_list_len: 3,
        max_string_len: 4,
        max_parameters: 5,
        ..Limits::default()
    };
    assert_eq!(
        fatal("#1=A((((1))))", &small),
        StepError::TooDeep { line: 7, limit: 3 }
    );
    assert!(one_with("#1=A(((1)))", &small).unwrap().is_ok());
    assert!(one_with("#1=A(1,2,3)", &small).unwrap().is_ok());
    assert_eq!(
        fatal("#1=A(1,2,3,4)", &small),
        StepError::TooLarge {
            what: "parameters in a list",
            limit: 3
        }
    );
    assert_eq!(
        fatal("#1=(A()B()C()D())", &small),
        StepError::TooLarge {
            what: "records in a complex instance",
            limit: 3
        }
    );
    assert!(one_with("#1=A('abcd')", &small).unwrap().is_ok());
    for text in ["#1=A('abcde')", "#1=A('\\X2\\00410041004100410041\\X0\\')"] {
        assert_eq!(
            fatal(text, &small),
            StepError::TooLarge {
                what: "characters in a string",
                limit: 4
            }
        );
    }
    assert_eq!(
        fatal("#1=A(\"0FFFFF\")", &small),
        StepError::TooLarge {
            what: "hex digits in a binary",
            limit: 4
        }
    );
    assert_eq!(
        fatal("#1=A((1,2),(3,4))", &small),
        StepError::TooLarge {
            what: "parameters",
            limit: 5
        }
    );
}

/// The parameter budget spans the whole file.
#[test]
fn the_parameter_count_is_capped_over_the_file() {
    let l = Limits {
        max_parameters: 4,
        ..Limits::default()
    };
    let file = |data: &str| {
        format!("ISO-10303-21;HEADER;FILE_NAME('a');ENDSEC;DATA;{data}ENDSEC;END-ISO-10303-21;")
    };
    assert!(read(file("#1=A(1,2);#2=A(3);").as_bytes(), &l).is_ok());
    assert_eq!(
        read(file("#1=A(1,2);#2=A(3,4);").as_bytes(), &l),
        Err(StepError::TooLarge {
            what: "parameters",
            limit: 4
        })
    );
}

const FILE: &str = "ISO-10303-21;
HEADER;
/* a comment; with (parentheses */
FILE_DESCRIPTION(('PathCraft test'),'2;1');
FILE_NAME('a.stp','2026-11-23T00:00:00',('C:\\users\\a'),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.)); /* trailing */
#2=( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );
#3=A(1 2);
ENDSEC;
END-ISO-10303-21;
";

#[test]
fn reads_the_exchange_structure() {
    let x = read(FILE.as_bytes(), &limits()).unwrap();
    assert!(x.header_unread.is_empty(), "{:?}", x.header_unread);
    assert_eq!(x.instances.len(), 2);
    assert!(matches!(
        &x.instances[1],
        EntityInstance::Complex { id: 2, records } if records.len() == 3
    ));
    assert_eq!(
        x.unread.get(&3),
        Some(&Unread {
            line: 11,
            name: "A".into(),
            reason: "expected `,` or `)` at `2)`".into(),
            keywords: vec!["A".into()],
            refs: vec![],
        })
    );
    let bad_header = FILE.replace("FILE_SCHEMA((", "FILE_SCHEMA(((");
    let x = read(bad_header.as_bytes(), &limits()).unwrap();
    assert_eq!(x.header_unread.len(), 1);
    assert_eq!(x.header_unread[0].name, "FILE_SCHEMA");
    assert_eq!(x.header_unread[0].line, 6);
}

#[test]
fn a_broken_exchange_structure_is_an_error() {
    let l = limits();
    let syntax = |text: &str, what: &str| match read(text.as_bytes(), &l) {
        Err(StepError::Syntax { message }) => {
            assert!(message.contains(what), "{message}");
        }
        other => panic!("{what}: {other:?}"),
    };
    syntax(
        "HEADER;ENDSEC;DATA;ENDSEC;",
        "does not start with ISO-10303-21",
    );
    syntax(&FILE.replace("DATA;", "DTA;"), "no DATA section");
    syntax(
        &FILE.replace("ENDSEC;\nEND-ISO", "END-ISO"),
        "the DATA section has no ENDSEC",
    );
    syntax(
        &FILE.replacen("ENDSEC;\nDATA;", "DATA;", 1),
        "the HEADER section has no ENDSEC",
    );
    syntax(
        &FILE.replace("#3=A(1 2);", "A(1);"),
        "line 11: not an entity instance",
    );
    syntax(
        &FILE.replace("/* trailing */", "/* trailing"),
        "inside a comment",
    );
    syntax(&FILE.replace("#3=A(1 2);", "#3=A('x);"), "inside a string");
    let two = FILE.replace("ENDSEC;\nEND-ISO", "ENDSEC;\nDATA;\nENDSEC;\nEND-ISO");
    assert!(matches!(
        read(two.as_bytes(), &l),
        Err(StepError::Unsupported { .. })
    ));
}

/// Hostile statements end in an error, never a panic or an unbounded recursion.
#[test]
fn hostile_statements_are_errors() {
    let l = limits();
    let deep = format!("#1=A({}1{})", "(".repeat(100_000), ")".repeat(100_000));
    assert!(matches!(
        one_with(&deep, &l),
        Err(StepError::TooDeep { .. })
    ));
    let typed = format!("#1=A({}1{})", "B(".repeat(100_000), ")".repeat(100_000));
    assert!(matches!(
        one_with(&typed, &l),
        Err(StepError::TooDeep { .. })
    ));
    for text in [
        "#1=A('",
        "#1=A('\\",
        "#1=A('\\X",
        "#1=A('\\X2\\",
        "#1=A('\\X4\\0001",
        "#1=A('\\S",
        "#1=A('\\P",
        "#1=A(\"",
        "#1=A(\"2",
        "#1=A(.",
        "#1=A(.X",
        "#1=A(#",
        "#1=A(1.",
        "#1=A(1.E",
        "#1=(",
        "#1=",
        "#1",
    ] {
        let s = Statement {
            text: text.to_owned(),
            line: 1,
        };
        let id = instance_id(&s).unwrap_or(1);
        let r = record::instance(id, text, 1, &l, &mut Tally::new(&l));
        assert!(matches!(r, Ok(Err(_))), "{text}: {r:?}");
    }
}

/// The string and whether it is lossy.
fn decoded(param: &str) -> (String, bool) {
    let text = format!("#1=A({param})");
    let l = limits();
    let mut tally = Tally::new(&l);
    let e = record::instance(1, &text, 7, &l, &mut tally)
        .unwrap()
        .unwrap_or_else(|e| panic!("{param}: {e}"));
    let EntityInstance::Simple { record, .. } = e else {
        panic!("{e:?}")
    };
    let [Parameter::String(s)] = record.args.as_slice() else {
        panic!("{record:?}")
    };
    assert!(tally.lossy_strings <= 1);
    (s.clone(), tally.lossy_strings == 1)
}

/// `\S\` after every code page of ISO 8859 parts 1 to 9 (`\PA\` to `\PI\`).
#[test]
fn reads_page_characters_of_every_iso_8859_part() {
    let exact = |p: &str, s: &str| {
        assert_eq!(decoded(p), (s.to_owned(), false), "{p}");
    };
    exact(r"'\PE\\S\d\S\e'", "фх");
    exact(r"'\PB\\S\!'", "Ą");
    exact(r"'\PD\\S\%'", "Ĩ");
    exact(r"'\PF\\S\G'", "ا");
    exact(r"'\PG\\S\A\PA\\S\i'", "Αé");
    exact(r"'\PH\\S\`'", "א");
    exact(r"'\PI\\S\p'", "ğ");
    exact(r"'\PC\\S\!'", "Ħ");
    // The page holds for its string only; an apostrophe as the character is written twice.
    exact(r"'\S\'''", "§");
    exact(r"'\PE\\S\'''", "Ї");
    assert_eq!(
        args(r"'\PE\\S\d','\S\d'"),
        [Parameter::String("ф".into()), Parameter::String("ä".into())]
    );
}

/// A control directive that does not decode becomes U+FFFD: the string, and the instance that
/// holds it, are still read (a regression: such a string made the whole instance unread, and an
/// assembly or a second solid named with it went unseen).
#[test]
fn directives_that_do_not_decode_are_lossy_not_unread() {
    let lossy = |p: &str, s: &str| {
        assert_eq!(decoded(p), (s.to_owned(), true), "{p}");
    };
    lossy(r"'\X\E'", "\u{FFFD}E");
    lossy(r"'a\X\'", "a\u{FFFD}");
    lossy(r"'\X2\00E9'", "é\u{FFFD}");
    lossy(r"'\X2\00E\X0\'", "\u{FFFD}00E\\X0\\");
    lossy(r"'\X2\\X0\'", "\u{FFFD}");
    lossy(r"'b\X2\D800\X0\'", "b\u{FFFD}");
    lossy(r"'\X2\D83D0041\X0\'", "\u{FFFD}A");
    lossy(r"'\X4\00110000\X0\x'", "\u{FFFD}x");
    lossy(r"'\S\'", "\u{FFFD}");
    lossy("'\\S\\\u{7f}'", "\u{FFFD}\u{7f}");
    // ISO 8859-3 leaves 0xA5 undefined.
    lossy(r"'\PC\\S\%'", "\u{FFFD}");
    let small = Limits {
        max_string_len: 2,
        ..limits()
    };
    assert_eq!(
        fatal(r"#1=A('\X2\00E9\X0\\X\\S\')", &small),
        StepError::TooLarge {
            what: "characters in a string",
            limit: 2
        }
    );
}

/// A lossy string is a warning of the file with its line.
#[test]
fn lossy_strings_are_a_warning() {
    let text = FILE.replace(
        r"#1=CARTESIAN_POINT(''",
        r"#1=CARTESIAN_POINT('\X2\D800\X0\'",
    );
    let x = read(text.as_bytes(), &limits()).unwrap();
    assert_eq!(x.instances.len(), 2);
    assert_eq!(x.warnings.len(), 1, "{:?}", x.warnings);
    assert_eq!(x.warnings[0].line, Some(9));
    assert!(
        x.warnings[0].message.starts_with("1 strings"),
        "{:?}",
        x.warnings
    );
    assert!(
        read(FILE.as_bytes(), &limits())
            .unwrap()
            .warnings
            .is_empty()
    );
}

/// The statement scanner's outline of an instance: the keywords of its records and its
/// references, outside strings, counted against the parameter budget.
#[test]
fn outlines_statements_without_their_grammar() {
    let outline = |t: &str| {
        let s = Statement {
            text: t.to_owned(),
            line: 1,
        };
        statements::outline(&s, &mut { usize::MAX }).unwrap()
    };
    let o = outline("#5=NEXT_ASSEMBLY_USAGE_OCCURRENCE('#9 X(','','',#1,#22,$,)");
    assert_eq!(o.keywords, ["NEXT_ASSEMBLY_USAGE_OCCURRENCE"]);
    assert_eq!(o.refs, [1, 22]);
    let o =
        outline("#5=(A(B(1),.T.) MANIFOLD_SOLID_BREP('x',#7) !USER(#PI, #99999999999999999999),)");
    assert_eq!(o.keywords, ["A", "MANIFOLD_SOLID_BREP", "!USER"]);
    assert_eq!(o.refs, [7]);
    let o = outline("FILE_NAME('a=B(#1)',(((#2))");
    assert_eq!(o.keywords, ["FILE_NAME"]);
    assert_eq!(o.refs, [2]);
    let o = outline("#5 = A(1) b(2) C2(#3)x");
    assert_eq!(o.keywords, ["A", "C2"]);
    assert_eq!(o.refs, [3]);
    let s = Statement {
        text: "#5=A(#1,#2)".into(),
        line: 1,
    };
    assert!(statements::outline(&s, &mut 3).is_some());
    assert!(statements::outline(&s, &mut 2).is_none());
}

/// An unread instance keeps the keywords of its records; a complex one is named by them.
#[test]
fn unread_instances_keep_their_keywords() {
    let text = FILE.replace(
        "#3=A(1 2);",
        "#3=(MANIFOLD_SOLID_BREP(#1) REPRESENTATION_ITEM('box'),);",
    );
    let x = read(text.as_bytes(), &limits()).unwrap();
    let u = x.unread.get(&3).unwrap();
    assert_eq!(u.keywords, ["MANIFOLD_SOLID_BREP", "REPRESENTATION_ITEM"]);
    assert_eq!(u.refs, [1]);
    assert_eq!(u.name, "(MANIFOLD_SOLID_BREP REPRESENTATION_ITEM)");
}

/// Whitespace, wherever it stands, is scanned in linear time (a regression: every character
/// trimmed the statement read so far, so 200 KB of spaces took 12.8 s).
#[test]
#[allow(clippy::disallowed_methods)] // Instant: the test measures the scan's time.
fn whitespace_is_scanned_in_linear_time() {
    let mb = 10 << 20;
    let spaces = " ".repeat(mb / 2);
    let lines = "\n".repeat(mb / 2);
    let text = FILE
        .replace("ISO-10303-21;", &format!("{spaces}ISO-10303-21;"))
        .replace(
            "#1=CARTESIAN_POINT(",
            &format!("{lines}#1=CARTESIAN_POINT({spaces}"),
        );
    let t = std::time::Instant::now();
    let x = read(text.as_bytes(), &limits()).unwrap();
    let elapsed = t.elapsed();
    assert_eq!(x.instances.len(), 2);
    // Line numbers count the blank lines; the scan stays linear (well under a second in a debug
    // build; the bound leaves room for a loaded machine, and a quadratic scan takes hours).
    assert_eq!(x.unread.get(&3).map(|u| u.line), Some(11 + mb / 2));
    assert!(elapsed.as_secs_f64() < 3.0, "{elapsed:?}");
}

/// The parse checks its cancellation token: in the scan, between statements and between
/// parameters; a set token stops it at the next checkpoint.
#[test]
fn the_parse_checks_its_cancellation_token() {
    let statements: String = (1..=70_000).map(|i| format!("#{i}=A();")).collect();
    let list = "0,".repeat(140_000);
    let big = format!(
        "ISO-10303-21;HEADER;ENDSEC;DATA;{statements}#0=A(({list}0));ENDSEC;END-ISO-10303-21;"
    );
    let mut l = limits();
    l.max_entities = 100_000;
    let whole = Cancel::new();
    assert!(super::read(big.as_bytes(), &l, &whole).is_ok());
    let n = whole.checks();
    // The scan: about a million characters, a check every 65 536; the parse: 70 001 statements
    // and 140 001 parameters, a check every 65 536 of them.
    assert!(n >= 15 + 3, "{n} checkpoints");
    for k in [0, 5, n - 1] {
        assert_eq!(
            super::read(big.as_bytes(), &l, &Cancel::after(k)),
            Err(StepError::Cancelled),
            "checkpoint {k} of {n}"
        );
    }
}

/// The default cap on parameters bounds the memory of the parsed tree (a regression: 40 million
/// parameters let a 78 MB file take 1.68 GB), with room for ten times the largest file of the
/// STEP corpus (970 875 parameters, `nist_stc_09_asme1_ap242-e3.stp`).
#[test]
fn the_default_limits_bound_the_memory_of_the_parse() {
    let l = Limits::default();
    let tree = l.max_parameters * std::mem::size_of::<Parameter>();
    assert!(tree <= 512 << 20, "{tree} bytes of parameters");
    assert!(l.max_parameters >= 10 * 970_875, "{}", l.max_parameters);
}

/// A UTF-8 byte order mark before `ISO-10303-21;` is skipped (a regression: it was refused).
#[test]
fn a_byte_order_mark_is_skipped() {
    let with_bom = format!("\u{feff}{FILE}");
    let x = read(with_bom.as_bytes(), &limits()).unwrap();
    assert_eq!(x, read(FILE.as_bytes(), &limits()).unwrap());
    // Only at the start.
    let inside = FILE.replace("DATA;", "\u{feff}DATA;");
    assert!(read(inside.as_bytes(), &limits()).is_err());
}

/// Statements outside the HEADER and DATA sections, after the DATA section's `ENDSEC;` or after
/// the end, are a warning naming the first; a file without `END-ISO-10303-21;` is a warning
/// (a regression: both were silent).
#[test]
fn statements_outside_the_sections_and_a_missing_end_are_warnings() {
    let warnings = |text: &str| -> Vec<String> {
        read(text.as_bytes(), &limits())
            .unwrap()
            .warnings
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert!(warnings(FILE).is_empty());
    let after = FILE.replace(
        "END-ISO-10303-21;",
        "#777777=GARBAGE(;\nEND-ISO-10303-21;\nX;",
    );
    let w = warnings(&after);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].starts_with("line 13: 2 statements outside the HEADER and DATA sections (the first is #777777=GARBAGE)"),
        "{w:?}"
    );
    let anchor = FILE.replace("DATA;", "ANCHOR;\n<a>=#1;\nENDSEC;\nDATA;");
    let w = warnings(&anchor);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains("3 statements outside") && w[0].contains("ANCHOR"),
        "{w:?}"
    );
    let no_end = FILE.replace("END-ISO-10303-21;", "");
    let w = warnings(&no_end);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("does not end with END-ISO-10303-21"), "{w:?}");
    let end_first = FILE
        .replace("END-ISO-10303-21;", "")
        .replace("HEADER;", "END-ISO-10303-21;HEADER;");
    let w = warnings(&end_first);
    assert_eq!(w.len(), 2, "{w:?}");
}

/// An instance name used twice is an error of the file whether or not either statement can be
/// read (a regression: it was caught only when both were).
#[test]
fn an_instance_name_used_twice_is_an_error_even_when_unread() {
    for (a, b) in [
        ("#3=A(1 2);", "#3=B(;"),
        ("#3=A(1);", "#3=B(1 2);"),
        ("#3=A(1 2);", "#3=B(1);"),
        ("#3=A(1);", "#3=B(1);"),
    ] {
        let text = FILE.replace("#3=A(1 2);", &format!("{a}\n{b}"));
        assert_eq!(
            read(text.as_bytes(), &limits()),
            Err(StepError::Malformed {
                id: Some(3),
                message: "line 12: the instance name is used twice".into()
            }),
            "{a} {b}"
        );
    }
}
