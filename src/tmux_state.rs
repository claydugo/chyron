use crate::config;
use serde_json::Value;
use std::io::{Read, Write};
use std::process::Command;

const PANE_OPTION: &str = "@chyron_pane_state";
const WINDOW_OPTION: &str = "@chyron_state";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaneState {
    Working,
    Blocked,
    Done,
    Clear,
}

impl PaneState {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "working" => Ok(Self::Working),
            "blocked" => Ok(Self::Blocked),
            "done" => Ok(Self::Done),
            "clear" => Ok(Self::Clear),
            other => Err(format!(
                "unknown tmux state '{other}' (expected working, blocked, done, or clear)"
            )),
        }
    }

    const fn label(self) -> Option<&'static str> {
        match self {
            Self::Working => Some("working"),
            Self::Blocked => Some("blocked"),
            Self::Done => Some("done"),
            Self::Clear => None,
        }
    }
}

fn string_field<'a>(payload: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .find_map(|key| payload.get(*key).and_then(Value::as_str))
        .unwrap_or("")
}

fn is_subagent(payload: &Value) -> bool {
    let conversation = string_field(payload, &["conversationId"]);
    let root = string_field(payload, &["rootConversationId"]);
    if !conversation.is_empty() && !root.is_empty() && conversation != root {
        return true;
    }
    !string_field(
        payload,
        &[
            "agent_id",
            "agentId",
            "subagent_id",
            "subagentId",
            "subagentType",
        ],
    )
    .is_empty()
}

fn is_blocking_tool(payload: &Value) -> bool {
    let tool = payload
        .pointer("/toolCall/name")
        .and_then(Value::as_str)
        .unwrap_or_else(|| string_field(payload, &["tool_name", "toolName", "tool"]));
    matches!(
        tool,
        "ask_question"
            | "ask_user"
            | "ask_user_question"
            | "AskUserQuestion"
            | "exit_plan_mode"
            | "ExitPlanMode"
            | ""
    )
}

fn resolve_state(payload: &Value) -> Option<PaneState> {
    if is_subagent(payload) {
        return None;
    }
    let event = string_field(payload, &["hook_event_name", "hookEventName"]);
    match event {
        "PreInvocation" => (payload
            .get("invocationNum")
            .and_then(Value::as_i64)
            .unwrap_or(-1)
            == 0)
            .then_some(PaneState::Working),
        "UserPromptSubmit"
        | "PostToolUse"
        | "PostToolUseFailure"
        | "PreModelRequest"
        | "BeforeAgent"
        | "AfterTool"
        | "pre_llm_call"
        | "post_tool_call"
        | "post_approval_response"
        | "on_human_input_resolved" => Some(PaneState::Working),
        "PreToolUse" | "BeforeTool" => is_blocking_tool(payload).then_some(PaneState::Blocked),
        "PermissionRequest" | "pre_approval_request" | "on_human_input_request" => {
            Some(PaneState::Blocked)
        }
        "Notification" => matches!(
            string_field(payload, &["notification_type", "notificationType"]),
            "permission_prompt" | "elicitation_dialog" | "ToolPermission"
        )
        .then_some(PaneState::Blocked),
        "Stop" => {
            let reason = string_field(payload, &["terminationReason", "reason"]);
            Some(
                if matches!(reason, "USER_CANCELED" | "aborted" | "interrupted") {
                    PaneState::Clear
                } else {
                    PaneState::Done
                },
            )
        }
        "on_session_end" => {
            let interrupted = payload
                .pointer("/extra/interrupted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(if interrupted {
                PaneState::Clear
            } else {
                PaneState::Done
            })
        }
        "AfterAgent" | "StopFailure" => Some(PaneState::Done),
        "SessionEnd"
        | "Interrupt"
        | "StopCancelled"
        | "on_session_finalize"
        | "agent_loop_stopped" => Some(PaneState::Clear),
        _ => None,
    }
}

fn urgent_window_state(pane_states: &str) -> Option<&'static str> {
    let mut best: Option<&'static str> = None;
    for state in pane_states.lines().map(str::trim) {
        match state {
            "blocked" => return Some("blocked"),
            "working" => best = Some("working"),
            "done" if best.is_none() => best = Some("done"),
            _ => {}
        }
    }
    best
}

fn apply(pane: &str, state: PaneState) {
    let pane_arguments: Vec<&str> = state.label().map_or_else(
        || vec!["set", "-pu", "-t", pane, PANE_OPTION],
        |label| vec!["set", "-p", "-t", pane, PANE_OPTION, label],
    );
    if !Command::new("tmux")
        .args(&pane_arguments)
        .status()
        .is_ok_and(|status| status.success())
    {
        return;
    }
    let format = format!("#{{{PANE_OPTION}}}");
    let Ok(output) = Command::new("tmux")
        .args(["list-panes", "-t", pane, "-F", &format])
        .output()
    else {
        return;
    };
    let listed = String::from_utf8_lossy(&output.stdout);
    let window_arguments: Vec<&str> = urgent_window_state(&listed).map_or_else(
        || vec!["set", "-wu", "-t", pane, WINDOW_OPTION],
        |label| vec!["set", "-w", "-t", pane, WINDOW_OPTION, label],
    );
    let _ = Command::new("tmux").args(&window_arguments).status();
}

pub fn run(explicit: Option<&str>) -> Result<(), String> {
    if config::disabled() {
        if explicit.is_none() {
            let _ = std::io::stdout().lock().write_all(b"{}\n");
        }
        return Ok(());
    }
    let state = if let Some(value) = explicit {
        Some(PaneState::parse(value)?)
    } else {
        let _ = std::io::stdout().lock().write_all(b"{}\n");
        let mut input = String::new();
        let _ = std::io::stdin().read_to_string(&mut input);
        serde_json::from_str::<Value>(&input)
            .ok()
            .and_then(|payload| resolve_state(&payload))
    };
    let Ok(pane) = std::env::var("TMUX_PANE") else {
        return Ok(());
    };
    if !pane.is_empty()
        && let Some(state) = state
    {
        apply(&pane, state);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT_CASES: [(&str, Option<PaneState>); 22] = [
        (
            r#"{"hookEventName":"PreInvocation","conversationId":"root","rootConversationId":"root","invocationNum":0}"#,
            Some(PaneState::Working),
        ),
        (
            r#"{"hookEventName":"PreInvocation","conversationId":"child","rootConversationId":"root","invocationNum":0}"#,
            None,
        ),
        (
            r#"{"hookEventName":"PreToolUse","toolCall":{"name":"ask_question"}}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hookEventName":"PreModelRequest","subagent_id":"worker-1"}"#,
            None,
        ),
        (
            r#"{"hookEventName":"PermissionRequest"}"#,
            Some(PaneState::Blocked),
        ),
        (r#"{"hookEventName":"Interrupt"}"#, Some(PaneState::Clear)),
        (
            r#"{"hookEventName":"Stop","terminationReason":"USER_CANCELED"}"#,
            Some(PaneState::Clear),
        ),
        (
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hook_event_name":"Notification","notification_type":"ToolPermission"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hook_event_name":"BeforeAgent"}"#,
            Some(PaneState::Working),
        ),
        (r#"{"hook_event_name":"AfterAgent"}"#, Some(PaneState::Done)),
        (
            r#"{"hook_event_name":"pre_llm_call"}"#,
            Some(PaneState::Working),
        ),
        (
            r#"{"hook_event_name":"pre_approval_request"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hook_event_name":"on_session_end","extra":{"interrupted":false}}"#,
            Some(PaneState::Done),
        ),
        (
            r#"{"hook_event_name":"on_session_end","extra":{"interrupted":true}}"#,
            Some(PaneState::Clear),
        ),
        (
            r#"{"hook_event_name":"on_session_finalize"}"#,
            Some(PaneState::Clear),
        ),
        (
            r#"{"hookEventName":"stop_cancelled","hook_event_name":"StopCancelled"}"#,
            Some(PaneState::Clear),
        ),
        (
            r#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","toolName":"AskUserQuestion"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","toolName":"ask_user_question"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","toolName":"exit_plan_mode"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hook_event_name":"BeforeTool","tool_name":"ask_user"}"#,
            Some(PaneState::Blocked),
        ),
        (
            r#"{"hookEventName":"pre_tool_use","hook_event_name":"PreToolUse","toolName":"AskUserQuestion","subagentType":"explore"}"#,
            None,
        ),
    ];

    #[test]
    fn resolves_harness_events_and_explicit_states() {
        for (raw, expected) in [
            ("working", Ok(PaneState::Working)),
            ("blocked", Ok(PaneState::Blocked)),
            ("done", Ok(PaneState::Done)),
            ("clear", Ok(PaneState::Clear)),
        ] {
            assert_eq!(PaneState::parse(raw), expected, "{raw} parses");
        }
        assert!(
            PaneState::parse("bogus").is_err(),
            "unknown state must fail"
        );
        for (raw, expected) in EVENT_CASES {
            let payload: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
            assert_eq!(
                resolve_state(&payload),
                expected,
                "unexpected state for {raw}"
            );
        }
        assert_eq!(
            (
                urgent_window_state("done\nworking\nblocked\n"),
                urgent_window_state("done\nworking\n"),
                urgent_window_state("\n"),
            ),
            (Some("blocked"), Some("working"), None),
            "window urgency order must be blocked > working > done > none"
        );
    }
}
