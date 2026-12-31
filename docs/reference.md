# Configuration Reference

`chyron` layers config in order: built-in defaults (`chyron default-config`), then the selected `theme` (`power` if your config sets neither `theme` nor `lines`), then `~/.config/chyron/config.toml` (or `$CHYRON_CONFIG`). Tables merge key by key; arrays replace.

A `colors` key applies just before the rest of the file that names it. Your `[palette]` thus wins over your `colors`, and your `colors` win over the palette of the theme.

```toml
#:schema ./schema.json
theme = "power"
colors = "nord"
separator = " [|](dim) "
color_depth = "auto"
reserve_columns = 4
time_format = "%H:%M"
save_input = true
levels = [{ at = 0, style = "green" }, { at = 50, style = "yellow" }, { at = 80, style = "red" }]

[palette]
accent = "#ff4a1c"

[bar]
width = 10
full = "█"
empty = "░"

[segments.context]
format = "[{bar} {percent}%](level:percent) [{input|human} in](dim)"
shorter = ["[{percent}%](level:percent)"]
priority = 90
```

Generate the JSON Schema for Taplo or Tombi with `chyron schema > ~/.config/chyron/schema.json`.

## Themes and color schemes

chyron looks for `NAME.toml` in `themes/` and `colors/` next to your config file, and then in the built-in sets. A theme file accepts every config key. Its own `theme` key names the theme that it extends. A color scheme file holds only palette entries:

```toml
ink = "#eceff4"
quiet = "#b4bdce"
good = "#a3be8c"
```

The built-in themes use these palette names:

| Name | Use |
| --- | --- |
| `ink`, `quiet` | Main text and secondary text |
| `rule` | Separators |
| `paper` | The terminal background, for text on a filled block |
| `raised` | The background of a quiet block |
| `good`, `warn`, `hot` | Levels and states |
| `accent`, `link`, `glow` | Other highlights |

A palette entry can replace a built-in color name such as `red`. The value `none` keeps the terminal default. Print a scheme to copy from with `chyron default-config --colors nord`.

## Layout and width fitting

Each entry in `lines` is one row. `"fill"` pushes all following segments to the right edge of the pane.

When a row exceeds the available width (`COLUMNS` or `terminal_width` minus `reserve_columns`), `chyron` first shrinks the lowest-priority segment that still has a `shorter` format, then drops segments by lowest `priority` (breaking ties from right to left). Any segment whose `urgent` format renders non-empty text outranks all non-urgent segments.

`powerline = "▶"` (or Nerd Font `"\ue0b0"`) replaces `separator` with a background transition glyph that skips hidden segments.

If you set `padding` in the Claude Code settings, add twice its value to `reserve_columns`.

`color_depth` accepts `auto`, `truecolor`, `256`, `16`, or `none`. `auto` respects `NO_COLOR`, `COLORTERM`, and `TERM`. `chyron` strips control characters from all payload values so session text cannot inject escape sequences. Set `CHYRON_DISABLE=1` to disable status line rendering and tmux hooks for one session.

## Format strings

| Syntax | Meaning |
| --- | --- |
| `{name}` | A variable from the segment |
| `{?name}` | Presence guard: prints nothing, hides its optional group (or segment) when `name` is empty |
| `{!name}` | Absence guard: hides its optional group (or segment) when `name` is non-empty |
| `{.path.to.field}` | Any field from the input JSON (supports array indexes like `{.workspace.added_dirs.0}`) |
| `{env.NAME}` | An environment variable |
| `{name\|filter\|filter:arg}` | Pipe a value (or guard) through filters in order |
| `[text](style)` | Styled text (nestable; inner styles override outer ones) |
| `(text)` | Optional group: disappears when all variables inside are empty or a guard fails |
| `\{` `\}` `\[` `\]` `\(` `\)` `\\` | Literal characters |

## Filters

| Filter | Result |
| --- | --- |
| `human` | `118400` -> `118k`, `1250000` -> `1.2M` |
| `duration`, `duration:ms` | Seconds or milliseconds -> `47m`, `2h13m`, `3d4h` |
| `round`, `round:2` | Round a number to N decimal places |
| `percent` | Ratio -> integer percent (`0.95` -> `95`) |
| `upper`, `lower` | Case conversion |
| `cut:12` | Truncate to 12 columns with `…` |
| `pad:8`, `lpad:8` | Pad right or left to 8 columns |
| `min:50`, `max:20` | Empty the value outside the threshold |
| `or:text` | Fallback text when empty |
| `eq:text`, `ne:text` | Keep value only if equal or not equal to `text` |

## Styles

Write a space-separated list of tokens:

- Attributes: `bold`, `dim`, `italic`, `underline`, `reverse`, `strikethrough`, `none`
- Colours: `black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `white`, `bright_*`, 256-colour indexes (`208`), true-colour hex (`#ff4a1c`), or names from `[palette]`
- Prefix with `bg:` for background (`fg:` is optional)
- Dynamic styles: `level:VAR` picks the highest matching `at` from `levels`; `case:VAR` looks up `VAR` in the segment's `cases` table (`_` matches anything else)

## Segment keys

| Key | Purpose |
| --- | --- |
| `type` | Segment type (defaults to the segment's name, so define multiple instances by setting `type`) |
| `format`, `shorter` | Primary format string and narrower fallbacks (longest first) |
| `style`, `levels`, `cases`, `bar` | Per-segment styling and bar overrides |
| `link` | Format string for an OSC 8 clickable link (omitted when empty) |
| `priority`, `urgent` | Narrow-pane retention priority (default `50`) and urgency trigger |
| `command`, `cache_seconds`, `timeout_milliseconds` | Shell command settings for `type = "command"` |

## Built-in segment types

| Type | Variables |
| --- | --- |
| `model` | `name` `id` `provider` (payload or Bedrock/Vertex/Foundry env) `effort` `effort_rank` (1-5) `effort_bar` `fast` `thinking` `agent` `output_style` |
| `context` | `percent` `remaining` `bar` `used` (k) `window` (`200k`, `1M`) `compact` `compact_left` `input` `output` `over_200k` |
| `cache` | `hit` `session_hit` `warm` (`warm`/`cold`) `status` `ttl` `expires_in` (`m:ss`) `expires_minutes` `requests` `misses` `miss_cause` `writes` (k) `recache` (k) |
| `cost` | `usd` (empty at `0.00`) `per_hour` `duration` `api_duration` `api_share` `added` `removed` |
| `limits` | For `five`, `seven`, and `spend`: `_percent` `_bar` `_reset` `_reset_in`, plus `_elapsed` and `_pace` (`+29` = 29 pts ahead of even burn). For `spend`: `spend_used` `spend_limit` `spend_period` |
| `pr` | `number` `url` `state` `kind` `label` (`PR` or `MR`) |
| `vim` | `mode` `short` (`N`, `I`, `V`, `VL`) |
| `version` | `version` |
| `directory` | `name` `path` (with `~`) `project` |
| `git` | `branch` (from payload, `.jj` bookmark or change, or `.git/HEAD`) `dirty` (`*` when uncommitted changes exist) `staged` `untracked` `ahead` `behind` `original_branch` `repo` (`owner/name`) `host` `worktree` (from payload, `.git` worktree, or `.jj` workspace) `added_dirs` |
| `session` | `name` `id` (first 8 chars) `transcript` |
| `agent` | `state` `mode` `sandbox` `subagents` (running count) `tasks` `artifacts` `pending` `confirm` `tier` |
| `time` | `now` (in `time_format`) |
| `text` | none |
| `command` | `output` |

The built-in config also defines `directory`, `git`, `repo`, `session`, `agent`, `cache_timer`, `lines_changed`, `duration`, `spend`, and `time` ready to add to `lines`.

## Command segments

```toml
[segments.dirty]
type = "command"
command = "git diff --quiet || echo '*'"
cache_seconds = 5
timeout_milliseconds = 200
format = "[{output}](yellow)"
```

Commands run via `sh -c` in the session's workspace directory with the status JSON on stdin. All the commands in a layout run at the same time. chyron reads the output until `sh` exits and does not wait for background processes. On Windows, chyron uses `sh.exe` from `PATH` or from Git for Windows. Without Git for Windows, `command` segments show nothing.

Output caches under `~/.cache/chyron/` for `cache_seconds`. When a command passes `timeout_milliseconds` (default `500`), chyron stops it and shows the last cached value. With `cache_seconds` set, chyron tries again only after that time. It deletes cached output that is older than 7 days.
