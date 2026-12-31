use crate::codex;
use crate::command;
use crate::config::{self, Source};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use toml_edit::{DocumentMut, Item, Table, value};

const PI_EXTENSION: &str = include_str!("../integrations/pi/chyron.ts");
const OPENCODE_PLUGIN: &str = include_str!("../integrations/opencode/tmux.ts");
const OPENCODE_TUI: &str = include_str!("../integrations/opencode/tui.ts");
const REFRESH_SECONDS: u64 = 10;
const HERMES_EVENTS: [&str; 8] = [
    "pre_llm_call",
    "pre_approval_request",
    "post_approval_response",
    "on_human_input_request",
    "on_human_input_resolved",
    "agent_loop_stopped",
    "on_session_end",
    "on_session_finalize",
];

#[derive(Clone, Copy)]
pub enum Target {
    Claude,
    Antigravity,
    Pi,
    Codex,
    Gemini,
    Hermes,
    Opencode,
    Grok,
}

impl Target {
    const ALL: [Self; 8] = [
        Self::Claude,
        Self::Antigravity,
        Self::Pi,
        Self::Codex,
        Self::Gemini,
        Self::Hermes,
        Self::Opencode,
        Self::Grok,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Antigravity => "Antigravity CLI",
            Self::Pi => "Pi",
            Self::Codex => "Codex CLI",
            Self::Gemini => "Gemini CLI",
            Self::Hermes => "Hermes Agent",
            Self::Opencode => "OpenCode",
            Self::Grok => "Grok Build",
        }
    }

    pub const fn has_status_line(self) -> bool {
        matches!(
            self,
            Self::Claude | Self::Antigravity | Self::Pi | Self::Codex | Self::Grok | Self::Opencode
        )
    }

    fn directory(self) -> PathBuf {
        match self {
            Self::Claude => config::base_directory("CLAUDE_CONFIG_DIR", ".claude"),
            Self::Antigravity => std::env::home_dir()
                .unwrap_or_default()
                .join(".gemini/antigravity-cli"),
            Self::Pi => config::base_directory("PI_CODING_AGENT_DIR", ".pi/agent"),
            Self::Codex => config::base_directory("CODEX_HOME", ".codex"),
            Self::Gemini => config::base_directory("GEMINI_CLI_HOME", ".gemini"),
            Self::Hermes if cfg!(windows) => match std::env::var_os("HERMES_HOME") {
                Some(directory) if !directory.is_empty() => PathBuf::from(directory),
                _ => config::base_directory("LOCALAPPDATA", "AppData/Local").join("hermes"),
            },
            Self::Hermes => config::base_directory("HERMES_HOME", ".hermes"),
            Self::Opencode => config::base_directory("XDG_CONFIG_HOME", ".config").join("opencode"),
            Self::Grok => config::base_directory("GROK_HOME", ".grok"),
        }
    }

    fn is_detected(self) -> bool {
        match self {
            Self::Gemini => self.file().is_file(),
            _ => self.directory().is_dir(),
        }
    }

    fn file(self) -> PathBuf {
        self.directory().join(match self {
            Self::Claude | Self::Antigravity | Self::Gemini => "settings.json",
            Self::Pi => "extensions/chyron.ts",
            Self::Codex | Self::Grok => "config.toml",
            Self::Hermes => "config.yaml",
            Self::Opencode => "plugins/chyron/tui.ts",
        })
    }

    pub fn install(self) -> Result<String, String> {
        match self {
            Self::Claude | Self::Antigravity => install_json(self),
            Self::Pi => install_extension(self, PI_EXTENSION),
            Self::Codex => install_codex(self),
            Self::Grok => install_grok(self),
            Self::Opencode => install_extension(self, OPENCODE_TUI),
            Self::Gemini | Self::Hermes => self.install_tmux(),
        }
    }

    pub fn uninstall(self) -> Result<String, String> {
        let mut output = match self {
            Self::Claude | Self::Antigravity => uninstall_json(self)?,
            Self::Pi | Self::Opencode => uninstall_extension(self)?,
            Self::Codex => uninstall_codex(self)?,
            Self::Grok => uninstall_grok(self)?,
            Self::Gemini | Self::Hermes => {
                return uninstall_tmux_hooks(self, true);
            }
        };
        output.push_str(&uninstall_tmux_hooks(self, false)?);
        Ok(output)
    }

    pub fn install_tmux(self) -> Result<String, String> {
        match self {
            Self::Claude => install_claude_tmux(),
            Self::Antigravity => install_antigravity_tmux(),
            Self::Codex => install_codex_tmux(),
            Self::Gemini => install_gemini_tmux(),
            Self::Hermes => install_hermes_tmux(),
            Self::Opencode => install_opencode_tmux(),
            Self::Grok => install_grok_tmux(),
            Self::Pi => Ok("Pi already includes tmux state in its chyron extension.\n".to_owned()),
        }
    }

    pub fn uninstall_tmux(self) -> Result<String, String> {
        uninstall_tmux_hooks(self, true)
    }
}

pub fn parse_targets(
    target: Option<&str>,
    include_tmux_only: bool,
) -> Result<(Vec<Target>, String), String> {
    let single = |target| Ok((vec![target], String::new()));
    match target.unwrap_or("all") {
        "claude" => single(Target::Claude),
        "agy" | "antigravity" => single(Target::Antigravity),
        "pi" => single(Target::Pi),
        "codex" => single(Target::Codex),
        "gemini" => single(Target::Gemini),
        "hermes" => single(Target::Hermes),
        "opencode" => single(Target::Opencode),
        "grok" => single(Target::Grok),
        "all" => {
            let candidates = Target::ALL
                .into_iter()
                .filter(|target| include_tmux_only || target.has_status_line());
            let (found, missing): (Vec<Target>, Vec<Target>) =
                candidates.partition(|target| target.is_detected());
            let mut message = String::new();
            for target in missing {
                let expected = if matches!(target, Target::Gemini) {
                    target.file()
                } else {
                    target.directory()
                };
                let _ = writeln!(
                    message,
                    "Skipped {}: {} does not exist.",
                    target.label(),
                    expected.display()
                );
            }
            Ok((found, message))
        }
        other => Err(format!(
            "unknown target '{other}' (expected claude, agy, pi, codex, gemini, hermes, opencode, grok, or all)"
        )),
    }
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".chyron-backup");
    path.with_file_name(name)
}

fn replace(path: &Path, content: &str) -> std::io::Result<()> {
    let partial = path.with_file_name(format!(".chyron-tmp-{}", std::process::id()));
    let mut file = std::fs::File::create(&partial)?;
    if let Ok(metadata) = std::fs::metadata(path) {
        file.set_permissions(metadata.permissions())?;
    }
    file.write_all(content.as_bytes())?;
    drop(file);
    std::fs::rename(&partial, path)
}

fn strip_verbatim(path: &str) -> String {
    path.strip_prefix(r"\\?\UNC\").map_or_else(
        || path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
        |unc| format!(r"\\{unc}"),
    )
}

fn write_with_backup(path: &Path, content: &str) -> Result<String, String> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let describe = |error: std::io::Error| format!("{}: {error}", path.display());
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(describe)?;
    let backup = backup_path(&path);
    let mut message = String::new();
    if path.exists() && !backup.exists() {
        std::fs::copy(&path, &backup).map_err(describe)?;
        let _ = writeln!(
            message,
            "Saved the old settings to {}.",
            strip_verbatim(&backup.display().to_string())
        );
    }
    replace(&path, content).map_err(describe)?;
    Ok(message)
}

fn executable() -> Result<String, String> {
    std::env::current_exe()
        .map(|path| {
            let path = path.display().to_string();
            if cfg!(windows) {
                strip_verbatim(&path).replace('\\', "/")
            } else {
                path
            }
        })
        .map_err(|error| format!("cannot find the chyron executable: {error}"))
}

#[derive(Clone, Copy)]
enum ShellStyle {
    Posix,
    PowerShell,
    Cmd,
}

fn quote_for_shell(path: &str, style: ShellStyle) -> String {
    match style {
        ShellStyle::Posix => {
            if path
                .chars()
                .all(|character| character.is_alphanumeric() || "/._-+:".contains(character))
            {
                path.to_owned()
            } else {
                format!("'{}'", path.replace('\'', r"'\''"))
            }
        }
        ShellStyle::PowerShell => {
            if path
                .chars()
                .all(|character| character.is_alphanumeric() || "/._-:".contains(character))
            {
                path.to_owned()
            } else {
                format!("& '{}'", path.replace('\'', "''"))
            }
        }
        ShellStyle::Cmd => {
            let native = path.replace('/', r"\");
            if native
                .chars()
                .all(|character| character.is_alphanumeric() || r"\._-:".contains(character))
            {
                native
            } else {
                format!("\"{native}\"")
            }
        }
    }
}

fn shell_style(target: Target) -> ShellStyle {
    if !cfg!(windows) {
        return ShellStyle::Posix;
    }
    match target {
        Target::Codex | Target::Gemini => ShellStyle::PowerShell,
        Target::Claude if command::shell().is_none() => ShellStyle::PowerShell,
        Target::Claude => ShellStyle::Posix,
        _ => ShellStyle::Cmd,
    }
}

fn status_command(target: Target) -> Result<String, String> {
    Ok(quote_for_shell(&executable()?, shell_style(target)))
}

fn parse_json(path: &Path, text: Option<&str>) -> Result<Value, String> {
    let value: Value = match text {
        Some(text) if !text.trim().is_empty() => {
            serde_json::from_str(text).map_err(|error| format!("{}: {error}", path.display()))?
        }
        _ => Value::Object(serde_json::Map::new()),
    };
    if value.is_object() {
        Ok(value)
    } else {
        Err(format!("{} does not hold a JSON object", path.display()))
    }
}

fn write_json(path: &Path, settings: &Value) -> Result<String, String> {
    let text = serde_json::to_string_pretty(settings)
        .map_err(|error| format!("cannot write settings: {error}"))?;
    write_with_backup(path, &format!("{text}\n"))
}

fn install_json(target: Target) -> Result<String, String> {
    let path = target.file();
    let original = parse_json(&path, read(&path)?.as_deref())?;
    let mut settings = original.clone();
    let mut status_line = settings["statusLine"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    if matches!(target, Target::Antigravity) {
        status_line.insert("enabled".to_owned(), Value::from(true));
    } else {
        status_line
            .entry("refreshInterval")
            .or_insert_with(|| Value::from(REFRESH_SECONDS));
    }
    status_line.insert("type".to_owned(), Value::from("command"));
    status_line.insert("command".to_owned(), Value::from(status_command(target)?));
    settings["statusLine"] = Value::Object(status_line);
    let mut message = if settings == original {
        format!("{} already runs chyron.\n", target.label())
    } else {
        let mut message = write_json(&path, &settings)?;
        let _ = writeln!(
            message,
            "{} now runs chyron ({}).",
            target.label(),
            path.display()
        );
        message
    };
    if settings["disableAllHooks"] == true {
        message.push_str("Warning: disableAllHooks is true, so the status line stays off.\n");
    }
    Ok(message)
}

fn runs_chyron(settings: &Value) -> bool {
    settings["statusLine"]["command"]
        .as_str()
        .is_some_and(|command| {
            let binary = command_binary(command);
            executable().is_ok_and(|executable| {
                binary == executable
                    || (cfg!(windows)
                        && binary.replace('\\', "/").eq_ignore_ascii_case(&executable))
            }) || Path::new(&binary.replace('\\', "/"))
                .file_name()
                .is_some_and(|name| name == "chyron" || name.eq_ignore_ascii_case("chyron.exe"))
        })
}

fn not_installed(target: Target) -> String {
    format!("{} does not run chyron. Nothing changed.\n", target.label())
}

fn uninstall_json(target: Target) -> Result<String, String> {
    let path = target.file();
    let mut settings = parse_json(&path, read(&path)?.as_deref())?;
    if !runs_chyron(&settings) {
        return Ok(not_installed(target));
    }
    let resolved = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let previous = read(&backup_path(&resolved))?
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|backup| !runs_chyron(backup))
        .and_then(|backup| backup.get("statusLine").cloned());
    let outcome = if previous.is_some() {
        "runs its previous status line again"
    } else {
        "no longer runs chyron"
    };
    if let Some(object) = settings.as_object_mut() {
        match previous {
            Some(previous) => {
                object.insert("statusLine".to_owned(), previous);
            }
            None => {
                object.shift_remove("statusLine");
            }
        }
    }
    let message = write_json(&path, &settings)?;
    Ok(format!("{message}{} {outcome}.\n", target.label()))
}

fn install_extension(target: Target, template: &str) -> Result<String, String> {
    let path = target.file();
    let command = serde_json::to_string(&executable()?)
        .map_err(|error| format!("cannot encode the executable path: {error}"))?;
    let content = template.replace("\"__CHYRON_COMMAND__\"", &command);
    if read(&path)?.as_deref() == Some(content.as_str()) {
        return Ok(format!("{} already runs chyron.\n", target.label()));
    }
    let message = write_with_backup(&path, &content)?;
    Ok(format!(
        "{message}{} now runs chyron ({}).\n",
        target.label(),
        path.display()
    ))
}

fn uninstall_extension(target: Target) -> Result<String, String> {
    let path = target.file();
    if !read(&path)?.is_some_and(|text| text.contains("const CHYRON_COMMAND = ")) {
        return Ok(not_installed(target));
    }
    std::fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if matches!(target, Target::Opencode)
        && let Some(parent) = path.parent()
    {
        let _ = std::fs::remove_dir(parent);
    }
    Ok(format!("{} no longer runs chyron.\n", target.label()))
}

fn opencode_tmux_path() -> PathBuf {
    Target::Opencode
        .directory()
        .join("plugins/chyron-tmux/tui.ts")
}

fn remove_legacy_opencode_tmux() -> Result<bool, String> {
    let legacy = Target::Opencode.directory().join("plugins/chyron/index.ts");
    if !read(&legacy)?.is_some_and(|text| text.contains("const CHYRON_COMMAND = ")) {
        return Ok(false);
    }
    std::fs::remove_file(&legacy).map_err(|error| format!("{}: {error}", legacy.display()))?;
    if let Some(parent) = legacy.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    Ok(true)
}

fn install_opencode_tmux() -> Result<String, String> {
    let path = opencode_tmux_path();
    let command = serde_json::to_string(&executable()?)
        .map_err(|error| format!("cannot encode the executable path: {error}"))?;
    let content = OPENCODE_PLUGIN.replace("\"__CHYRON_COMMAND__\"", &command);
    let removed_legacy = remove_legacy_opencode_tmux()?;
    if !removed_legacy && read(&path)?.as_deref() == Some(content.as_str()) {
        return Ok("OpenCode tmux hooks are already installed.\n".to_owned());
    }
    let message = write_with_backup(&path, &content)?;
    Ok(format!(
        "{message}OpenCode tmux hooks installed ({}).\n",
        path.display()
    ))
}

fn uninstall_opencode_tmux(explicit: bool) -> Result<String, String> {
    let path = opencode_tmux_path();
    let has_current = read(&path)?.is_some_and(|text| text.contains("const CHYRON_COMMAND = "));
    if has_current {
        std::fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
    let removed_legacy = remove_legacy_opencode_tmux()?;
    if !has_current && !removed_legacy {
        return Ok(if explicit {
            "OpenCode has no chyron tmux hooks.\n".to_owned()
        } else {
            String::new()
        });
    }
    Ok(format!(
        "OpenCode tmux hooks removed ({}).\n",
        path.display()
    ))
}

fn parse_toml(path: &Path, text: Option<&str>) -> Result<DocumentMut, String> {
    text.unwrap_or_default()
        .parse()
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn child_table<'a>(
    document: &'a mut DocumentMut,
    key: &str,
) -> Result<&'a mut dyn toml_edit::TableLike, String> {
    let entry = document.entry(key).or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    entry
        .as_table_like_mut()
        .ok_or_else(|| format!("'{key}' in config.toml is not a table"))
}

fn inline(pairs: [(&str, toml_edit::Value); 2]) -> Item {
    value(toml_edit::InlineTable::from_iter(pairs))
}

fn install_codex(target: Target) -> Result<String, String> {
    let path = target.file();
    let existing = read(&path)?;
    let mut document = parse_toml(&path, existing.as_deref())?;
    child_table(&mut document, "features")?.insert("tui_extensions_statusline", value(true));
    child_table(&mut document, "tui")?.insert(
        "status_line_provider",
        inline([("server", "chyron".into()), ("tool", "statusline".into())]),
    );
    child_table(&mut document, "mcp_servers")?.insert(
        "chyron",
        inline([
            ("command", executable()?.into()),
            (
                "args",
                toml_edit::Value::Array(toml_edit::Array::from_iter(["codex-mcp"])),
            ),
        ]),
    );
    let text = document.to_string();
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(format!("{} already runs chyron.\n", target.label()));
    }
    let message = write_with_backup(&path, &text)?;
    Ok(format!(
        "{message}{} now runs chyron ({}).\n",
        target.label(),
        path.display()
    ))
}

fn uninstall_codex(target: Target) -> Result<String, String> {
    let path = target.file();
    let mut document = parse_toml(&path, read(&path)?.as_deref())?;
    let installed = document
        .get("mcp_servers")
        .and_then(|servers| servers.get("chyron"))
        .is_some();
    if !installed {
        return Ok(not_installed(target));
    }
    let resolved = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let backup = parse_toml(&path, read(&backup_path(&resolved))?.as_deref())?;
    for (parent, key) in [
        ("mcp_servers", "chyron"),
        ("tui", "status_line_provider"),
        ("features", "tui_extensions_statusline"),
    ] {
        let previous = backup
            .get(parent)
            .and_then(|table| table.get(key))
            .filter(|_| key != "chyron")
            .cloned();
        let table = child_table(&mut document, parent)?;
        match previous {
            Some(previous) => {
                table.insert(key, previous);
            }
            None => {
                table.remove(key);
            }
        }
        if table.is_empty() {
            document.remove(parent);
        }
    }
    let message = write_with_backup(&path, &document.to_string())?;
    Ok(format!(
        "{message}{} no longer runs chyron.\n",
        target.label()
    ))
}

fn grok_hooks_path() -> PathBuf {
    Target::Grok.directory().join("hooks/chyron.json")
}

fn install_grok(target: Target) -> Result<String, String> {
    let path = target.file();
    let existing = read(&path)?;
    let mut document = parse_toml(&path, existing.as_deref())?;
    let ui = child_table(&mut document, "ui")?;
    let status_entry = ui.entry("status_line").or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(false);
        Item::Table(table)
    });
    let status = status_entry
        .as_table_like_mut()
        .ok_or_else(|| "'ui.status_line' in config.toml is not a table".to_owned())?;
    status.insert("type", value("command"));
    let command = if cfg!(windows) {
        executable()?
    } else {
        status_command(target)?
    };
    status.insert("command", value(command));
    if !status.contains_key("refresh_interval") {
        status.insert("refresh_interval", value(10_i64));
    }
    let text = document.to_string();
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(format!("{} already runs chyron.\n", target.label()));
    }
    let message = write_with_backup(&path, &text)?;
    Ok(format!(
        "{message}{} now runs chyron ({}).\n",
        target.label(),
        path.display()
    ))
}

fn uninstall_grok(target: Target) -> Result<String, String> {
    let path = target.file();
    let mut document = parse_toml(&path, read(&path)?.as_deref())?;
    let installed = document
        .get("ui")
        .and_then(|ui| ui.get("status_line"))
        .and_then(|status| status.get("command"))
        .and_then(Item::as_str)
        .is_some_and(|command| command.contains("chyron"));
    if !installed {
        return Ok(not_installed(target));
    }
    let resolved = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let backup = parse_toml(&path, read(&backup_path(&resolved))?.as_deref())?;
    let previous = backup
        .get("ui")
        .and_then(|ui| ui.get("status_line"))
        .filter(|status| {
            !status
                .get("command")
                .and_then(Item::as_str)
                .is_some_and(|command| command.contains("chyron"))
        })
        .cloned();
    let ui = child_table(&mut document, "ui")?;
    match previous {
        Some(previous) => {
            ui.insert("status_line", previous);
        }
        None => {
            ui.remove("status_line");
        }
    }
    if ui.is_empty() {
        document.remove("ui");
    }
    let message = write_with_backup(&path, &document.to_string())?;
    Ok(format!(
        "{message}{} no longer runs chyron.\n",
        target.label()
    ))
}

fn tmux_command(target: Target) -> Result<String, String> {
    Ok(format!("{} tmux-state", status_command(target)?))
}

fn is_chyron_tmux_hook(entry: &Value) -> bool {
    entry
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|command| command.contains("chyron") && command.contains("tmux-state"))
}

fn strip_nested_tmux_hooks(hooks: &mut Map<String, Value>) {
    hooks.retain(|_, entries| {
        let Some(groups) = entries.as_array_mut() else {
            return true;
        };
        groups.retain_mut(|group| {
            let Some(nested) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return !is_chyron_tmux_hook(group);
            };
            nested.retain(|hook| !is_chyron_tmux_hook(hook));
            !nested.is_empty()
        });
        !groups.is_empty()
    });
}

fn install_nested_tmux_hooks(
    path: &Path,
    target: Target,
    events: &[(&str, Option<&str>)],
) -> Result<String, String> {
    let original = parse_json(path, read(path)?.as_deref())?;
    let mut document = original.clone();
    let label = target.label();
    let command = tmux_command(target)?;
    let mut hooks = document
        .get("hooks")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    strip_nested_tmux_hooks(&mut hooks);
    for (event, matcher) in events {
        let mut entry = Map::new();
        if let Some(pattern) = matcher {
            entry.insert("matcher".to_owned(), Value::from(*pattern));
        }
        entry.insert(
            "hooks".to_owned(),
            json!([{ "type": "command", "command": command }]),
        );
        let list = hooks
            .entry((*event).to_owned())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(array) = list.as_array_mut() {
            array.push(Value::Object(entry));
        }
    }
    document["hooks"] = Value::Object(hooks);
    if document == original {
        return Ok(format!("{label} tmux hooks are already installed.\n"));
    }
    let message = write_json(path, &document)?;
    Ok(format!(
        "{message}{label} tmux hooks installed ({}).\n",
        path.display()
    ))
}

fn install_claude_tmux() -> Result<String, String> {
    install_nested_tmux_hooks(
        &Target::Claude.file(),
        Target::Claude,
        &[
            ("UserPromptSubmit", None),
            ("PreToolUse", Some("AskUserQuestion|ExitPlanMode")),
            ("PostToolUse", Some("AskUserQuestion|ExitPlanMode")),
            ("Notification", None),
            ("Stop", None),
            ("SessionEnd", None),
        ],
    )
}

fn antigravity_hooks_path() -> PathBuf {
    std::env::home_dir()
        .unwrap_or_default()
        .join(".gemini/config/hooks.json")
}

fn install_antigravity_tmux() -> Result<String, String> {
    let path = antigravity_hooks_path();
    let original = parse_json(&path, read(&path)?.as_deref())?;
    let mut document = original.clone();
    let command = tmux_command(Target::Antigravity)?;
    let hook = json!({ "type": "command", "command": command, "timeout": 5 });
    document["chyron-tmux-state"] = json!({
        "PreInvocation": [hook],
        "PreToolUse": [{ "matcher": "ask_question", "hooks": [hook] }],
        "PostToolUse": [{ "matcher": "ask_question", "hooks": [hook] }],
        "Stop": [hook],
    });
    if document == original {
        return Ok("Antigravity CLI tmux hooks are already installed.\n".to_owned());
    }
    let message = write_json(&path, &document)?;
    Ok(format!(
        "{message}Antigravity CLI tmux hooks installed ({}).\n",
        path.display()
    ))
}

fn install_codex_tmux() -> Result<String, String> {
    install_nested_tmux_hooks(
        &Target::Codex.directory().join("hooks.json"),
        Target::Codex,
        &[
            ("UserPromptSubmit", None),
            ("PermissionRequest", None),
            ("PostToolUse", None),
            ("Stop", None),
            ("Interrupt", None),
            ("SessionEnd", None),
        ],
    )
}

fn install_gemini_tmux() -> Result<String, String> {
    install_nested_tmux_hooks(
        &Target::Gemini.file(),
        Target::Gemini,
        &[
            ("BeforeAgent", None),
            ("BeforeTool", Some("ask_user")),
            ("AfterTool", None),
            ("Notification", None),
            ("AfterAgent", None),
            ("SessionEnd", None),
        ],
    )
}

fn install_grok_tmux() -> Result<String, String> {
    install_nested_tmux_hooks(
        &grok_hooks_path(),
        Target::Grok,
        &[
            ("UserPromptSubmit", None),
            ("PreToolUse", Some("AskUserQuestion|ExitPlanMode")),
            ("PostToolUse", None),
            ("PostToolUseFailure", None),
            ("Notification", None),
            ("Stop", None),
            ("StopFailure", None),
            ("StopCancelled", None),
            ("SessionEnd", None),
        ],
    )
}

fn is_hermes_chyron_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with("- command:")
        && trimmed.contains("chyron")
        && trimmed.contains("tmux-state")
}

fn yaml_indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn strip_hermes_hooks(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    let Some(hooks_index) = lines.iter().position(|line| line.trim_end() == "hooks:") else {
        return text.to_owned();
    };
    let mut hooks_end = hooks_index + 1;
    while hooks_end < lines.len() {
        let line = lines[hooks_end];
        if !line.trim().is_empty() && !line.trim_start().starts_with('#') && yaml_indent(line) == 0
        {
            break;
        }
        hooks_end += 1;
    }
    let mut kept_section: Vec<&str> = Vec::new();
    let mut index = hooks_index + 1;
    while index < hooks_end {
        let line = lines[index];
        if yaml_indent(line) == 2 && line.trim_end().ends_with(':') {
            let mut event_end = index + 1;
            let mut event_lines = Vec::new();
            while event_end < hooks_end {
                let child = lines[event_end];
                if !child.trim().is_empty() && yaml_indent(child) <= 2 {
                    break;
                }
                if !is_hermes_chyron_line(child) {
                    event_lines.push(child);
                }
                event_end += 1;
            }
            if event_lines
                .iter()
                .any(|entry| !entry.trim().is_empty() && !entry.trim_start().starts_with('#'))
            {
                kept_section.push(line);
                kept_section.extend(event_lines);
            }
            index = event_end;
        } else {
            kept_section.push(line);
            index += 1;
        }
    }
    let mut replacement = Vec::new();
    if kept_section
        .iter()
        .any(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
    {
        replacement.push("hooks:");
        replacement.extend(kept_section);
    }
    lines.splice(hooks_index..hooks_end, replacement);
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

fn render_hermes_hooks(text: &str, command: &str) -> Result<String, String> {
    let encoded = serde_json::to_string(command)
        .map_err(|error| format!("cannot encode the tmux command: {error}"))?;
    let entry = format!("    - command: {encoded}");
    let cleaned = strip_hermes_hooks(text);
    let mut lines: Vec<String> = cleaned.lines().map(str::to_owned).collect();
    if let Some(hooks_index) = lines.iter().position(|line| line.trim_end() == "hooks:") {
        let mut hooks_end = hooks_index + 1;
        while hooks_end < lines.len() {
            let line = &lines[hooks_end];
            if !line.trim().is_empty()
                && !line.trim_start().starts_with('#')
                && yaml_indent(line) == 0
            {
                break;
            }
            hooks_end += 1;
        }
        let mut missing = Vec::new();
        for event in HERMES_EVENTS {
            let header = format!("  {event}:");
            if let Some(offset) = lines[hooks_index + 1..hooks_end]
                .iter()
                .position(|line| line.trim_end() == header)
            {
                lines.insert(hooks_index + 1 + offset + 1, entry.clone());
                hooks_end += 1;
            } else {
                missing.push(header);
                missing.push(entry.clone());
            }
        }
        for (offset, line) in missing.into_iter().enumerate() {
            lines.insert(hooks_end + offset, line);
        }
    } else {
        if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
        }
        lines.push("hooks:".to_owned());
        for event in HERMES_EVENTS {
            lines.push(format!("  {event}:"));
            lines.push(entry.clone());
        }
    }
    Ok(format!("{}\n", lines.join("\n")))
}

fn install_hermes_tmux() -> Result<String, String> {
    let path = Target::Hermes.file();
    let existing = read(&path)?.unwrap_or_default();
    let updated = render_hermes_hooks(&existing, &tmux_command(Target::Hermes)?)?;
    if updated == existing {
        return Ok("Hermes Agent tmux hooks are already installed.\n".to_owned());
    }
    let message = write_with_backup(&path, &updated)?;
    Ok(format!(
        "{message}Hermes Agent tmux hooks installed ({}).\n\
         Approve the new hooks on your next Hermes launch (or run with --accept-hooks).\n",
        path.display()
    ))
}

fn uninstall_hermes_tmux(explicit: bool) -> Result<String, String> {
    let path = Target::Hermes.file();
    let Some(existing) = read(&path)? else {
        return Ok(if explicit {
            "Hermes Agent has no chyron tmux hooks.\n".to_owned()
        } else {
            String::new()
        });
    };
    let updated = strip_hermes_hooks(&existing);
    if updated == existing {
        return Ok(if explicit {
            "Hermes Agent has no chyron tmux hooks.\n".to_owned()
        } else {
            String::new()
        });
    }
    let message = write_with_backup(&path, &updated)?;
    Ok(format!(
        "{message}Hermes Agent tmux hooks removed ({}).\n",
        path.display()
    ))
}

fn uninstall_grok_tmux(explicit: bool) -> Result<String, String> {
    let path = grok_hooks_path();
    if !read(&path)?.is_some_and(|text| text.contains("tmux-state")) {
        return Ok(if explicit {
            "Grok Build has no chyron tmux hooks.\n".to_owned()
        } else {
            String::new()
        });
    }
    std::fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(format!(
        "Grok Build tmux hooks removed ({}).\n",
        path.display()
    ))
}

fn uninstall_tmux_hooks(target: Target, explicit: bool) -> Result<String, String> {
    let path = match target {
        Target::Pi => {
            return Ok(if explicit {
                "Pi tmux state is managed by its chyron extension.\n".to_owned()
            } else {
                String::new()
            });
        }
        Target::Opencode => return uninstall_opencode_tmux(explicit),
        Target::Hermes => return uninstall_hermes_tmux(explicit),
        Target::Grok => return uninstall_grok_tmux(explicit),
        Target::Claude => Target::Claude.file(),
        Target::Antigravity => antigravity_hooks_path(),
        Target::Codex => Target::Codex.directory().join("hooks.json"),
        Target::Gemini => Target::Gemini.file(),
    };
    let Some(text) = read(&path)? else {
        return Ok(if explicit {
            format!("{} has no chyron tmux hooks.\n", target.label())
        } else {
            String::new()
        });
    };
    let original = parse_json(&path, Some(&text))?;
    let mut updated = original.clone();
    match target {
        Target::Antigravity => {
            if let Some(object) = updated.as_object_mut() {
                object.shift_remove("chyron-tmux-state");
            }
        }
        Target::Claude | Target::Codex | Target::Gemini => {
            if let Some(hooks) = updated.get_mut("hooks").and_then(Value::as_object_mut) {
                strip_nested_tmux_hooks(hooks);
                if hooks.is_empty()
                    && let Some(object) = updated.as_object_mut()
                {
                    object.shift_remove("hooks");
                }
            }
        }
        Target::Pi | Target::Hermes | Target::Opencode | Target::Grok => {}
    }
    if updated == original {
        return Ok(if explicit {
            format!("{} has no chyron tmux hooks.\n", target.label())
        } else {
            String::new()
        });
    }
    let message = write_json(&path, &updated)?;
    Ok(format!(
        "{message}{} tmux hooks removed ({}).\n",
        target.label(),
        path.display()
    ))
}

pub fn select(path: &Path, theme: Option<&str>, colors: Option<&str>) -> Result<String, String> {
    if let Some(name) = theme {
        config::THEME_LIBRARY.source(name, Some(path))?;
    }
    if let Some(name) = colors {
        config::COLOR_LIBRARY.source(name, Some(path))?;
    }
    let mut document = parse_toml(path, read(path)?.as_deref())?;
    let mut message = String::new();
    for (key, name) in [("colors", colors), ("theme", theme)] {
        if let Some(name) = name {
            match document.get_mut(key).and_then(Item::as_value_mut) {
                Some(existing) => {
                    let decoration = existing.decor().clone();
                    *existing = name.into();
                    *existing.decor_mut() = decoration;
                }
                None => document[key] = value(name),
            }
            let _ = writeln!(message, "Set {key} = \"{name}\" in {}.", path.display());
        }
    }
    let saved = write_with_backup(path, &document.to_string())?;
    Ok(format!("{saved}{message}"))
}

fn command_binary(command: &str) -> String {
    let trimmed = command.trim_start_matches(['&', ' ']);
    if let Some((quoted, _)) = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'))
    {
        return quoted.to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let mut parsed = String::new();
        let mut remaining = rest;
        while let Some((chunk, after)) = remaining.split_once('\'') {
            parsed.push_str(chunk);
            if let Some(continued) = after.strip_prefix(r"\''") {
                parsed.push('\'');
                remaining = continued;
            } else if let Some(continued) = after.strip_prefix('\'') {
                parsed.push('\'');
                remaining = continued;
            } else {
                return parsed;
            }
        }
        return parsed;
    }
    if Path::new(trimmed).is_file() {
        return trimmed.to_owned();
    }
    trimmed
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn missing_binary(binary: &str) -> bool {
    binary.contains(['/', '\\']) && !Path::new(binary).is_file()
}

fn pi_binary(text: &str) -> Option<String> {
    let literal = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("const CHYRON_COMMAND = "))?
        .trim_end_matches(';');
    serde_json::from_str::<String>(literal).ok()
}

fn check_json_client(name: &str, path: &Path, require_enabled: bool) -> (bool, String) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (
            true,
            format!("  -  {name:<12} not configured ({})", path.display()),
        );
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return (
            false,
            format!("  ✗  {name:<12} invalid JSON in {}", path.display()),
        );
    };
    let Some(status) = json.get("statusLine").and_then(Value::as_object) else {
        return (
            true,
            format!("  -  {name:<12} no statusLine in {}", path.display()),
        );
    };
    if require_enabled
        && status
            .get("enabled")
            .and_then(Value::as_bool)
            .is_some_and(|enabled| !enabled)
    {
        return (
            false,
            format!(
                "  ✗  {name:<12} statusLine is disabled in {}",
                path.display()
            ),
        );
    }
    if json["disableAllHooks"] == true {
        return (
            false,
            format!(
                "  ✗  {name:<12} disableAllHooks turns off the status line in {}",
                path.display()
            ),
        );
    }
    let command = status.get("command").and_then(Value::as_str).unwrap_or("");
    if command.contains("chyron") {
        let binary = command_binary(command);
        if missing_binary(&binary) {
            return (
                false,
                format!(
                    "  ✗  {name:<12} missing binary ({binary}); run chyron install --target {name}"
                ),
            );
        }
        (true, format!("  ✓  {name:<12} {command}"))
    } else {
        (
            true,
            format!("  -  {name:<12} uses another statusLine ({command})"),
        )
    }
}

fn check_extension_path(name: &str, path: &Path) -> (bool, String) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (
            true,
            format!("  -  {name:<12} not installed ({})", path.display()),
        );
    };
    match pi_binary(&text) {
        Some(binary) if missing_binary(&binary) => (
            false,
            format!(
                "  ✗  {name:<12} missing binary ({binary}); run chyron install --target {name}"
            ),
        ),
        Some(_) => (true, format!("  ✓  {name:<12} {}", path.display())),
        None => (
            false,
            format!("  ✗  {name:<12} unexpected contents in {}", path.display()),
        ),
    }
}

fn check_nested_tmux_client(name: &str, path: &Path) -> (bool, String) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (
            true,
            format!("  -  {name:<12} not configured ({})", path.display()),
        );
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return (
            false,
            format!("  ✗  {name:<12} invalid JSON in {}", path.display()),
        );
    };
    let command = json
        .get("hooks")
        .and_then(Value::as_object)
        .and_then(|hooks| {
            hooks
                .values()
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(|group| group.get("hooks")?.as_array())
                .flatten()
                .filter(|entry| is_chyron_tmux_hook(entry))
                .find_map(|entry| entry.get("command").and_then(Value::as_str))
        });
    let Some(command) = command else {
        return (
            true,
            format!("  -  {name:<12} no tmux hooks in {}", path.display()),
        );
    };
    let binary = if cfg!(windows) && !command.starts_with(['"', '\'', '&']) {
        command.trim().to_owned()
    } else {
        command_binary(command)
    };
    if missing_binary(&binary) {
        (
            false,
            format!(
                "  ✗  {name:<12} missing binary ({binary}); run chyron install --target {name}"
            ),
        )
    } else {
        (
            true,
            format!("  ✓  {name:<12} tmux hooks ({})", path.display()),
        )
    }
}

fn check_hermes_client() -> (bool, String) {
    let path = Target::Hermes.file();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (
            true,
            format!("  -  {:<12} not configured ({})", "hermes", path.display()),
        );
    };
    let command = text.lines().find_map(|line| {
        let trimmed = line.trim();
        let raw = trimmed.strip_prefix("- command:")?.trim();
        let decoded = serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned());
        (decoded.contains("chyron") && decoded.contains("tmux-state")).then_some(decoded)
    });
    let Some(command) = command else {
        return (
            true,
            format!("  -  {:<12} no tmux hooks in {}", "hermes", path.display()),
        );
    };
    let binary = command_binary(&command);
    if missing_binary(&binary) {
        (
            false,
            format!(
                "  ✗  {:<12} missing binary ({binary}); run chyron install --target hermes",
                "hermes"
            ),
        )
    } else {
        (
            true,
            format!("  ✓  {:<12} tmux hooks ({})", "hermes", path.display()),
        )
    }
}

fn check_codex_client() -> (bool, String) {
    let path = Target::Codex.file();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (
            true,
            format!("  -  {:<12} not configured ({})", "codex", path.display()),
        );
    };
    let Ok(parsed) = toml::from_str::<toml::Table>(&text) else {
        return (
            false,
            format!("  ✗  {:<12} invalid TOML in {}", "codex", path.display()),
        );
    };
    let has_provider = parsed
        .get("tui")
        .and_then(toml::Value::as_table)
        .and_then(|tui| tui.get("status_line_provider"))
        .and_then(toml::Value::as_table)
        .and_then(|provider| provider.get("server"))
        .and_then(toml::Value::as_str)
        == Some("chyron");
    let server = parsed
        .get("mcp_servers")
        .and_then(toml::Value::as_table)
        .and_then(|servers| servers.get("chyron"));
    let codex_command = server
        .and_then(toml::Value::as_table)
        .and_then(|entry| entry.get("command"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    match (has_provider, server.is_some()) {
        (true, true) if missing_binary(codex_command) => (
            false,
            format!(
                "  ✗  {:<12} missing binary ({codex_command}); run chyron install --target codex",
                "codex"
            ),
        ),
        (true, true) => (
            true,
            format!(
                "  ✓  {:<12} status_line_provider + mcp_servers.chyron",
                "codex"
            ),
        ),
        (false, false) => (
            true,
            format!("  -  {:<12} not configured ({})", "codex", path.display()),
        ),
        _ => (
            false,
            format!(
                "  ✗  {:<12} partial setup in {} (run chyron install --target codex)",
                "codex",
                path.display()
            ),
        ),
    }
}

fn check_grok_client() -> (bool, String) {
    let name = "grok";
    let path = Target::Grok.file();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (
            true,
            format!("  -  {name:<12} not configured ({})", path.display()),
        );
    };
    let Ok(parsed) = toml::from_str::<toml::Table>(&text) else {
        return (
            false,
            format!("  ✗  {name:<12} invalid TOML in {}", path.display()),
        );
    };
    let Some(status) = parsed
        .get("ui")
        .and_then(toml::Value::as_table)
        .and_then(|ui| ui.get("status_line"))
        .and_then(toml::Value::as_table)
    else {
        return (
            true,
            format!("  -  {name:<12} no ui.status_line in {}", path.display()),
        );
    };
    let command = status
        .get("command")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    if !command.contains("chyron") {
        return (
            true,
            format!("  -  {name:<12} uses another status_line ({command})"),
        );
    }
    let binary = if cfg!(windows) && !command.starts_with(['"', '\'', '&']) {
        command.trim().to_owned()
    } else {
        command_binary(command)
    };
    if missing_binary(&binary) {
        (
            false,
            format!(
                "  ✗  {name:<12} missing binary ({binary}); run chyron install --target {name}"
            ),
        )
    } else if status.get("type").and_then(toml::Value::as_str) != Some("command") {
        (
            false,
            format!(
                "  ✗  {name:<12} ui.status_line.type is not \"command\" in {}",
                path.display()
            ),
        )
    } else {
        (true, format!("  ✓  {name:<12} {command}"))
    }
}

fn check_antigravity_tmux_hooks() -> (bool, String) {
    let path = antigravity_hooks_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (
            true,
            format!(
                "  -  {:<12} not configured ({})",
                "agy-tmux",
                path.display()
            ),
        );
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return (
            false,
            format!("  ✗  {:<12} invalid JSON in {}", "agy-tmux", path.display()),
        );
    };
    let command = json.as_object().and_then(|groups| {
        groups
            .values()
            .filter_map(Value::as_object)
            .flat_map(|group| group.values())
            .filter_map(Value::as_array)
            .flatten()
            .find_map(antigravity_hook_command)
    });
    let Some(command) = command else {
        return (
            true,
            format!(
                "  -  {:<12} no tmux hooks in {}",
                "agy-tmux",
                path.display()
            ),
        );
    };
    let binary = if cfg!(windows) && !command.starts_with(['"', '\'', '&']) {
        command.trim().to_owned()
    } else {
        command_binary(command)
    };
    if missing_binary(&binary) {
        (
            false,
            format!(
                "  ✗  {:<12} missing binary ({binary}); run chyron install --tmux --target agy",
                "agy-tmux"
            ),
        )
    } else {
        (
            true,
            format!("  ✓  {:<12} tmux hooks ({})", "agy-tmux", path.display()),
        )
    }
}

fn antigravity_hook_command(entry: &Value) -> Option<&str> {
    if is_chyron_tmux_hook(entry) {
        return entry.get("command").and_then(Value::as_str);
    }
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .and_then(|hooks| hooks.iter().find(|hook| is_chyron_tmux_hook(hook)))
        .and_then(|hook| hook.get("command"))
        .and_then(Value::as_str)
}

fn tmux_text_has_state(text: &str) -> bool {
    text.contains("@chyron_state") || text.contains("@chyron_pane_state")
}

fn tmux_config_with_state() -> Option<PathBuf> {
    let candidates = [
        std::env::home_dir().unwrap_or_default().join(".tmux.conf"),
        config::base_directory("XDG_CONFIG_HOME", ".config").join("tmux/tmux.conf"),
    ];
    candidates.into_iter().find(|path| {
        std::fs::read_to_string(path).is_ok_and(|contents| tmux_text_has_state(&contents))
    })
}

fn active_tmux_has_state() -> bool {
    for flags in [["show-options", "-gw"], ["show-options", "-g"]] {
        let Ok(output) = Command::new("tmux")
            .args(flags)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return false;
        };
        if output.status.success() && tmux_text_has_state(&String::from_utf8_lossy(&output.stdout))
        {
            return true;
        }
    }
    false
}

fn check_tmux_format() -> (bool, String) {
    let in_tmux = std::env::var_os("TMUX").is_some_and(|value| !value.is_empty());
    if in_tmux && active_tmux_has_state() {
        return (
            true,
            format!("  ✓  {:<12} @chyron_state active in tmux", "tmux-format"),
        );
    }
    if let Some(path) = tmux_config_with_state() {
        let message = if in_tmux {
            format!(
                "  -  {:<12} @chyron_state in {}, reload tmux",
                "tmux-format",
                path.display()
            )
        } else {
            format!(
                "  ✓  {:<12} @chyron_state in {}",
                "tmux-format",
                path.display()
            )
        };
        return (true, message);
    }
    (
        true,
        format!(
            "  -  {:<12} @chyron_state not in tmux.conf (see docs/tmux.md)",
            "tmux-format"
        ),
    )
}

pub fn doctor(source: Source) -> (bool, String) {
    let config_path = source.path.unwrap_or(Path::new(""));
    let mut lines = Vec::new();
    let mut healthy = true;
    match std::env::current_exe() {
        Ok(executable) => lines.push(format!("  ✓  {:<12} {}", "binary", executable.display())),
        Err(error) => {
            healthy = false;
            lines.push(format!("  ✗  {:<12} {error}", "binary"));
        }
    }
    match config::load(source) {
        Ok(_) if config_path.exists() => {
            lines.push(format!("  ✓  {:<12} {}", "config", config_path.display()));
        }
        Ok(_) => lines.push(format!(
            "  ✓  {:<12} built-in defaults ({} not present)",
            "config",
            config_path.display()
        )),
        Err(error) => {
            healthy = false;
            lines.push(format!("  ✗  {:<12} {error}", "config"));
        }
    }
    for (ok, line) in [
        check_json_client("claude", &Target::Claude.file(), false),
        check_nested_tmux_client("claude-tmux", &Target::Claude.file()),
        check_json_client("agy", &Target::Antigravity.file(), true),
        check_antigravity_tmux_hooks(),
        check_extension_path("pi", &Target::Pi.file()),
        check_codex_client(),
        check_nested_tmux_client("codex-tmux", &Target::Codex.directory().join("hooks.json")),
        check_nested_tmux_client("gemini", &Target::Gemini.file()),
        check_hermes_client(),
        check_extension_path("opencode", &Target::Opencode.file()),
        check_extension_path("opencode-tmux", &opencode_tmux_path()),
        check_grok_client(),
        check_nested_tmux_client("grok-tmux", &grok_hooks_path()),
        check_tmux_format(),
    ] {
        healthy &= ok;
        lines.push(line);
    }
    match codex::self_test(source) {
        Ok(()) => lines.push(format!(
            "  ✓  {:<12} MCP handshake and render ok",
            "codex-mcp"
        )),
        Err(error) => {
            healthy = false;
            lines.push(format!("  ✗  {:<12} {error}", "codex-mcp"));
        }
    }
    (healthy, format!("{}\n", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting_verbatim_paths_and_binary_parsing() {
        assert_eq!(
            [
                quote_for_shell("C:/Users/clay/chyron.exe", ShellStyle::Cmd),
                quote_for_shell("C:/Users/my name/chyron.exe", ShellStyle::Cmd),
                quote_for_shell("C:/Users/clay/chyron.exe", ShellStyle::PowerShell),
                quote_for_shell("C:/Users/O'Brien $1/chyron.exe", ShellStyle::PowerShell),
                quote_for_shell("C:/Users/my $name/chyron.exe", ShellStyle::Posix),
                strip_verbatim(r"\\?\C:\Users\clay\chyron.exe"),
                strip_verbatim(r"\\?\UNC\server\share\chyron.exe"),
                command_binary("& 'C:/Users/O''Brien/chyron.exe' tmux-state"),
                command_binary(r#""C:\Users\my name\chyron.exe" tmux-state"#),
            ],
            [
                r"C:\Users\clay\chyron.exe",
                r#""C:\Users\my name\chyron.exe""#,
                "C:/Users/clay/chyron.exe",
                "& 'C:/Users/O''Brien $1/chyron.exe'",
                "'C:/Users/my $name/chyron.exe'",
                r"C:\Users\clay\chyron.exe",
                r"\\server\share\chyron.exe",
                "C:/Users/O'Brien/chyron.exe",
                r"C:\Users\my name\chyron.exe",
            ],
            "shell quoting, verbatim stripping, and binary extraction must handle all shell styles"
        );
        assert!(
            missing_binary(r"C:\nonexistent\chyron.exe")
                && !missing_binary("chyron")
                && runs_chyron(&json!({
                    "statusLine": { "command": r"C:\Users\clay\CHYRON.EXE" }
                })),
            "missing_binary and runs_chyron must handle Windows paths and casing"
        );
    }
}
