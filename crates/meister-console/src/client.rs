//! The one bounded synchronous MCP stdio client (modern era,
//! `2026-07-28`): the console's only path to meister. The server
//! is spawned as a child; `server/discover` opens the session;
//! every request carries the era `_meta`; each round trip has a
//! deadline; inbound frames are capped; the child is killed on
//! drop. Argv is separate — no shell anywhere in the path.
//!
//! There is deliberately no second implementation of any meister
//! behaviour here: the client moves JSON-RPC frames, the facade
//! (see `facade`) names the tools, and the server owns the logic
//! (PATH-TO-1.0 TUI-01: never a second write path).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

/// The protocol version both sides speak (modern era only, D-113).
pub const PROTOCOL_VERSION: &str = "2026-07-28";
/// Per-request deadline for one MCP round trip.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Maximum bytes in one inbound MCP line.
pub const FRAME_BYTES_MAX: usize = 4 * 1_048_576;
/// Maximum foreign frames skipped while waiting for one response.
pub const FOREIGN_FRAMES_MAX: usize = 64;

/// A console-side failure: spawn, transport, protocol, or a tool
/// error body relayed from the server (kept as JSON so the typed
/// store/lane codes survive to the hand surface unchanged).
#[derive(Debug)]
pub enum ConsoleError {
    /// The server binary could not be spawned.
    Spawn(String),
    /// The transport broke or the deadline passed.
    Transport(String),
    /// The peer spoke something that is not the modern-era protocol.
    Protocol(String),
    /// A tool answered `isError`: the server's own error body.
    Tool(Value),
}

impl std::fmt::Display for ConsoleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConsoleError::Spawn(m) | ConsoleError::Transport(m) | ConsoleError::Protocol(m) => {
                write!(f, "{m}")
            }
            ConsoleError::Tool(body) => write!(f, "{}", body),
        }
    }
}

impl std::error::Error for ConsoleError {}

/// How to launch the server: binary, explicit env. The console
/// never guesses store state: `MEISTER_PROJECTS_ROOT` and
/// `MEISTER_PROFILE` are passed through (or set from flags by
/// `main`) so the console and a direct server launch see the
/// same surface.
#[derive(Debug, Clone)]
pub struct ServerLaunch {
    /// Path of the `meister` server binary.
    pub binary: PathBuf,
    /// Environment variables set on the child.
    pub env: Vec<(String, String)>,
}

/// A live stdio session with one meister server child.
pub struct StdioClient {
    launch: ServerLaunch,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Option<Receiver<std::io::Result<String>>>,
    next_id: u64,
    /// `(name, version)` from `server/discover`.
    pub server_info: Option<(String, String)>,
}

impl StdioClient {
    pub fn new(launch: ServerLaunch) -> Self {
        StdioClient {
            launch,
            child: None,
            stdin: None,
            lines: None,
            next_id: 0,
            server_info: None,
        }
    }

    fn meta(&self) -> Value {
        json!({
            "io.modelcontextprotocol/protocolVersion": PROTOCOL_VERSION,
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {
                "name": "meister-console",
                "version": env!("CARGO_PKG_VERSION"),
            },
        })
    }

    /// Spawn the child (if not running) and open the session
    /// with `server/discover`.
    pub fn ensure_started(&mut self) -> Result<(), ConsoleError> {
        if self.child.is_some() {
            return Ok(());
        }
        let mut command = Command::new(&self.launch.binary);
        for (key, value) in &self.launch.env {
            command.env(key, value);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                ConsoleError::Spawn(format!("cannot spawn {:?}: {e}", self.launch.binary))
            })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ConsoleError::Spawn("spawned server has no stdin".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ConsoleError::Spawn("spawned server has no stdout".to_string()))?;
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut buf = Vec::new();
                let outcome = (&mut reader)
                    .take(FRAME_BYTES_MAX as u64 + 1)
                    .read_until(b'\n', &mut buf);
                let done = matches!(outcome, Ok(0) | Err(_));
                let line = outcome.map(|_| String::from_utf8_lossy(&buf).into_owned());
                if sender.send(line).is_err() || done {
                    return;
                }
            }
        });
        self.child = Some(child);
        self.stdin = Some(stdin);
        self.lines = Some(receiver);
        let discovered = self.request("server/discover", json!({}))?;
        let info = &discovered["_meta"]["io.modelcontextprotocol/serverInfo"];
        let name = info["name"].as_str().unwrap_or("").to_string();
        let version = info["version"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            return Err(ConsoleError::Protocol(format!(
                "server/discover answered without serverInfo: {discovered}"
            )));
        }
        self.server_info = Some((name, version));
        Ok(())
    }

    /// One JSON-RPC round trip: returns the response's `result`.
    pub fn request(&mut self, method: &str, mut params: Value) -> Result<Value, ConsoleError> {
        self.ensure_started()?;
        self.next_id += 1;
        let id = self.next_id;
        params["_meta"] = self.meta();
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| ConsoleError::Transport("server stdin is closed".to_string()))?;
        writeln!(stdin, "{frame}")
            .map_err(|e| ConsoleError::Transport(format!("cannot write to server: {e}")))?;
        stdin
            .flush()
            .map_err(|e| ConsoleError::Transport(format!("cannot flush to server: {e}")))?;
        let lines = self
            .lines
            .as_ref()
            .ok_or_else(|| ConsoleError::Transport("server stdout is closed".to_string()))?;
        let mut skipped = 0usize;
        loop {
            let line = lines
                .recv_timeout(REQUEST_TIMEOUT)
                .map_err(|_| {
                    ConsoleError::Transport(format!(
                        "no answer to {method} within {}s",
                        REQUEST_TIMEOUT.as_secs()
                    ))
                })?
                .map_err(|e| ConsoleError::Transport(format!("cannot read from server: {e}")))?;
            if line.len() > FRAME_BYTES_MAX {
                return Err(ConsoleError::Protocol(format!(
                    "inbound frame exceeds {FRAME_BYTES_MAX} bytes"
                )));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let response: Value = serde_json::from_str(trimmed)
                .map_err(|e| ConsoleError::Protocol(format!("inbound frame is not JSON: {e}")))?;
            if response["id"].as_u64() != Some(id) {
                skipped += 1;
                if skipped > FOREIGN_FRAMES_MAX {
                    return Err(ConsoleError::Protocol(format!(
                        "more than {FOREIGN_FRAMES_MAX} foreign frames while waiting for {method}"
                    )));
                }
                continue;
            }
            if let Some(error) = response.get("error").filter(|e| !e.is_null()) {
                return Err(ConsoleError::Protocol(format!(
                    "{method} answered a protocol error: {error}"
                )));
            }
            return Ok(response["result"].clone());
        }
    }

    /// The served tool definitions under the server's profile.
    pub fn list_tools(&mut self) -> Result<Value, ConsoleError> {
        let result = self.request("tools/list", json!({}))?;
        Ok(result["tools"].clone())
    }

    /// Call one tool. On success returns the tool's body; on a
    /// tool error returns `ConsoleError::Tool` carrying the
    /// server's typed error body verbatim.
    pub fn call_tool(&mut self, name: &str, arguments: Value) -> Result<Value, ConsoleError> {
        let result = self.request("tools/call", json!({"name": name, "arguments": arguments}))?;
        let text = result["content"][0]["text"].as_str().ok_or_else(|| {
            ConsoleError::Protocol(format!("tool {name} answered without text content"))
        })?;
        let body: Value = serde_json::from_str(text).map_err(|e| {
            ConsoleError::Protocol(format!("tool {name} answered non-JSON text: {e}"))
        })?;
        if result["isError"].as_bool() == Some(true) {
            return Err(ConsoleError::Tool(body));
        }
        Ok(body)
    }
}

impl Drop for StdioClient {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
