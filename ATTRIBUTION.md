# Attribution

Every third-party dependency and every asset in PathCraft, with its licence (AGENTS.md rules 5
and 8). `cargo deny check licenses` and `cargo xtask assets` enforce parts of this file; the
licences below were verified from the licence files in each crate, not from its `license` field
alone.

## Dependencies

"MIT terms" says whether the crate can be used under MIT (or a licence that binds no one beyond
MIT); a crate that is Apache-2.0 only binds everyone who receives PathCraft under MIT and is
marked **Apache-2.0 only**. "Output" records the transcendental audit (architecture §10) for
crates that influence output; dev-only crates are not audited.

| Crate | Version read | Licence | Licence files read | MIT terms | Used by | Output |
|---|---|---|---|---|---|---|
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | job (file read/write), oracle (tolerances file, report JSON), xtask | audited: no std transcendental calls in code (one in a doc comment) |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | tool, job, oracle | data model only |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde, serde_json | audited: no std transcendental calls in code |
| `serde_derive` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde (build time, proc-macro) | build time only |
| `schemars` | 1.2.3 | MIT | `LICENSE` | yes | tool, job (JSON Schema generation) | schemas only, not G-code; audited: no std transcendental calls in code |
| `schemars_derive` | 1.2.3 | MIT | `LICENSE` | yes | via schemars (build time, proc-macro) | build time only |
| `serde_derive_internals` | 0.30.0 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via schemars_derive (build time) | build time only |
| `dyn-clone` | 1.0.20 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via schemars | schemas only |
| `ref-cast` | 1.0.27 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via schemars | schemas only |
| `ref-cast-impl` | 1.0.27 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via ref-cast (build time, proc-macro) | build time only |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | proc-macros (build time) | build time only |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | proc-macros (build time) | build time only |
| `syn` | 3.0.9 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | proc-macros (build time) | build time only |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | `LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE-UNICODE` | yes, plus the Unicode notice (D24): the notice must accompany copies or their documentation | via proc-macro2 (build time) | build time only; not linked into binaries |
| `libm` | 0.2.16 | MIT | `LICENSE.txt` (MIT; contributions also under Apache-2.0) | yes | geom (`geom::m`) | the deterministic implementation itself (architecture §10); the default `arch` feature only uses exactly rounded hardware operations (sqrt, rounding, fma) |
| `itoa` | 1.0.18 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | via serde_json | audited: no std transcendental calls in code |
| `memchr` | 2.8.3 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes (MIT) | via serde_json | audited: no std transcendental calls in code |
| `zmij` | 1.0.23 | MIT | `LICENSE-MIT` | yes | via serde_json (float formatting) | audited: no std transcendental calls in code |

## Assets

Icons, images, part and CAD files, machine and tool data. Fonts are never committed (golden
rule 8). A path ending in `/` covers a directory.

| Path | Author | Source | Licence |
|---|---|---|---|
| `machines/generic-grbl-300x300.json` | The PathCraft contributors | original, generic values (architecture §5 example) | MIT OR Apache-2.0 |
