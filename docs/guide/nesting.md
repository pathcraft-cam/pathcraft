# Nesting

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

Nesting packs copies of a setup's parts onto its stock: several parts, several copies of
each, on one sheet. PathCraft places the copies, stores each copy's place in the job, and the
operations of a part then cut every copy of it. The verifier checks the whole sheet, every
copy against its neighbours.

What the packing keeps to:

- Copies stay at least the **separation** apart: by default the diameter of the largest tool
  that cuts them plus the setup's **gap**, so the tool passes between two parts and leaves the
  gap standing.
- They stay that far from every clamp, keep-out area and flaw of the stock that the setup
  declares.
- A part turns only by the angles it is allowed, by default the quarter turns. Give one angle
  for material with a grain.
- The stock is a box. Drawings are placed by their outline, solids by their silhouette from
  above.

The search is random but repeatable: the same job nests the same way every time, on every
computer. A seed and the number of attempts are parameters; they matter when a tight sheet
does not fit at the first try.

## In the app

With the parts imported, the stock chosen and the operations added, press *Nest parts…* on the
ribbon's *Geometry* tab. Enter the copies of each part, change the turns or the *Gap (mm)* if
needed, and press *Nest the parts*. The copies appear on the stock in the 3D view. Nesting is
one step for *Undo*. Then *Calculate all* as usual.

The built-in example `21-nest-sheet` on the start screen is a nested sheet with three copies
each of a DXF plate, an SVG tab and an STL block.

## On the command line

Save this as `sheet.json`: a 160 × 110 × 6 mm sheet, two drawings from the built-in example,
and a profile operation for each that cuts 4 mm deep around the part and inside its hole. Each
part lies at the stock's corner until it is nested.

```json file=sheet.json
{
  "schema": "pathcraft.job/1",
  "meta": { "name": "sheet" },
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
        "path": "builtin:examples/21-nest-sheet/part.dxf",
        "sha256": "543ce59ad9c297a80602a9cf234ee399b8a991228b1436ba37b0834a7a0ed670",
        "format": "dxf"
      },
      "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 6]]
    },
    {
      "id": "tab",
      "source": {
        "path": "builtin:examples/21-nest-sheet/part.svg",
        "sha256": "13616cb3c49142a69fa44bcc5dbb01bf59d9edb2923355d2e583621e0f8eace2",
        "format": "svg"
      },
      "transform": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 6]]
    }
  ],
  "setups": [
    {
      "id": "top",
      "stock": { "shape": { "box": { "min": [0, 0, 0], "max": [160, 110, 6] } }, "material": "aluminium" },
      "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
      "operations": [
        {
          "id": "profile-plate", "tool": "flat6", "kind": { "profile": {} },
          "geometry": { "part": "plate" },
          "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
          "heights": { "bottom": -4, "step_down": 2 }
        },
        {
          "id": "profile-tab", "tool": "flat6", "kind": { "profile": {} },
          "geometry": { "part": "tab" },
          "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
          "heights": { "bottom": -4, "step_down": 2 }
        }
      ]
    }
  ]
}
```

The nesting command is `job.nest`. Its parameters go in a file, `nest.json`: four plates and
three tabs, with a gap of 2 mm.

```json file=nest.json
{
  "path": "sheet.json",
  "gap": 2,
  "parts": [
    { "part": "plate", "copies": 4 },
    { "part": "tab", "copies": 3 }
  ]
}
```

```sh
pathcraft-cli call job.nest @nest.json
```

```json output
{
  "ok": true,
  "value": {
    "setup": "top",
    "tool_diameter": 6,
    "gap": 2,
    "separation": 8,
    "min_gap": "…",
    "instances": [
      { "id": "plate-1", "part": "plate", "placement": "…" },
      { "id": "plate-2", "part": "plate" },
      { "id": "plate-3", "part": "plate" },
      { "id": "plate-4", "part": "plate" },
      { "id": "tab-1", "part": "tab" },
      { "id": "tab-2", "part": "tab" },
      { "id": "tab-3", "part": "tab" }
    ],
    "job": { "schema": "pathcraft.job/1" }
  }
}
```

The answer names every copy with its place, the separation it used (6 mm tool plus 2 mm gap)
and `min_gap`, the smallest distance it measured between two copies. Without an
`output` the command writes nothing: the nested job comes back as `value.job`
(`pathcraft-cli nest` with `-o` writes it in one step). Save it as the job to run, here with
`jq` (or copy it out of the answer):

```sh
pathcraft-cli call job.nest @nest.json | jq .value.job > nested.json
pathcraft-cli run nested.json -o sheet.nc
```

```json output
{
  "ok": true,
  "value": {
    "files": [{ "path": "sheet.nc", "tool": 1 }],
    "report": { "pass": true, "metrics": { "max_gouge_mm": 0 } }
  }
}
```

In `nested.json` the setup has a `nesting` entry with the gap and the copies, each with an
offset and a turn. You can edit a placement by hand; `run` checks the layout again and warns
(`nest_layout`) where copies have come closer than the separation, and refuses the setup where
they come closer than the largest tool's diameter.

## Reading the result

- **`does_not_fit`** names the copies that found no place. Use a larger stock, fewer copies,
  more allowed turns or a smaller gap; for a sheet that is nearly full, raise `budget` (the
  number of attempts, 16 by default) or try another `seed`.
- **Leftover warnings on a sheet of drawings are expected.** For a drawing, the verifier
  derives the finished shape from the operations, and takes a profile to remove everything
  outside its part. On a sheet that is the uncut material between the parts, which it reports
  as `unexpected_leftover`. What matters here is that no copy is gouged: `max_gouge_mm` is 0
  and the report has no `gouge` finding.
- A solid that only lies on the sheet (a part with no operation) still counts as a neighbour
  that must not be cut.
- A part cannot be nested inside another part's hole.

Every parameter of the command is on the page of
[`job.nest`](../../schemas/commands.json).
