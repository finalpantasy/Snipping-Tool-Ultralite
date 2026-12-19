//! A Model Context Protocol server on stdin/stdout (`snipping-tool-ul mcp`),
//! so AI agents can take screenshots, read text and copy results through UL.
//! Messages are newline-delimited JSON-RPC 2.0. Logs stay on stderr.

use crate::agent::{self, Target};
use base64::Engine;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// Long edge of screenshots returned inline; full size stays in the saved file.
const DEFAULT_PREVIEW_SIDE: u32 = 1568;

/// Runs one tool. `Ok` holds MCP content items; `Err` becomes an error result.
pub type CallTool<'a> = dyn FnMut(&str, &Value) -> Result<Vec<Value>, String> + 'a;

pub fn text(s: impl Into<String>) -> Value {
    json!({"type": "text", "text": s.into()})
}

fn target_schema() -> Value {
    json!({
        "target": {"type": "string", "enum": ["screen", "monitor", "region", "window", "foreground"],
                   "description": "What to capture. Default: inferred from monitor/region/window, else the whole screen."},
        "monitor": {"type": "integer", "minimum": 0, "description": "Monitor number from list_monitors."},
        "region": {"type": "string", "description": "Physical pixels \"x,y,width,height\"; negative x/y allowed."},
        "window": {"type": "string", "description": "Part of a window title from list_windows (any case)."}
    })
}

fn with(mut base: Value, extra: Value) -> Value {
    if let (Some(b), Some(e)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            b.insert(k.clone(), v.clone());
        }
    }
    base
}

pub fn tool_list() -> Value {
    let read_only = json!({"readOnlyHint": true, "openWorldHint": false});
    let mut tools = vec![
        json!({
            "name": "screenshot",
            "title": "Take a screenshot",
            "description": "Capture the screen, one monitor, a region, a window or the focused window. Saves a PNG (path returned) and returns a preview image. Optionally copies it to the clipboard.",
            "inputSchema": {"type": "object", "properties": with(target_schema(), json!({
                "path": {"type": "string", "description": "Where to save (.png, .jpg or .webp). Default: a temp file."},
                "clipboard": {"type": "boolean", "description": "Also copy the screenshot to the clipboard. Default false."},
                "include_image": {"type": "boolean", "description": "Return the image inline. Default true."},
                "max_side": {"type": "integer", "minimum": 64, "description": "Long edge of the inline image in pixels. Default 1568."}
            }))}
        }),
        json!({
            "name": "read_text",
            "title": "Read text (OCR)",
            "description": "Read the text in an image file, or capture a screen area and read it, with Windows' built-in OCR. Fully local.",
            "inputSchema": {"type": "object", "properties": with(target_schema(), json!({
                "path": {"type": "string", "description": "Image file to read. When given, nothing is captured."},
                "words": {"type": "boolean", "description": "Return each word with its box instead of plain text. Default false."}
            }))},
            "annotations": read_only
        }),
        json!({
            "name": "list_monitors",
            "title": "List monitors",
            "description": "Monitors with their physical desktop rectangles, numbered for screenshot's monitor.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": read_only
        }),
        json!({
            "name": "list_windows",
            "title": "List windows",
            "description": "Visible windows, front to back, with titles and rectangles; the focused one is marked.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": read_only
        }),
        json!({
            "name": "copy_to_clipboard",
            "title": "Copy to clipboard",
            "description": "Put a file on the clipboard: images as pictures, other files (audio, video, documents) as the file, ready to paste into chats, email or a folder.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string", "description": "File to copy."}
            }, "required": ["path"]}
        }),
    ];
    if cfg!(windows) {
        tools.push(json!({
            "name": "record_voice_note",
            "title": "Record a voice note",
            "description": "Record the microphone and/or PC sound for a number of seconds to an .m4a file, then copy the file to the clipboard.",
            "inputSchema": {"type": "object", "properties": {
                "seconds": {"type": "number", "minimum": 0.5, "maximum": 600, "description": "How long to record."},
                "microphone": {"type": "boolean", "description": "Record the microphone. Default true."},
                "pc_sound": {"type": "boolean", "description": "Record what the PC plays. Default false."},
                "path": {"type": "string", "description": "Where to save. Default: Videos\\Snipping Tool UL."}
            }, "required": ["seconds"]}
        }));
    }
    json!({ "tools": tools })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Answers one JSON-RPC message. Notifications get no answer.
pub fn handle(msg: &Value, call: &mut CallTool<'_>) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str);
    let Some(method) = method else {
        // A response or garbage; answer only if it carries an id.
        return id.map(|id| error(id, -32600, "Invalid request"));
    };
    let id = id?; // notifications (initialized, cancelled) need no reply
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "snipping-tool-ul", "title": "Snipping Tool UL", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Screenshots, OCR, clipboard and voice notes on the user's computer. Coordinates are physical desktop pixels. Use list_windows or list_monitors to aim a screenshot."
            })
        }
        "ping" => json!({}),
        "tools/list" => tool_list(),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(name, &args) {
                Ok(content) => json!({"content": content, "isError": false}),
                Err(e) => json!({"content": [text(e)], "isError": true}),
            }
        }
        _ => return Some(error(id, -32601, &format!("Method not found: {method}"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Serves until stdin closes.
pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    call: &mut CallTool<'_>,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| handle(m, call)).collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(msg) => handle(&msg, call),
            Err(e) => Some(error(Value::Null, -32700, &format!("Parse error: {e}"))),
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn arg_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// The real tools, on this computer.
pub fn call_tool(name: &str, args: &Value) -> Result<Vec<Value>, String> {
    match name {
        "screenshot" => {
            let shot = agent::capture(&Target::from_args(args)?)?;
            let path = arg_str(args, "path")
                .map(PathBuf::from)
                .unwrap_or_else(agent::temp_shot_path);
            agent::save(&shot, &path)?;
            let clipboard = arg_bool(args, "clipboard", false);
            if clipboard {
                agent::copy_image(&shot.rgba, shot.rect.width, shot.rect.height)?;
            }
            let info =
                json!({"path": path, "rect": agent::rect_json(shot.rect), "copied": clipboard});
            let mut content = vec![text(info.to_string())];
            if arg_bool(args, "include_image", true) {
                let side = args
                    .get("max_side")
                    .and_then(Value::as_u64)
                    .map_or(DEFAULT_PREVIEW_SIDE, |s| s.clamp(64, 8192) as u32);
                let png = agent::preview_png(&shot.rgba, shot.rect.width, shot.rect.height, side)?;
                content.push(json!({
                    "type": "image",
                    "mimeType": "image/png",
                    "data": base64::engine::general_purpose::STANDARD.encode(png)
                }));
            }
            Ok(content)
        }
        "read_text" => {
            let (rgba, w, h) = match arg_str(args, "path") {
                Some(p) => agent::load_image(std::path::Path::new(p))?,
                None => {
                    let shot = agent::capture(&Target::from_args(args)?)?;
                    (shot.rgba, shot.rect.width, shot.rect.height)
                }
            };
            if arg_bool(args, "words", false) {
                Ok(vec![text(agent::ocr_words(rgba, w, h)?.to_string())])
            } else {
                Ok(vec![text(agent::ocr(rgba, w, h)?)])
            }
        }
        "list_monitors" => {
            let list: Vec<Value> = agent::monitors()
                .into_iter()
                .enumerate()
                .map(|(i, r)| with(json!({"monitor": i}), agent::rect_json(r)))
                .collect();
            Ok(vec![text(Value::Array(list).to_string())])
        }
        "list_windows" => {
            let list: Vec<Value> = agent::windows()
                .into_iter()
                .map(|w| json!({"title": w.title, "rect": agent::rect_json(w.rect), "focused": w.foreground}))
                .collect();
            Ok(vec![text(Value::Array(list).to_string())])
        }
        "copy_to_clipboard" => {
            let path = arg_str(args, "path").ok_or("path is required")?;
            let kind = agent::copy_file(std::path::Path::new(path))?;
            Ok(vec![text(format!(
                "Copied {path} to the clipboard as {kind}"
            ))])
        }
        #[cfg(windows)]
        "record_voice_note" => {
            let seconds = args
                .get("seconds")
                .and_then(Value::as_f64)
                .ok_or("seconds is required")?;
            let out = arg_str(args, "path").map(PathBuf::from);
            let note = agent::voice_note(
                seconds,
                arg_bool(args, "microphone", true),
                arg_bool(args, "pc_sound", false),
                out.as_deref(),
            )?;
            let mut info = json!({"path": note.path, "seconds": note.seconds, "bytes": note.bytes, "copied": true});
            if let Some(w) = note.warning {
                info["warning"] = json!(w);
            }
            Ok(vec![text(info.to_string())])
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
}
