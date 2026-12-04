//! A small MCP client for the chat's external tool connections: starts a server command,
//! speaks JSON-RPC over its stdin/stdout (one message per line), lists its tools and calls them.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

pub struct McpClient {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Value>,
    next_id: i64,
    pub tools: Vec<Value>,
}

impl McpClient {
    /// Start `command args...`, initialize, and list the tools.
    pub fn start(command: &str, args: &[String]) -> Result<Self, String> {
        let mut child = Command::new(command)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("couldn't start '{command}': {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let mut c = McpClient { child, stdin, rx, next_id: 1, tools: vec![] };
        c.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "openspritelab-chat", "version": env!("CARGO_PKG_VERSION")}}),
            Duration::from_secs(20),
        )?;
        c.notify("notifications/initialized")?;
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cur) => json!({"cursor": cur}),
                None => json!({}),
            };
            let r = c.request("tools/list", params, Duration::from_secs(20))?;
            if let Some(t) = r.get("tools").and_then(|t| t.as_array()) {
                c.tools.extend(t.iter().cloned());
            }
            cursor = r.get("nextCursor").and_then(|n| n.as_str()).map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(c)
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(v).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).and_then(|_| self.stdin.flush()).map_err(|e| format!("server closed: {e}"))
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        self.send(&json!({"jsonrpc": "2.0", "method": method}))
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let msg = self.rx.recv_timeout(left).map_err(|_| format!("no answer to {method} within {}s", timeout.as_secs()))?;
            // a request from the server (roots, sampling...): we don't offer those
            if msg.get("method").is_some() {
                if let Some(rid) = msg.get("id") {
                    let _ = self.send(&json!({"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": "not supported"}}));
                }
                continue;
            }
            if msg.get("id").and_then(|v| v.as_i64()) != Some(id) {
                continue;
            }
            if let Some(e) = msg.get("error") {
                return Err(e.get("message").and_then(|m| m.as_str()).unwrap_or("error").to_string());
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Call a tool; returns the MCP result (`content` list, `isError`).
    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        self.request("tools/call", json!({"name": name, "arguments": args}), Duration::from_secs(300))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
