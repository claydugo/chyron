# Tmux window and pane state

`chyron tmux-state` tracks whether an agent session in a tmux pane is `working`, `blocked` on user input, or `done`. It sets `@chyron_pane_state` on the active pane and sets `@chyron_state` on the window to the highest-urgency state across all panes in that window (`blocked` beats `working`, and `working` beats `done`). Subagent hook events do not overwrite the root session state.

On Windows, use [psmux](https://github.com/psmux/psmux) 3.4.0 or later. Earlier versions do not store pane options and can set the state on the wrong session.

## Quick setup

Run one command to configure hooks for every detected CLI (Claude Code, Antigravity CLI, Codex CLI, Gemini CLI, Hermes Agent, OpenCode, and Grok Build; Pi enables tmux state automatically):

```sh
chyron install --tmux
```

To remove only the tmux hooks while keeping the status line, run `chyron uninstall --tmux`.

## Configure tmux

Add colored status indicators to `tmux.conf`:

```tmux
set -g window-status-format '#I:#W#{?window_flags,#{window_flags}, }#{?#{==:#{@chyron_state},working},#[fg=yellow]●,}#{?#{==:#{@chyron_state},blocked},#[fg=red]●,}#{?#{==:#{@chyron_state},done},#[fg=green]●,}'
set -g window-status-current-format '#I:#W#{?window_flags,#{window_flags}, }#{?#{==:#{@chyron_state},working},#[fg=yellow]●,}#{?#{==:#{@chyron_state},blocked},#[fg=red]●,}'
```

To clear `done` when you switch to a window:

```tmux
set-hook -g session-window-changed {
  if -F '#{==:#{@chyron_state},done}' { set -wu @chyron_state }
  if -F -t '{last}' '#{==:#{@chyron_state},done}' { set -wu -t '{last}' @chyron_state }
}
```

## Jump to a blocked pane

Bind a key in `tmux.conf` to jump straight to the first pane waiting for input:

```tmux
bind B run-shell 'target=$(tmux list-panes -a -F "#{@chyron_pane_state} #{pane_id}" | awk "\$1==\"blocked\"{print \$2; exit}"); [ -n "$target" ] && tmux switch-client -t "$target"'
```

With `fzf`, open a popup picker sorted by urgency (`blocked`, then `working`, then `done`):

```tmux
bind A display-popup -E -w 70% -h 50% '
  tmux list-panes -a -F "#{@chyron_pane_state}\t#{session_name}:#{window_index}.#{pane_index}\t#{window_name}\t#{pane_current_path}\t#{pane_id}" \
    | awk -F"\t" "\$1 != \"\" { rank = (\$1==\"blocked\" ? 1 : (\$1==\"working\" ? 2 : 3)); print rank \"\t\" \$0 }" \
    | sort -k1,1n | cut -f2- \
    | fzf --delimiter="\t" --with-nth=1,2,3,4 \
    | awk -F"\t" "{print \$NF}" \
    | xargs -r tmux switch-client -t
'
```

## Manual hook configuration

### Claude Code

Add hooks to `~/.claude/settings.json`:

```json
{
  "hooks": {
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "PreToolUse": [{ "matcher": "AskUserQuestion|ExitPlanMode", "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "PostToolUse": [{ "matcher": "AskUserQuestion|ExitPlanMode", "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "Notification": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "Stop": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "SessionEnd": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }]
  }
}
```

### Antigravity CLI

Add hooks to `~/.gemini/config/hooks.json`:

```json
{
  "chyron-tmux-state": {
    "PreInvocation": [{ "type": "command", "command": "chyron tmux-state", "timeout": 5 }],
    "PreToolUse": [{ "matcher": "ask_question", "hooks": [{ "type": "command", "command": "chyron tmux-state", "timeout": 5 }] }],
    "PostToolUse": [{ "matcher": "ask_question", "hooks": [{ "type": "command", "command": "chyron tmux-state", "timeout": 5 }] }],
    "Stop": [{ "type": "command", "command": "chyron tmux-state", "timeout": 5 }]
  }
}
```

### Codex CLI

Add hooks to `~/.codex/hooks.json`:

```json
{
  "hooks": {
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "PermissionRequest": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "PostToolUse": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "Stop": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "Interrupt": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "SessionEnd": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }]
  }
}
```

Codex 0.180.0 runs hooks in a shared background server. All windows then report to the pane that started the server. To make each window report its own state, start Codex with `--no-daemon` or run `codex features disable daemon_auto_start`.

### Gemini CLI

Run `chyron install --target gemini` (or `chyron install --tmux`), or add hooks to `~/.gemini/settings.json`:

```json
{
  "hooks": {
    "BeforeAgent": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "BeforeTool": [{ "matcher": "ask_user", "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "AfterTool": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "Notification": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "AfterAgent": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }],
    "SessionEnd": [{ "hooks": [{ "type": "command", "command": "chyron tmux-state" }] }]
  }
}
```

### Hermes Agent

Run `chyron install --target hermes` (or `chyron install --tmux`), then approve the new shell hooks on your next Hermes launch (or run Hermes with `--accept-hooks` / `HERMES_ACCEPT_HOOKS=1`). Or add shell hooks manually to `~/.hermes/config.yaml`:

```yaml
hooks:
  pre_llm_call:
    - command: "chyron tmux-state"
  pre_approval_request:
    - command: "chyron tmux-state"
  post_approval_response:
    - command: "chyron tmux-state"
  on_human_input_request:
    - command: "chyron tmux-state"
  on_human_input_resolved:
    - command: "chyron tmux-state"
  agent_loop_stopped:
    - command: "chyron tmux-state"
  on_session_end:
    - command: "chyron tmux-state"
  on_session_finalize:
    - command: "chyron tmux-state"
```

### OpenCode

Run `chyron install --tmux --target opencode` (or `chyron install --tmux`) to install `~/.config/opencode/plugins/chyron-tmux/tui.ts`, which maps `session.execution`, `permission`, and `form` events of the open session to `chyron tmux-state`. `chyron install --target opencode` installs the `prompt.footer` status line in `~/.config/opencode/plugins/chyron/tui.ts`.

### Grok Build

Run `chyron install --tmux --target grok` (or `chyron install --tmux`) to install `~/.grok/hooks/chyron.json`, which wires `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `Notification`, `Stop`, `StopFailure`, `StopCancelled`, and `SessionEnd` to `chyron tmux-state`.

### Pi

`chyron install --target pi` wires `agent_start` (`working`), `agent_end` (`done`), and `session_shutdown` (`clear`) automatically inside tmux.

### Any other CLI or script

Pass the state as an argument:

```sh
chyron tmux-state working
chyron tmux-state blocked
chyron tmux-state done
chyron tmux-state clear
```
