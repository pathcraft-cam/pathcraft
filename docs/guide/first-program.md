# From a part to a verified program

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

A program comes from a **job**: the machine, the tools, the parts, and one or more **setups**.
A setup is one clamping of the stock, with the stock's size, the program's zero (the origin you
touch off at) and the operations that cut. PathCraft generates the toolpaths of a setup, writes
them as G-code for the machine's controller, and replays that G-code in its verifier against
the part, the stock, the clamps and the machine. Only a program the verifier passes is written
to a file. There is no switch to skip that.

This page goes through it once with a small example: a pocket of 60 × 40 mm, 4 mm deep, in an
aluminium plate of 80 × 60 × 15 mm, from a DXF drawing, cut with a 6 mm end mill. The desktop
app and the command line do the same things with the same commands, so use either, or both on
the same job file.

## In the desktop app

### Look at the finished example first

On the start screen, the group *Examples* lists the built-in jobs. Open `07-pocket-rect`: the
3D view shows the plate and the drawing. Press *Calculate all* in the program bar under the 3D
view. The toolpath appears, the bar says the verdict, the *Verify* tab at the bottom reports the
verification, and *Simulate* in the bar plays the program back on the verifier's stock. Turn the view by dragging it, or
with the cube in its top left corner: a click on a face, an edge or a corner looks from there,
its arrows turn the view by 90°, and its *View options* menu fits everything (F) or what you
selected. The examples are read-only: *Save as…* keeps a copy of your own.

### Build the job yourself

1. **Start.** Press *Import a part…* on the start screen and choose your file: an STL, 3MF or
   STEP solid, or a DXF or SVG drawing. That starts a job named after the file. You can also
   drop the file onto the window. A DXF, SVG, STEP or 3MF file states its units. An STL does
   not and is read in millimetres; if the part comes out 25.4 times too small, select it in
   the job tree and change *Units in file*.
2. **Machine.** A new job is for the *Default machine* of *Preferences…* (at first the library's first). Select *Machine* in the job
   tree on the left to choose yours ([Choosing a machine and controller](machines.md)).
3. **Stock and origin.** Press *Choose the stock and origin*. Under *Stock and material*, give
   the stock as a *Size* with the part's place in it, or press *Fit to part* to take the
   part's box plus the *Fit margin* on every side, and choose the *Material*. Under *Origin*, click the corner of the stock where you will touch off, or
   the middle of its top. Confirm with *Add the properties*.
4. **Tool.** On the ribbon's *Job* tab, press *Add tool*. Enter the cutter and its lengths and
   confirm with *Add the tool*, or press *From your tool library…*, which opens your tool
   library, and copy one into the job with *Add to job*. A tool taken from a library stays
   linked to it: the job keeps its own copy, a change you apply to it in the job also changes
   the library's tool, and *Detach from library* in the tool's inspector makes it the job's
   alone. A fresh installation's library holds demo tools; their feeds are starting values to
   check against your tool maker's figures.
5. **Operation.** On the *Toolpaths* tab, *Add 2D* and *Add 3D* list the operations. For the
   example choose *Add pocket*, pick the tool, set the depth, check the feeds (they start from the tool's preset for the
   stock's material, where it has one), and confirm with
   *Add the operation*. The [2.5D](2d.md) and [3D](3d.md) pages say what each operation does.
6. **Calculate.** Press *Calculate all* in the program bar under the 3D view (*Calculate setup*
   calculates the selected setup alone once a job has two). This generates the toolpaths,
   writes the G-code and verifies it, in one step; the bar then says the verdict.
7. **Read the verification.** The *Verify* tab lists what the verifier found, in three groups.
   A blocking finding (a gouge into the part, a collision with a clamp) means no program is
   written. *Locate* shows where a finding is. Fix the
   job where the finding points, never the G-code, and calculate again. A warning (material
   left where the tool cannot reach, for example) comes with a program that passed; read each
   one and *Acknowledge* it when it is what you expect.
8. **Simulate.** *Simulate* plays the program back step by step; the timeline is split by
   operation. The *G-code* tab shows the program text.
9. **Export.** In the program bar, press *Export G-code…* and choose a file. The button is
   offered once the program is calculated, and locked while it failed verification. A machine without a tool changer gets
   one file per tool, named in running order (`plate.T1.nc`, `plate.T2.nc`); load the tool a
   file names, set its Z zero, then run the file.
10. **Save.** *Save as…* writes the job as a `.pcjob.json` file. It is the same file the
    command line reads.

*Undo* and *Redo* on the *Job* tab step through every change of the job. The next step is
always listed as a to-do in the job tree; its button, *Import part…* on the ribbon or
*Calculate all* and *Export G-code…* in the program bar, is highlighted.

## On the command line

The command line works on job files. Write one in a text editor (the
[job format](../../schemas/pathcraft.job-1.json) lists every field), or build the job in the
app and save it.

### 1. Check the part

`import` reads a part file and reports what it found. Look at the bounding box: it is how you
catch a file in the wrong units. The `sha256` goes into the job, so a later run notices when
the part file has changed.

```sh
pathcraft-cli import builtin:examples/07-pocket-rect/part.dxf
```

```json output
{
  "ok": true,
  "diagnostics": [{ "severity": "info", "code": "bounding_box", "message": "…bounding box (0, 0) to (60, 40) mm, size 60 x 40 mm" }],
  "value": {
    "format": "dxf",
    "units_in_file": "mm",
    "curves": 1,
    "bbox": { "min": [0, 0, 0], "max": [60, 40, 0], "size": [60, 40, 0] },
    "sha256": "3fc5f776f4a03c278cc73d6ae5372b418f6e6c5218184d81ce5dfa08b9161773"
  }
}
```

For an STL in inches, add `--inch`.

### 2. Write the job

Save this as `job.json`. A part's `path` is relative to the job file; here it names the
built-in example's drawing, so the job runs as it stands. The part's `transform` moves the
drawing 10 mm in from the stock's corner and up to the stock's top; the origin is the stock's
top front left corner, so depths are negative Z.

```json file=job.json
{
  "schema": "pathcraft.job/1",
  "meta": { "name": "pocket" },
  "machine": { "ref": { "id": "generic-grbl-300x300" } },
  "tools": [
    {
      "id": "flat6",
      "tool": {
        "number": 1, "name": "6 mm flat", "cutter": { "kind": "flat", "d": 6 },
        "flute_length": 20, "shank_d": 6, "stickout": 30, "gauge_length": 70,
        "flutes": 2, "center_cutting": true
      }
    }
  ],
  "parts": [
    {
      "id": "plate",
      "source": {
        "path": "builtin:examples/07-pocket-rect/part.dxf",
        "sha256": "3fc5f776f4a03c278cc73d6ae5372b418f6e6c5218184d81ce5dfa08b9161773",
        "format": "dxf"
      },
      "transform": [[1, 0, 0, 10], [0, 1, 0, 10], [0, 0, 1, 15]]
    }
  ],
  "setups": [
    {
      "id": "top",
      "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [80, 60, 15] } }, "material": "aluminium" },
      "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
      "operations": [
        {
          "id": "pocket", "tool": "flat6", "kind": { "pocket": {} },
          "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
          "heights": { "bottom": -4, "step_down": 2 },
          "linking": { "entry": { "helix": { "r": 2, "angle": 3 } } }
        }
      ]
    }
  ]
}
```

### 3. Validate it

`validate` checks the file against the format and reports every problem with its place in the
file (a JSON pointer such as `/setups/0/operations/0/feeds`).

```sh
pathcraft-cli validate job.json
```

```json output
{ "ok": true, "diagnostics": [], "value": { "machine": "generic-grbl-300x300", "tools": 1, "parts": 1, "setups": 1, "operations": 1 } }
```

### 4. Generate, verify and write the program

`run` does the whole pipeline and writes the program only if the verifier passes it.

```sh
pathcraft-cli run job.json -o pocket.nc
```

```json output
{
  "ok": true,
  "diagnostics": ["…"],
  "value": {
    "dialect": "grbl-1.1",
    "files": [{ "name": "T1", "path": "pocket.nc", "tool": 1, "lines": 167 }],
    "ops": [{ "op": "pocket", "file": 0, "first": 9, "last": 165 }],
    "report": {
      "pass": true,
      "counts": {},
      "findings": [],
      "metrics": { "coverage_pct": 100, "max_gouge_mm": 0, "max_leftover_mm": 0 }
    },
    "cycle_time": { "total_s": "…" }
  }
}
```

Read the answer before the file goes to the machine:

- `diagnostics` holds the warnings and notes of the run. A warning names what was left out or
  could not be reached, with its place.
- `report.pass` is true, or the command would have failed with `verification_failed`, every
  finding among the diagnostics, and no file. `report.counts` counts the findings by kind;
  `report.metrics` gives the deepest gouge and the highest leftover the verifier measured.
- `ops` says which lines of which file belong to which operation.
- `cycle_time.total_s` estimates the run time on the job's machine, in seconds.

The program starts by setting everything it relies on (units, plane, absolute mode), so it
does not depend on what the controller was left in:

```text
(PathCraft job: pocket)
(Tool T1: 6 mm flat)
(Load this tool, then set Z zero for it before running)
G21
G17 G90 G91.1 G94
G40 G80 G49
G54
G0 Z5
M3 S18000
```

Without `-o`, `run` writes nothing and returns the program text in the answer. `generate`
stops after the toolpaths, when you only want their lengths and warnings:

```sh
pathcraft-cli generate job.json
```

```json output
{ "ok": true, "value": { "setup": "top", "safe_z": 5, "operations": [{ "op": "pocket", "rapids": "…", "feeds": "…" }] } }
```

### 5. Verify a file again

`verify` checks G-code files against a job: a program PathCraft wrote, one you edited by hand,
or one from another program. Run it whenever a file and a job may have drifted apart.

```sh
pathcraft-cli verify pocket.nc --job job.json
```

```json output
{ "ok": true, "value": { "pass": true, "report": { "counts": {} } } }
```

A failed verification is exit code 1 and `pass: false`, with every finding and the line of the
file it is on. Here the same program is held against another job, the built-in example with a
pocket only 3 mm deep at that place:

```sh exit=1
pathcraft-cli verify pocket.nc --job builtin:examples/12-nested-pockets/job.json
```

```json output
{
  "ok": true,
  "diagnostics": ["…", { "severity": "error", "code": "gouge", "location": { "kind": "file", "path": "pocket.nc", "line": "…" }, "message": "…" }, "…"],
  "value": { "pass": false, "report": { "pass": false, "counts": { "gouge": "…" } } }
}
```

### 6. Look at the result

`render` draws the stock as the verifier leaves it, seen from above, as a PNG:

```sh
pathcraft-cli render job.json -o pocket.png --size 400
```

```json output
{ "ok": true, "value": { "path": "pocket.png", "width": 400, "pass": true } }
```

## What the subcommands are

Each subcommand is one command of the registry the app uses too: `validate` is `job.validate`,
`import` is `part.import`, `generate` is `toolpath.generate`, `run` is `job.run`, `verify` is
`gcode.verify`, `render` is `sim.render_png`, `nest` is `job.nest`. Any other command runs by its id with its
parameters as JSON, for example the tool library's demo tools:

```sh
pathcraft-cli call tools.load
```

Commands that edit the job open in a session (`job.open`, `op.add`, `job.undo`) keep that
session only for one call on the command line. They are for the app and for agents, which hold
a session: see the [agent tutorial](../agent-tutorial.md).
