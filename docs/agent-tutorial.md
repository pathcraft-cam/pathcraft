# Agent tutorial: from a part to verified G-code over MCP

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

This tutorial takes an agent from a part to a verified G-code file through PathCraft's MCP
server, `pathcraft-cli mcp`. It uses a built-in example (a 60 × 40 mm pocket in an aluminium
plate, from a DXF drawing), declares the clamp that holds the stock, lets the oracle find that
the program would cut into the clamp, fixes that, and writes the program. Every request below
is real: the test `agent_tutorial_replays_against_the_stdio_server`
([apps/pathcraft-cli/tests/agent_tutorial.rs](../apps/pathcraft-cli/tests/agent_tutorial.rs))
sends them in this order to the built server and checks each answer against the response shown
after it, so this page and the server cannot disagree.

How the server is built, and why its file access is confined, is in
[architecture §9](architecture.md#9-command-registry-pathcraft-engine-l5) ("MCP"). The
reference of every tool is `command_describe`, or the docs site's command pages.

## Starting the server

The server speaks JSON-RPC 2.0 on stdin and stdout, one message per line. An MCP host starts it
as a subprocess; the `--root` directories are the only places where the files a request
names are read and written (relative paths resolve against the first); the built-in examples
(`builtin:…`) are readable from anywhere, never writable, and the machine library and the tool
libraries come from the configuration directory (`machine_list`, `tools_list`):

```json
{ "mcpServers": { "pathcraft": { "command": "pathcraft-cli", "args": ["mcp", "--root", "/home/me/cam"] } } }
```

Without a `--root` every file read and write is refused, which is enough for exploring the
built-in examples but not for writing a program.

## Reading the messages

Requests are shown over several lines; send each as one line. Responses are abbreviated, and
the replay test reads them the same way:

- an object shows only some of its fields;
- `"…"` stands for any value;
- a string with `…` in it stands for any string that has the other parts in that order, so
  `"the oracle found … problem(s)"` matches the message whatever the count;
- an array with `"…"` among its elements stands for any array that has the other elements in
  that order, `"…"` standing for any number of elements; an array without it has exactly the
  elements shown;
- numbers compare by value (`6` is `6.0`).

A `tools/call` result carries the command's JSON as a string in `content[0].text`. Below it is
shown parsed. On success it is `{"value": …, "diagnostics": […]}`; on failure `isError` is true
and it is the error: `code`, `message`, `location` and `diagnostics`, every problem with where
it is (a JSON pointer into the job, a file and line, or a parameter).

## 1. Initialize and list the tools

Initialize first. The `instructions` say where the workspace roots are and name the built-in
examples.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "initialize",
  "params": {
    "protocolVersion": "2025-06-18",
    "capabilities": {},
    "clientInfo": { "name": "tutorial-agent", "version": "1.0" }
  }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "protocolVersion": "2025-06-18",
    "capabilities": { "tools": { "listChanged": false } },
    "serverInfo": { "name": "pathcraft", "title": "PathCraft" },
    "instructions": "PathCraft CAM commands, one tool per registry command; start with command_list. Files are read and written only inside the workspace roots: …. The built-in example jobs are readable, never writable, outside the roots: builtin:examples/<name>/job.json for 01-block, …, 07-pocket-rect, …"
  }
}
```

The `initialized` notification gets no answer.

```json mcp-request
{ "jsonrpc": "2.0", "method": "notifications/initialized" }
```

Each registry command is one tool, named after its id with `.` → `_`. A description says when
to call the tool, what it returns and what its errors mean; `readOnlyHint` marks the tools that
write no files, `destructiveHint` those that may.

```json mcp-request
{ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 2,
  "result": {
    "tools": [
      {
        "name": "command_describe",
        "description": "Describe a command: documentation, parameter and output schemas, examples.…",
        "inputSchema": { "type": "object", "required": ["id"] },
        "annotations": { "readOnlyHint": true, "openWorldHint": false }
      },
      "…",
      { "name": "job_open", "annotations": { "readOnlyHint": true } },
      "…",
      {
        "name": "job_run",
        "description": "Generate, post and verify a setup; write the G-code only if the oracle passes it.…Errors: `verification_failed`…",
        "annotations": { "readOnlyHint": false, "destructiveHint": true }
      },
      "…"
    ]
  }
}
```

## 2. Choose a machine

`machine_list` gives the machine library: the built-in machines, and the user's own, which hide a
built-in machine of the same id (`shadows` names the files hidden). Travel is in mm in machine coordinates. A job names its
machine by `id`; the example below uses `generic-grbl-300x300`, a GRBL 1.1 router.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 3,
  "method": "tools/call",
  "params": { "name": "machine_list", "arguments": {} }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 3,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": [
        {
          "id": "generic-grbl-300x300",
          "name": "Generic GRBL router 300x300",
          "dialect": "grbl-1.1",
          "axes": [
            { "name": "X", "kind": "linear", "min": 0, "max": 300 },
            { "name": "Y", "kind": "linear", "min": 0, "max": 300 },
            { "name": "Z", "kind": "linear", "min": -80, "max": 0 }
          ],
          "source": "builtin:machines/generic-grbl-300x300.json"
        },
        "…"
      ]
    } }]
  }
}
```

## 3. Open a job and look at its part

`job_open` opens a job in the session for editing. Here it is the built-in example
`07-pocket-rect`: an 80 × 60 × 15 mm aluminium plate, a 6 mm flat end mill, and one pocket
operation that clears the drawing's 60 × 40 mm rectangle 4 mm deep. The result is the job with
every default written out, so it also shows the ids and JSON pointers the edits below use.
To start from nothing instead, `job_new` takes a machine id.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 4,
  "method": "tools/call",
  "params": {
    "name": "job_open",
    "arguments": { "path": "builtin:examples/07-pocket-rect/job.json" }
  }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 4,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": {
        "path": "builtin:examples/07-pocket-rect/job.json",
        "modified": false,
        "job": {
          "machine": { "ref": { "id": "generic-grbl-300x300" } },
          "tools": [{ "id": "flat6", "tool": { "number": 1, "cutter": { "kind": "flat", "d": 6 } } }],
          "parts": [{
            "id": "plate",
            "source": { "path": "part.dxf", "format": "dxf" },
            "transform": [[1, 0, 0, 10], [0, 1, 0, 10], [0, 0, 1, 15]]
          }],
          "setups": [{
            "id": "top",
            "stock": { "material": "aluminium", "shape": { "box": { "min": [0, 0, 0], "max": [80, 60, 15] } } },
            "wcs": { "register": "G54", "origin": { "stock_corner": { "x": "min", "y": "min", "z": "top" } } },
            "operations": [{
              "id": "pocket",
              "tool": "flat6",
              "kind": { "pocket": { "stepover": 0.4, "pattern": "offset" } },
              "feeds": { "rpm": 18000, "cut": 1000, "plunge": 300 },
              "heights": { "bottom": -4, "step_down": 2 }
            }]
          }]
        }
      },
      "diagnostics": []
    } }]
  }
}
```

The part is a drawing placed by its `transform` 10 mm in from the stock's corner and on its top.
`part_import` reads a part file and reports its size: check it on every new part, since an STL
file has no units and an inch file read as mm is 25.4 times too small. Its `sha256` is what the
job's `/parts/<i>/source/sha256` holds; a part file that no longer matches it stops a run.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 5,
  "method": "tools/call",
  "params": {
    "name": "part_import",
    "arguments": { "path": "builtin:examples/07-pocket-rect/part.dxf" }
  }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 5,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": {
        "format": "dxf",
        "units_in_file": "mm",
        "curves": 1,
        "bbox": { "min": [0, 0, 0], "max": [60, 40, 0], "size": [60, 40, 0] },
        "sha256": "…"
      },
      "diagnostics": [{
        "severity": "info",
        "code": "bounding_box",
        "message": "…size 60 x 40 mm"
      }]
    } }]
  }
}
```

## 4. Inspect the operation, declare the clamp, validate

`toolpath_generate` plans every operation of the setup without posting or verifying it, a quick
check that each operation plans and how much it moves (lengths in mm). `session: true` takes the
job open in the session, with its unsaved edits. `safe_z` is the clearance plane above the
stock top, in the workpiece frame.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 6,
  "method": "tools/call",
  "params": { "name": "toolpath_generate", "arguments": { "session": true } }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 6,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": {
        "setup": "top",
        "safe_z": 5,
        "operations": [{ "op": "pocket", "chains": "…", "feed_length": "…", "rapid_length": "…" }]
      }
    } }]
  }
}
```

The plate is held by a strap clamp across its front edge. The oracle checks the program
against every fixture the setup declares, so declare it: a box in the job frame (here the
stock's own coordinates, mm), 20 mm wide, reaching 12 mm in from the edge and standing 3 mm
above the stock top. `job_edit` applies a JSON Patch; the whole job is validated, and an edit
that leaves it invalid changes nothing. Every edit is one undo step (`job_undo`).

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 7,
  "method": "tools/call",
  "params": {
    "name": "job_edit",
    "arguments": {
      "patch": [{
        "op": "add",
        "path": "/setups/0/fixtures",
        "value": [{ "name": "front clamp", "shape": { "box": { "min": [30, -5, 15], "max": [50, 12, 18] } } }]
      }]
    }
  }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 7,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": { "changed": ["/setups/0/fixtures"], "modified": true, "undo": 1, "redo": 0 }
    } }]
  }
}
```

`job_validate` checks the whole job and reads no part files; on failure its error is
`invalid_job` with every problem located by a JSON pointer.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 8,
  "method": "tools/call",
  "params": { "name": "job_validate", "arguments": { "session": true } }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 8,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": { "machine": "generic-grbl-300x300", "tools": 1, "parts": 1, "setups": 1, "operations": 1 },
      "diagnostics": []
    } }]
  }
}
```

## 5. Run, and read the oracle's verdict

`job_run` plans the operations, posts the program for the machine's controller and runs the
oracle on the posted text. Without `output` it writes nothing and returns the text. When the
oracle finds a problem of severity `block`, the run fails with `verification_failed`, nothing is
written, and every finding is a diagnostic with its code, message, file and line. There is no
way to skip the verification.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 9,
  "method": "tools/call",
  "params": { "name": "job_run", "arguments": { "session": true } }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 9,
  "result": {
    "isError": true,
    "content": [{ "type": "text", "text": {
      "code": "verification_failed",
      "message": "the oracle found … blocking problem(s); no file was written",
      "location": { "kind": "file", "path": "T1", "line": "…" },
      "diagnostics": [
        {
          "severity": "error",
          "code": "fixture_contact",
          "message": "… move: the cutter reaches … mm below the top of fixture 0 (front clamp)",
          "location": { "kind": "file", "path": "T1", "line": "…" }
        },
        "…"
      ]
    } }]
  }
}
```

The program would cut into the clamp: the pocket's outer ring passes under it. `T1` is the
program's file for tool 1; `sim_render_png` draws the oracle's stock of the failing program and
returns its `ops`, the lines each operation wrote, to tell which operation a line belongs to.

## 6. Fix the finding

Fix the job, never the G-code. Here the clamp can grip less of the plate: reaching 6 mm in
instead of 12, it stays 4 mm clear of the pocket, whose wall is 10 mm in. (Changing the
operation would do too: a smaller pocket, or another tool.) `job_edit` replaces the one number.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 10,
  "method": "tools/call",
  "params": {
    "name": "job_edit",
    "arguments": {
      "patch": [{ "op": "replace", "path": "/setups/0/fixtures/0/shape/box/max/1", "value": 6 }]
    }
  }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 10,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": { "changed": ["/setups/0/fixtures/0/shape/box/max/1"], "modified": true, "undo": 2 }
    } }]
  }
}
```

## 7. Export the program and check the file

With `output`, `job_run` writes the program once the oracle passes it, atomically, inside the
workspace root. The posts write one file per tool (`out.T1.nc`, …; [gcode.md](gcode.md) §1,
"Tool changes"), and a program of one file goes to `output` itself; this job has one tool, so
one file. `report.pass` is true and `report.findings` lists what the oracle
reports below `block` (here nothing); `ops` gives each operation's lines and `cycle_time` the
estimated run time in seconds.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 11,
  "method": "tools/call",
  "params": { "name": "job_run", "arguments": { "session": true, "output": "pocket.nc" } }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 11,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": {
        "setup": "top",
        "dialect": "grbl-1.1",
        "files": [{ "name": "T1", "tool": 1, "path": "pocket.nc", "lines": "…", "sha256": "…" }],
        "report": { "pass": true, "findings": [] },
        "ops": [{ "op": "pocket", "file": 0, "first": "…", "last": "…" }],
        "cycle_time": { "total_s": "…" }
      }
    } }]
  }
}
```

`gcode_verify` runs the same oracle on files as they are, so it checks the written file, or one
edited by hand or written by another program, before it goes to the machine. A failed
verification is its result (`pass: false`), not an error.

```json mcp-request
{
  "jsonrpc": "2.0",
  "id": 12,
  "method": "tools/call",
  "params": { "name": "gcode_verify", "arguments": { "session": true, "gcode": ["pocket.nc"] } }
}
```

```json mcp-response
{
  "jsonrpc": "2.0",
  "id": 12,
  "result": {
    "isError": false,
    "content": [{ "type": "text", "text": {
      "value": {
        "pass": true,
        "report": { "pass": true, "findings": [] },
        "ops": [{ "op": "pocket" }]
      }
    } }]
  }
}
```

`pocket.nc` is ready for the machine: load the 6 mm end mill, set the WCS zero at the stock's
front-left top corner (`G54`, as the setup's `wcs` says), and run it.

## Where to go from here

- `job_save` keeps the edited job. A built-in example cannot be saved over; save it under the
  root with a `path`. `job_save` names each part file relative to the job file it writes; a
  built-in example's part keeps its `builtin:` path, which `part_paths_relative` points out.
- `op_add` and `op_update` add and change operations; `op_region` shows the area an operation
  on a drawing would cut before it is planned; `view_scene` and `sim_stock` give what the
  desktop app's 3D view and playback draw.
- An error is never a crash: its `code` says what kind of problem it is, its `location` and
  `diagnostics` say where, and each tool's description says what to do about the codes it
  returns. A command that ran into an internal error returns `internal_panic`, writes nothing,
  and the server keeps the open job ([architecture §13](architecture.md#13-error-handling-and-safety-mechanics)).
