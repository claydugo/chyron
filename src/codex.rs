use crate::config::{self, Source};
use crate::render;
use crate::snapshot::Client;
use crate::style::ColorDepth;
use crate::ui_tree;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const RESOURCE_URI: &str = "ui://chyron/footer";
const TOOL_NAME: &str = "statusline";
const STATE_META_KEY: &str = "com.openai/codex-statusline-state";
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
const RENDER_DEADLINE: Duration = Duration::from_millis(800);
const STUCK_AFTER: Duration = Duration::from_secs(10);

#[derive(Default)]
struct RenderSlot {
    generation: u64,
    started: Option<Instant>,
}

struct SharedState {
    slot: Mutex<RenderSlot>,
    last_good: Mutex<Value>,
}

impl SharedState {
    fn last_tree(&self) -> Value {
        self.last_good
            .lock()
            .map_or(Value::Null, |guard| guard.clone())
    }
}

struct SlotGuard {
    shared: Arc<SharedState>,
    generation: u64,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.shared.slot.lock()
            && slot.generation == self.generation
        {
            slot.started = None;
        }
    }
}

struct Server<'a> {
    source: Source<'a>,
    keep_input: bool,
    last_saved: String,
    shared: Arc<SharedState>,
    deadline: Duration,
}

impl<'a> Server<'a> {
    fn new(source: Source<'a>, keep_input: bool) -> Self {
        Self {
            source,
            keep_input,
            last_saved: String::new(),
            shared: Arc::new(SharedState {
                slot: Mutex::new(RenderSlot::default()),
                last_good: Mutex::new(Value::Null),
            }),
            deadline: RENDER_DEADLINE,
        }
    }

    fn run(&mut self, mut reader: impl BufRead, mut writer: impl Write) -> std::io::Result<()> {
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            if reader.read_until(b'\n', &mut buffer)? == 0 {
                return Ok(());
            }
            let line = String::from_utf8_lossy(&buffer);
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_line(&line) {
                writeln!(writer, "{reply}")?;
                writer.flush()?;
            }
        }
    }

    fn handle_line(&mut self, line: &str) -> Option<Value> {
        let request: Value = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(_) => return Some(rpc_error(&Value::Null, -32700, "Parse error")),
        };
        let id = request.get("id");
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            return Some(rpc_error(
                id.unwrap_or(&Value::Null),
                -32600,
                "Invalid request",
            ));
        };
        let id = id?.clone();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        Some(match self.respond(method, &params) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => rpc_error(&id, code, message),
        })
    }

    fn respond(&mut self, method: &str, params: &Value) -> Result<Value, (i64, &'static str)> {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION),
                "capabilities": { "tools": {}, "resources": {} },
                "serverInfo": { "name": "chyron", "version": env!("CARGO_PKG_VERSION") },
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": [statusline_tool()] })),
            "tools/call" => {
                if params.get("name").and_then(Value::as_str) != Some(TOOL_NAME) {
                    return Err((-32602, "Unknown tool name"));
                }
                Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": format!("The chyron statusline resource is {RESOURCE_URI}."),
                    }]
                }))
            }
            "resources/list" => Ok(json!({
                "resources": [{
                    "name": "footer",
                    "uri": RESOURCE_URI,
                    "mimeType": "application/json",
                }]
            })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
            "resources/read" => {
                if params.get("uri").and_then(Value::as_str) != Some(RESOURCE_URI) {
                    return Err((-32602, "Unknown resource URI"));
                }
                let snapshot = params
                    .get("_meta")
                    .and_then(|meta| meta.get(STATE_META_KEY))
                    .cloned()
                    .unwrap_or(Value::Null);
                let tree = self.render_bounded(snapshot);
                Ok(json!({
                    "contents": [{
                        "uri": RESOURCE_URI,
                        "mimeType": "application/json",
                        "text": tree.to_string(),
                    }]
                }))
            }
            _ => Err((-32601, "Method not found")),
        }
    }

    fn render_bounded(&mut self, snapshot: Value) -> Value {
        if config::disabled() {
            return ui_tree::build(&[], false);
        }
        let loaded = match config::load(self.source) {
            Ok(config) => config,
            Err(error) => return Value::String(format!("chyron: {error}")),
        };
        if loaded.save_input && self.keep_input {
            let serialized = snapshot.to_string();
            if serialized != self.last_saved {
                config::save_last_input(Client::Codex, &serialized);
                self.last_saved = serialized;
            }
        }
        let Some(generation) = self.acquire_slot() else {
            return self.shared.last_tree();
        };
        let guard = SlotGuard {
            shared: Arc::clone(&self.shared),
            generation,
        };
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("chyron-codex-render".to_owned())
            .spawn(move || {
                let tree = match ColorDepth::detect(&loaded.color_depth).and_then(|depth| {
                    let lines = render::render_lines(&loaded, &snapshot, None, None)?;
                    Ok(ui_tree::build(&lines, depth != ColorDepth::None))
                }) {
                    Ok(tree) => tree,
                    Err(error) => Value::String(format!("chyron: {error}")),
                };
                if let Ok(slot) = guard.shared.slot.lock()
                    && slot.generation == guard.generation
                    && let Ok(mut last) = guard.shared.last_good.lock()
                {
                    *last = tree.clone();
                }
                drop(guard);
                let _ = sender.send(tree);
            });
        if spawned.is_err() {
            return self.shared.last_tree();
        }
        receiver
            .recv_timeout(self.deadline)
            .unwrap_or_else(|_| self.shared.last_tree())
    }

    fn acquire_slot(&self) -> Option<u64> {
        let mut slot = self.shared.slot.lock().ok()?;
        if slot
            .started
            .is_some_and(|started| started.elapsed() < STUCK_AFTER)
        {
            return None;
        }
        slot.generation += 1;
        slot.started = Some(Instant::now());
        Some(slot.generation)
    }
}

pub fn serve(source: Source) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    Server::new(source, true).run(stdin.lock(), stdout.lock())
}

pub fn self_test(source: Source) -> Result<(), String> {
    let requests = format!(
        "{}\n{}\n{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": DEFAULT_PROTOCOL_VERSION}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": {
            "uri": RESOURCE_URI,
            "_meta": { STATE_META_KEY: {
                "app": { "cli_version": "0.180.0" },
                "thread": { "model": { "id": "gpt-6.3", "display_name": "GPT-6.3" } }
            }}
        }}),
    );
    let mut output = Vec::new();
    Server::new(source, false)
        .run(requests.as_bytes(), &mut output)
        .map_err(|error| error.to_string())?;
    let replies: Vec<Value> = String::from_utf8_lossy(&output)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    if replies.len() != 3 || replies.iter().any(|reply| reply.get("error").is_some()) {
        return Err("unexpected MCP response during self-test".to_owned());
    }
    let rendered = replies[2]
        .pointer("/result/contents/0/text")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing status line content during self-test".to_owned())?;
    if rendered.starts_with("\"chyron: ") {
        return Err(rendered.trim_matches('"').to_owned());
    }
    Ok(())
}

fn rpc_error(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

fn statusline_tool() -> Value {
    json!({
        "name": TOOL_NAME,
        "title": "chyron",
        "description": "Render your chyron statusline in the Codex footer.",
        "inputSchema": { "type": "object", "properties": {} },
        "_meta": {
            "openai/ui": {
                "entrypoints": [
                    { "type": "statusline", "resourceUri": RESOURCE_URI }
                ]
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot() -> Value {
        json!({
            "account": {
                "rate_limits": [{
                    "limit_id": "codex",
                    "primary_limit": { "used_percent": 42, "window_minutes": 300, "resets_at": 1_900_000_000 },
                    "secondary_limit": { "used_percent": 13.5, "window_minutes": 10080, "resets_at": 1_900_500_000 }
                }]
            },
            "app": { "cli_version": "0.180.0" },
            "thread": {
                "id": "thread-123",
                "name": "Codex test",
                "agent": { "state": "working" },
                "model": {
                    "id": "gpt-5.5-codex",
                    "display_name": "gpt-5.5-codex",
                    "reasoning_level": "high"
                },
                "workspace": { "cwd": "/tmp" },
                "usage": {
                    "context": { "context_window_size": 272_000, "used_tokens": 68_000, "used_percentage": 25 },
                    "total": {
                        "total_input_tokens": 120_000,
                        "cache_read_input_tokens": 90_000,
                        "cache_write_input_tokens": 0,
                        "other_input_tokens": 30_000,
                        "output_tokens": 8_000
                    },
                    "cost": { "total_cost_usd": 1.25 }
                }
            }
        })
    }

    fn run_mcp(source: Source, requests: &[Value]) -> Vec<Value> {
        let mut input = String::new();
        for request in requests {
            input.push_str(&request.to_string());
            input.push('\n');
        }
        let mut output = Vec::new();
        assert!(
            Server::new(source, false,)
                .run(input.as_bytes(), &mut output)
                .is_ok(),
            "MCP server loop should succeed"
        );
        String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    #[test]
    fn codex_mcp_lifecycle_and_render() {
        let lines = run_mcp(
            Source {
                theme: Some("power"),
                ..Source::default()
            },
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}}),
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
                json!({"jsonrpc": "2.0", "id": 3, "method": "resources/read", "params": {"uri": RESOURCE_URI, "_meta": {STATE_META_KEY: sample_snapshot()}}}),
            ],
        );
        assert_eq!(lines.len(), 3, "notification must not produce a reply");
        assert_eq!(
            lines[0]["result"]["protocolVersion"],
            json!("2025-11-25"),
            "initialize must echo protocolVersion"
        );
        assert_eq!(
            lines[1]["result"]["tools"][0]["_meta"]["openai/ui"]["entrypoints"][0]["resourceUri"],
            json!(RESOURCE_URI),
            "tools/list must declare statusline entrypoint"
        );
        let tree_text = lines[2]["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(
            tree_text.contains("gpt-5.5-codex")
                && tree_text.contains("Codex test")
                && tree_text.contains("5h 42%"),
            "rendered Codex UI tree must include model, session name, and 5h limit: {tree_text}"
        );
        let colorless_path =
            std::env::temp_dir().join(format!("chyron-colorless-{}.toml", std::process::id()));
        assert!(
            std::fs::write(&colorless_path, "color_depth = \"none\"\n").is_ok(),
            "temporary colorless config should be created"
        );
        let colorless = run_mcp(
            Source {
                path: Some(&colorless_path),
                ..Source::default()
            },
            &[
                json!({"jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": {"uri": RESOURCE_URI, "_meta": {STATE_META_KEY: {
                    "thread": { "model": { "id": "gpt-6.3", "display_name": "GPT-6.3", "reasoning_level": "none" } }
                }}}}),
            ],
        );
        let _ = std::fs::remove_file(&colorless_path);
        let colorless_text = colorless[0]["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_default();
        assert!(
            !colorless_text.contains("\"color\"") && !colorless_text.contains("none"),
            "color_depth none must omit colors and reasoning_level 'none': {colorless_text}"
        );
    }
}
