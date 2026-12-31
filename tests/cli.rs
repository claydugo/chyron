#![expect(
    clippy::panic_in_result_fn,
    reason = "Test assertions report differences while setup errors propagate"
)]

use std::error::Error;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> std::io::Result<PathBuf> {
    let home = std::env::temp_dir().join(format!("chyron {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".config/chyron/themes"))?;
    Ok(home)
}

#[cfg(windows)]
fn windows_git_shell() -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path).find_map(|directory| {
                let direct = directory.join("sh.exe");
                if direct.is_file() {
                    return Some(direct);
                }
                if !directory.join("git.exe").is_file() {
                    return None;
                }
                [
                    directory.with_file_name("bin").join("sh.exe"),
                    directory.with_file_name("usr").join("bin").join("sh.exe"),
                    directory
                        .with_file_name("apps")
                        .join("git")
                        .join("current")
                        .join("bin")
                        .join("sh.exe"),
                ]
                .into_iter()
                .find(|candidate| candidate.is_file())
            })
        })
        .unwrap_or_else(|| PathBuf::from("C:/Program Files/Git/bin/sh.exe"))
}

#[cfg(windows)]
fn default_path() -> std::ffi::OsString {
    if Path::new(r"C:\Program Files\Git\cmd\git.exe").is_file() {
        return std::ffi::OsString::from(r"C:\Program Files\Git\cmd;C:\Windows\System32");
    }
    let shell = windows_git_shell();
    let entries = shell
        .parent()
        .into_iter()
        .chain([Path::new(r"C:\Windows\System32")]);
    std::env::join_paths(entries)
        .unwrap_or_else(|_| std::ffi::OsString::from(r"C:\Windows\System32"))
}

#[cfg(not(windows))]
fn default_path() -> &'static str {
    "/usr/bin:/bin"
}

fn invoke(
    program: &Path,
    arguments: &[&str],
    home: &Path,
    environment: &[(&str, &str)],
    input: &str,
) -> Result<Output, Box<dyn Error>> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env_clear()
        .env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, home)
        .env("PATH", default_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", system_root);
    }
    for (key, value) in environment {
        command.env(key, value);
    }
    let mut child = {
        let mut attempts = 0;
        loop {
            match command.spawn() {
                Ok(child) => break child,
                Err(error)
                    if error.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 =>
                {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.into()),
            }
        }
    };
    if let Err(error) = child
        .stdin
        .take()
        .ok_or("the child has no stdin")?
        .write_all(input.as_bytes())
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        return Err(error.into());
    }
    Ok(child.wait_with_output()?)
}

fn run(
    program: &Path,
    arguments: &[&str],
    home: &Path,
    input: &str,
) -> Result<String, Box<dyn Error>> {
    let output = invoke(program, arguments, home, &[], input)?;
    if output.status.success() {
        Ok(String::from_utf8(output.stdout)?)
    } else {
        Err(format!(
            "{} {arguments:?} failed:\n{}\n{}",
            program.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .into())
    }
}

fn write_fixtures(
    home: &Path,
    settings_text: &str,
    codex_text: &str,
    grok_text: &str,
) -> std::io::Result<()> {
    let settings = home.join(".claude/settings.json");
    let antigravity = home.join(".gemini/antigravity-cli/settings.json");
    let codex = home.join(".codex/config.toml");
    let grok = home.join(".grok/config.toml");
    let config = home.join(".config/chyron/config.toml");
    std::fs::create_dir_all(home.join(".claude"))?;
    std::fs::create_dir_all(home.join(".gemini/antigravity-cli"))?;
    std::fs::create_dir_all(home.join(".codex"))?;
    std::fs::create_dir_all(home.join(".grok"))?;
    std::fs::write(&settings, settings_text)?;
    #[cfg(unix)]
    std::fs::set_permissions(&settings, PermissionsExt::from_mode(0o600))?;
    std::fs::write(&antigravity, "{}\n")?;
    std::fs::write(&codex, codex_text)?;
    std::fs::write(&grok, grok_text)?;
    std::fs::write(&config, "# look\ntheme = \"focus\" # calm\n")?;
    std::fs::write(
        home.join(".tmux.conf"),
        "set -g window-status-format '#I:#W#{@chyron_state}'\n",
    )?;
    std::fs::write(
        home.join(".config/chyron/themes/mine.toml"),
        "theme = \"minimal\"\ncolors = \"nord\"\nlines = [[\"model\"]]\n[palette]\ngood = \"#010203\"\n[segments.model]\nformat = \"[{name}](good) [x](hot)\"\n",
    )
}

#[test]
#[expect(clippy::too_many_lines, reason = "One scenario covers the full flow")]
fn install_doctor_set_and_uninstall_round_trip() -> Result<(), Box<dyn Error>> {
    let home = scratch("install")?;
    let binary = home.join(format!("chyron{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_chyron"), &binary)?;
    let settings = home.join(".claude/settings.json");
    let codex = home.join(".codex/config.toml");
    let grok = home.join(".grok/config.toml");
    let config = home.join(".config/chyron/config.toml");
    let settings_before =
        "{\n  \"statusLine\": {\n    \"command\": \"mine.sh\",\n    \"padding\": 1\n  }\n}\n";
    let codex_before = "# notes\nmodel = \"gpt\" # keep\n\n[tui]\ntheme = \"x\"\n";
    let grok_before = "# grok\n[ui]\ntheme = \"dark\"\n";
    write_fixtures(&home, settings_before, codex_before, grok_before)?;

    let message = run(&binary, &["install", "--theme", "mine"], &home, "")?;
    let again = run(&binary, &["install"], &home, "")?;
    let doctor = run(&binary, &["doctor"], &home, "")?;
    assert!(
        message.contains("Skipped Pi")
            && !home.join(".pi").exists()
            && again.contains("already runs chyron")
            && doctor.contains("✓  claude")
            && doctor.contains("✓  agy")
            && doctor.contains("✓  codex-mcp")
            && doctor.contains("✓  grok")
            && doctor.contains("✓  tmux-format  @chyron_state in "),
        "install, idempotent re-install, and doctor must cover all detected targets:\n{message}\n{again}\n{doctor}"
    );
    let installed: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&settings)?)?;
    let command = installed["statusLine"]["command"]
        .as_str()
        .ok_or("no command")?;
    #[cfg(windows)]
    let shell_path = windows_git_shell();
    #[cfg(not(windows))]
    let shell_path = PathBuf::from("/bin/sh");
    assert_eq!(
        (
            run(
                &shell_path,
                &["-c", command],
                &home,
                "{\"model\":{\"display_name\":\"Opus\"}}"
            )?,
            std::fs::read_to_string(&config)?,
        ),
        (
            "\u{1b}[38;2;1;2;3mOpus\u{1b}[0m \u{1b}[38;2;235;154;163mx\u{1b}[0m".to_owned(),
            "# look\ntheme = \"mine\" # calm\n".to_owned(),
        ),
        "installed command must run with spaces and keep TOML comments"
    );
    #[cfg(unix)]
    assert_eq!(
        std::fs::metadata(&settings)?.permissions().mode() & 0o777,
        0o600,
        "install must preserve permissions"
    );

    run(&binary, &["uninstall"], &home, "")?;
    assert_eq!(
        (
            std::fs::read_to_string(&settings)?.as_str(),
            std::fs::read_to_string(&codex)?.as_str(),
            std::fs::read_to_string(&grok)?.as_str(),
        ),
        (settings_before, codex_before, grok_before),
        "default uninstall must restore previous configs"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

#[cfg(windows)]
#[test]
#[expect(clippy::too_many_lines, reason = "One scenario covers the full flow")]
fn installed_commands_run_in_each_windows_shell() -> Result<(), Box<dyn Error>> {
    use std::os::windows::process::CommandExt;
    for folder in [
        format!("chyron windows shells {}", std::process::id()),
        format!("chyron-windows-shells-{}", std::process::id()),
    ] {
        let home = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&home);
        let binary = home.join("chyron.exe");
        for directory in [".claude", ".codex", ".gemini/antigravity-cli", ".grok"] {
            std::fs::create_dir_all(home.join(directory))?;
        }
        std::fs::copy(env!("CARGO_BIN_EXE_chyron"), &binary)?;
        std::fs::write(home.join(".gemini/settings.json"), "{}\n")?;
        let without_git = [("PATH", r"C:\Windows\System32")];
        invoke(&binary, &["install", "--tmux"], &home, &without_git, "")?;
        let grok: toml::Table =
            toml::from_str(&std::fs::read_to_string(home.join(".grok/config.toml"))?)?;
        assert_eq!(
            grok["ui"]["status_line"]["command"].as_str(),
            Some(binary.display().to_string().replace('\\', "/").as_str()),
            "Grok Build must get a bare path"
        );
        let doctor = run(&binary, &["doctor"], &home, "")?;
        assert!(
            doctor.contains("✓  grok ") && doctor.contains("✓  gemini"),
            "doctor must accept each installed form: {doctor}"
        );
        let nested = "/hooks/Stop/0/hooks/0/command";
        for (file, pointer, shell) in [
            (".claude/settings.json", nested, "powershell.exe"),
            (".codex/hooks.json", nested, "powershell.exe"),
            (
                ".gemini/settings.json",
                "/hooks/AfterAgent/0/hooks/0/command",
                "powershell.exe",
            ),
            (
                ".gemini/config/hooks.json",
                "/chyron-tmux-state/Stop/0/command",
                "cmd.exe",
            ),
        ] {
            let settings: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(home.join(file))?)?;
            let command = settings
                .pointer(pointer)
                .and_then(serde_json::Value::as_str)
                .ok_or("no command")?;
            let line = if shell == "cmd.exe" {
                format!("/C \"{command}\"")
            } else {
                format!("-NoProfile -Command \"{}\"", command.replace('"', "\\\""))
            };
            let output = Command::new(shell)
                .raw_arg(line)
                .env_remove("TMUX_PANE")
                .stdin(Stdio::null())
                .output()?;
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).trim(),
                "{}",
                "{shell} must run {command}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::fs::remove_dir_all(&home)?;
    }
    Ok(())
}

#[test]
#[expect(clippy::too_many_lines, reason = "One scenario covers the full flow")]
fn command_segments_bound_timeouts_and_reuse_cache() -> Result<(), Box<dyn Error>> {
    let home = scratch("commands")?;
    let counter = home.join("runs").display().to_string().replace('\\', "/");
    std::fs::write(
        home.join(".config/chyron/config.toml"),
        format!(
            r#"
lines = [["background", "unread", "quick", "cached"]]
separator = " "
[segments.background]
type = "command"
command = "sleep 6 & echo background"
timeout_milliseconds = 5000
format = "{{output}}"
[segments.unread]
type = "command"
command = "sleep 1; echo late > '{survivor}'"
timeout_milliseconds = 300
format = "{{output}}"
[segments.quick]
type = "command"
command = "wc -c | tr -d ' '"
timeout_milliseconds = 5000
format = "{{output}}"
[segments.cached]
type = "command"
command = "echo x >> '{counter}' && wc -l < '{counter}' | tr -d ' '"
cache_seconds = 60
timeout_milliseconds = 5000
format = "c{{output}}"
"#,
            survivor = home
                .join("survivor")
                .display()
                .to_string()
                .replace('\\', "/"),
        ),
    )?;
    let binary = Path::new(env!("CARGO_BIN_EXE_chyron"));
    let input = format!("{{\"padding\":\"{}\"}}", "x".repeat(300_000));
    let started = Instant::now();
    let first = run(binary, &[], &home, &input)?;
    assert_eq!(
        first,
        format!("background {} c1", input.len()),
        "finished commands must show and timed-out ones must hide"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "timeout must bound render time"
    );
    let second = run(binary, &[], &home, "{\"padding\":\"ok\"}")?;
    assert_eq!(
        second, "background 16 c1",
        "cached command must reuse output within cache_seconds"
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        !home.join("survivor").exists(),
        "a timed-out command must not keep running"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

#[test]
fn check_schema_and_variables_cli() -> Result<(), Box<dyn Error>> {
    let home = scratch("cli-tools")?;
    let binary = Path::new(env!("CARGO_BIN_EXE_chyron"));
    let schema: serde_json::Value = serde_json::from_str(&run(binary, &["schema"], &home, "")?)?;
    assert_eq!(
        schema["type"], "object",
        "schema command must emit a valid JSON Schema object"
    );
    let variables = run(binary, &["variables"], &home, "")?;
    assert!(
        variables.contains("model.name") && variables.contains("context.percent"),
        "variables command must list built-in variables: {variables}"
    );
    let broken = home.join("broken.toml");
    std::fs::write(
        &broken,
        "lines = [[\"model\"]]\n[segments.model]\nformat = \"{nmae}\"\n",
    )?;
    let failed = invoke(
        binary,
        &["check", "--config", &broken.display().to_string()],
        &home,
        &[],
        "",
    )?;
    assert!(
        !failed.status.success(),
        "check must fail on unknown variable"
    );
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("did you mean 'name'"),
        "check must suggest close variable names"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn tmux_state_sets_generic_pane_and_window_options() -> Result<(), Box<dyn Error>> {
    let home = scratch("tmux-state")?;
    let binary = Path::new(env!("CARGO_BIN_EXE_chyron"));
    let bin = home.join("bin");
    let log = home.join("tmux.log");
    std::fs::create_dir_all(&bin)?;
    let stub = bin.join("tmux");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = \"list-panes\" ]; then printf 'done\\nblocked\\n'; fi\nif [ \"$1\" = \"show-options\" ] && [ \"$2\" = \"-gw\" ]; then printf 'window-status-format \"#I:#W#{{@chyron_state}}\"\\n'; fi\n",
            log.display()
        ),
    )?;
    std::fs::set_permissions(&stub, PermissionsExt::from_mode(0o755))?;
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = [
        ("PATH", path.as_str()),
        ("TMUX_PANE", "%7"),
        ("TMUX", "/tmp/tmux-1000/default,1,0"),
    ];
    let off = [
        ("PATH", path.as_str()),
        ("TMUX_PANE", "%7"),
        ("CHYRON_DISABLE", "1"),
    ];
    let run_with = |args, vars, input| invoke(binary, args, &home, vars, input);
    let explicit = run_with(&["tmux-state", "working"], &env, "")?;
    let hook = run_with(
        &["tmux-state"],
        &env,
        r#"{"hookEventName":"PermissionRequest"}"#,
    )?;
    let disabled = run_with(
        &["tmux-state"],
        &off,
        r#"{"hookEventName":"UserPromptSubmit"}"#,
    )?;
    let doctor = run_with(&["doctor"], &env, "")?;
    let logged = std::fs::read_to_string(&log)?;
    let doctor_text = String::from_utf8_lossy(&doctor.stdout);
    assert!(
        explicit.status.success()
            && hook.status.success()
            && disabled.status.success()
            && doctor.status.success()
            && hook.stdout == b"{}\n"
            && disabled.stdout == b"{}\n"
            && doctor_text.contains("✓  tmux-format  @chyron_state active in tmux")
            && logged.contains("set -p -t %7 @chyron_pane_state working")
            && logged.contains("set -p -t %7 @chyron_pane_state blocked")
            && logged.contains("set -w -t %7 @chyron_state blocked")
            && logged
                .lines()
                .filter(|line| line.contains("working"))
                .count()
                == 1,
        "tmux-state and doctor must manage @chyron_state options and honor CHYRON_DISABLE: {logged}"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

#[test]
fn disable_provider_and_git_dirty_render() -> Result<(), Box<dyn Error>> {
    let home = scratch("render-flags")?;
    let binary = Path::new(env!("CARGO_BIN_EXE_chyron"));
    let disabled = invoke(
        binary,
        &[],
        &home,
        &[("CHYRON_DISABLE", "1")],
        "{\"model\":{\"display_name\":\"Opus\"}}",
    )?;
    assert!(
        disabled.status.success() && disabled.stdout.is_empty(),
        "CHYRON_DISABLE=1 must silence status line output"
    );
    let repo = home.join("dirty-repo");
    std::fs::create_dir_all(&repo)?;
    assert!(
        Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&repo)
            .status()?
            .success(),
        "git init should succeed"
    );
    std::fs::write(repo.join("dirty.txt"), "change\n")?;
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_owned());
    let rendered = invoke(
        binary,
        &["--theme", "power"],
        &home,
        &[
            ("PATH", path.as_str()),
            ("CLAUDE_CODE_USE_BEDROCK", "1"),
            ("NO_COLOR", "1"),
        ],
        &serde_json::json!({
            "model": { "display_name": "Opus" },
            "workspace": { "current_dir": repo },
        })
        .to_string(),
    )?;
    let rendered_text = String::from_utf8_lossy(&rendered.stdout);
    assert!(
        rendered.status.success()
            && rendered_text.contains("Bedrock")
            && rendered_text.contains("main*"),
        "rendered status line must include Bedrock provider and git dirty indicator: {rendered_text}"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

#[test]
#[expect(clippy::too_many_lines, reason = "One scenario covers the full flow")]
fn install_pi_symlinks_warnings_and_corrupt_configs() -> Result<(), Box<dyn Error>> {
    let home = scratch("install-edges")?;
    let binary = Path::new(env!("CARGO_BIN_EXE_chyron"));
    std::fs::create_dir_all(home.join(".pi/agent"))?;
    std::fs::create_dir_all(home.join(".claude"))?;

    let pi_output = run(binary, &["install", "--target", "pi"], &home, "")?;
    let pi_extension = home.join(".pi/agent/extensions/chyron.ts");
    assert!(
        pi_output.contains("Pi now runs chyron") && pi_extension.exists(),
        "pi install must create extension file: {pi_output}"
    );
    assert!(
        std::fs::read_to_string(&pi_extension)?
            .contains(&binary.display().to_string().replace('\\', "/")),
        "pi extension must embed the binary path"
    );
    run(binary, &["uninstall", "--target", "pi"], &home, "")?;
    assert!(!pi_extension.exists(), "pi uninstall must remove extension");

    #[cfg(unix)]
    let link_settings = home.join(".claude/settings.json");
    let target_settings = home.join(if cfg!(unix) {
        "real-settings.json"
    } else {
        ".claude/settings.json"
    });
    std::fs::write(&target_settings, "{\"disableAllHooks\": true}\n")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target_settings, &link_settings)?;
    let warned = run(binary, &["install", "--target", "claude"], &home, "")?;
    assert!(
        warned.contains("disableAllHooks"),
        "install must warn when disableAllHooks is true: {warned}"
    );
    #[cfg(unix)]
    assert!(
        std::fs::symlink_metadata(&link_settings)?
            .file_type()
            .is_symlink(),
        "install must preserve symlinked settings files"
    );
    let sick = invoke(binary, &["doctor"], &home, &[], "")?;
    assert!(
        !sick.status.success() && String::from_utf8_lossy(&sick.stdout).contains("disableAllHooks"),
        "doctor must fail when disableAllHooks disables statusLine"
    );

    std::fs::write(
        &target_settings,
        "{\"statusLine\":{\"type\":\"command\",\"command\":\"'/nonexistent path/chyron'\"}}\n",
    )?;
    let missing = invoke(binary, &["doctor"], &home, &[], "")?;
    assert!(
        !missing.status.success()
            && String::from_utf8_lossy(&missing.stdout).contains("missing binary"),
        "doctor must fail when configured binary path does not exist"
    );

    std::fs::write(&target_settings, "{not valid json")?;
    let broken = invoke(binary, &["install", "--target", "claude"], &home, &[], "")?;
    assert!(
        !broken.status.success() && std::fs::read_to_string(&target_settings)? == "{not valid json",
        "corrupt settings must fail cleanly without clobbering the file"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}

const TMUX_FIXTURES: [(&str, &str); 6] = [
    (
        ".claude/settings.json",
        "{\"hooks\":{\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"custom-stop.sh\"}]}]}}\n",
    ),
    (".gemini/antigravity-cli/settings.json", "{}\n"),
    (".gemini/config/hooks.json", "{\"custom-group\":{}}\n"),
    (
        ".codex/hooks.json",
        "{\"hooks\":{\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"custom-codex.sh\"}]}]}}\n",
    ),
    (
        ".gemini/settings.json",
        "{\"hooks\":{\"AfterAgent\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"custom-gemini.sh\"}]}]}}\n",
    ),
    (
        if cfg!(windows) {
            "AppData/Local/hermes/config.yaml"
        } else {
            ".hermes/config.yaml"
        },
        "model: hermes-4\nhooks:\n  pre_llm_call:\n    - command: custom-hermes.sh\n",
    ),
];

const TMUX_INSTALLED: [&str; 8] = [
    "Claude Code tmux hooks installed",
    "Antigravity CLI tmux hooks installed",
    "Codex CLI tmux hooks installed",
    "Gemini CLI tmux hooks installed",
    "Hermes Agent tmux hooks installed",
    "OpenCode now runs chyron",
    "OpenCode tmux hooks installed",
    "Grok Build tmux hooks installed",
];

const TMUX_DOCTOR: [&str; 9] = [
    "✓  claude-tmux",
    "✓  agy-tmux",
    "✓  codex-tmux",
    "✓  gemini",
    "✓  hermes",
    "✓  opencode",
    "✓  opencode-tmux",
    "✓  grok",
    "✓  grok-tmux",
];

#[test]
#[expect(clippy::too_many_lines, reason = "One scenario covers the full flow")]
fn install_and_uninstall_tmux_hooks_preserve_user_hooks() -> Result<(), Box<dyn Error>> {
    let home = scratch("tmux-hooks")?;
    let binary = Path::new(env!("CARGO_BIN_EXE_chyron"));
    for (relative, content) in TMUX_FIXTURES {
        let path = home.join(relative);
        std::fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        std::fs::write(&path, content)?;
    }
    std::fs::create_dir_all(home.join(".config/opencode/plugins/chyron"))?;
    std::fs::write(
        home.join(".config/opencode/plugins/chyron/index.ts"),
        "const CHYRON_COMMAND = \"chyron\";\n",
    )?;
    std::fs::create_dir_all(home.join(".grok"))?;

    let installed = run(binary, &["install", "--tmux"], &home, "")?;
    let again = run(binary, &["install", "--tmux"], &home, "")?;
    let doctor = run(binary, &["doctor"], &home, "")?;
    for expected in TMUX_INSTALLED {
        assert!(
            installed.contains(expected),
            "missing '{expected}' in {installed}"
        );
    }
    for expected in TMUX_DOCTOR {
        assert!(
            doctor.contains(expected),
            "missing '{expected}' in {doctor}"
        );
    }
    assert!(
        again.contains("already installed")
            && again.contains("OpenCode already runs chyron")
            && !home
                .join(".config/opencode/plugins/chyron/index.ts")
                .exists(),
        "re-install must be idempotent and remove legacy OpenCode tmux plugin: {again}"
    );

    run(binary, &["uninstall", "--tmux"], &home, "")?;
    let read_json = |relative| -> Result<serde_json::Value, Box<dyn Error>> {
        Ok(serde_json::from_str(&std::fs::read_to_string(
            home.join(relative),
        )?)?)
    };
    let hook_count = |relative, event| -> Result<Option<usize>, Box<dyn Error>> {
        Ok(read_json(relative)?["hooks"][event]
            .as_array()
            .map(Vec::len))
    };
    let hermes_after = std::fs::read_to_string(home.join(if cfg!(windows) {
        "AppData/Local/hermes/config.yaml"
    } else {
        ".hermes/config.yaml"
    }))?;
    let agy_after = read_json(".gemini/config/hooks.json")?;
    assert!(
        read_json(".claude/settings.json")?["statusLine"]["command"].is_string()
            && hook_count(".claude/settings.json", "Stop")? == Some(1)
            && agy_after.get("chyron-tmux-state").is_none()
            && agy_after.get("custom-group").is_some()
            && hook_count(".codex/hooks.json", "Stop")? == Some(1)
            && hook_count(".gemini/settings.json", "AfterAgent")? == Some(1)
            && hermes_after.contains("custom-hermes.sh")
            && !hermes_after.contains("tmux-state")
            && !home
                .join(".config/opencode/plugins/chyron-tmux/tui.ts")
                .exists()
            && home.join(".config/opencode/plugins/chyron/tui.ts").exists()
            && !home.join(".grok/hooks/chyron.json").exists(),
        "uninstall --tmux must remove only chyron hooks and preserve statusLine and custom hooks"
    );
    std::fs::remove_dir_all(&home)?;
    Ok(())
}
