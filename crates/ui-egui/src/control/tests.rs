use super::*;
use crate::harness::Queryable;
use crate::harness::controlled;
use crate::harness::shell;
use egui::Color32;
use egui::ViewportId;
use std::time::Duration;

fn setup() -> (Outbox, egui_kittest::Harness<'static, Controlled>) {
    let (outbox, inbox) = channel();
    let h = controlled(Controlled {
        shell: shell(),
        inbox: Some(inbox),
    });
    (outbox, h)
}

fn answer(rx: &mpsc::Receiver<Reply>) -> Reply {
    rx.recv_timeout(Duration::from_secs(5)).unwrap()
}

/// A command from the control channel runs through the shell's dispatch and is logged in the
/// Commands tab, after the shell's own first command.
#[test]
fn a_command_runs_through_the_shell_and_is_logged() {
    let (outbox, mut h) = setup();
    let rx = outbox
        .submit(UiRequest::CommandRun {
            id: "job.new".into(),
            params: json!({ "machine": "nope" }),
        })
        .unwrap();
    h.step();
    let err = answer(&rx).unwrap_err();
    assert_eq!(err["code"], "invalid_job", "{err}");
    assert_eq!(err["diagnostics"][0]["code"], "unknown_reference", "{err}");
    let rx = outbox
        .submit(UiRequest::CommandRun {
            id: "command.list".into(),
            params: json!({}),
        })
        .unwrap();
    h.step();
    let ok = answer(&rx).unwrap();
    assert!(ok["value"].as_array().is_some_and(|a| !a.is_empty()));
    let ids: Vec<&str> = h
        .state()
        .shell
        .log()
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "command.list",
            "machine.list",
            "tools.load",
            "job.new",
            "command.list"
        ]
    );
    h.get_by_label("Commands").click();
    h.run();
    h.get_by_label(r#"pathcraft-cli call job.new '{"machine":"nope"}'"#);
}

/// `ui.state` reads what the shell shows, and the open job, without a log entry of its own.
#[test]
fn ui_state_reads_the_shell() {
    let (outbox, mut h) = setup();
    h.get_by_label("Commands").click();
    h.run();
    let rx = outbox.submit(UiRequest::State).unwrap();
    h.step();
    let s = answer(&rx).unwrap();
    assert_eq!(s["ribbon_tab"], "Job");
    assert_eq!(s["left_tab"], "Job tree");
    assert_eq!(s["selected_node"], Value::Null);
    assert_eq!(s["bottom_tab"], "Commands");
    assert_eq!(s["setups"], json!([]));
    assert_eq!(s["selected_setup"], Value::Null);
    assert_eq!(s["notices"], json!([]));
    assert_eq!(s["status_bar"][0], "Units: mm");
    assert_eq!(s["status_bar"][6], "Export locked: no job open");
    assert!(s["command_count"].as_u64().is_some_and(|n| n > 10));
    assert_eq!(s["log"][0]["id"], "command.list");
    assert_eq!(s["log"][0]["cli"], "pathcraft-cli call command.list '{}'");
    assert_eq!(s["log"][0]["error"], Value::Null);
    assert_eq!(s["open_job"], Value::Null);
    assert_eq!(s["open_job_error"], Value::Null);
    assert_eq!(
        h.state().shell.log().len(),
        crate::actions::START.len(),
        "ui.state logs nothing"
    );
}

/// A screenshot asks the viewport for a capture and answers with the PNG once it arrives.
#[test]
fn a_screenshot_is_answered_from_the_captured_frame() {
    let (outbox, mut h) = setup();
    let rx = outbox.submit(UiRequest::Screenshot).unwrap();
    h.step();
    let cmds = &h.output().viewport_output[&ViewportId::ROOT].commands;
    let callback = cmds
        .iter()
        .find_map(|c| match c {
            ViewportCommand::Screenshot(cb) => Some(cb.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no screenshot command in {cmds:?}"));
    assert_eq!(h.state().inbox.as_ref().unwrap().screenshots_waiting(), 1);
    let mut img = ColorImage::filled([4, 3], Color32::from_rgb(10, 20, 30));
    img.pixels[0] = Color32::RED;
    // What a renderer does once it has read the frame back.
    callback.complete(Arc::new(img));
    h.step();
    let shot = answer(&rx).unwrap();
    assert_eq!(shot["width"], 4);
    assert_eq!(shot["height"], 3);
    let b64 = shot["png_base64"].as_str().unwrap();
    // "\x89PNG\r\n\x1a\n" in base64.
    assert!(b64.starts_with("iVBORw0KGgo"), "{b64}");
    assert_eq!(h.state().inbox.as_ref().unwrap().screenshots_waiting(), 0);
}

/// A renderer that never captures (this harness) fails the screenshot instead of holding it.
#[test]
fn a_screenshot_without_a_capture_expires() {
    let (outbox, mut h) = setup();
    let rx = outbox.submit(UiRequest::Screenshot).unwrap();
    for _ in 0..=SCREENSHOT_FRAMES + 1 {
        h.step();
    }
    let err = answer(&rx).unwrap_err();
    assert_eq!(err["code"], code::SCREENSHOT_FAILED);
}

#[test]
fn too_many_screenshots_are_busy() {
    let (outbox, mut h) = setup();
    let rxs: Vec<_> = (0..=MAX_SCREENSHOTS)
        .map(|_| outbox.submit(UiRequest::Screenshot).unwrap())
        .collect();
    h.step();
    let busy = answer(rxs.last().unwrap()).unwrap_err();
    assert_eq!(busy["code"], code::BUSY);
}

#[test]
fn a_full_queue_is_busy_and_a_closed_ui_is_reported() {
    let (outbox, h) = setup();
    let held: Vec<_> = (0..MAX_QUEUED)
        .map(|_| outbox.submit(UiRequest::State).unwrap())
        .collect();
    let e = outbox.submit(UiRequest::State).unwrap_err();
    assert_eq!(e["code"], code::BUSY);
    drop(h);
    let e = outbox.submit(UiRequest::State).unwrap_err();
    assert_eq!(e["code"], code::UI_CLOSED);
    // The queued requests' answers are gone with the UI: their receivers see a disconnect.
    assert!(held[0].recv_timeout(Duration::from_secs(1)).is_err());
}

#[test]
fn malformed_frames_are_errors_not_panics() {
    let empty = ColorImage::new([0, 0], vec![]);
    assert_eq!(
        screenshot_result(&empty, 1.0).unwrap_err()["code"],
        code::SCREENSHOT_FAILED
    );
    let short = ColorImage {
        size: [5, 5],
        source_size: egui::Vec2::splat(5.0),
        pixels: vec![Color32::BLACK; 3],
    };
    assert_eq!(
        screenshot_result(&short, 1.0).unwrap_err()["code"],
        code::SCREENSHOT_FAILED
    );
}

/// `job.open`, `job.new` and `job.close` from the control channel replace the window's
/// workspace as the UI's own actions do (M2l.24): the job's tree and title, then the start
/// screen.
#[test]
fn job_open_and_close_refresh_the_window() {
    let job = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/07-pocket-rect/job.json"
    ))
    .unwrap();
    let dxf = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/07-pocket-rect/part.dxf"
    ))
    .unwrap();
    let mut host = crate::harness::MemHost::default();
    host.files.insert(crate::abs!("/w/07/job.json").into(), job);
    host.files.insert(crate::abs!("/w/07/part.dxf").into(), dxf);
    let (outbox, inbox) = channel();
    let mut h = controlled(Controlled {
        shell: crate::harness::shell_with(host),
        inbox: Some(inbox),
    });
    h.run();
    h.get_by_label("Start a new job");
    let run = |h: &mut egui_kittest::Harness<'static, Controlled>, id: &str, params: Value| {
        let rx = outbox
            .submit(UiRequest::CommandRun {
                id: id.into(),
                params,
            })
            .unwrap();
        h.step();
        let reply = answer(&rx);
        h.run();
        reply
    };
    run(
        &mut h,
        "job.open",
        json!({ "path": crate::abs!("/w/07/job.json") }),
    )
    .unwrap();
    assert!(h.query_by_label("Start a new job").is_none());
    assert_eq!(
        h.state().shell.job().unwrap()["meta"]["name"],
        "07-pocket-rect"
    );
    h.get_by_label("The job");
    run(&mut h, "job.close", json!({})).unwrap();
    assert!(h.state().shell.job().is_none());
    h.get_by_label("Start a new job");
    run(
        &mut h,
        "job.new",
        json!({ "machine": "generic-grbl-300x300" }),
    )
    .unwrap();
    assert!(h.state().shell.job().is_some());
    assert!(h.query_by_label("Start a new job").is_none());
    // A command that fails changes nothing.
    let err = run(
        &mut h,
        "job.open",
        json!({ "path": crate::abs!("/w/none.json") }),
    );
    assert!(err.is_err());
    assert!(h.state().shell.job().is_some());
}
