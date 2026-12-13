# Contributing to chyron

We welcome themes, color schemes, new CLI harnesses, and bug fixes.

If you work with a coding agent, this repository includes tool-agnostic skills under `.agents/skills/` (also linked at `.claude/skills/`):

- `contribute-chyron`: step-by-step checklists for adding a color scheme, theme, or CLI harness.
- `customize-chyron`: guide for building and checking user configs.

## Development setup

You need Rust 1.88 or newer (and Node 24 if you regenerate theme or color SVGs).

Run these checks before opening a pull request:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

If you add or change a theme or color scheme, rebuild and regenerate the preview SVGs:

```sh
cargo build --locked
CHYRON_BINARY=target/debug/chyron node scripts/render-themes.mjs
```

## Contributing a color scheme

1. Add `colors/<name>.toml` defining the 11 semantic palette roles (`ink`, `quiet`, `rule`, `paper`, `raised`, `good`, `warn`, `hot`, `accent`, `link`, `glow`). Use an existing file such as `colors/nord.toml` as a template.
2. Register `("<name>", include_str!("../colors/<name>.toml"))` in `COLORS` in `src/config.rs` in alphabetical order.
3. Run `cargo test --locked`. The contrast test verifies that every built-in theme renders alphanumeric text with at least a 4.5 contrast ratio against `paper` or the segment background.
4. Regenerate `docs/colors/<name>.svg` with `node scripts/render-themes.mjs` and add the scheme to `README.md`.

## Contributing a theme

1. Add `themes/<name>.toml`. Use semantic palette names (`ink`, `quiet`, `rule`, `paper`, `raised`, `good`, `warn`, `hot`, `accent`, `link`, `glow`) instead of hardcoded hex codes so every color scheme works with your theme.
2. Add `shorter` formats and `priority` values so the layout degrades cleanly at 80 columns.
3. Avoid vendor-specific URLs or assumptions in segment definitions.
4. Register `("<name>", include_str!("../themes/<name>.toml"))` in `THEMES` in `src/config.rs` in alphabetical order.
5. Run `cargo test --locked`, regenerate `docs/themes/<name>.svg` with `node scripts/render-themes.mjs`, and add the theme to `README.md`.

## Contributing a new CLI harness

Adding support for another coding agent CLI touches four places:

1. **Snapshot normalization (`src/snapshot.rs`)**: add a variant to `Client`, detect its payload in `Client::detect`, parse its CLI flag in `Client::parse`, and map its fields into `Snapshot` in `Snapshot::from_value`.
2. **Installer and diagnostics (`src/install.rs`)**: add a variant to `Target`, implement `install`, `uninstall`, and a `doctor` check. Keep backups (`*.chyron-backup`) and preserve unrelated settings. If the harness requires an external bridge script (like `integrations/pi/chyron.ts`), place it under `integrations/<harness>/`.
3. **Tmux state (`src/tmux_state.rs`)**: if the harness emits hook JSON on stdin, map its events in `resolve_state`. If it runs in-process extensions, call `chyron tmux-state working|blocked|done|clear`.
4. **Tests and docs**: add a normalization case in `src/snapshot.rs`, a render fixture or CLI test under `tests/`, and update `README.md` and `src/main.rs` help text.

## Code standards

- Follow `rustfmt.toml` and `clippy.toml`. Clippy runs with pedantic and strict deny lints (`unwrap_used`, `expect_used`, `panic`, `missing_assert_message`).
- Keep tests focused on behavior contracts rather than duplicating fixtures.
