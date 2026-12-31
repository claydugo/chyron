#![warn(unused_crate_dependencies)]

mod codex;
mod command;
mod config;
mod install;
mod render;
mod segments;
mod snapshot;
mod style;
mod template;
mod tmux_state;
mod ui_tree;
#[cfg(windows)]
mod windows;

use crate::config::Source;
use crate::snapshot::{Client, Snapshot};
use serde_json::Value;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const SAMPLE: &str = include_str!("../config/sample.json");

struct Arguments {
    config_path: PathBuf,
    input_path: Option<PathBuf>,
    columns: Option<usize>,
    theme: Option<String>,
    colors: Option<String>,
    target: Option<String>,
    client: Option<Client>,
    state: Option<String>,
    all: bool,
    tmux: bool,
    subcommand: Option<String>,
}

fn emit(text: &str) {
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

fn report(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

fn parse_columns(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|width| *width > 0)
        .ok_or_else(|| format!("chyron: --columns needs a positive integer, got '{value}'"))
}

fn parse_arguments() -> Result<Arguments, String> {
    let mut parsed = Arguments {
        config_path: config::path(),
        input_path: None,
        columns: std::env::var("COLUMNS")
            .ok()
            .and_then(|value| value.parse().ok()),
        theme: None,
        colors: None,
        target: None,
        client: None,
        state: None,
        all: false,
        tmux: false,
        subcommand: None,
    };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--config" | "--input" | "--columns" | "--theme" | "--colors" | "--target"
            | "--client" => {
                let value = arguments
                    .next()
                    .ok_or_else(|| format!("chyron: {argument} needs a value"))?;
                match argument.as_str() {
                    "--config" => parsed.config_path = PathBuf::from(value),
                    "--input" => parsed.input_path = Some(PathBuf::from(value)),
                    "--theme" => parsed.theme = Some(value),
                    "--colors" => parsed.colors = Some(value),
                    "--target" => parsed.target = Some(value),
                    "--client" => parsed.client = Some(Client::parse(&value)?),
                    _ => parsed.columns = Some(parse_columns(&value)?),
                }
            }
            "--all" => parsed.all = true,
            "--tmux" => parsed.tmux = true,
            "tmux-state" => {
                parsed.subcommand = Some(argument);
                parsed.state = arguments.next();
            }
            "preview" | "check" | "default-config" | "themes" | "colors" | "variables"
            | "install" | "uninstall" | "set" | "doctor" | "codex-mcp" | "--version" | "-V"
            | "schema" | "help" | "--help" | "-h" => {
                parsed.subcommand = Some(argument);
            }
            _ => {
                return Err(format!(
                    "chyron: unknown argument '{argument}' (try chyron help)"
                ));
            }
        }
    }
    Ok(parsed)
}

fn main() -> ExitCode {
    #[cfg(windows)]
    windows::keep_standard_handles_private();
    let arguments = match parse_arguments() {
        Ok(arguments) => arguments,
        Err(error) => {
            report(&error);
            return ExitCode::FAILURE;
        }
    };
    let source = Source {
        path: Some(&arguments.config_path),
        theme: arguments.theme.as_deref(),
        colors: arguments.colors.as_deref(),
    };
    match arguments.subcommand.as_deref() {
        None if std::io::stdin().is_terminal() => print(&help(&arguments.config_path)),
        None => status_line(source, arguments.columns),
        Some("preview") if arguments.all => gallery(&arguments, config::THEME_LIBRARY),
        Some("preview") => preview(source, &arguments),
        Some("check") => check(source, &arguments),
        Some("variables") => variables(&arguments),
        Some("install") => install(&arguments),
        Some("uninstall") if arguments.tmux => {
            for_each_target(&arguments, true, install::Target::uninstall_tmux)
        }
        Some("uninstall") => for_each_target(&arguments, true, install::Target::uninstall),
        Some("set") if source.theme.is_none() && source.colors.is_none() => {
            fail("set needs --theme NAME, --colors NAME, or both")
        }
        Some("set") => finish(install::select(
            &arguments.config_path,
            source.theme,
            source.colors,
        )),
        Some("doctor") => {
            let (healthy, output) = install::doctor(source);
            emit(&output);
            if healthy {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Some("tmux-state") => match tmux_state::run(arguments.state.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(&error),
        },
        Some("codex-mcp") => match codex::serve(source) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(&format!("codex-mcp: {error}")),
        },
        Some("themes") => gallery(&arguments, config::THEME_LIBRARY),
        Some("colors") => gallery(&arguments, config::COLOR_LIBRARY),
        Some("default-config") => default_config(source),
        Some("schema") => print(&config::schema()),
        Some("--version" | "-V") => print(concat!("chyron ", env!("CARGO_PKG_VERSION"), "\n")),
        _ => print(&help(&arguments.config_path)),
    }
}

fn default_config(source: Source) -> ExitCode {
    let text = match (source.theme, source.colors) {
        (Some(name), _) => config::THEME_LIBRARY.source(name, source.path),
        (None, Some(name)) => config::COLOR_LIBRARY.source(name, source.path),
        (None, None) => Ok(config::DEFAULT_CONFIG.into()),
    };
    text.map_or_else(|error| fail(&error), |text| print(&text))
}

fn help(config_path: &Path) -> String {
    format!(
        "chyron: a customizable status line for coding agent CLIs\n\n\
         set up:\n  \
         chyron install            set up chyron in detected CLIs (--target all|claude|agy|pi|codex|gemini|hermes|opencode|grok, --tmux)\n  \
         chyron uninstall          undo install, restore previous status line (--tmux for hooks only)\n  \
         chyron doctor             check config and CLI integrations\n\n\
         choose a look:\n  \
         chyron themes             show every theme with your last session\n  \
         chyron colors             show every color scheme with your last session\n  \
         chyron set                save --theme NAME, --colors NAME, or both\n\n\
         customize:\n  \
         chyron preview            render your last session (or a sample)\n  \
         chyron variables          list every variable and its current value\n  \
         chyron check              find config errors and misspelled variables\n  \
         chyron default-config     print the built-in config, a theme, or a color scheme\n  \
         chyron schema             print a JSON Schema for the config file\n\n\
         run by the CLIs:\n  \
         chyron                    read status JSON on stdin, print the status line\n  \
         chyron codex-mcp          serve the status line to Codex over MCP stdio\n  \
         chyron tmux-state [STATE] set tmux pane state from hook JSON or working|blocked|done|clear\n\n\
         options:\n  \
         --theme NAME              use a theme and ignore the config file\n  \
         --colors NAME             use a color scheme\n  \
         --target NAME             all (default), claude, agy, pi, codex, gemini, hermes, opencode, or grok\n  \
         --client NAME             use the last session of claude, agy, pi, codex, or grok\n  \
         --all                     with preview, show every theme\n  \
         --tmux                    with install or uninstall, manage tmux state hooks\n  \
         --input PATH              status JSON to render\n  \
         --columns N               width to fit\n  \
         --config PATH             config file (now {})\n  \
         --version                 print the version\n",
        config_path.display()
    )
}

fn print(text: &str) -> ExitCode {
    emit(text);
    ExitCode::SUCCESS
}

fn status_line(source: Source, columns: Option<usize>) -> ExitCode {
    if config::disabled() {
        return ExitCode::SUCCESS;
    }
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let payload: Value = match serde_json::from_str(&input) {
        Ok(payload) => payload,
        Err(error) => {
            emit(&format!(
                "\x1b[31mchyron: status JSON did not parse: {error}\x1b[0m"
            ));
            return ExitCode::SUCCESS;
        }
    };
    let loaded = config::load(source);
    if loaded.as_ref().is_ok_and(|config| config.save_input) {
        config::save_last_input(Client::detect(&payload), &input);
    }
    match loaded.and_then(|config| render::render(&config, &payload, columns, None)) {
        Ok(text) => emit(&text),
        Err(error) => {
            let fallback = config::load(Source::default())
                .and_then(|config| render::render(&config, &payload, columns, None))
                .unwrap_or_default();
            emit(&format!("{fallback}\n\x1b[31mchyron: {error}\x1b[0m"));
        }
    }
    ExitCode::SUCCESS
}

fn parse_payload(source: &str, text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("{source}: {error}"))
}

fn fail(error: &str) -> ExitCode {
    report(&format!("chyron: {error}"));
    ExitCode::FAILURE
}

fn preview_input(
    input_path: Option<&Path>,
    client: Option<Client>,
) -> Result<(String, String), String> {
    if let Some(path) = input_path {
        return std::fs::read_to_string(path)
            .map(|text| (path.display().to_string(), text))
            .map_err(|error| format!("{}: {error}", path.display()));
    }
    let saved = config::last_input_path(client);
    if client.is_some() {
        return std::fs::read_to_string(&saved)
            .map(|text| (saved.display().to_string(), text))
            .map_err(|error| format!("{}: {error}", saved.display()));
    }
    Ok(std::fs::read_to_string(&saved).map_or_else(
        |_| ("built-in sample".to_owned(), fresh_sample()),
        |text| (saved.display().to_string(), text),
    ))
}

fn preview(source: Source, arguments: &Arguments) -> ExitCode {
    let result = preview_input(arguments.input_path.as_deref(), arguments.client).and_then(
        |(origin, text)| {
            let payload = parse_payload(&origin, &text)?;
            let config = config::load(source)?;
            report(&format!("\x1b[2minput: {origin}\x1b[0m"));
            render::render(&config, &payload, arguments.columns, None)
        },
    );
    finish(result.map(|output| format!("{output}\n")))
}

fn check(source: Source, arguments: &Arguments) -> ExitCode {
    let theme = source.theme;
    let config_path = arguments.config_path.as_path();
    if theme.is_none() && !config_path.exists() && *config_path != config::path() {
        return fail(&format!("{}: not found", config_path.display()));
    }
    let config = match config::load(source) {
        Ok(config) => config,
        Err(error) => return fail(&error),
    };
    let mut inputs = vec![("built-in sample".to_owned(), SAMPLE.to_owned())];
    if let Ok(input) = preview_input(arguments.input_path.as_deref(), arguments.client) {
        inputs.push(input);
    }
    let (names, paths) = match unknown_names(&config, &inputs) {
        Ok(found) => found,
        Err(error) => return fail(&error),
    };
    for path in &paths {
        report(&format!(
            "chyron: warning: {path} is not in any input (check the spelling)"
        ));
    }
    warn_layout(&config, config_path, theme);
    for name in &names {
        report(&format!("chyron: unknown variable {name}"));
    }
    if !names.is_empty() {
        return ExitCode::FAILURE;
    }
    if let Some(theme) = theme {
        emit(&format!("theme {theme}: ok\n"));
    } else if config_path.exists() {
        emit(&format!("{}: ok\n", config_path.display()));
    } else {
        emit(&format!(
            "{}: not found, the default theme is in use\n",
            config_path.display()
        ));
    }
    ExitCode::SUCCESS
}

fn unknown_names(
    config: &config::Config,
    inputs: &[(String, String)],
) -> Result<(Vec<String>, Vec<String>), String> {
    let mut names = Vec::new();
    let mut missing: Option<Vec<String>> = None;
    for (source, text) in inputs {
        let unknown = RefCell::new(Vec::new());
        parse_payload(source, text)
            .and_then(|payload| render::render(config, &payload, None, Some(&unknown)))?;
        let describe = |entry: &template::Unknown| {
            let place = if entry.segment.is_empty() {
                "the separator".to_owned()
            } else {
                format!("segment '{}'", entry.segment)
            };
            format!("'{{{}}}' in {place}{}", entry.name, entry.hint)
        };
        let (paths, variables): (Vec<_>, Vec<_>) = unknown
            .into_inner()
            .into_iter()
            .partition(|entry| entry.name.starts_with('.'));
        names.extend(variables.iter().map(describe));
        let paths: Vec<String> = paths.iter().map(describe).collect();
        missing = Some(match missing {
            None => paths,
            Some(previous) => previous
                .into_iter()
                .filter(|path| paths.contains(path))
                .collect(),
        });
    }
    let mut paths = missing.unwrap_or_default();
    for list in [&mut names, &mut paths] {
        list.sort();
        list.dedup();
    }
    Ok((names, paths))
}

fn warn_layout(config: &config::Config, config_path: &Path, theme: Option<&str>) {
    if config.lines.len() > 5 {
        report("chyron: warning: more than five rows may be truncated");
    }
    let user: Option<toml::Table> = theme
        .is_none()
        .then(|| std::fs::read_to_string(config_path).ok())
        .flatten()
        .and_then(|text| toml::from_str(&text).ok());
    let defined = user
        .as_ref()
        .and_then(|table| table.get("segments")?.as_table().cloned())
        .unwrap_or_default();
    for name in defined.keys() {
        if !config.lines.iter().flatten().any(|entry| entry == name) {
            report(&format!(
                "chyron: warning: segment '{name}' is not in lines, so it never shows"
            ));
        }
    }
}

fn variables(arguments: &Arguments) -> ExitCode {
    let input = preview_input(arguments.input_path.as_deref(), arguments.client);
    let result = input.and_then(|(source, text)| {
        let payload = parse_payload(&source, &text)?;
        let snapshot = Snapshot::from_value(&payload);
        let config = config::load(Source::default())?;
        let mut output = format!("input: {source}\n");
        let mut kinds: Vec<&str> = config
            .segments
            .iter()
            .map(|(name, segment)| segment.kind.as_deref().unwrap_or(name))
            .filter(|kind| !matches!(*kind, "text" | "command"))
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        for kind in kinds {
            let values = segments::variables(
                kind,
                kind,
                &config::SegmentConfig::default(),
                &config,
                (&snapshot, &command::Outputs::new()),
            )?;
            for (name, value) in values {
                let label = format!("{kind}.{name}");
                let _ = writeln!(output, "{label:<28} {value}");
            }
        }
        Ok(output)
    });
    match result {
        Ok(output) => {
            emit(&output);
            emit(
                "\nUse a variable as {name} in its segment type. Any input field works as {.path.to.field}.\n",
            );
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error),
    }
}

fn install(arguments: &Arguments) -> ExitCode {
    let theme = arguments.theme.as_deref();
    let colors = arguments.colors.as_deref();
    let source = Source {
        path: Some(&arguments.config_path),
        theme,
        colors,
    };
    if (theme.is_some() || colors.is_some())
        && let Err(error) = config::load(source)
    {
        return fail(&error);
    }
    let installed = for_each_target(arguments, arguments.tmux, |target| {
        let mut message = target.install()?;
        if arguments.tmux && target.has_status_line() {
            message.push_str(&target.install_tmux()?);
        }
        Ok(message)
    });
    if installed != ExitCode::SUCCESS || (theme.is_none() && colors.is_none()) {
        return installed;
    }
    finish(install::select(&arguments.config_path, theme, colors))
}

fn for_each_target(
    arguments: &Arguments,
    include_tmux_only: bool,
    action: impl Fn(install::Target) -> Result<String, String>,
) -> ExitCode {
    let (targets, message) =
        match install::parse_targets(arguments.target.as_deref(), include_tmux_only) {
            Ok(parsed) => parsed,
            Err(error) => return fail(&error),
        };
    emit(&message);
    for target in targets {
        match action(target) {
            Ok(message) => emit(&message),
            Err(error) => return fail(&error),
        }
    }
    ExitCode::SUCCESS
}

fn finish(result: Result<String, String>) -> ExitCode {
    result.map_or_else(|error| fail(&error), |text| print(&text))
}

fn gallery(arguments: &Arguments, library: config::Library) -> ExitCode {
    let path = Some(arguments.config_path.as_path());
    let names = library.names(path);
    if !arguments.all && !std::io::stdout().is_terminal() {
        return print(&format!("{}\n", names.join("\n")));
    }
    let result = preview_input(arguments.input_path.as_deref(), arguments.client).and_then(
        |(source, text)| {
            let payload = parse_payload(&source, &text)?;
            let mut output = String::new();
            for name in &names {
                let selected = if library.noun == "theme" {
                    Source {
                        path,
                        theme: Some(name),
                        colors: arguments.colors.as_deref(),
                    }
                } else {
                    Source {
                        path,
                        theme: arguments.theme.as_deref(),
                        colors: Some(name),
                    }
                };
                let rendered = config::load(selected)
                    .and_then(|config| render::render(&config, &payload, arguments.columns, None))
                    .unwrap_or_else(|error| format!("\x1b[31m{error}\x1b[0m"));
                let _ = write!(output, "\x1b[1m{name}\x1b[0m\n{rendered}\n\n");
            }
            let option = if library.noun == "theme" {
                "--theme"
            } else {
                "--colors"
            };
            let _ = writeln!(output, "To use one: chyron set {option} NAME");
            Ok(output)
        },
    );
    finish(result)
}

fn fresh_sample() -> String {
    let now = segments::now_seconds().round();
    let mut sample: Value = serde_json::from_str(SAMPLE).unwrap_or_default();
    for (pointer, offset) in [
        (
            "/rate_limits/five_hour/resets_at",
            2.0 * 3600.0 + 13.0 * 60.0,
        ),
        (
            "/rate_limits/seven_day/resets_at",
            3.0 * 86_400.0 + 5.0 * 3600.0,
        ),
        ("/prompt_cache/expires_at", 272.0),
    ] {
        if let Some(field) = sample.pointer_mut(pointer) {
            *field = Value::from(now + offset);
        }
    }
    sample.to_string()
}
