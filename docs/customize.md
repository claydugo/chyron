# Customizing chyron

This guide covers common config edits. For the complete list of keys, variables, filters, and styles, see the [configuration reference](reference.md).

## 1. Check the live session data

After running one session in any supported CLI, inspect the values available to your config:

```sh
chyron variables
chyron preview
```

Pass `--client claude`, `--client codex`, `--client agy`, `--client pi`, or `--client grok` to inspect the last payload saved for a specific CLI.

## 2. Layer changes over a built-in theme

Create `~/.config/chyron/config.toml` (or point `CHYRON_CONFIG` at another path). Tables merge key by key over the selected theme, and arrays replace.

Start from a built-in theme and inspect its source before overriding segments:

```sh
chyron default-config --theme power
```

Example: keep the `power` layout, raise the weekly pace threshold, and hide the `clock` segment:

```toml
theme = "power"
lines = [
  ["session", "git", "pr", "diff", "fill", "spend", "host"],
  ["model", "context", "cache", "fill", "week", "five", "vim"],
]

[segments.week]
format = "[7d {seven_percent}%](level:seven_pace)( [pace {seven_pace|min:20}](level:seven_pace))"
```

Validate and preview after each edit:

```sh
chyron check
chyron preview --columns 100
```

## 3. Format strings, guards, and filters

A segment hides itself when all variables inside it are empty or when a guard fails.

- `{name}` prints a variable.
- `(...)` groups text that disappears when every variable inside is empty.
- `{?name}` requires `name` to be non-empty without printing it.
- `{!name}` requires `name` to be empty without printing it.
- `[text](style)` applies palette names, hex colors, ANSI colors, attributes, or dynamic styles (`level:VAR`, `case:VAR`).
- `{.path.to.field}` reads any raw field from the input JSON.

Example: show a compact warning only when context usage passes 70%:

```toml
[segments.context]
format = "[{percent}%](level:percent)( [compact in {compact_left|human}{?percent|min:70}](bold hot))"
```

## 4. Handle narrow terminals

Set `shorter` fallbacks (longest first), `priority` (higher stays longer), and `urgent` (renders non-empty when the segment must outrank normal priorities):

```toml
[segments.context]
format = "[{bar}](level:percent) [{input|human}/{compact|human}](level:percent)"
shorter = ["[{percent}%](level:percent)"]
urgent = "{percent|min:85}"
priority = 95
```

Test narrow layouts directly:

```sh
chyron preview --columns 60
```

## 5. Add shell command segments

Define a `command` segment to pull local data that the CLI payload does not include. Commands run in parallel in the session directory with the status JSON on stdin:

```toml
[segments.dirty]
type = "command"
command = "git diff --quiet || echo dirty"
cache_seconds = 5
timeout_milliseconds = 200
format = "[{output}](warn)"
priority = 40
```

Always set `cache_seconds` and a tight `timeout_milliseconds` so slow commands cannot delay renders. If a command times out, `chyron` shows the previous cached value.

### Example: alert only on high system load

```toml
[segments.load]
type = "command"
command = "cut -d' ' -f1 /proc/loadavg"
cache_seconds = 10
timeout_milliseconds = 100
format = "[load {output|min:12}](bold hot)"
priority = 88
```

This segment stays hidden until the load average reaches 12, then appears in bold `hot`.

## 6. Create reusable user themes and color schemes

Save personal themes in `~/.config/chyron/themes/NAME.toml`. A user theme can extend any built-in theme:

```toml
theme = "radar"
colors = "nord"

[palette]
accent = "#88c0d0"
```

Save personal color schemes in `~/.config/chyron/colors/NAME.toml` with palette role entries (`ink`, `quiet`, `rule`, `paper`, `raised`, `good`, `warn`, `hot`, `accent`, `link`, `glow`). Select them with `chyron set --theme NAME --colors SCHEME`.

## 7. Editor completion and agent skill

Generate the JSON Schema for Taplo or Tombi:

```sh
chyron schema > ~/.config/chyron/schema.json
```

Add `#:schema ./schema.json` to the top of `~/.config/chyron/config.toml`.

If you use an AI coding agent that reads `.agents/skills/` or `.claude/skills/`, this repository includes the `customize-chyron` skill to help draft and verify configs interactively.
