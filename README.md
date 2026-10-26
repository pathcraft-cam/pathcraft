# PathCraft

An open-source, pure-Rust, multi-axis CAM program for CNC mills and routers. PathCraft turns
parts (STL, STEP, DXF/SVG) into **verified** G-code: an independent simulator replays every
emitted program against the part and stock, and a program that fails verification is never
written out. It is planned as a desktop app, a CLI and an MCP server that share one command
registry.

Version 1.0 machines in 3 axes. Indexed and simultaneous 4th-axis machining follow directly
after, then 5-axis. The job, machine and toolpath formats, the post processors and the verifier
are designed for multiple axes from the start, so these steps add features without changing
file formats.

## Status

**Phase 1: M0 under way. The workspace skeleton exists, but nothing here is usable for machining yet.**
The design is under owner review. Points that still wait for an owner decision are marked
**(proposed, open: Dn)** in the docs, and each milestone in the roadmap lists the questions
that block it. Development starts with milestone M0 once those are answered.

## Documents

| Document | Contents |
|---|---|
| [ROADMAP.md](ROADMAP.md) | One-page summary: stage, headline numbers, milestones, what's next |
| [docs/architecture.md](docs/architecture.md) | Crate layers, job model, toolpath IR, posts, G-code parser, command registry, determinism, multi-axis design |
| [docs/oracle.md](docs/oracle.md) | The verifier: inputs, pipeline, tolerances, analytic tests, reference corpus (owner-owned) |
| [docs/gcode.md](docs/gcode.md) | Safe G-code output subset, cross-controller hazards, parser specification |
| [docs/roadmap.md](docs/roadmap.md) | Stage gates, milestones M0–M7 with measurable exit criteria, blocking questions, open items |
| [AGENTS.md](AGENTS.md) | Rules for everyone, human or AI agent, who changes this repository |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Licence terms for contributions, DCO sign-off, clean-room statement |

The docs describe the current design. The history of how it got there is in the git log. The
research behind the design (papers, controller documentation, dependency licenses) is kept in
maintainer-local notes; each algorithm module names its sources in a `//! Source:` note.

PathCraft is an independent project. Its repository layout and agent workflow are inspired by the
ArtCraft apps (for example gridcraft and photocraft), but it is not part of ArtCraft and shares no
code or standards with it.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option. See also [NOTICE](NOTICE).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
PathCraft by you, as defined in the Apache-2.0 license, shall be dual-licensed as above, without
any additional terms or conditions. Commits are signed off under the Developer Certificate of
Origin; see [CONTRIBUTING.md](CONTRIBUTING.md).
