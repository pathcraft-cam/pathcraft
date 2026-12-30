# Choosing a machine and controller

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

Every job names a machine. The machine definition tells PathCraft three things it cannot
guess: how far each axis travels and how fast it may go, what the spindle can do, and which
**controller** reads the program. The controller decides the dialect of G-code that is
written, and the verifier reads the program back the way that controller would.

## The machine library

PathCraft carries a library of generic machines: none is a product, each stands for a common
kind of desktop machine. Choose the one closest to yours by controller, size and spindle, then
check its numbers against your machine.

```sh
pathcraft-cli call machine.list
```

```json output
{
  "ok": true,
  "value": [
    { "id": "generic-grbl-300x300", "dialect": "grbl-1.1", "source": "builtin:machines/generic-grbl-300x300.json" },
    { "id": "generic-grbl-dc-300x180", "dialect": "grbl-1.1" },
    { "id": "generic-grbl-dc-laser-400x400", "dialect": "grbl-1.1" },
    { "id": "generic-grbl-trim-600x600", "dialect": "grbl-1.1" },
    { "id": "generic-grbl-vfd-1000x1000", "dialect": "grbl-1.1" },
    { "id": "generic-grbl-vfd-laser-800x800", "dialect": "grbl-1.1" },
    { "id": "generic-linuxcnc-400x300", "dialect": "linuxcnc" },
    { "id": "generic-linuxcnc-4axis-400x300", "dialect": "linuxcnc" },
    { "id": "generic-linuxcnc-mill-250x150", "dialect": "linuxcnc" },
    { "id": "generic-linuxcnc-mill-400x200", "dialect": "linuxcnc" },
    { "id": "generic-linuxcnc-vfd-600x900", "dialect": "linuxcnc" }
  ]
}
```

| Machine | Controller | Travel X × Y × Z (mm) | Spindle |
|---|---|---|---|
| [generic-grbl-300x300](../../machines/generic-grbl-300x300.json) | GRBL 1.1 | 300 × 300 × 80 | 8000 to 24000 rpm |
| [generic-grbl-dc-300x180](../../machines/generic-grbl-dc-300x180.json) | GRBL 1.1 | 300 × 180 × 45 | DC spindle, up to 10000 rpm |
| [generic-grbl-dc-laser-400x400](../../machines/generic-grbl-dc-laser-400x400.json) | GRBL 1.1 | 400 × 400 × 60 | DC spindle, up to 12000 rpm, and a laser module |
| [generic-grbl-trim-600x600](../../machines/generic-grbl-trim-600x600.json) | GRBL 1.1 | 600 × 600 × 90 | Trim router, speed set on its dial |
| [generic-grbl-vfd-1000x1000](../../machines/generic-grbl-vfd-1000x1000.json) | GRBL 1.1 | 1000 × 1000 × 120 | 2.2 kW on a VFD, 6000 to 24000 rpm |
| [generic-grbl-vfd-laser-800x800](../../machines/generic-grbl-vfd-laser-800x800.json) | GRBL 1.1 | 800 × 800 × 100 | 0.8 kW on a VFD, 8000 to 24000 rpm, and a laser module |
| [generic-linuxcnc-400x300](../../machines/generic-linuxcnc-400x300.json) | LinuxCNC | 400 × 300 × 120 | 1000 to 24000 rpm |
| [generic-linuxcnc-4axis-400x300](../../machines/generic-linuxcnc-4axis-400x300.json) | LinuxCNC | 400 × 300 × 120, A continuous | 1000 to 24000 rpm, a rotary A axis along X |
| [generic-linuxcnc-mill-250x150](../../machines/generic-linuxcnc-mill-250x150.json) | LinuxCNC | 250 × 150 × 200 | Bench mill, 200 to 5000 rpm |
| [generic-linuxcnc-mill-400x200](../../machines/generic-linuxcnc-mill-400x200.json) | LinuxCNC | 400 × 200 × 280 | Bench mill, 100 to 4000 rpm |
| [generic-linuxcnc-vfd-600x900](../../machines/generic-linuxcnc-vfd-600x900.json) | LinuxCNC | 600 × 900 × 150 | 1.5 kW on a VFD, 6000 to 24000 rpm |

Each machine's page gives all its values and notes. The laser modules are described in the
definitions; [Laser engraving and cutting](laser.md) burns with them.

**In the app,** select *Machine* in the job tree. Its editor, *Machine and controller*, lists
the library; the status bar at the bottom always shows the job's machine and dialect.
*Preferences…* on the *Job* tab sets the *Default machine* for new jobs. *Machine library…*
opens the library's window, where [a machine of your own](#your-own-machine) is made.

**In a job file,** the machine is named by its id:

```json
{ "machine": { "ref": { "id": "generic-linuxcnc-400x300" } } }
```

## What the machine changes

- **The dialect.** The same job gives different program text for GRBL and for LinuxCNC:
  number formats, the modes set in the preamble, the longest line the controller takes.
- **Travel.** A job whose moves would leave the machine's travel is refused, with the axis
  and the operation named.
- **Feed limits.** A feed above what the machine allows is limited, and the run says so.
- **Spindle.** A speed outside the spindle's range is an error. On a machine whose spindle
  is only switched (the trim router), set the dial to the speed the program's header names.
- **Tool changes.** Every machine of the library changes tools by hand, so a job with several
  tools becomes one program file per tool. Each file sets everything it needs itself; load the
  tool it names, set Z zero for that tool, and run it.

The built-in example `16-linuxcnc-plate` is a job for a LinuxCNC mill:

```sh
pathcraft-cli run builtin:examples/16-linuxcnc-plate/job.json -o plate.ngc
```

```json output
{ "ok": true, "value": { "dialect": "linuxcnc", "files": [{ "path": "plate.ngc" }], "report": { "pass": true } } }
```

## The controllers

| Controller | Dialect id | Notes |
|---|---|---|
| GRBL 1.1 | `grbl-1.1` | The firmware of most hobby routers. It has no tool change command, so a tool change is always a new file. |
| LinuxCNC | `linuxcnc` | PC-based control for mills and routers. |
| FluidNC | `fluidnc` | ESP32-based control. The machine file states the controller's arc tolerance (`controller.arc_tolerance_mm`), without which nothing is written; no laser programs. |

The dialect pages of this site list what each one writes: units, decimals, arcs, comments and
the longest line. A controller that is not in the list has no dialect; do not run a
program written for another controller on it, because the verifier has checked the program as
the named controller reads it.

## Your own machine

**In the app,** open *Machine library…* from the *Machine* node of a job, select the library
machine closest to yours and choose *Duplicate machine* (or *New machine* to start with
nothing filled in). Give it an id and a name of its own and enter your machine's values; each
is checked as you leave its field, and a problem stands beside it. *Apply library machine*
stores the machine in `machines/` of your configuration directory, and every job can name
it from then on. A machine with a rotary axis gets it from *Add rotary axis A*. To change a
machine for one job only, choose *Edit machine in the job* in the *Machine* node: the job then
carries its own machine. *Remove machine* takes a machine of your own out of the library; its
file is renamed to `<file>.removed`, not deleted.

**As a file,** start from the library machine closest to yours. Copy its file (each machine's
page shows it), give it an `id` and a `name` of its own and enter your machine's values. The
fields are in the [machine format](../../schemas/pathcraft.machine-1.json). The ones to get
right:

- `axes`: for each axis its travel (`min`, `max`, in machine coordinates), its highest feed
  (`max_feed`, mm/min) and acceleration (`max_accel`, mm/s²);
- `feeds`: the highest cutting and plunging feed;
- `spindle`: its speed range and whether the controller sets the speed (`pwm`) or only
  switches it (`on_off`);
- `controller.dialect`: one of the dialect ids above;
- `controller.arc_tolerance_mm` on GRBL: the arc tolerance `$12` of your controller (0.002 mm
  unless you changed it). GRBL cuts an arc as short lines within it, which the program cannot
  show, so the verifier blocks arcs on a GRBL machine that does not state it.

Save this as `machines/my-router.json` in the directory you work in:

```json file=machines/my-router.json
{
  "schema": "pathcraft.machine/1",
  "id": "my-router",
  "name": "My router 400x300",
  "notes": "Measured on my machine.",
  "axes": [
    { "kind": "linear", "name": "X", "dir": [1, 0, 0], "min": 0, "max": 400, "max_feed": 4000, "max_accel": 400 },
    { "kind": "linear", "name": "Y", "dir": [0, 1, 0], "min": 0, "max": 300, "max_feed": 4000, "max_accel": 400 },
    { "kind": "linear", "name": "Z", "dir": [0, 0, 1], "min": -70, "max": 0, "max_feed": 800, "max_accel": 150 }
  ],
  "kinematics": { "part_side": [], "tool_side": ["X", "Y", "Z"] },
  "feeds": { "max_cut": 3000, "max_plunge": 600, "rapid_estimate": 4000 },
  "spindle": { "control": "pwm", "min_rpm": 8000, "max_rpm": 24000, "directions": ["cw"], "spinup_s": 3.0 },
  "tool_change": { "type": "manual", "procedure": "split_files" },
  "controller": { "dialect": "grbl-1.1", "arc_tolerance_mm": 0.002, "overrides": {} }
}
```

`--machines` names a directory of machine files for one command:

```sh
pathcraft-cli --machines machines call machine.list
```

```json output
{
  "ok": true,
  "value": ["…", { "id": "my-router", "name": "My router 400x300", "dialect": "grbl-1.1", "source": "machines/my-router.json" }]
}
```

To have a machine in every job and in the app, put its file in `machines/` of your
configuration directory ([where that is](install.md#where-your-settings-live)). A machine id
is looked up in `--machines` (or `PATHCRAFT_MACHINES`) first, then in the configuration
directory, then in the built-in library, so a machine of your own with a library machine's id
replaces it; `machine.list` shows each machine's `source` and what it hides. A file with a
mistake is reported when the program starts and left out.

A job can also carry its machine inside it (`"machine": { "inline": { … } }` with the whole
definition), which makes a job file complete for someone who does not have your machine file.
