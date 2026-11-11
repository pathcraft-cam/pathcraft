//! The control channel (`--control <port>`, `docs/control-protocol.md`): a local socket on
//! which an agent drives and looks at the running app.
//!
//! Transport: `std::net::TcpListener` bound to 127.0.0.1 only (never another interface), one
//! thread accepting and one per connection (at most [`MAX_CONNECTIONS`]); line-delimited JSON,
//! each line at most [`MAX_LINE_BYTES`]. Every connection must first send `hello` with the
//! token; anything else, including a line that is not JSON (an HTTP request a web page sent to
//! the port, for one), closes it. Requests that reach the UI go through
//! [`pathcraft_ui_egui::control::Outbox`] to the UI thread, which runs them between frames in
//! arrival order. Nothing here panics on input: every malformed request gets an error line.

use pathcraft_mcp::Line;
use pathcraft_mcp::read_line;
use pathcraft_ui_egui::control::Outbox;
use pathcraft_ui_egui::control::Reply;
use pathcraft_ui_egui::control::UiRequest;
use pathcraft_ui_egui::control::code;
use pathcraft_ui_egui::control::error;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::hash::BuildHasher;
use std::hash::Hasher;
use std::io;
use std::io::BufReader;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::Shutdown;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Duration;

/// The protocol's version, reported by `hello`.
pub const PROTOCOL: u32 = 1;
/// The longest request line (16 MiB, as for the MCP server); a longer one is discarded with
/// `line_too_long`.
pub const MAX_LINE_BYTES: usize = 16 << 20;
/// Connections served at once; one more is told `busy` and closed.
pub const MAX_CONNECTIONS: usize = 4;
/// How long a new connection may take to send `hello`.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a request waits for the UI thread (a long `job.run` included).
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(600);
/// The shortest token accepted from `PATHCRAFT_CONTROL_TOKEN`.
pub const MIN_TOKEN_LEN: usize = 16;
/// The methods, as `hello` lists them.
pub const METHODS: [&str; 5] = [
    "hello",
    "command.run",
    "ui.state",
    "ui.screenshot",
    "ui.cancel",
];

/// A fresh token: 32 hex digits from the standard library's per-process random hash keys (no
/// random-number dependency) and the process id; the keys come from the operating system's
/// random source.
pub fn new_token() -> String {
    let mut out = String::new();
    for salt in 0u64..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// A token from `PATHCRAFT_CONTROL_TOKEN`: at least [`MIN_TOKEN_LEN`] visible ASCII characters.
pub fn check_token(token: &str) -> Result<(), String> {
    if token.len() < MIN_TOKEN_LEN || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(format!(
            "PATHCRAFT_CONTROL_TOKEN must be at least {MIN_TOKEN_LEN} visible ASCII characters \
             without spaces"
        ));
    }
    Ok(())
}

/// Compares in time independent of where the first difference is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The response line: `{ "id", "ok": true, "result" }` or `{ "id", "ok": false, "error" }`.
pub fn response(id: Value, reply: Reply) -> Value {
    match reply {
        Ok(result) => json!({ "id": id, "ok": true, "result": result }),
        Err(error) => json!({ "id": id, "ok": false, "error": error }),
    }
}

/// A request line, parsed.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Hello { token: String },
    Ui(UiRequest),
}

/// Parses one request line into its id and request. On failure the id is the request's own
/// when it could be read, else `null`.
pub fn parse(line: &[u8]) -> Result<(Value, Request), (Value, Value)> {
    let msg: Value = serde_json::from_slice(line).map_err(|e| {
        (
            Value::Null,
            error(code::PARSE_ERROR, format!("the line is not JSON: {e}")),
        )
    })?;
    let Value::Object(mut msg) = msg else {
        return Err((
            Value::Null,
            error(code::INVALID_REQUEST, "a request is a JSON object"),
        ));
    };
    let id = msg.remove("id").unwrap_or(Value::Null);
    if !(id.is_null() || id.is_string() || id.is_number()) {
        return Err((
            Value::Null,
            error(
                code::INVALID_REQUEST,
                "id must be a string, a number or null",
            ),
        ));
    }
    let fail = |c: &str, m: String| Err((id.clone(), error(c, m)));
    let method = match msg.remove("method") {
        Some(Value::String(m)) => m,
        _ => return fail(code::INVALID_REQUEST, "method must be a string".to_owned()),
    };
    let mut params = match msg.remove("params") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(p)) => p,
        Some(_) => return fail(code::INVALID_PARAMS, "params must be an object".to_owned()),
    };
    if let Some(k) = msg.keys().next() {
        return fail(code::INVALID_REQUEST, format!("unknown member {k:?}"));
    }
    let request = match method.as_str() {
        "hello" => match params.remove("token") {
            Some(Value::String(token)) => Request::Hello { token },
            _ => {
                return fail(
                    code::INVALID_PARAMS,
                    "hello needs a string token".to_owned(),
                );
            }
        },
        "command.run" => {
            let id = match params.remove("id") {
                Some(Value::String(c)) => c,
                _ => {
                    return fail(
                        code::INVALID_PARAMS,
                        "command.run needs the command id as a string".to_owned(),
                    );
                }
            };
            let p = params.remove("params").unwrap_or_else(|| json!({}));
            Request::Ui(UiRequest::CommandRun { id, params: p })
        }
        "ui.state" => Request::Ui(UiRequest::State),
        "ui.screenshot" => Request::Ui(UiRequest::Screenshot),
        "ui.cancel" => Request::Ui(UiRequest::Cancel),
        other => {
            return fail(
                code::UNKNOWN_METHOD,
                format!(
                    "unknown method {other:?}; the methods are {}",
                    METHODS.join(", ")
                ),
            );
        }
    };
    if let Some(k) = params.keys().next() {
        return fail(
            code::INVALID_PARAMS,
            format!("{method} has no parameter {k:?}"),
        );
    }
    Ok((id, request))
}

/// What a connection does after a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub response: Value,
    /// Close the connection after sending the response.
    pub close: bool,
}

/// One connection's protocol state: unauthenticated until `hello` with the right token.
pub struct Session {
    token: Arc<str>,
    outbox: Outbox,
    pub authenticated: bool,
}

impl Session {
    pub fn new(token: Arc<str>, outbox: Outbox) -> Self {
        Session {
            token,
            outbox,
            authenticated: false,
        }
    }

    /// Answers one request line. Before `hello`, every failure closes the connection.
    pub fn handle(&mut self, line: &[u8]) -> Answer {
        let (id, request) = match parse(line) {
            Ok(r) => r,
            Err((id, e)) => {
                return Answer {
                    response: response(id, Err(e)),
                    close: !self.authenticated,
                };
            }
        };
        match request {
            Request::Hello { token } => {
                if same(&token, &self.token) {
                    self.authenticated = true;
                    Answer {
                        response: response(
                            id,
                            Ok(json!({
                                "app": "PathCraft",
                                "version": env!("CARGO_PKG_VERSION"),
                                "protocol": PROTOCOL,
                                "methods": METHODS,
                            })),
                        ),
                        close: false,
                    }
                } else {
                    Answer {
                        response: response(id, Err(error(code::UNAUTHORIZED, "wrong token"))),
                        close: true,
                    }
                }
            }
            Request::Ui(_) if !self.authenticated => Answer {
                response: response(
                    id,
                    Err(error(
                        code::UNAUTHORIZED,
                        "send hello with the token first; the connection is closed",
                    )),
                ),
                close: true,
            },
            Request::Ui(r) => Answer {
                response: response(id, self.ask_ui(r)),
                close: false,
            },
        }
    }

    fn ask_ui(&self, request: UiRequest) -> Reply {
        let answer = self.outbox.submit(request)?;
        answer.recv_timeout(REPLY_TIMEOUT).map_err(|e| match e {
            std::sync::mpsc::RecvTimeoutError::Timeout => error(
                code::TIMEOUT,
                format!(
                    "the UI did not answer within {} s (a minimized window may not draw \
                     frames); the request may still run",
                    REPLY_TIMEOUT.as_secs()
                ),
            ),
            std::sync::mpsc::RecvTimeoutError::Disconnected => {
                error(code::UI_CLOSED, "the PathCraft window has closed")
            }
        })?
    }
}

fn write_line(w: &mut impl Write, msg: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(msg).map_err(io::Error::other)?;
    bytes.push(b'\n');
    w.write_all(&bytes)?;
    w.flush()
}

/// Serves one connection until it closes, errs or the protocol closes it.
fn serve_connection(
    stream: TcpStream,
    mut session: Session,
    hello_timeout: Duration,
) -> io::Result<()> {
    stream.set_read_timeout(Some(hello_timeout))?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let mut buf = Vec::new();
    loop {
        let answer = match read_line(&mut reader, MAX_LINE_BYTES, &mut buf) {
            Ok(Line::Eof) => return Ok(()),
            // A connection that does not say hello in time is closed.
            Err(e)
                if !session.authenticated
                    && matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
            {
                Answer {
                    response: response(
                        Value::Null,
                        Err(error(
                            code::UNAUTHORIZED,
                            format!("no hello within {} ms", hello_timeout.as_millis()),
                        )),
                    ),
                    close: true,
                }
            }
            Err(e) => return Err(e),
            Ok(Line::TooLong) => Answer {
                response: response(
                    Value::Null,
                    Err(error(
                        code::LINE_TOO_LONG,
                        format!(
                            "a request is longer than {MAX_LINE_BYTES} bytes; it was discarded"
                        ),
                    )),
                ),
                close: !session.authenticated,
            },
            Ok(Line::Text) => {
                let line = buf.strip_suffix(b"\r").unwrap_or(&buf);
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let was = session.authenticated;
                let answer = session.handle(line);
                if session.authenticated && !was {
                    // Authenticated connections may stay idle between requests.
                    reader.get_ref().set_read_timeout(None)?;
                }
                answer
            }
        };
        write_line(&mut writer, &answer.response)?;
        if answer.close {
            let _ = writer.shutdown(Shutdown::Both);
            return Ok(());
        }
    }
}

type Connections = Arc<Mutex<Vec<(JoinHandle<()>, TcpStream)>>>;

/// The running listener. Dropping it (or [`Server::stop`]) closes every connection and joins
/// every thread.
pub struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    connections: Connections,
}

/// Binds 127.0.0.1:`port` (0: the system picks one) and starts accepting.
pub fn start(port: u16, token: String, outbox: Outbox) -> io::Result<Server> {
    start_with(port, token, outbox, HELLO_TIMEOUT)
}

fn start_with(
    port: u16,
    token: String,
    outbox: Outbox,
    hello_timeout: Duration,
) -> io::Result<Server> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let connections: Connections = Arc::new(Mutex::new(Vec::new()));
    let token: Arc<str> = token.into();
    let accept = {
        let stop = Arc::clone(&stop);
        let connections = Arc::clone(&connections);
        std::thread::Builder::new()
            .name("pathcraft-control".to_owned())
            .spawn(move || {
                accept_loop(
                    &listener,
                    &stop,
                    &connections,
                    &token,
                    &outbox,
                    hello_timeout,
                );
            })?
    };
    Ok(Server {
        addr,
        stop,
        accept: Some(accept),
        connections,
    })
}

fn join(handle: JoinHandle<()>) {
    if handle.join().is_err() {
        eprintln!("pathcraft: warning: a control-channel thread failed");
    }
}

fn accept_loop(
    listener: &TcpListener,
    stop: &AtomicBool,
    connections: &Connections,
    token: &Arc<str>,
    outbox: &Outbox,
    hello_timeout: Duration,
) {
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let mut stream = match stream {
            Ok(s) => s,
            Err(e) => {
                // Out of file descriptors and the like: wait instead of spinning.
                eprintln!("pathcraft: warning: control channel: {e}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let mut conns = connections.lock().unwrap_or_else(PoisonError::into_inner);
        // Reap finished connections; their joins are results, a failed one is reported.
        let (done, running): (Vec<_>, Vec<_>) = conns.drain(..).partition(|(h, _)| h.is_finished());
        *conns = running;
        for (h, _) in done {
            join(h);
        }
        if conns.len() >= MAX_CONNECTIONS {
            let _ = write_line(
                &mut stream,
                &response(
                    Value::Null,
                    Err(error(
                        code::BUSY,
                        format!("{MAX_CONNECTIONS} control connections are open already"),
                    )),
                ),
            );
            continue;
        }
        let Ok(handle_stream) = stream.try_clone() else {
            continue;
        };
        let session = Session::new(Arc::clone(token), outbox.clone());
        match std::thread::Builder::new()
            .name("pathcraft-control-conn".to_owned())
            .spawn(move || {
                // A connection error (the client went away) ends only that connection.
                let _ = serve_connection(stream, session, hello_timeout);
            }) {
            Ok(h) => conns.push((h, handle_stream)),
            Err(e) => eprintln!("pathcraft: warning: control channel: {e}"),
        }
    }
    let mut conns = connections.lock().unwrap_or_else(PoisonError::into_inner);
    for (_, s) in conns.iter() {
        let _ = s.shutdown(Shutdown::Both);
    }
    for (h, _) in conns.drain(..) {
        join(h);
    }
}

impl Server {
    /// The address it listens on (127.0.0.1 and the port).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stops accepting, closes every connection and joins every thread.
    pub fn stop(&mut self) {
        let Some(accept) = self.accept.take() else {
            return;
        };
        self.stop.store(true, Ordering::SeqCst);
        // Wake the accepting thread with a connection of our own.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
        join(accept);
        // Connections accepted after the stop flag was read are closed here too.
        let mut conns = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for (_, s) in conns.iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
        for (h, _) in conns.drain(..) {
            join(h);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
