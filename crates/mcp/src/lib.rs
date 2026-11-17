//! Stdio MCP server front end (architecture §9): every registry command is one MCP tool.
//!
//! Source: Model Context Protocol specification (revisions 2024-11-05 to 2025-11-25): base
//! protocol, lifecycle, stdio transport, tools; JSON-RPC 2.0 specification.
//!
//! The transport is newline-delimited JSON-RPC 2.0 on stdin and stdout, hand-rolled and
//! synchronous: rmcp's stdio transport enables tokio's `net` feature, which `deny.toml` bans
//! (§9 allows this replacement). Methods: `initialize`, `ping`, `tools/list`, `tools/call`;
//! notifications are accepted and never answered. A tool is a registry id with `.` → `_`; a call
//! goes through `Registry::invoke` inside the same panic guard as the CLI. Files are reached only
//! through the `Ctx`'s host, which for the server is `host::RootedHost`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]
// The engine's CommandError carries every diagnostic; errors are the cold path.
#![allow(clippy::result_large_err)]

pub mod crash;
pub mod host;
pub mod library;

use pathcraft_engine::CommandError;
use pathcraft_engine::Ctx;
use pathcraft_engine::Diagnostic;
use pathcraft_engine::Entry;
use pathcraft_engine::Registry;
use pathcraft_engine::Session;
use pathcraft_engine::Severity;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::io;
use std::io::BufRead;
use std::io::Write;

/// The error code of a panic caught by the last-resort guard (AGENTS.md rule 3).
pub const INTERNAL_PANIC: &str = "internal_panic";

/// The result field that holds a PNG in base64 (`sim.render_png`); the server sends it as MCP
/// image content.
pub const PNG_FIELD: &str = "png_base64";

/// Protocol revisions the server speaks, newest first; the first is offered to clients that ask
/// for another one.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The longest message line read from stdin (16 MiB); a longer one is discarded with an error.
pub const MAX_LINE_BYTES: usize = 16 << 20;

/// JSON-RPC 2.0 error codes.
pub mod rpc {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
}

/// The last-resort guard (AGENTS.md rule 3) shared by the CLI and the MCP server: an escaped
/// panic becomes `internal_panic`, and, once [`crash::install`] has run, a local crash report
/// (§13). Hosts write files only as a command's last step, so a panic leaves no partial output,
/// and the failed command writes nothing more.
pub fn invoke_guarded(
    registry: &Registry,
    ctx: &mut Ctx,
    id: &str,
    params: Value,
) -> Result<Value, CommandError> {
    // Drop whatever an earlier, already handled panic left on this thread.
    let _ = crash::take();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        registry.invoke(ctx, id, params)
    }))
    .unwrap_or_else(|payload| {
        let info = crash::take().unwrap_or_else(|| crash::PanicInfo {
            message: crash::payload_text(payload.as_ref()),
            ..Default::default()
        });
        let report = match crash::write_report(id, &info) {
            Some(path) => format!(" A crash report was written to {}.", path.display()),
            None => String::new(),
        };
        Err(CommandError::new(
            INTERNAL_PANIC,
            format!(
                "PathCraft hit an internal error in {id} and stopped without writing output: \
                     {}. Please report it.{report}",
                crash::sanitize(&info.message)
            ),
        ))
    })
}

/// After an `internal_panic` from [`invoke_guarded`], clears the session (except the open job
/// and its undo history), which a half-run command may have left inconsistent (§13), and says
/// so in an `info` diagnostic `session_reset`. Other errors are left alone. Used by the MCP server and the desktop app,
/// which keep one session across commands.
pub fn reset_after_panic(ctx: &mut Ctx, e: &mut CommandError) {
    if e.code == INTERNAL_PANIC {
        // The open job and its history stay: edit commands replace them only after the whole
        // edit has succeeded, so a panic cannot leave them half-changed, and the unsaved edits
        // are the user's work.
        let job = ctx.session.job.take();
        ctx.session = Session {
            job,
            ..Session::default()
        };
        e.diagnostics.push(Diagnostic::new(
            Severity::Info,
            "session_reset",
            "the session was cleared except the open job and its history; parts and \
             programs load again from their files",
            None,
        ));
    }
}

/// The MCP tool name of a registry id: `job.validate` → `job_validate`.
pub fn tool_name(id: &str) -> String {
    id.replace('.', "_")
}

/// The tool description: the command's summary, its markdown body (when to call it, what it
/// returns, its errors and what to do about each), and where its examples are: `tools/list`
/// has no place for them, `command_describe` returns them with their expected results.
pub fn description(e: &Entry) -> String {
    let mut d = e.docs.summary.clone();
    if !e.docs.body.is_empty() {
        d.push_str("\n\n");
        d.push_str(&e.docs.body);
    }
    d.push_str(
        "\n\nExamples, with the result or error each gets, and the output schema: \
         `command_describe` with `{\"id\": \"",
    );
    d.push_str(e.id);
    d.push_str("\"}`.");
    d
}

/// One `tools/list` entry.
pub fn tool(e: &Entry) -> Value {
    let mut annotations = json!({
        "readOnlyHint": e.docs.read_only,
        // No command reaches the network or a machine (§1, §13).
        "openWorldHint": false,
    });
    if !e.docs.read_only {
        annotations["destructiveHint"] = json!(true);
    }
    json!({
        "name": tool_name(e.id),
        "description": description(e),
        "inputSchema": e.params_schema,
        "annotations": annotations,
    })
}

type RpcError = (i64, String);

fn response(id: Value, result: Result<Value, RpcError>) -> Value {
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    }
}

fn params_object(params: &Value) -> Result<serde_json::Map<String, Value>, RpcError> {
    match params {
        Value::Null => Ok(serde_json::Map::new()),
        Value::Object(m) => Ok(m.clone()),
        _ => Err((
            rpc::INVALID_PARAMS,
            "params must be a JSON object".to_owned(),
        )),
    }
}

/// The server state: the registry, the session and its host, and the tool-name map.
pub struct Server {
    registry: Registry,
    ctx: Ctx,
    tools: BTreeMap<String, &'static str>,
    instructions: String,
}

impl Server {
    /// Fails when two registry ids map to the same tool name.
    pub fn new(registry: Registry, ctx: Ctx, instructions: String) -> Result<Self, String> {
        let mut tools = BTreeMap::new();
        for e in registry.entries() {
            if let Some(other) = tools.insert(tool_name(e.id), e.id) {
                return Err(format!(
                    "registry ids {other} and {} map to the same MCP tool name",
                    e.id
                ));
            }
        }
        Ok(Server {
            registry,
            ctx,
            tools,
            instructions,
        })
    }

    /// The registry id of a tool name.
    pub fn id_of(&self, tool: &str) -> Option<&'static str> {
        self.tools.get(tool).copied()
    }

    /// Handles one message line; `None` for notifications and client responses.
    pub fn handle_line(&mut self, line: &[u8]) -> Option<Value> {
        match serde_json::from_slice::<Value>(line) {
            Ok(v) => self.handle(v),
            Err(e) => Some(response(
                Value::Null,
                Err((rpc::PARSE_ERROR, format!("the message is not JSON: {e}"))),
            )),
        }
    }

    /// Handles one parsed message; `None` for notifications and client responses.
    pub fn handle(&mut self, msg: Value) -> Option<Value> {
        let obj = match msg {
            Value::Object(o) => o,
            Value::Array(_) => {
                return Some(response(
                    Value::Null,
                    Err((
                        rpc::INVALID_REQUEST,
                        "JSON-RPC batches are not supported; send one message per line".to_owned(),
                    )),
                ));
            }
            _ => {
                return Some(response(
                    Value::Null,
                    Err((
                        rpc::INVALID_REQUEST,
                        "a message must be a JSON object".to_owned(),
                    )),
                ));
            }
        };
        let id = match obj.get("id") {
            None => None,
            Some(v @ (Value::String(_) | Value::Number(_))) => Some(v.clone()),
            Some(_) => {
                return Some(response(
                    Value::Null,
                    Err((
                        rpc::INVALID_REQUEST,
                        "id must be a string or a number".to_owned(),
                    )),
                ));
            }
        };
        let invalid = |id: Option<Value>, why: &str| {
            id.map(|id| response(id, Err((rpc::INVALID_REQUEST, why.to_owned()))))
        };
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return invalid(id, "jsonrpc must be \"2.0\"");
        }
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            if obj.contains_key("result") || obj.contains_key("error") {
                return None; // a response; the server sends no requests
            }
            return invalid(id, "method must be a string");
        };
        // Notifications (initialized, cancelled, …) need no answer; calls run synchronously, so
        // there is nothing to cancel.
        let id = id?;
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => self.initialize(&params),
            "ping" => params_object(&params).map(|_| json!({})),
            "tools/list" => self.list(&params),
            "tools/call" => self.call(&params),
            other => Err((
                rpc::METHOD_NOT_FOUND,
                format!("unknown method {other}; this server offers tools only"),
            )),
        };
        Some(response(id, result))
    }

    fn initialize(&self, params: &Value) -> Result<Value, RpcError> {
        let p = params_object(params)?;
        let asked = p.get("protocolVersion").and_then(Value::as_str);
        let version = PROTOCOL_VERSIONS
            .iter()
            .find(|v| Some(**v) == asked)
            .or(PROTOCOL_VERSIONS.first())
            .copied()
            .unwrap_or_default();
        Ok(json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": "pathcraft",
                "title": "PathCraft",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": self.instructions,
        }))
    }

    fn list(&self, params: &Value) -> Result<Value, RpcError> {
        let p = params_object(params)?;
        if p.get("cursor").is_some_and(|c| !c.is_null()) {
            return Err((
                rpc::INVALID_PARAMS,
                "unknown cursor; tools/list returns every tool at once".to_owned(),
            ));
        }
        Ok(json!({ "tools": self.registry.entries().map(tool).collect::<Vec<_>>() }))
    }

    fn call(&mut self, params: &Value) -> Result<Value, RpcError> {
        let p = params_object(params)?;
        let name = p
            .get("name")
            .and_then(Value::as_str)
            .ok_or((rpc::INVALID_PARAMS, "name must be a string".to_owned()))?;
        let id = self.id_of(name).ok_or_else(|| {
            (
                rpc::INVALID_PARAMS,
                format!("unknown tool {name}; see tools/list"),
            )
        })?;
        let args = p.get("arguments").cloned().unwrap_or(Value::Null);
        let mut image = None;
        let (text, is_error) = match invoke_guarded(&self.registry, &mut self.ctx, id, args) {
            Ok(mut v) => {
                // A PNG result goes out as image content, not as base64 inside the text.
                image = v
                    .get_mut("value")
                    .and_then(Value::as_object_mut)
                    .and_then(|o| o.remove(PNG_FIELD));
                (serde_json::to_string(&v), false)
            }
            Err(mut e) => {
                reset_after_panic(&mut self.ctx, &mut e);
                (serde_json::to_string(&e), true)
            }
        };
        let text = text.map_err(|e| {
            (
                rpc::INTERNAL_ERROR,
                format!("cannot encode the result: {e}"),
            )
        })?;
        let mut content = vec![json!({ "type": "text", "text": text })];
        if let Some(data) = image {
            content.push(json!({ "type": "image", "data": data, "mimeType": "image/png" }));
        }
        Ok(json!({ "content": content, "isError": is_error }))
    }
}

/// What [`read_line`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// A line (possibly empty) is in the buffer.
    Text,
    /// The line was longer than the limit; it was consumed and discarded.
    TooLong,
    /// The stream ended.
    Eof,
}

/// Reads one line into `buf` (without the newline), keeping at most `max` bytes; the rest of an
/// overlong line is consumed and discarded, so input never sizes an allocation beyond `max`.
/// Also used by the desktop app's control channel.
pub fn read_line(r: &mut impl BufRead, max: usize, buf: &mut Vec<u8>) -> io::Result<Line> {
    buf.clear();
    let mut too_long = false;
    loop {
        let chunk = match r.fill_buf() {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            return Ok(match (too_long, buf.is_empty()) {
                (true, _) => Line::TooLong,
                (false, true) => Line::Eof,
                (false, false) => Line::Text,
            });
        }
        let newline = chunk.iter().position(|b| *b == b'\n');
        let content = match newline {
            Some(i) => chunk.get(..i).unwrap_or(chunk),
            None => chunk,
        };
        if !too_long {
            if buf.len().saturating_add(content.len()) > max {
                too_long = true;
                buf.clear();
            } else {
                buf.extend_from_slice(content);
            }
        }
        let used = newline.map_or(chunk.len(), |i| i.saturating_add(1));
        r.consume(used);
        if newline.is_some() {
            return Ok(if too_long { Line::TooLong } else { Line::Text });
        }
    }
}

fn write_message(w: &mut impl Write, msg: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(msg).map_err(io::Error::other)?;
    w.write_all(&bytes)?;
    w.write_all(b"\n")?;
    w.flush()
}

/// Serves until EOF on `input`. An I/O error on either stream ends the loop with that error.
pub fn serve(
    server: &mut Server,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    serve_with_limit(server, &mut input, &mut output, MAX_LINE_BYTES)
}

fn serve_with_limit(
    server: &mut Server,
    input: &mut impl BufRead,
    output: &mut impl Write,
    max: usize,
) -> io::Result<()> {
    let mut buf = Vec::new();
    loop {
        let reply = match read_line(input, max, &mut buf)? {
            Line::Eof => return Ok(()),
            Line::TooLong => Some(response(
                Value::Null,
                Err((
                    rpc::INVALID_REQUEST,
                    format!("a message is longer than {max} bytes; it was discarded"),
                )),
            )),
            Line::Text => {
                let line = buf.strip_suffix(b"\r").unwrap_or(&buf);
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                server.handle_line(line)
            }
        };
        if let Some(r) = reply {
            write_message(output, &r)?;
        }
    }
}

#[cfg(test)]
mod tests;
