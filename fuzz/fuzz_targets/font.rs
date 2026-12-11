//! The font readers on untrusted bytes, as the engine reads a font named by an engraved text
//! (an SVG font and a Hershey `.jhf` font), each laid out with a short line when it reads.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pathcraft_geom::Vec2;
use pathcraft_import::font;

fuzz_target!(|data: &[u8]| {
    let layout = font::Layout {
        size: 5.0,
        spacing: 0.5,
        align: font::Align::Center,
        at: Vec2::new(10.0, 10.0),
    };
    for read in [font::svg_font::read, font::hershey::read] {
        match read(data) {
            Ok(f) => {
                for text in ["H", "Hello, world 1.5", " ~"] {
                    match font::layout(&f, text, &layout) {
                        Ok((d, _)) => {
                            let _ = d.bbox();
                        }
                        Err(e) => {
                            let _ = e.to_string();
                        }
                    }
                }
            }
            Err(e) => {
                let _ = e.to_string();
            }
        }
    }
});
