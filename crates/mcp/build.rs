//! Lists the built-in machine library and examples for `include_bytes!` (M5.28): every
//! `machines/*.json`, and every corpus directory with a `job.json`, embedded with its job and
//! its part files (`part.*` of a part format). The list is generated, so a new machine file or
//! corpus part is built in without a code change. Each file is embedded Deflate-compressed
//! (RFC 1951, miniz_oxide; the corpus's ASCII STL parts shrink about fivefold) and inflated when
//! read; nothing is read from disk at run time.

use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;

/// The part formats an example may carry (`pathcraft-import`).
const PART_EXTENSIONS: &[&str] = &["stl", "dxf", "svg", "3mf", "step", "stp"];

fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| {
            e.map(|e| e.path())
                .map_err(|e| format!("{}: {e}", dir.display()))
        })
        .collect::<Result<_, _>>()?;
    out.sort();
    Ok(out)
}

fn name(p: &Path) -> Result<&str, String> {
    p.file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{}: the name is not valid text", p.display()))
}

/// A Rust string literal of `p` (its `Debug` form escapes backslashes and quotes).
fn literal(p: &Path) -> Result<String, String> {
    p.to_str()
        .map(|s| format!("{s:?}"))
        .ok_or_else(|| format!("{}: the path is not valid text", p.display()))
}

/// `p` compressed into `OUT_DIR`, as a literal path for `include_bytes!`.
fn packed(p: &Path, out: &Path, n: &mut usize) -> Result<String, String> {
    let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let dest = out.join(format!("builtin-{n}.deflate"));
    *n += 1;
    std::fs::write(&dest, miniz_oxide::deflate::compress_to_vec(&bytes, 10))
        .map_err(|e| format!("{}: {e}", dest.display()))?;
    literal(&dest)
}

fn main() -> Result<(), String> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let root = Path::new(&manifest).join("..").join("..");
    let machines = root.join("machines");
    let corpus = root.join("corpus");
    // A directory is scanned for any change below it.
    println!("cargo::rerun-if-changed={}", machines.display());
    println!("cargo::rerun-if-changed={}", corpus.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").map_err(|e| e.to_string())?);
    let mut n = 0;
    let mut out = String::from("/// The built-in machine files: (file name, Deflate stream).\n");
    out.push_str("pub const MACHINES: &[(&str, &[u8])] = &[\n");
    for p in sorted_entries(&machines)? {
        if p.extension().is_some_and(|e| e == "json") && p.is_file() {
            let _ = writeln!(
                out,
                "    ({:?}, include_bytes!({})),",
                name(&p)?,
                packed(&p, &out_dir, &mut n)?
            );
        }
    }
    out.push_str("];\n\n");
    out.push_str("/// The built-in examples: (directory name, [(file name, Deflate stream)]).\n");
    out.push_str("pub type Files = &'static [(&'static str, &'static [u8])];\n");
    out.push_str("pub const EXAMPLES: &[(&str, Files)] = &[\n");
    for dir in sorted_entries(&corpus)? {
        if !dir.join("job.json").is_file() {
            continue;
        }
        let _ = writeln!(out, "    ({:?}, &[", name(&dir)?);
        for p in sorted_entries(&dir)? {
            let file = name(&p)?;
            let part = file.starts_with("part.")
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| PART_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
            if p.is_file() && (file == "job.json" || part) {
                let _ = writeln!(
                    out,
                    "        ({file:?}, include_bytes!({})),",
                    packed(&p, &out_dir, &mut n)?
                );
            }
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    let dest = out_dir.join("builtin.rs");
    std::fs::write(&dest, out).map_err(|e| format!("{}: {e}", dest.display()))
}
