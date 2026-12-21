//! A client of `openosaka debug mcp` over stdio.
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

/// A running server and its stdout, one JSON-RPC message per line. Every line read must parse as JSON-RPC 2.0.
pub(crate) struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    id: u64,
}

impl Server {
    /// `settings` is a scratch settings file, so no user settings are read or created; `content` is optional.
    pub(crate) fn start(settings: &Path, content: Option<&Path>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_openosaka"));
        command.args(["debug", "mcp"]).arg("--config").arg(settings).env("OPENOSAKA_LOG", "debug");
        if let Some(content) = content {
            command.arg("--content").arg(content);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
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
    pub(crate) fn request(&mut self, method: &str, params: Value) -> Value {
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

    pub(crate) fn initialize(&mut self) -> Value {
        let result = self.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "openosaka-test", "version": "0" } }),
        );
        self.notify("notifications/initialized");
        result
    }

    /// A tool call: `(is_error, content blocks)`.
    pub(crate) fn tool(&mut self, name: &str, arguments: Value) -> (bool, Vec<Value>) {
        let result = self.request("tools/call", json!({ "name": name, "arguments": arguments }));
        let content = result["content"].as_array().cloned().unwrap_or_default();
        (result["isError"] == true, content)
    }

    /// The whole answer, result or protocol error, to a tool call that may be refused either way.
    pub(crate) fn answer(&mut self, name: &str, arguments: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(120))
                .unwrap_or_else(|error| panic!("no answer to {name}: {error}"));
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|error| panic!("stdout line is not JSON ({error}): {line:?}"));
            if message["id"] == id {
                return message;
            }
        }
    }

    /// A tool call that must succeed and answer one JSON text block.
    pub(crate) fn json(&mut self, name: &str, arguments: Value) -> Value {
        let (is_error, content) = self.tool(name, arguments);
        let text = content.first().and_then(|block| block["text"].as_str()).unwrap_or_default().to_owned();
        assert!(!is_error, "{name} was refused: {text}");
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{name} answered no JSON ({error}): {text}"))
    }

    /// Waits at most `timeout` for the server to exit.
    pub(crate) fn wait_for_exit(&mut self, timeout: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("check server exit") {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Closes stdin as a client does when it ends; the server must exit by itself with nothing else on stdout.
    pub(crate) fn finish(mut self) {
        drop(self.stdin.take());
        let status = self.wait_for_exit(Duration::from_secs(10)).expect("server did not exit after stdin closed");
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

/// A testkit scratch directory holding a settings file path that does not exist yet (the server creates it with
/// defaults).
pub(crate) struct Scratch(openosaka_testkit::Scratch);

impl Scratch {
    pub(crate) fn new(name: &str) -> Self {
        Self(openosaka_testkit::Scratch::new(&format!("mcp-{name}")))
    }

    pub(crate) fn settings(&self) -> PathBuf {
        self.0.join("settings.toml")
    }
}

/// An MCP session that starts a world on the imported content.
pub(crate) fn started(name: &str, seed: u64, passes: u64) -> (Scratch, Server) {
    let scratch = Scratch::new(name);
    let content = openosaka_testkit::content();
    let mut server = Server::start(&scratch.settings(), Some(&content));
    server.initialize();
    let began = server.json("world_start", json!({ "seed": seed }));
    assert_eq!(began["state"]["updates"], 0);
    let stepped = server.json("world_step", json!({ "passes": passes }));
    assert_eq!(stepped["state"]["updates"], passes);
    (scratch, server)
}
