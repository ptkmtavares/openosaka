//! `openosaka debug mcp` over stdio. Tier 1 needs no content: the handshake, the tool list, a refusal when no world can
//! start, and that stdout carries nothing but JSON-RPC. Tier 2 (`OPENOSAKA_CONTENT`) starts a world, steps it, forces an
//! action and reads it back, and captures a frame.
#![cfg(feature = "debug")]
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};

use serde_json::{Value, json};

/// A running server and its stdout, one JSON-RPC message per line. Every line read must parse as JSON-RPC 2.0.
struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    id: u64,
}

impl Server {
    /// `settings` is a scratch settings file, so no user settings are read or created; `content` is optional.
    fn start(settings: &Path, content: Option<&Path>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_openosaka"));
        command.args(["debug", "mcp"]).arg("--config").arg(settings);
        if let Some(content) = content {
            command.arg("--content").arg(content);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn openosaka debug mcp");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("piped stdout");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        Self { child, stdin, lines, id: 0 }
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{message}").expect("write to the server");
        stdin.flush().expect("flush");
    }

    fn notify(&mut self, method: &str) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method }));
    }

    /// Sends a request and returns its `result`, after checking every line that arrives on the way.
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(120))
                .unwrap_or_else(|error| panic!("no answer to {method}: {error}"));
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|error| panic!("stdout line is not JSON ({error}): {line:?}"));
            assert_eq!(message["jsonrpc"], "2.0", "stdout line is not JSON-RPC: {line:?}");
            if message["id"] == id {
                assert!(message.get("error").is_none(), "{method} failed: {message}");
                return message["result"].clone();
            }
        }
    }

    fn initialize(&mut self) -> Value {
        let result = self.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "openosaka-test", "version": "0" } }),
        );
        self.notify("notifications/initialized");
        result
    }

    /// A tool call: `(is_error, content blocks)`.
    fn tool(&mut self, name: &str, arguments: Value) -> (bool, Vec<Value>) {
        let result = self.request("tools/call", json!({ "name": name, "arguments": arguments }));
        let content = result["content"].as_array().cloned().unwrap_or_default();
        (result["isError"] == true, content)
    }

    /// A tool call that must succeed and answer one JSON text block.
    fn json(&mut self, name: &str, arguments: Value) -> Value {
        let (is_error, content) = self.tool(name, arguments);
        let text = content.first().and_then(|block| block["text"].as_str()).unwrap_or_default().to_owned();
        assert!(!is_error, "{name} was refused: {text}");
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{name} answered no JSON ({error}): {text}"))
    }

    /// Closes stdin as a client does when it ends; the server must exit by itself with nothing else on stdout.
    fn finish(mut self) {
        drop(self.stdin.take());
        let status = self.child.wait().expect("wait for the server");
        assert!(status.success(), "the server exited with {status}");
        for line in self.lines.try_iter() {
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|error| panic!("stdout line is not JSON ({error}): {line:?}"));
            assert_eq!(message["jsonrpc"], "2.0", "{line:?}");
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Disposable directory holding a settings file path that does not exist yet (the server creates it with defaults).
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static SEQUENCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique =
            format!("{name}-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mcp").join(unique);
        std::fs::create_dir_all(&path).expect("create the scratch directory");
        Self(path)
    }

    fn settings(&self) -> PathBuf {
        self.0.join("settings.toml")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn content() -> PathBuf {
    let dir = std::env::var_os("OPENOSAKA_CONTENT")
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
    assert!(
        dir.join("base/content.toml").is_file(),
        "OPENOSAKA_CONTENT={} holds no imported base content",
        dir.display()
    );
    dir
}

#[test]
fn the_server_handshakes_lists_its_tools_and_keeps_stdout_to_the_protocol() {
    let scratch = Scratch::new("handshake");
    let mut server = Server::start(&scratch.settings(), None);
    let init = server.initialize();
    assert_eq!(init["serverInfo"]["name"], "openosaka");
    assert!(init["capabilities"]["tools"].is_object(), "{init}");

    let tools = server.request("tools/list", json!({}));
    let names: Vec<&str> =
        tools["tools"].as_array().expect("tool list").iter().filter_map(|tool| tool["name"].as_str()).collect();
    for expected in [
        "world_start",
        "world_replay",
        "world_step",
        "world_state",
        "events_drain",
        "force_action",
        "play_animation",
        "walk_to",
        "set_autonomy",
        "set_actor",
        "set_time",
        "set_simulation",
        "item_grant",
        "item_revoke",
        "shop_offer",
        "shop_expire",
        "shop_buy",
        "trigger_ending",
        "list_actions",
        "list_animations",
        "list_items",
        "config_get",
        "config_set",
        "frame_capture",
    ] {
        assert!(names.contains(&expected), "tool {expected} is missing from {names:?}");
    }
    let start = tools["tools"]
        .as_array()
        .and_then(|tools| tools.iter().find(|tool| tool["name"] == "world_start"))
        .expect("world_start");
    assert!(start["inputSchema"]["properties"]["seed"].is_object(), "the parameters carry a JSON schema: {start}");

    // The static listings need no world.
    let actions = server.json("list_actions", json!({}));
    assert!(
        actions.as_array().expect("actions").iter().any(|action| action["name"] == "walk" && action["kind"] == "walk")
    );
    let clips = server.json("list_animations", json!({}));
    assert!(clips.as_array().expect("clips").iter().all(|clip| clip["kind"] == "clip" || clip["kind"] == "wrapper"));
    assert!(
        server
            .json("list_items", json!({}))
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["key"] == "ending" && item["ending"] == true)
    );

    // Without a world, or without content, a call is a readable tool error, not a protocol failure.
    let (refused, content) = server.tool("world_state", json!({}));
    assert!(refused && content[0]["text"].as_str().is_some_and(|text| text.contains("world_start")), "{content:?}");
    let (refused, content) = server.tool("world_start", json!({ "seed": 1 }));
    assert!(refused && content[0]["text"].as_str().is_some_and(|text| text.contains("content")), "{content:?}");
    let config = server.json("config_get", json!({}));
    assert!(config["content_error"].is_string(), "{config}");
    server.finish();
}

#[test]
fn help_says_how_to_register_the_server() {
    let output = Command::new(env!("CARGO_BIN_EXE_openosaka"))
        .args(["debug", "mcp", "--help"])
        .output()
        .expect("run openosaka debug mcp --help");
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).expect("UTF-8 help");
    assert!(
        help.contains("mcpServers") && help.contains("\"command\": \"/path/to/openosaka\"") && help.contains("\"mcp\""),
        "{help}"
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_world_starts_steps_takes_a_forced_action_and_reports_it() {
    let scratch = Scratch::new("round-trip");
    let content = content();
    let mut server = Server::start(&scratch.settings(), Some(&content));
    server.initialize();

    let started = server.json("world_start", json!({ "seed": 7 }));
    assert_eq!(started["state"]["updates"], 0);
    let stepped = server.json("world_step", json!({ "passes": 600 }));
    assert_eq!(stepped["state"]["updates"], 600);

    let money = 12_345;
    server.json("set_autonomy", json!({ "enabled": false }));
    server.json("set_actor", json!({ "money": money, "need_50": 1.5 }));
    server.json("play_animation", json!({ "clip": "sleep", "duration_ms": 3000 }));
    let after = server.json("world_step", json!({ "passes": 5 }));
    assert_eq!(after["state"]["action"], "sleep", "{after}");
    assert!(
        after["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|event| event["kind"] == "action_started" && event["detail"] == "sleep")
    );
    // The forced relocation of the actor leaves her dress and hair on her (it used to strand the dress as a long streak).
    let reach = &after["state"]["reach"];
    assert!(
        reach["cloth"].as_f64().is_some_and(|cloth| cloth < 100.0)
            && reach["hair"].as_f64().is_some_and(|hair| hair < 10.0),
        "{reach}"
    );
    let state = server.json("world_state", json!({}));
    assert_eq!((state["money"].as_u64(), state["autonomous"].as_bool()), (Some(money), Some(false)));
    assert_eq!(state["needs"]["need_50"], 1.5);
    // The physics summary: the garment pieces, the body deviation and (while `secondary_physics` is on, its default) the counters.
    #[cfg(feature = "modern-physics")]
    {
        assert!(!state["physics"]["secondary"].is_null(), "on by default: {}", state["physics"]);
        server.json("config_set", json!({ "secondary_physics": false }));
        let off = server.json("world_state", json!({}));
        assert!(off["physics"]["secondary"].is_null(), "off when switched off: {}", off["physics"]);
        server.json("config_set", json!({ "secondary_physics": true }));
        server.json("world_step", json!({ "passes": 5 }));
    }
    let state = server.json("world_state", json!({}));
    let physics = &state["physics"];
    assert!(
        physics["cloth"].as_array().is_some_and(|pieces| !pieces.is_empty() && pieces[0]["loose"].as_u64() > Some(0))
    );
    assert!(physics["body_deviation"]["max"].is_number(), "{physics}");
    #[cfg(feature = "modern-physics")]
    assert!(
        physics["secondary"]["pushed"].is_number() && physics["secondary"]["mean_microseconds"].is_number(),
        "{physics}"
    );

    // A wrong name is refused with the valid ones, and the world carries on.
    let (refused, content) = server.tool("force_action", json!({ "action": "dance" }));
    let text = content[0]["text"].as_str().expect("text");
    assert!(refused && text.contains("unknown action") && text.contains("walk"), "{text}");
    assert_eq!(server.json("world_state", json!({}))["action"], "sleep");

    // A second world_start replaces the first.
    let again = server.json("world_start", json!({ "seed": 7, "canvas": "small" }));
    assert_eq!(again["state"]["updates"], 0);
    assert_eq!(again["state"]["options"]["canvas"], "small");
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
#[cfg(feature = "window")]
fn a_frame_is_captured_as_a_png_of_the_canvas() {
    let scratch = Scratch::new("capture");
    let content = content();
    let mut server = Server::start(&scratch.settings(), Some(&content));
    server.initialize();
    server.json("world_start", json!({ "seed": 7 }));
    server.json("world_step", json!({ "passes": 600 }));
    let (refused, blocks) = server.tool("frame_capture", json!({}));
    assert!(!refused, "{blocks:?}");
    let image = blocks.iter().find(|block| block["type"] == "image").expect("an image block");
    assert_eq!(image["mimeType"], "image/png");
    let info: Value = serde_json::from_str(blocks.iter().find_map(|block| block["text"].as_str()).expect("info text"))
        .expect("info JSON");
    assert_eq!((info["width"].as_u64(), info["height"].as_u64()), (Some(800), Some(600)));
    assert!(image["data"].as_str().is_some_and(|data| data.starts_with("iVBORw0KGgo")), "PNG signature in base64");
    server.finish();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
#[cfg(feature = "window")]
fn every_shop_offer_renders() {
    let scratch = Scratch::new("shop-items");
    let content = content();
    let mut server = Server::start(&scratch.settings(), Some(&content));
    server.initialize();
    server.json("world_start", json!({ "seed": 1 }));
    server.json("world_step", json!({ "passes": 40 }));
    let items = server.json("list_items", json!({}));
    let keys: Vec<String> =
        items.as_array().expect("items").iter().map(|item| item["key"].as_str().expect("key").to_owned()).collect();
    // The overlay skin draws (bodyBlade's pieces, nenekoCap's cap) carry the overlay projection, not the camera's.
    assert!(keys.iter().any(|key| key == "nenekoCap"));
    assert!(keys.iter().any(|key| key == "bodyBlade"));
    for key in &keys {
        server.json("shop_offer", json!({ "key": key }));
        server.json("world_step", json!({ "passes": 3 }));
        let (refused, blocks) = server.tool("frame_capture", json!({}));
        let text = blocks.iter().find_map(|block| block["text"].as_str()).unwrap_or_default();
        assert!(!refused, "the shop offer {key} does not render: {text}");
    }
    server.finish();
}
