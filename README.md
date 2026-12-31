# chyron

A fast, local status line and tmux alert tracker for coding agent CLIs. Show context left before auto-compact, prompt cache expiry, rate-limit pace, git/jj state, and PR status from one TOML config.

- Status line and tmux alerts: Claude Code, Codex CLI, Antigravity CLI, Pi, Grok Build, OpenCode
- Tmux alerts (`working`, `blocked`, `done`): Gemini CLI, Hermes Agent

![The power theme in a calm session and in a busy session](docs/themes/power.svg)

`power` is the default theme. Calm sessions stay quiet. In the busy session above, `power` surfaces five signals:

- Auto-compact starts in 32k tokens.
- The prompt cache is cold, so the next turn rebuilds it.
- Weekly usage is 33 percentage points ahead of an even burn (`pace +33`).
- The 5-hour limit is at 84% and resets in 55 minutes.
- `#128` in red shows that PR #128 has changes requested.

## Install

Install a prebuilt binary on Linux, macOS, or Windows (no Rust toolchain needed):

```sh
# Homebrew (macOS and Linux)
brew install claydugo/tap/chyron

# Shell installer (Linux and macOS)
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/claydugo/chyron/releases/latest/download/install.sh | sh

# Scoop (Windows)
scoop install https://github.com/claydugo/chyron/releases/latest/download/chyron.json
```

Or install with Cargo:

```sh
cargo binstall chyron
# or build from crates.io: cargo install --locked chyron
```

Then configure your CLIs:

```sh
chyron install
```

`chyron install` sets up status lines for every detected CLI below. Add `--tmux` to also install tmux hooks across all eight CLIs, or `--target` to pick one (`claude`, `codex`, `agy`, `pi`, `grok`, `gemini`, `hermes`, `opencode`):

| CLI | Status line | Tmux hooks (`--tmux`) |
| --- | --- | --- |
| Claude Code | `~/.claude/settings.json` | `~/.claude/settings.json` |
| Codex CLI | `~/.codex/config.toml` | `~/.codex/hooks.json` |
| Antigravity CLI | `~/.gemini/antigravity-cli/settings.json` | `~/.gemini/config/hooks.json` |
| Pi | `~/.pi/agent/extensions/chyron.ts` | Included in extension |
| Grok Build | `~/.grok/config.toml` | `~/.grok/hooks/chyron.json` |
| Gemini CLI | None | `~/.gemini/settings.json` |
| Hermes Agent | None | `~/.hermes/config.yaml` |
| OpenCode | `~/.config/opencode/plugins/chyron/tui.ts` | `~/.config/opencode/plugins/chyron-tmux/tui.ts` |

`chyron install` keeps your existing settings (and preserves comments in TOML and YAML files). On first edit, it saves a `*.chyron-backup` copy next to each existing file. Run `chyron uninstall` (with an optional `--target` or `--tmux`) to remove `chyron` and restore backups.

On Windows, Hermes Agent uses `%LOCALAPPDATA%\hermes\config.yaml`. The Codex CLI status line needs a Codex version with the `tui_extensions_statusline` feature (0.180.0 has it). `command` segments need [Git for Windows](https://gitforwindows.org), and tmux alerts need [psmux](https://github.com/psmux/psmux) 3.4.0 or later.

For Claude Code and Grok Build, `chyron install` sets a 10-second refresh interval when unset so countdown timers stay current while idle.

## Themes

Preview all nine built-in themes against your last session (or a built-in sample before your first session), then pick one:

```sh
chyron themes
chyron set --theme radar
```

`chyron set` creates or updates `~/.config/chyron/config.toml`. The top of this page shows `power`.

`radar` is a two-row bar for sessions with branches, PRs, subagents, and rate limits:

![radar theme](docs/themes/radar.svg)

`line` fits common metrics on one row and marks alerts with `▲` and `✕` without relying on color:

![line theme](docs/themes/line.svg)

<details>
<summary>Six more themes (ribbon, signal, focus, minimal, dashboard, powerline)</summary>

`ribbon` puts each metric in its own color block:

![ribbon theme](docs/themes/ribbon.svg)

`signal` uses hairline dividers and highlights only alerts:

![signal theme](docs/themes/signal.svg)

`focus` shows only the model name until something needs attention:

![focus theme](docs/themes/focus.svg)

`minimal` fits a narrow pane:

![minimal theme](docs/themes/minimal.svg)

`dashboard` labels every metric across three rows:

![dashboard theme](docs/themes/dashboard.svg)

`powerline` joins filled blocks with powerline arrow transitions using its own fixed palette:

![powerline theme](docs/themes/powerline.svg)

</details>

## Color schemes

`chyron` includes 15 fixed color schemes (all meeting at least 4.5:1 text contrast, WCAG AA) plus `terminal` to inherit your terminal's 16 ANSI colors. Color schemes recolor any theme that uses semantic palette roles (all built-in themes except `powerline`):

```sh
chyron colors
chyron set --theme power --colors tokyo-night
```

`tokyo-night`:

![power theme in tokyo-night](docs/colors/tokyo-night.svg)

`light`:

![power theme in light](docs/colors/light.svg)

<details>
<summary>13 more color schemes</summary>

`colorblind`

![power theme in colorblind](docs/colors/colorblind.svg)

`colorblind-light`

![power theme in colorblind-light](docs/colors/colorblind-light.svg)

`catppuccin`

![power theme in catppuccin](docs/colors/catppuccin.svg)

`catppuccin-latte`

![power theme in catppuccin-latte](docs/colors/catppuccin-latte.svg)

`dracula`

![power theme in dracula](docs/colors/dracula.svg)

`gruvbox`

![power theme in gruvbox](docs/colors/gruvbox.svg)

`kanagawa`

![power theme in kanagawa](docs/colors/kanagawa.svg)

`nord`

![power theme in nord](docs/colors/nord.svg)

`one-dark`

![power theme in one-dark](docs/colors/one-dark.svg)

`rose-pine`

![power theme in rose-pine](docs/colors/rose-pine.svg)

`solarized-dark`

![power theme in solarized-dark](docs/colors/solarized-dark.svg)

`solarized-light`

![power theme in solarized-light](docs/colors/solarized-light.svg)

`dark`

![power theme in dark](docs/colors/dark.svg)

</details>

## Customize

Put only your overrides in `~/.config/chyron/config.toml` (or `$CHYRON_CONFIG`). Your settings layer on top of the active theme:

```toml
theme = "focus"
lines = [[
  "context", "cache_cold", "cache_soon", "five", "week", "review",
  "git", "kube", "fill", "model",
]]

[segments.week]
format = "[▲ week {seven_pace|min:20} over pace](warn)"

[segments.git]
format = "[{branch}](link)([{dirty}](warn))( [↑{ahead}](quiet))"

[segments.kube]
type = "command"
command = "kubectl config current-context"
cache_seconds = 10
timeout_milliseconds = 200
format = "[☸ {output}](quiet)"
```

Use these commands while editing:

```sh
chyron preview                               # render your last session (or built-in sample)
chyron variables                             # list every variable and its current value
chyron check                                 # catch config errors and misspelled variables
chyron default-config --theme focus          # print a theme to copy from
chyron schema > ~/.config/chyron/schema.json # editor schema (add #:schema ./schema.json)
```

See the [customization guide](docs/customize.md) for walkthroughs and the [configuration reference](docs/reference.md) for every segment, variable, filter, and style.

## Tmux alerts

Show in your tmux status bar when an agent pane is `working`, `blocked` on user input, or `done`.

Run `chyron install --tmux` to install status lines and tmux hooks for every detected CLI (Pi bundles tmux state in its extension; Hermes Agent prompts to approve new hooks on next launch). Run `chyron uninstall --tmux` to remove only the tmux hooks (for Pi, run `chyron uninstall --target pi`).

Add to `tmux.conf` to display `@chyron_state` on background windows and clear `done` when you return to a window:

```tmux
set -g window-status-format '#I:#W#{?@chyron_state, [#{@chyron_state}],}'

set-hook -g session-window-changed {
  if -F '#{==:#{@chyron_state},done}' { set -wu @chyron_state }
}
```

`chyron tmux-state` sets `@chyron_pane_state` on the agent's pane (`$TMUX_PANE`) and aggregates the highest-urgency state across all panes in that window onto `@chyron_state` (`blocked` > `working` > `done`). Any other CLI or script can call `chyron tmux-state working`, `blocked`, `done`, or `clear`.

See the [tmux setup guide](docs/tmux.md) for active-window styling, colored indicators, manual hook configs, and a one-key binding to jump to a blocked pane.

## Performance and local data

- Renders run locally with no network requests. `chyron` reads status JSON from stdin and inspects `.git/HEAD` and `.jj` directly.
- Layouts that use `{dirty}`, `{staged}`, `{untracked}`, `{ahead}`, or `{behind}` run `git --no-optional-locks status` with a 500ms timeout.
- `command` segments run in parallel and stop after `timeout_milliseconds`.
- `chyron` saves the last stdin payload to `~/.cache/chyron/last.json` (and `last-<client>.json`) for `preview` and `variables`. Set `save_input = false` to disable this cache.

## Troubleshooting

- Run `chyron doctor` to inspect your config, binary paths, and each CLI setup.
- Set `CHYRON_DISABLE=1` to turn off the status line and tmux hooks for a single session.
- Claude Code runs a status line only in trusted workspaces, and disables it when `disableAllHooks` is `true`.

## Contributing

Open a pull request to add a theme, color scheme, or CLI. See [CONTRIBUTING.md](CONTRIBUTING.md) for layout rules, checks, and the contributor skills in `.agents/skills/`.

## License

[MIT](LICENSE)
