---
name: contribute-chyron
description: Add a new theme, color scheme, or coding agent CLI harness to the chyron repository and run all required verification checks.
---

## Context

Read `CONTRIBUTING.md` first, then inspect only the files relevant to your track:

- Color schemes: `colors/`, `src/config.rs` (`COLORS`), `src/render.rs` (contrast test)
- Themes: `themes/`, `src/config.rs` (`THEMES`), `docs/reference.md`
- Harnesses: `src/snapshot.rs`, `src/install.rs`, `src/tmux_state.rs`, `src/main.rs`, `integrations/`

Follow the lint rules in `Cargo.toml` and `clippy.toml`: clippy denies pedantic warnings, `unwrap_used`, `expect_used`, `panic`, and `missing_assert_message`, caps functions at 60 lines, and caps cognitive complexity at 20.

## Task

Follow the matching track below.

### Track A: Color scheme

1. Create `colors/<name>.toml` defining all 11 semantic palette roles: `ink`, `quiet`, `rule`, `paper`, `raised`, `good`, `warn`, `hot`, `accent`, `link`, `glow`.
2. Add `("<name>", include_str!("../colors/<name>.toml"))` in alphabetical order to `COLORS` in `src/config.rs` and update the array length.
3. Run `cargo test --locked`. If `every_theme_is_readable_in_every_color_scheme` fails, inspect the reported text and contrast ratio, then adjust the failing foreground role against `paper` or `raised` until every ratio is at least 4.5.
4. Build and regenerate SVGs: `cargo build --locked && CHYRON_BINARY=target/debug/chyron node scripts/render-themes.mjs`.
5. Add `<name>` and `docs/colors/<name>.svg` to `README.md`.

### Track B: Theme

1. Create `themes/<name>.toml`. Use semantic palette names (`ink`, `quiet`, `rule`, `paper`, `raised`, `good`, `warn`, `hot`, `accent`, `link`, `glow`) rather than raw hex codes so all 16 color schemes work.
2. Add `shorter` fallbacks, `priority`, and `urgent` triggers so the layout degrades cleanly at 80 and 60 columns. Do not hardcode vendor URLs.
3. Add `("<name>", include_str!("../themes/<name>.toml"))` in alphabetical order to `THEMES` in `src/config.rs` and update the array length.
4. Run `cargo test --locked` to check rendering across all harnesses and WCAG 4.5 contrast across all color schemes.
5. Build and regenerate SVGs: `cargo build --locked && CHYRON_BINARY=target/debug/chyron node scripts/render-themes.mjs`.
6. Add `<name>` and `docs/themes/<name>.svg` to `README.md`.

### Track C: CLI harness

1. Add the client variant to `Client` in `src/snapshot.rs` (`detect`, `parse`, `as_str`) and map its payload fields into `Snapshot::from_value` (`model`, `context`, `cache`, `cost`, `limits`, `pull_request`, `git`, `agent`, `cwd`, `session_name`, `session_id`, `version`, `terminal_width`). Keep `Snapshot` harness-agnostic.
2. Add the target variant to `Target` in `src/install.rs` (`ALL`, `label`, `directory`, `file`, `install`, `uninstall`, `parse_targets`, `doctor`). Preserve unrelated user settings and write `*.chyron-backup` before first edit.
3. If the harness requires an extension or bridge script, place it under `integrations/<harness>/`, embed it in `src/install.rs`, and keep `/integrations` in `Cargo.toml`'s `include` list.
4. Add hook event resolution in `src/tmux_state.rs` (`resolve_state`), or invoke `chyron tmux-state working|blocked|done|clear` from the integration.
5. Add targeted tests: normalization in `src/snapshot.rs`, event handling in `src/tmux_state.rs`, and install, doctor, and uninstall coverage in `tests/cli.rs` (or a render case under `tests/cases/`).
6. Update `README.md`, `docs/tmux.md`, and `help()` in `src/main.rs`.

## Verification

Run every check before finishing:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo package --locked --allow-dirty
diff -u <(ls themes | sed 's/\.toml$//' | sort) <(target/debug/chyron themes | sort)
diff -u <(ls colors | sed 's/\.toml$//' | sort) <(target/debug/chyron colors | sort)
```
