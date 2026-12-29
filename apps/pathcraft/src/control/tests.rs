use super::*;
use crate::GuardedEngine;
use crate::host::DesktopHost;
use pathcraft_engine::Ctx;
use pathcraft_engine::Registry;
use pathcraft_ui_egui::Shell;
use pathcraft_ui_egui::control::Controlled;
use pathcraft_ui_egui::control::channel;
use std::io::BufRead;
use std::io::Read;

const TOKEN: &str = "0123456789abcdef-test";

fn err_code(r: &Result<(Value, Request), (Value, Value)>) -> String {
    match r {
        Ok(_) => "ok".to_owned(),
        Err((_, e)) => e["code"].as_str().unwrap_or_default().to_owned(),
    }
}

#[test]
fn parsing_rejects_garbage_with_errors() {
    for (line, want) in [
        (&b"not json"[..], code::PARSE_ERROR),
        (b"GET / HTTP/1.1", code::PARSE_ERROR),
        (b"\xff\xfe", code::PARSE_ERROR),
        (b"{\"method\": ", code::PARSE_ERROR),
        (b"[1, 2]", code::INVALID_REQUEST),
        (b"42", code::INVALID_REQUEST),
        (b"{}", code::INVALID_REQUEST),
        (b"{\"method\": 7}", code::INVALID_REQUEST),
        (
            b"{\"id\": [1], \"method\": \"ui.state\"}",
            code::INVALID_REQUEST,
        ),
        (
            b"{\"method\": \"ui.state\", \"extra\": 1}",
            code::INVALID_REQUEST,
        ),
        (
            b"{\"method\": \"ui.state\", \"params\": [1]}",
            code::INVALID_PARAMS,
        ),
        (
            b"{\"method\": \"ui.state\", \"params\": {\"x\": 1}}",
            code::INVALID_PARAMS,
        ),
        (b"{\"method\": \"hello\"}", code::INVALID_PARAMS),
        (
            b"{\"method\": \"hello\", \"params\": {\"token\": 5}}",
            code::INVALID_PARAMS,
        ),
        (
            b"{\"method\": \"command.run\", \"params\": {}}",
            code::INVALID_PARAMS,
        ),
        (
            b"{\"method\": \"command.run\", \"params\": {\"id\": 1}}",
            code::INVALID_PARAMS,
        ),
        (b"{\"method\": \"rm -rf\"}", code::UNKNOWN_METHOD),
    ] {
        assert_eq!(
            err_code(&parse(line)),
            want,
            "{}",
            String::from_utf8_lossy(line)
        );
    }
    // The request's id comes back with its error when it could be read.
    let (id, _) = parse(br#"{"id": "a1", "method": "nope"}"#).unwrap_err();
    assert_eq!(id, "a1");
}

#[test]
fn parsing_accepts_the_methods() {
    assert_eq!(
        parse(br#"{"id": 1, "method": "hello", "params": {"token": "t"}}"#).unwrap(),
        (json!(1), Request::Hello { token: "t".into() })
    );
    assert_eq!(
        parse(br#"{"method": "command.run", "params": {"id": "job.get"}}"#).unwrap(),
        (
            Value::Null,
            Request::Ui(UiRequest::CommandRun {
                id: "job.get".into(),
                params: json!({})
            })
        )
    );
    assert_eq!(
        parse(br#"{"method": "command.run", "params": {"id": "x", "params": [1]}}"#)
            .unwrap()
            .1,
        Request::Ui(UiRequest::CommandRun {
            id: "x".into(),
            params: json!([1])
        })
    );
    assert_eq!(
        parse(br#"{"method": "ui.state", "params": null}"#)
            .unwrap()
            .1,
        Request::Ui(UiRequest::State)
    );
    assert_eq!(
        parse(br#"{"id": "s", "method": "ui.screenshot"}"#)
            .unwrap()
            .1,
        Request::Ui(UiRequest::Screenshot)
    );
}

#[test]
fn tokens() {
    let a = new_token();
    let b = new_token();
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
    assert!(check_token(&a).is_ok());
    assert!(check_token("short").is_err());
    assert!(check_token("has a space in it, long enough").is_err());
    assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "abcd"));
}

/// Before `hello` with the right token, every request (garbage included) closes the
/// connection; after it, errors keep it open.
#[test]
fn a_session_needs_the_token_first() {
    let (outbox, _inbox) = channel();
    let mut s = Session::new(TOKEN.into(), outbox.clone());
    let a = s.handle(br#"{"id": 1, "method": "ui.state"}"#);
    assert!(a.close);
    assert_eq!(a.response["error"]["code"], code::UNAUTHORIZED);
    assert_eq!(a.response["id"], 1);
    let a = s.handle(b"POST / HTTP/1.1");
    assert!(a.close);
    let a = s.handle(br#"{"method": "hello", "params": {"token": "wrong-wrong-wrong"}}"#);
    assert!(a.close && !s.authenticated);
    let a =
        s.handle(format!(r#"{{"method": "hello", "params": {{"token": "{TOKEN}"}}}}"#).as_bytes());
    assert!(!a.close && s.authenticated, "{}", a.response);
    assert_eq!(a.response["result"]["protocol"], PROTOCOL);
    let a = s.handle(b"garbage");
    assert!(!a.close);
    assert_eq!(a.response["ok"], false);
    assert_eq!(a.response["error"]["code"], code::PARSE_ERROR);
}

fn hello(token: &str) -> String {
    format!(
        "{}\n",
        json!({ "id": 0, "method": "hello", "params": { "token": token } })
    )
}

struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Client {
    fn connect(addr: SocketAddr) -> Client {
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        Client {
            writer: s.try_clone().unwrap(),
            reader: BufReader::new(s),
        }
    }

    fn send(&mut self, line: &str) -> Value {
        self.writer.write_all(line.as_bytes()).unwrap();
        self.recv()
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
    }

    /// True when the server has closed the connection.
    fn closed(&mut self) -> bool {
        let mut rest = Vec::new();
        matches!(self.reader.read_to_end(&mut rest), Ok(0))
    }
}

fn shell() -> Controlled {
    let (machines, problems) =
        pathcraft_mcp::host::load_machines(concat!(env!("CARGO_MANIFEST_DIR"), "/../../machines"));
    assert!(problems.is_empty(), "{problems:?}");
    let engine = GuardedEngine {
        registry: Registry::new(),
        ctx: Ctx::new(Box::new(DesktopHost), machines),
    };
    Controlled {
        shell: Shell::new(Box::new(engine)),
        inbox: None,
    }
}

/// The whole path: a listener on 127.0.0.1 port 0, a client on a thread, and the UI frames on
/// this thread (the harness), as in the app.
#[test]
fn loopback_runs_commands_and_reads_state() {
    let (outbox, inbox) = channel();
    let mut server = start(0, TOKEN.to_owned(), outbox).unwrap();
    let addr = server.addr();
    assert!(addr.ip().is_loopback());
    let mut c = shell();
    c.inbox = Some(inbox);
    let mut h = pathcraft_ui_egui::harness::controlled(c);

    let client = std::thread::spawn(move || {
        // A web page posting to the port: closed at its first line.
        let mut web = Client::connect(addr);
        let r = web.send("POST / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert_eq!(r["error"]["code"], code::PARSE_ERROR);
        assert!(web.closed());
        // A wrong token: closed.
        let mut bad = Client::connect(addr);
        let r = bad.send(&hello("not-the-token-at-all"));
        assert_eq!(r["error"]["code"], code::UNAUTHORIZED);
        assert!(bad.closed());

        let mut c = Client::connect(addr);
        let r = c.send(&hello(TOKEN));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["id"], 0);
        let r = c.send(
            "{\"id\": 1, \"method\": \"command.run\", \"params\": {\"id\": \"job.new\", \
             \"params\": {\"machine\": \"generic-grbl-300x300\", \"name\": \"ctl\"}}}\n",
        );
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["id"], 1);
        // Errors keep the connection open.
        let r =
            c.send("{\"id\": 2, \"method\": \"command.run\", \"params\": {\"id\": \"no.such\"}}\n");
        assert_eq!(r["error"]["code"], "unknown_command", "{r}");
        let r = c.send("{\"id\": 3, \"method\": \"nope\"}\n");
        assert_eq!(r["error"]["code"], code::UNKNOWN_METHOD);
        let r = c.send("]]]\n");
        assert_eq!(r["error"]["code"], code::PARSE_ERROR);
        // An oversize line is discarded with an error; the next line is served.
        let mut long = vec![b'x'; MAX_LINE_BYTES + 10];
        long.push(b'\n');
        c.writer.write_all(&long).unwrap();
        let r = c.recv();
        assert_eq!(r["error"]["code"], code::LINE_TOO_LONG);
        let r = c.send("{\"id\": \"s\", \"method\": \"ui.state\"}\n");
        assert_eq!(r["id"], "s");
        let s = &r["result"];
        let ids: Vec<&str> = s["log"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap())
            .collect();
        // The window reads the new job and its scene after `job.new`, as after the UI's own
        // New job (M2l.24). The refresh runs in the window's frames while the client goes on,
        // so `no.such` may be logged before or between them: only their order relative to
        // `job.new` and to each other is the contract.
        assert_eq!(
            ids.get(..4),
            Some(&["command.list", "machine.list", "tools.load", "job.new"][..]),
            "{ids:?}"
        );
        let mut rest = ids.get(4..).unwrap_or_default().to_vec();
        let get = rest.iter().position(|id| *id == "job.get");
        let scene = rest.iter().position(|id| *id == "view.scene");
        assert!(
            matches!((get, scene), (Some(g), Some(v)) if g < v),
            "{ids:?}"
        );
        rest.sort_unstable();
        assert_eq!(rest, ["job.get", "no.such", "view.scene"], "{ids:?}");
        assert_eq!(s["open_job"]["job"]["meta"]["name"], "ctl", "{s}");
        // The harness captures no frames, so a screenshot expires with an error.
        let r = c.send("{\"id\": 9, \"method\": \"ui.screenshot\"}\n");
        assert_eq!(
            r["error"]["code"],
            pathcraft_ui_egui::control::code::SCREENSHOT_FAILED
        );
    });
    let mut frames = 0;
    while !client.is_finished() {
        h.step();
        frames += 1;
        assert!(frames < 100_000, "the client did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    client.join().unwrap();
    // The commands are in the shell's log, as UI actions are (after the start-up commands), with
    // the refresh after `job.new` (`job.get`, `view.scene`, M2l.24).
    assert_eq!(
        h.state().shell.log().len(),
        pathcraft_ui_egui::actions::START.len() + 4
    );
    server.stop();
    // Stopped: nothing listens any more.
    assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_err());
}

/// One connection more than the limit is told `busy`; stopping closes the open ones.
#[test]
fn connections_are_limited_and_closed_on_stop() {
    let (outbox, _inbox) = channel();
    let mut server = start(0, TOKEN.to_owned(), outbox).unwrap();
    let mut open: Vec<Client> = (0..MAX_CONNECTIONS)
        .map(|_| {
            let mut c = Client::connect(server.addr());
            assert_eq!(c.send(&hello(TOKEN))["ok"], true);
            c
        })
        .collect();
    let mut extra = Client::connect(server.addr());
    assert_eq!(extra.recv()["error"]["code"], code::BUSY);
    assert!(extra.closed());
    server.stop();
    for c in &mut open {
        assert!(c.closed());
    }
}

/// A connection that never says hello is closed after the hello timeout.
#[test]
fn a_silent_connection_is_closed() {
    let (outbox, _inbox) = channel();
    let server = start_with(0, TOKEN.to_owned(), outbox, Duration::from_millis(200)).unwrap();
    let mut c = Client::connect(server.addr());
    assert_eq!(c.recv()["error"]["code"], code::UNAUTHORIZED);
    assert!(c.closed());
}

#[test]
fn a_port_in_use_is_an_error() {
    let (outbox, _inbox) = channel();
    let server = start(0, TOKEN.to_owned(), outbox.clone()).unwrap();
    assert!(start(server.addr().port(), TOKEN.to_owned(), outbox).is_err());
}
