---
name: customize-chyron
description: Customize a user's chyron status line configuration, personal themes, color schemes, or command segments and verify the result.
---

## Context

Check the user's current setup before proposing or writing config edits:

- Active config: `${CHYRON_CONFIG:-$HOME/.config/chyron/config.toml}`
- Live session variables: `chyron variables` (or `chyron variables --client <name>`)
- Built-in themes and color schemes: `chyron themes` and `chyron colors`
- Documentation in this repo (if present): `docs/customize.md` and `docs/reference.md`

## Task

1. **Check the available data**
   - Run `chyron variables` to see which fields exist in the user's active CLI payload.
   - Skip segments whose variables are always empty in that CLI unless the user wants conditional alerts or a `command` segment.

2. **Layer minimal overrides**
   - Start from the closest built-in theme (`theme = "<name>"`) instead of copying a full theme into `config.toml`.
   - Print the base theme with `chyron default-config --theme <name>` before changing segment names or `lines`.
   - Use semantic palette names (`ink`, `quiet`, `rule`, `paper`, `raised`, `good`, `warn`, `hot`, `accent`, `link`, `glow`) so `--colors` schemes still apply.
   - Add `shorter`, `priority`, and `urgent` to custom segments so narrow panes stay readable.
   - On `type = "command"` segments, always set `cache_seconds` and a short `timeout_milliseconds` (100 to 500 ms).
   - For reusable layouts, save under `~/.config/chyron/themes/<name>.toml` (and personal palettes under `~/.config/chyron/colors/<name>.toml`) rather than bloating `config.toml`.
   - Offer `chyron schema > ~/.config/chyron/schema.json` with `#:schema ./schema.json` if the user wants editor completion.

3. **Verify before finishing**
   - Run `chyron check` and resolve every error and warning (including unused segments and unknown variables).
   - Run `chyron preview --columns 120` and `chyron preview --columns 60` to verify both wide and narrow rendering.
   - If the user runs multiple CLIs, preview with `--client <name>` for each one they use.
   - Report the exact files changed and how to revert them.
