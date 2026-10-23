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
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | xtask | dev only |
| `serde_core` | 1.0.229 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | xtask (via serde_json) | dev only |
| `itoa` | 1.0.18 | MIT OR Apache-2.0 | `LICENSE-MIT`, `LICENSE-APACHE` | yes | xtask (via serde_json) | dev only |
| `memchr` | 2.8.3 | Unlicense OR MIT | `COPYING`, `LICENSE-MIT`, `UNLICENSE` | yes (MIT) | xtask (via serde_json) | dev only |
| `zmij` | 1.0.23 | MIT | `LICENSE-MIT` | yes | xtask (via serde_json) | dev only |

## Assets

Icons, images, part and CAD files, machine and tool data. Fonts are never committed (golden
rule 8). A path ending in `/` covers a directory.

| Path | Author | Source | Licence |
|---|---|---|---|
