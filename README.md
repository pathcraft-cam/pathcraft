# PathCraft

An open-source, pure-Rust, multi-axis CAM program for CNC mills and routers. PathCraft turns
parts (STL, 3MF, STEP, DXF/SVG) into **verified** G-code: an independent simulator replays every
emitted program against the part and stock, and a program that fails verification is never
written out. It runs as a desktop app, a CLI and an MCP server that share one command registry:
every action in the app is a registry command, so the CLI and agents can do everything the app
does. The app edits jobs with undo and redo, shows part, stock and toolpath in 3D, plays the
program back on the verifier's stock model, lists the verifier's findings, and exports only a
verified program.

Version 1.0 machines in 3 axes. Indexed and simultaneous 4th-axis machining follow directly
after, then 5-axis. The job, machine and toolpath formats, the post processors and the verifier
are designed for multiple axes from the start, so these steps add features without changing
file formats.

## Status

> **Not ready to use.** Do not run G-code from PathCraft on a machine yet: the hardware checks
> are open, and the verifier has known gaps (the issues labelled `oracle`).

**Pre-alpha.** The desktop app, the CLI and the MCP server turn STL, 3MF and STEP parts
(facing; Z-level roughing, waterline and raster finishing, also with ball and bull-nose end
mills) and DXF/SVG drawings (profile, pocket, drilling) into G-code for GRBL 1.1 and LinuxCNC,
with arcs as G2/G3, that the oracle has verified. The current stage, milestone and numbers
are in [ROADMAP.md](ROADMAP.md). Points that still wait for an owner decision are marked
**(proposed, open: Dn)** in the docs, and each milestone in the roadmap lists the questions that
block it.

## Build and run

With the pinned Rust toolchain (`rust-toolchain.toml`; rustup picks it up):

```sh
cargo run --release -p pathcraft              # desktop app
cargo run --release -p pathcraft-cli -- --help  # CLI
cargo xtask dist                                # portable zip of both, with the licence texts
cargo xtask package                             # installers of this platform (needs cargo-packager)
```

Both carry the built-in machine library and examples and run from any directory; your own
machines go in `machines/` of the configuration directory
([architecture §9](docs/architecture.md#9-command-registry-pathcraft-engine-l5), "Where the data
comes from").

The desktop app needs a GPU driver (Vulkan, Metal or DX12; Mesa's lavapipe also works). On Linux
it loads the Wayland or X11 libraries at run time. On NixOS, run `nix-shell` first: `shell.nix`
provides rustup, cargo-deny and wasmtime and puts those libraries on `LD_LIBRARY_PATH`; the GPU
driver comes from the system (`hardware.graphics.enable = true;`).

The full check, `cargo xtask ci`, also needs cargo-deny and wasmtime. On other Linux machines,
including a cloud environment's setup script, `scripts/install-tools.sh` installs them pinned and
checksum-verified (into `~/.local/bin`, or the prefix given as its argument). On a Windows
machine, even a fresh one, `powershell -ExecutionPolicy Bypass -File scripts\install-tools.ps1`
sets up everything: the MSVC build tools (through winget), rustup and the pinned toolchain, and
the two tools (into `%LOCALAPPDATA%\pathcraft-tools\bin`, or `-Prefix <dir>`). Elsewhere, build them with
`cargo install --locked cargo-deny@0.20.2 wasmtime-cli@49.0.4`.

## Documents

| Document | Contents |
|---|---|
| [ROADMAP.md](ROADMAP.md) | One-page summary: stage, milestones and their state, what waits on the owner |
| [docs/architecture.md](docs/architecture.md) | Crate layers, job model, toolpath IR, posts, G-code parser, command registry, determinism, multi-axis design |
| [docs/oracle.md](docs/oracle.md) | The verifier: inputs, pipeline, tolerances, analytic tests, reference corpus (owner-owned) |
| [docs/gcode.md](docs/gcode.md) | Safe G-code output subset, cross-controller hazards, parser specification |
| [docs/control-protocol.md](docs/control-protocol.md) | The desktop app's control channel for agents: methods, token, limits, error codes |
| [docs/guide/](docs/guide/README.md) | For users: installing and the first start, from a part to a verified program in the app and the CLI, 2.5D, 3D, nesting, choosing a machine; every command line run as a test |
| [docs/agent-tutorial.md](docs/agent-tutorial.md) | For agents: from a part to verified G-code over `pathcraft-cli mcp`, every request replayed as a test |
| [docs/roadmap.md](docs/roadmap.md) | Stage gates, milestones M0–M7 with measurable exit criteria, blocking questions, open items |
| [AGENTS.md](AGENTS.md) | Rules for everyone, human or AI agent, who changes this repository |
| [docs/workflow.md](docs/workflow.md) | How to carry out the procedures AGENTS.md names: owner questions, companion repositories, worktrees, Claude Code settings |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Licence terms for contributions, clean-room statement |

The docs describe the current design. The history of how it got there is in the git log. The
research behind the design (papers, controller documentation, dependency licenses) is kept in a
private companion repository of research notes; each algorithm module names its sources in a
`//! Source:` note.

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
any additional terms or conditions. Commits need no sign-off; see
[CONTRIBUTING.md](CONTRIBUTING.md).
