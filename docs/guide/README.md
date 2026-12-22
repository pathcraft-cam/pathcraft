# User guide

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

PathCraft turns a part into G-code for a CNC mill or router and writes a program only after its
verifier has replayed it against the part, the stock and the machine. This guide takes you from
installing it to a verified program, in the desktop app and on the command line.

| Page | What it covers |
|---|---|
| [Installing and the first start](install.md) | Getting a build for Windows, macOS or Linux, starting an unsigned build, where your settings live |
| [From a part to a verified program](first-program.md) | The whole path once, in the app and with `pathcraft-cli` |
| [2.5D machining](2d.md) | Drawings (DXF, SVG): facing, profile, pocket, adaptive clearing, drilling, engraving |
| [3D machining](3d.md) | Solids (STL, 3MF, STEP): Z-level roughing, raster finishing, waterline, rest machining |
| [Laser engraving and cutting](laser.md) | A laser module: a drawing's curves burnt, its regions filled, its outline cut out |
| [Nesting](nesting.md) | Copies of several parts packed onto one sheet |
| [Choosing a machine and controller](machines.md) | The machine library, your own machines, GRBL, LinuxCNC and FluidNC |

The reference behind the guide is generated from the program itself: every
[command](../../schemas/commands.json) with its parameters and errors, the
[job file](../../schemas/pathcraft.job-1.json), [machine file](../../schemas/pathcraft.machine-1.json)
and [tool library](../../schemas/pathcraft.tools-1.json) field by field, and the machines and
controller dialects. Agents that drive PathCraft over MCP start with the
[agent tutorial](../agent-tutorial.md).

## Before you cut

PathCraft checks the program against the model of your part, stock, tools, clamps and machine
that the job describes. It cannot check that the job describes your shop: that the stock is the
size you entered, that the origin is where you touched off, that the tool in the spindle is the
one the program names. The machines of the library are generic, and the demo tools' feeds are
starting values from handbooks, marked `demo`. Check both against your machine and your tool
maker's figures, and run a new program above the part first.

## How this guide shows things

A control of the desktop app is written like this: *Calculate all*. A test holds every such
label against the app, so the guide names the buttons the app has.

Command lines are for `pathcraft-cli`, in a terminal in a directory of your own. Every one on
these pages runs as a test (`user_guide.rs` in
[apps/pathcraft-cli/tests](../../apps/pathcraft-cli/tests)), block by block, in an empty
directory on a fresh installation, so you can type them as they stand. Where a page
says to save a file, save it under that name first. The commands need no part files of your
own: they use the examples built into the program, at `builtin:examples/<name>/`.

```sh
pathcraft-cli --version
```

Every other command prints JSON, and exits with 0 when it succeeded, 1 when the command failed
or a verification did not pass, and 2 when the command line itself was wrong. The answers are
shown abbreviated, and the test reads them the same way:

- an object shows only some of its fields;
- `"…"` stands for any value;
- a string with `…` in it stands for any string that has the other parts in that order;
- an array with `"…"` among its elements stands for any array that has the other elements in
  that order; an array without it has exactly the elements shown;
- numbers compare by value (`6` is `6.0`).

```sh
pathcraft-cli list
```

```json output
{
  "ok": true,
  "value": ["…", { "id": "job.run", "summary": "Generate, post and verify a setup; write the G-code only if the oracle passes it." }, "…"]
}
```

`pathcraft-cli describe <id>` gives one command's full reference, the same text as its page
here:

```sh
pathcraft-cli describe job.run
```

## What this guide does not cover

V-carving, engraved text, chamfering, thread milling and circuit boards (Gerber and drill
files) are in the app (*Add V-carving*, *Add chamfer*, *Add thread milling*) and the
[job format](../../schemas/pathcraft.job-1.json), but have no page here. Engraving a drawing's curves with a V-bit, an engraver or an end mill is in
[2D](2d.md#engraving). The tool library takes chamfer mills. A fourth axis is planned after version 1.0. The plan is the
[roadmap](../roadmap.md).
