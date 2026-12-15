//! What the holder check costs on a rotary setup (M6.9; not a test, not a default): the bar
//! faced at four indices (`rotary_judging.rs`'s program) with a holder of radius 10 three
//! millimetres above the flutes, against the same tool without holder data, and the slot of
//! `holder.rs`'s first test, whose walls lie 0.0025 mm into the holder over the whole bar, so
//! every interval near the walls is measured.
//!
//! Run: `cargo run -p pathcraft-oracle --release --example holder_cost`. It writes nothing.

#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/holder_setup/mod.rs"]
mod holder_setup;

use common::*;
use holder_setup::program;
use holder_setup::*;
use pathcraft_oracle::verify;

#[allow(clippy::disallowed_methods)]
fn main() {
    let mut body: Vec<String> = Vec::new();
    for a in [0.0, 90.0, 180.0, 270.0] {
        body.push(format!("G0 A{}", f(a)));
        body.push("G0 X-5 Y-13".to_owned());
        body.push("G1 Z8 F300".to_owned());
        let mut y = -13.0;
        let mut right = true;
        while y <= 13.0 + 1e-9 {
            body.push(format!(
                "G1 X{} Y{} F1000",
                if right { 45 } else { -5 },
                f(y)
            ));
            right = !right;
            y += 4.0;
        }
        body.push("G0 Z30".to_owned());
    }
    let refs: Vec<&str> = body.iter().map(String::as_str).collect();
    let l = program(&refs);
    let with = holder_tool(3.0, 6.0, 3.0, 3.0, 20.0, 20.0);
    let mut without = with.clone();
    without.holder.clear();
    // The slot of the first test, its walls 0.0025 mm into the holder over the whole bar: every
    // interval near the walls is measured.
    let slot = program(&[
        "G0 X-5 Y0",
        "G1 Z5.5 F300",
        "G1 X45 F1000",
        "G0 Z30",
        "G0 X-5",
        "G1 Z2 F300",
        "G1 X45 F1000",
    ]);
    let near = holder_tool(7.5, 6.0, 7.5, 8.0 - (NOISE + 0.002), 20.0, 20.0);
    let mut bare = near.clone();
    bare.holder.clear();
    for (name, t) in [("slot without holder", bare), ("slot with holder", near)] {
        let inp = bar(2.0, t);
        let t0 = std::time::Instant::now();
        let r = verify(&text(&slot), &inp);
        eprintln!(
            "{name}: {:.2} s, {} findings",
            t0.elapsed().as_secs_f64(),
            r.findings.len()
        );
    }
    for (name, t) in [("without holder", without), ("with holder", with)] {
        let inp = bar(8.0, t);
        let t0 = std::time::Instant::now();
        let r = verify(&text(&l), &inp);
        eprintln!(
            "{name}: {:.2} s, {} findings",
            t0.elapsed().as_secs_f64(),
            r.findings.len()
        );
    }
}
