//! Agent tools: target parsing, window lookup, the MCP protocol and the
//! command line. Nothing here captures the desktop or opens a window.

use serde_json::{json, Value};
use snipping_tool_ul::agent::{self, Target, WindowInfo};
use snipping_tool_ul::capture::ScreenRect;
use snipping_tool_ul::mcp;
use std::io::Write;
use std::process::{Command, Stdio};

fn rect(x: i32, y: i32, width: u32, height: u32) -> ScreenRect {
    ScreenRect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn targets_come_from_explicit_kinds_or_the_detail_given() {
    let t = |v: Value| Target::from_args(&v);
    assert_eq!(t(json!({})), Ok(Target::Screen));
    assert_eq!(t(json!({"monitor": 1})), Ok(Target::Monitor(1)));
    assert_eq!(
        t(json!({"region": "-10,20,300,200"})),
        Ok(Target::Region(rect(-10, 20, 300, 200)))
    );
    assert_eq!(
        t(json!({"window": "Notepad"})),
        Ok(Target::Window("Notepad".into()))
    );
    assert_eq!(t(json!({"target": "foreground"})), Ok(Target::Foreground));
    assert_eq!(t(json!({"target": "monitor"})), Ok(Target::Monitor(0)));
    assert!(t(json!({"target": "region"})).is_err());
    assert!(t(json!({"target": "window", "window": "  "})).is_err());
    assert!(t(json!({"target": "everything"})).is_err());
    assert!(t(json!({"region": "1,2,0,4"})).is_err());
}

#[test]
fn window_lookup_prefers_an_exact_title_then_the_front_most_match() {
    let w = |title: &str, x| WindowInfo {
        title: title.into(),
        rect: rect(x, 0, 100, 100),
        foreground: false,
    };
    let list = [w("Notes - Notepad", 1), w("notepad", 2), w("Notepad++", 3)];
    assert_eq!(agent::find_window(&list, "NOTEPAD").unwrap().rect.x, 2);
    assert_eq!(agent::find_window(&list, "pad+").unwrap().rect.x, 3);
    assert_eq!(agent::find_window(&list, "notes").unwrap().rect.x, 1);
    assert!(agent::find_window(&list, "").is_none());
    assert!(agent::find_window(&list, "Paint").is_none());
}

#[test]
fn previews_shrink_to_the_long_edge_and_stay_valid_png() {
    let rgba = vec![200u8; 3000 * 1000 * 4];
    let png = agent::preview_png(&rgba, 3000, 1000, 1500).unwrap();
    let img = image::load_from_memory(&png).unwrap();
    assert_eq!((img.width(), img.height()), (1500, 500));
    let small = agent::preview_png(&rgba[..40 * 30 * 4], 40, 30, 1500).unwrap();
    let img = image::load_from_memory(&small).unwrap();
    assert_eq!((img.width(), img.height()), (40, 30));
}

#[test]
fn only_image_extensions_copy_as_pictures() {
    for p in ["a.png", "b.JPG", "c.jpeg", "d.webp"] {
        assert!(agent::is_image_path(std::path::Path::new(p)), "{p}");
    }
    for p in ["a.m4a", "b.mp4", "c.txt", "noext"] {
        assert!(!agent::is_image_path(std::path::Path::new(p)), "{p}");
    }
}

fn no_tools(_: &str, _: &Value) -> Result<Vec<Value>, String> {
    panic!("no tool should run")
}

#[test]
fn initialize_negotiates_a_known_protocol_version() {
    let reply = mcp::handle(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
        &mut no_tools,
    )
    .unwrap();
    assert_eq!(reply["id"], 1);
    assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(reply["result"]["serverInfo"]["name"], "snipping-tool-ul");
    assert!(reply["result"]["capabilities"]["tools"].is_object());

    let reply = mcp::handle(
        &json!({"jsonrpc": "2.0", "id": "a", "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
        &mut no_tools,
    )
    .unwrap();
    assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
}

#[test]
fn notifications_get_no_reply_and_unknown_methods_an_error() {
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert!(mcp::handle(&note, &mut no_tools).is_none());
    let reply = mcp::handle(
        &json!({"jsonrpc": "2.0", "id": 7, "method": "resources/list"}),
        &mut no_tools,
    )
    .unwrap();
    assert_eq!(reply["error"]["code"], -32601);
    let ping = mcp::handle(
        &json!({"jsonrpc": "2.0", "id": 8, "method": "ping"}),
        &mut no_tools,
    )
    .unwrap();
    assert_eq!(ping["result"], json!({}));
}

#[test]
fn every_listed_tool_has_a_name_description_and_object_schema() {
    let list = mcp::tool_list();
    let tools = list["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for expected in [
        "screenshot",
        "read_text",
        "list_monitors",
        "list_windows",
        "copy_to_clipboard",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} missing from {names:?}"
        );
    }
    assert_eq!(
        names.contains(&"record_voice_note"),
        cfg!(windows),
        "voice notes are Windows only"
    );
    for t in tools {
        assert!(!t["description"].as_str().unwrap().is_empty());
        assert_eq!(t["inputSchema"]["type"], "object");
    }
}

#[test]
fn tool_calls_pass_arguments_through_and_report_failures_as_tool_errors() {
    let mut seen = Vec::new();
    let mut call = |name: &str, args: &Value| -> Result<Vec<Value>, String> {
        seen.push((name.to_string(), args.clone()));
        if name == "broken" {
            Err("it broke".into())
        } else {
            Ok(vec![mcp::text("fine")])
        }
    };
    let ok = mcp::handle(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "screenshot", "arguments": {"monitor": 1}}}),
        &mut call,
    )
    .unwrap();
    assert_eq!(ok["result"]["isError"], false);
    assert_eq!(ok["result"]["content"][0]["text"], "fine");
    let bad = mcp::handle(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "broken"}}),
        &mut call,
    )
    .unwrap();
    assert_eq!(bad["result"]["isError"], true);
    assert_eq!(bad["result"]["content"][0]["text"], "it broke");
    assert_eq!(seen[0], ("screenshot".into(), json!({"monitor": 1})));
    assert_eq!(seen[1], ("broken".into(), json!({})));
}

#[test]
fn the_server_answers_line_by_line_and_survives_bad_json() {
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        "\n\n",
        "not json\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"[{"jsonrpc":"2.0","id":2,"method":"ping"},{"jsonrpc":"2.0","id":3,"method":"ping"}]"#,
        "\n"
    );
    let mut out = Vec::new();
    mcp::serve(input.as_bytes(), &mut out, &mut no_tools).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["error"]["code"], -32700);
    assert_eq!(lines[2].as_array().unwrap().len(), 2);
}

/// Runs the app with stdin text; kills it after 30 s.
fn run_app(args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_snipping-tool-ul"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start snipping-tool-ul");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("snipping-tool-ul {args:?} did not exit");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_mcp_command_speaks_over_pipes() {
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"copy_to_clipboard","arguments":{}}}"#,
        "\n"
    );
    let (code, stdout, stderr) = run_app(&["mcp"], input);
    assert_eq!(code, 0, "stderr: {stderr}");
    let replies: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l:?}")))
        .collect();
    assert_eq!(replies.len(), 3, "stdout: {stdout:?}");
    assert_eq!(
        replies[0]["result"]["serverInfo"]["name"],
        "snipping-tool-ul"
    );
    assert!(replies[1]["result"]["tools"].as_array().unwrap().len() >= 5);
    assert_eq!(replies[2]["result"]["isError"], true);
    assert!(!stdout.contains("INFO"), "a log line reached stdout");
}

#[test]
fn ocr_command_reads_rendered_text_from_a_file() {
    let font = fontdue::Font::from_bytes(
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/font.ttf")).unwrap(),
        fontdue::FontSettings::default(),
    )
    .unwrap();
    let (w, h) = (900u32, 160u32);
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255]));
    let mut x = 30.0f32;
    for ch in "SNIPPING 12345".chars() {
        let (m, cov) = font.rasterize(ch, 64.0);
        let top = 110 - m.height as i32 - m.ymin;
        for (i, c) in cov.iter().enumerate() {
            let px = x as i32 + m.xmin + (i % m.width.max(1)) as i32;
            let py = top + (i / m.width.max(1)) as i32;
            if *c > 0 && px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                let v = 255 - *c;
                img.put_pixel(px as u32, py as u32, image::Rgba([v, v, v, 255]));
            }
        }
        x += m.advance_width;
    }
    let dir = std::env::temp_dir().join(format!("ul-agent-ocr-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("text.png");
    img.save(&path).unwrap();
    let (code, stdout, stderr) = run_app(&["ocr", path.to_str().unwrap()], "");
    let _ = std::fs::remove_dir_all(&dir);
    if !cfg!(windows) {
        assert_ne!(code, 0, "OCR is Windows only");
        return;
    }
    assert_eq!(code, 0, "stderr: {stderr}");
    let text = stdout.to_uppercase();
    assert!(
        text.contains("SNIPPING") && text.contains("12345"),
        "{stdout:?}"
    );
}

#[test]
fn ocr_command_reports_a_missing_file() {
    let (code, stdout, stderr) = run_app(&["ocr", "no-such-file.png"], "");
    assert_eq!(code, 1);
    assert!(stdout.trim().is_empty());
    assert!(stderr.contains("no-such-file.png"), "{stderr}");
}
