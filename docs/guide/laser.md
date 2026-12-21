# Laser engraving and cutting

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

A laser module on a router burns a drawing into a sheet: its curves as lines, its closed regions
filled, or its outline cut through in several passes. The part is a **DXF or SVG drawing**, as
for [2.5D machining](2d.md), and the beam is focused at a fixed height, the sheet's top unless
you set another, or, for a laser line with `onto` (in a job file), on a 3D part's surface.

| Operation | In the app | `kind` in a job file | What it burns |
|---|---|---|---|
| Laser line | *Add laser line* | `laser_line` | Along the curves, open or closed, on centre: once to engrave, in passes to cut |
| Laser fill | *Add laser fill* | `laser_fill` | The inside of the closed regions, with parallel raster lines |

In the app they are under *Add laser* on the *Toolpaths* tab.

## What a laser job needs

- **A machine with a laser.** Its machine file has a `laser` with the S value of full power,
  as the controller is set up (GRBL's `$30`): `"laser": { "s_full": 1000 }`. The library's
  `generic-grbl-dc-laser-400x400` and `generic-grbl-vfd-laser-800x800` carry a laser module.
  Only GRBL 1.1 writes laser programs; a LinuxCNC machine refuses laser operations.
- **A laser in the job.** Lasers are listed in `lasers`, beside `tools`, with the spot's
  diameter and the distance from the head to the focus. An operation's `tool` names it:

  ```json
  { "id": "diode", "laser": { "name": "5 W diode", "spot_d": 0.2, "focus_distance": 20 } }
  ```

- **A setup of its own.** A setup's operations are all laser operations with one laser, or all
  spindle operations: the controller runs the program in one mode, and GRBL's laser mode must
  be off for a spindle.

Every laser operation has a `power`, a fraction of the machine's full power (0.5 is half). Its
`feeds` are the burning feed (`cut`) and the feed of the focus steps (`plunge`); `rpm` is 0,
since a laser has no spindle speed. A spindle's fields (a bottom, a step down, an allowance, an
entry, leads) are refused, never ignored.

## A tag, engraved, filled and cut out

The built-in example `35-laser-tag` burns an 80 × 50 mm tag from 3 mm plywood: a wave engraved,
a ring filled, and the outline and a hanging hole cut through.

```sh
pathcraft-cli run builtin:examples/35-laser-tag/job.json -o tag.nc
```

```json output
{
  "ok": true,
  "value": {
    "files": [{ "name": "laser", "path": "tag.nc" }],
    "ops": [{ "op": "wave", "file": 0 }, { "op": "ring", "file": 0 }, { "op": "cut", "file": 0 }],
    "report": { "pass": true, "metrics": { "laser_coverage_pct": 100 } }
  }
}
```

### Laser line

```json
{ "id": "cut", "tool": "diode",
  "kind": { "laser_line": { "power": 0.9, "passes": 3, "focus_step": 1 } },
  "geometry": { "part": "drawing", "select": { "curves": [1, 0] } },
  "feeds": { "rpm": 0, "cut": 300, "plunge": 300 } }
```

The beam follows each curve on its centre, open curves in the direction they are drawn and
closed ones from their first vertex. `passes` burns each curve that often (default 1), with the
focus lowered `focus_step` after each, so the focus follows the cut into the sheet; a closed
curve's passes are one loop, stepped down at the beam off.

### Laser fill

```json
{ "id": "ring", "tool": "diode",
  "kind": { "laser_fill": { "power": 0.35, "angle": 45, "overscan": 1.5 } },
  "geometry": { "part": "drawing", "select": { "curves": [2, 3] } },
  "feeds": { "rpm": 0, "cut": 2500, "plunge": 300 } }
```

Parallel lines `spacing` apart cover the regions (a curve inside another is a hole), back and
forth at `angle` from X. The default spacing, half the spot, burns every point; lines wider
apart than the spot leave unburnt strips, and the run warns. Each line runs `overscan` (default
2 mm) past the region at both ends with the beam off, so the head is at speed where it burns.
Open curves are not filled, and the run says how many.

## What the program does, and what you set on the machine

The program's header names the settings the controller needs:

```text
(Laser mode: set $32=1 and $30=12000 before running)
(Fit the laser, then set Z zero at its focus before running)
```

Set GRBL's laser mode (`$32=1`) and its full-power value (`$30`) to these before you run it, and
back to `$32=0` before you mill again. Zero Z with the laser's focus on the sheet's top. The
program uses dynamic power (`M4`), so the beam is dark wherever the machine stands still, sets
the power with `S` where a burn starts or its power changes, turns the beam off with `S0` before every rapid and
`M5` at the end, and has no spindle, coolant or tool-change words.

The verifier judges the program as a laser's: the beam off on every rapid and at the end, every
power within the machine's and the laser's range, the head clear of the sheet and the clamps,
and every burning move on the drawing. Its report gives how much of the drawing the beam burns
(`laser_coverage_pct`) and how far a burn strays from it (`laser_off_track_mm`).
