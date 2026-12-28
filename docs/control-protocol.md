# Control channel protocol

> **Last reviewed:** 2026-12-18 (M2 and M3 close)

The desktop app's control channel lets an agent drive and look at the running app: run a
registry command as if the user had clicked it, read what the UI shows, and take a screenshot.
It complements the MCP server
([architecture §9](architecture.md#9-command-registry-pathcraft-engine-l5)), which runs the same
commands without a window. Code: `apps/pathcraft/src/control.rs` (the socket and the protocol)
and `crates/ui-egui/src/control.rs` (the UI thread's side).

## Starting it

```sh
pathcraft --control 0          # any free port
pathcraft --control 47110      # a fixed port
```

The channel is **off** unless `--control <port>` is given. It listens on **127.0.0.1 only**,
never on another interface, so only processes on the same machine can reach it. The app binds
the port before it opens its window (a port in use ends it with exit code 2) and prints one JSON
line on stdout:

```json
{"control":{"address":"127.0.0.1:47110","token":"9f2c…"}}
```

The **token** is `$PATHCRAFT_CONTROL_TOKEN` when that is set (at least 16 visible ASCII
characters, no spaces), else 32 random hex digits made fresh at every start. A launcher that
starts the app for an agent either reads the line or sets the variable.

Why a token on a local port: every program on the machine, and every web page open in a browser
on it, can connect to 127.0.0.1. A page can send an HTTP request whose body looks like a request
line; it cannot know the token, and its first line (`POST / HTTP/1.1`) is not JSON, which closes
the connection. Other users on a shared machine cannot read the app's stdout. The channel moves
no machine (v1 has no machine sender, architecture §1), but `command.run` can write files
through the desktop `Host` as the user could. The owner chose a token on a loopback port over a
Unix socket or named pipe with file permissions, which would need separate code on each
platform.

## Messages

Line-delimited JSON over TCP, UTF-8: one request per line, one response line per request, in
order. `\r\n` line ends are accepted; blank lines are ignored.

Request:

```json
{"id": 1, "method": "command.run", "params": {"id": "job.get"}}
```

* `id`: a string, a number or `null` (or missing); it comes back in the response.
* `method`: one of the methods below.
* `params`: an object (missing or `null` is `{}`). Unknown members of the request or of
  `params` are errors.

Response:

```json
{"id": 1, "ok": true, "result": {…}}
{"id": 1, "ok": false, "error": {"code": "unknown_method", "message": "…"}}
```

An error is always an object with `code` and `message`; a failed command's error is its whole
`CommandError` (`code`, `message`, `location`, `diagnostics`), as the CLI and MCP report it.
When a request could not be read far enough to find its `id`, the response's `id` is `null`.

## Methods

| Method | Params | Result |
|---|---|---|
| `hello` | `token` | `{ "app": "PathCraft", "version", "protocol": 1, "methods": […] }` |
| `command.run` | `id` (a registry id), `params` (default `{}`) | the command's `{ "value", "diagnostics" }` |
| `ui.state` | none | what the UI shows (below) |
| `ui.screenshot` | none | `{ "width", "height", "pixels_per_point", "png_base64" }` |
| `ui.cancel` | none | `{ "command", "cancelling" }` |

* **`hello` comes first.** Until a connection has sent `hello` with the right token, any other
  request, a wrong token, a line that is not JSON or an overlong line is answered with an error
  and closes the connection. A connection that sends nothing for 10 s is closed the same way
  (`unauthorized`). After `hello`, errors leave the connection open, and it may stay idle.
* **`command.run`** runs the registry command through the same `Dispatch` as every UI action:
  inside the last-resort panic guard (after an `internal_panic` the session is reset, except the
  open job and its undo history, as for MCP), logged in the Commands tab as
  `pathcraft-cli call <id> '<params>'`. The registry decides what the params mean; file paths
  are absolute (the desktop `Host`). A `job.open`, `job.new` or `job.close` that succeeds
  replaces the window's workspace as the UI's own *Open…*, *New job* and *Close job* do: the
  new job's tree and views, or the start screen.
* **`ui.state`** returns what the window shows: `ribbon_tab`, `left_tab` (always `"Job tree"`),
  `bottom_tab`, `selected_node` (the accessibility label of the selected job tree row, `"The job"`
  for the Job node, which is selected while no other node is; `null` with no job open), `panels`
  (each panel's collapsed state and the size the user gave it), `setups`, `selected_setup`,
  `notices`, `status_bar` (the status bar's items as text, the job's status last, with the selected setup's
  export state before it, which the window shows in the program bar),
  `messages` (the Messages tab: counts, current and earlier messages, the toast),
  `command_count`, `log` (every command the UI ran, oldest first, with its `cli` line and its
  `count`: a run of playback's `sim.advance` calls is one entry with the last call),
  `open_job` (the `job.get` value, or `null` with no job open), `open_job_error` (`null`, or
  the `code` and `message` of any other `job.get` failure) and `busy` (`null`, or the long command
  under way: its `command` id, what it is `doing` as the window says it, its `seconds` so
  far, and `stopping`, `null` or what the window says once a cancel was asked; `open_job` is
  then the job as it was when that command started). `ui_state` in
  `crates/ui-egui/src/control.rs` and `messages_state` in `crates/ui-egui/src/messages.rs` build
  them; `crates/ui-egui/src/control/tests.rs` tests them. Reading the job is not logged, because
  it changes nothing.
* **`ui.cancel`** is the job tree overlay's *Cancel*: it asks the long command under way to stop
  (`command`: its id, or `null` when none runs; `cancelling`: whether a cancel was asked now). The
  command then ends with the error `cancelled` and has changed nothing, or, when it was done
  already, with its result; the `command.run` that started it is answered with that.
* **`ui.screenshot`** captures the next frame the window draws (eframe's viewport screenshot)
  as an RGB 8-bit PNG in physical pixels, base64-encoded. A renderer that delivers no capture
  within 30 frames fails it with `screenshot_failed`; at most 8 wait at once.

## Order and threads

A thread accepts connections and one thread serves each (at most 4 at once; one more is told
`busy` and closed). A request for the UI goes into a queue (at most 64 waiting; more is `busy`)
and wakes the UI with `request_repaint`. At the start of each frame, before any widget, the UI
thread takes up to 16 requests in arrival order and runs them; the frame then shows their
effects. So a command from the channel runs between UI actions, never during one, and the
requests of one connection run in the order sent. A connection waits for each answer before it
reads its next line.

A long command (`job.run`, `job.nest`, `sim.render_png`, `sim.stock`, `part.import`, `part.replace`, `view.scene`), whether
the UI or `command.run` started it, runs while the window keeps drawing. Meanwhile a
`command.run`, and every request that arrives after it, waits in order until the long command is
done; a `ui.state` or `ui.screenshot` before them is answered at once, and a `ui.cancel` always
is. A `command.run` of a long command is answered when it is done.

A request waits at most 600 s for the UI (`timeout`; the request may still run later). A
minimized window may draw no frames, so its requests wait. When the window closes, waiting
requests are answered `ui_closed`, and the app closes every connection and joins every thread
before it exits.

## Limits and error codes

A request line is at most 16 MiB; a longer one is read to its end, discarded and answered
`line_too_long`, so input never sizes an allocation beyond that. Nothing a client sends can
crash the app (AGENTS.md rule 3): every malformed request gets an error.

| Code | Meaning |
|---|---|
| `parse_error` | the line is not JSON |
| `invalid_request` | not a request object, a bad `id`, no `method`, an unknown member |
| `unknown_method` | no such method |
| `invalid_params` | the method's params are wrong |
| `line_too_long` | the line is longer than 16 MiB |
| `unauthorized` | no `hello` with the right token first; the connection is closed |
| `busy` | too many connections, queued requests or waiting screenshots |
| `timeout` | the UI did not answer within 600 s |
| `ui_closed` | the window has closed |
| `screenshot_failed` | no frame was captured, or it could not be encoded |
| anything else | the command's own error code (`command.run`) |

## Offscreen snapshots

The `snapshot` example draws the shell in the headless harness with egui's wgpu renderer into
PNGs, without a window or a display; its module doc (`apps/pathcraft/examples/snapshot.rs`) lists
its forms and screens:

```sh
cargo run -p pathcraft --example snapshot --features snapshot -- shell.png
```

It needs a wgpu adapter, a GPU or a software one (Mesa's lavapipe or llvmpipe); without one it
ends with an error that says so.
