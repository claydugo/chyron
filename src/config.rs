use schemars::JsonSchema;
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG: &str = include_str!("../config/default.toml");

pub fn disabled() -> bool {
    std::env::var("CHYRON_DISABLE").is_ok_and(|value| {
        let trimmed = value.trim();
        !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case("0")
            && !trimmed.eq_ignore_ascii_case("false")
            && !trimmed.eq_ignore_ascii_case("no")
    })
}

const DEFAULT_THEME: &str = "power";

pub const THEMES: [(&str, &str); 9] = [
    ("dashboard", include_str!("../themes/dashboard.toml")),
    ("focus", include_str!("../themes/focus.toml")),
    ("line", include_str!("../themes/line.toml")),
    ("minimal", include_str!("../themes/minimal.toml")),
    ("power", include_str!("../themes/power.toml")),
    ("powerline", include_str!("../themes/powerline.toml")),
    ("radar", include_str!("../themes/radar.toml")),
    ("ribbon", include_str!("../themes/ribbon.toml")),
    ("signal", include_str!("../themes/signal.toml")),
];

pub const COLORS: [(&str, &str); 16] = [
    ("catppuccin", include_str!("../colors/catppuccin.toml")),
    (
        "catppuccin-latte",
        include_str!("../colors/catppuccin-latte.toml"),
    ),
    ("colorblind", include_str!("../colors/colorblind.toml")),
    (
        "colorblind-light",
        include_str!("../colors/colorblind-light.toml"),
    ),
    ("dark", include_str!("../colors/dark.toml")),
    ("dracula", include_str!("../colors/dracula.toml")),
    ("gruvbox", include_str!("../colors/gruvbox.toml")),
    ("kanagawa", include_str!("../colors/kanagawa.toml")),
    ("light", include_str!("../colors/light.toml")),
    ("nord", include_str!("../colors/nord.toml")),
    ("one-dark", include_str!("../colors/one-dark.toml")),
    ("rose-pine", include_str!("../colors/rose-pine.toml")),
    (
        "solarized-dark",
        include_str!("../colors/solarized-dark.toml"),
    ),
    (
        "solarized-light",
        include_str!("../colors/solarized-light.toml"),
    ),
    ("terminal", include_str!("../colors/terminal.toml")),
    ("tokyo-night", include_str!("../colors/tokyo-night.toml")),
];

#[derive(Clone, Copy, Debug, Default)]
pub struct Source<'a> {
    pub path: Option<&'a Path>,
    pub theme: Option<&'a str>,
    pub colors: Option<&'a str>,
}

#[derive(Clone, Copy)]
pub struct Library {
    pub noun: &'static str,
    directory: &'static str,
    built_in: &'static [(&'static str, &'static str)],
}

pub const THEME_LIBRARY: Library = Library {
    noun: "theme",
    directory: "themes",
    built_in: &THEMES,
};

pub const COLOR_LIBRARY: Library = Library {
    noun: "color scheme",
    directory: "colors",
    built_in: &COLORS,
};

impl Library {
    fn user_directory(self, config_path: Option<&Path>) -> Option<PathBuf> {
        Some(config_path?.parent()?.join(self.directory))
    }

    pub fn names(self, config_path: Option<&Path>) -> Vec<String> {
        let mut names: Vec<String> = self
            .built_in
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        let entries = self
            .user_directory(config_path)
            .and_then(|directory| std::fs::read_dir(directory).ok());
        for path in entries
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
        {
            if path
                .extension()
                .is_some_and(|extension| extension == "toml")
            {
                names.extend(path.file_stem().map(|stem| stem.to_string_lossy().into()));
            }
        }
        names.sort();
        names.dedup();
        names
    }

    pub fn source(
        self,
        name: &str,
        config_path: Option<&Path>,
    ) -> Result<Cow<'static, str>, String> {
        let plain = !name.contains(['/', '\\']);
        if let Some(directory) = self.user_directory(config_path).filter(|_| plain) {
            let path = directory.join(format!("{name}.toml"));
            match std::fs::read_to_string(&path) {
                Ok(text) => return Ok(Cow::Owned(text)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
        if let Some((_, source)) = self
            .built_in
            .iter()
            .find(|(candidate, _)| *candidate == name)
        {
            return Ok(Cow::Borrowed(source));
        }
        let names = self.names(config_path);
        Err(format!(
            "no {} named '{name}'{} (available: {})",
            self.noun,
            hint(name, names.iter().map(String::as_str)),
            names.join(", "),
        ))
    }
}

#[derive(Deserialize, Debug, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub lines: Vec<Vec<String>>,
    pub separator: String,
    pub powerline: Option<String>,
    pub color_depth: String,
    #[serde(default)]
    pub palette: crate::style::Palette,
    pub reserve_columns: usize,
    pub time_format: String,
    pub save_input: bool,
    pub levels: Vec<LevelConfig>,
    pub bar: BarConfig,
    pub segments: BTreeMap<String, SegmentConfig>,
}

impl Config {
    pub fn segment(&self, name: &str) -> Result<&SegmentConfig, String> {
        self.segments.get(name).ok_or_else(|| {
            let hint = hint(name, self.segments.keys().map(String::as_str));
            format!("no segment named '{name}'{hint}")
        })
    }
}

#[derive(Deserialize, Debug, Clone, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LevelConfig {
    pub at: f64,
    pub style: String,
}

#[derive(Deserialize, Debug, Clone, Default, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BarConfig {
    pub width: Option<usize>,
    pub full: Option<String>,
    pub empty: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SegmentConfig {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub format: Option<String>,
    #[serde(default)]
    pub shorter: Vec<String>,
    pub style: Option<String>,
    pub levels: Option<Vec<LevelConfig>>,
    #[serde(default)]
    pub cases: BTreeMap<String, String>,
    pub link: Option<String>,
    pub priority: Option<i64>,
    pub urgent: Option<String>,
    pub bar: Option<BarConfig>,
    pub command: Option<String>,
    pub cache_seconds: Option<u64>,
    pub timeout_milliseconds: Option<u64>,
}

pub fn path() -> PathBuf {
    if let Some(path) = std::env::var_os("CHYRON_CONFIG") {
        return PathBuf::from(path);
    }
    base_directory("XDG_CONFIG_HOME", ".config").join("chyron/config.toml")
}

pub fn cache_directory() -> PathBuf {
    base_directory("XDG_CACHE_HOME", ".cache").join("chyron")
}

pub fn last_input_path(client: Option<crate::snapshot::Client>) -> PathBuf {
    let filename = client.map_or_else(
        || "last.json".to_owned(),
        |client| format!("last-{}.json", client.as_str()),
    );
    cache_directory().join(filename)
}

pub fn save_last_input(client: crate::snapshot::Client, text: &str) {
    let directory = cache_directory();
    let _ = std::fs::create_dir_all(&directory);
    for target in [last_input_path(None), last_input_path(Some(client))] {
        let partial = directory.join(format!(
            ".last-{}-{}.tmp",
            client.as_str(),
            std::process::id()
        ));
        if std::fs::write(&partial, text).is_ok() {
            let _ = std::fs::rename(&partial, target);
        }
    }
}

pub fn base_directory(variable: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(variable) {
        Some(directory) if !directory.is_empty() => PathBuf::from(directory),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback),
    }
}

pub fn schema() -> String {
    let mut schema = schemars::generate::SchemaSettings::draft2020_12()
        .with_transform(schemars::transform::RecursiveTransform(
            |schema: &mut schemars::Schema| {
                schema.remove("required");
            },
        ))
        .into_generator()
        .into_root_schema_for::<Config>();
    if let Some(properties) = schema
        .get_mut("properties")
        .and_then(serde_json::Value::as_object_mut)
    {
        properties.insert(
            "theme".to_owned(),
            serde_json::json!({ "anyOf": [{ "enum": THEMES.map(|(name, _)| name) }, { "type": "string" }] }),
        );
        properties.insert(
            "colors".to_owned(),
            serde_json::json!({ "anyOf": [{ "enum": COLORS.map(|(name, _)| name) }, { "type": "string" }] }),
        );
    }
    format!("{:#}\n", schema.as_value())
}

pub fn hint<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> String {
    let distance = |candidate: &str| {
        let target: Vec<char> = candidate.chars().collect();
        let mut previous: Vec<usize> = (0..=target.len()).collect();
        for (row, character) in name.chars().enumerate() {
            let mut current = vec![row + 1];
            for (column, other) in target.iter().enumerate() {
                let substitution = previous[column] + usize::from(character != *other);
                current.push(
                    substitution
                        .min(previous[column + 1] + 1)
                        .min(current[column] + 1),
                );
            }
            previous = current;
        }
        previous[target.len()]
    };
    candidates
        .into_iter()
        .map(|candidate| (distance(candidate), candidate))
        .filter(|(steps, candidate)| *steps > 0 && *steps <= 2.max(candidate.len() / 4))
        .min()
        .map_or_else(String::new, |(_, candidate)| {
            format!(", did you mean '{candidate}'?")
        })
}

fn read_user(path: &Path) -> Result<Option<toml::Table>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map(Some)
            .map_err(|error| format!("{}: {}", path.display(), error.to_string().trim())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn take_name(layer: &mut toml::Table, key: &str) -> Result<Option<String>, String> {
    match layer.remove(key) {
        None => Ok(None),
        Some(toml::Value::String(name)) => Ok(Some(name)),
        Some(_) => Err(format!("config: '{key}' must be a string")),
    }
}

fn apply_colors(table: &mut toml::Table, name: &str, path: Option<&Path>) -> Result<(), String> {
    let palette: toml::Table = toml::from_str(&COLOR_LIBRARY.source(name, path)?)
        .map_err(|error| format!("color scheme '{name}': {}", error.to_string().trim()))?;
    let mut layer = toml::Table::new();
    layer.insert("palette".to_owned(), toml::Value::Table(palette));
    merge(table, layer);
    Ok(())
}

pub fn load(source: Source) -> Result<Config, String> {
    let Source {
        path,
        theme,
        colors,
    } = source;
    let mut table: toml::Table =
        toml::from_str(DEFAULT_CONFIG).map_err(|error| format!("default config: {error}"))?;
    let mut layers = Vec::new();
    let mut next = theme.map(str::to_owned);
    if let Some(mut user) = path
        .filter(|_| theme.is_none())
        .map(read_user)
        .transpose()?
        .flatten()
    {
        next = take_name(&mut user, "theme")?;
        layers.push(user);
    }
    if !layers.iter().any(|layer| layer.contains_key("lines")) {
        next.get_or_insert_with(|| DEFAULT_THEME.to_owned());
    }
    let mut visited: Vec<String> = Vec::new();
    while let Some(name) = next {
        if visited.contains(&name) {
            return Err(format!(
                "theme '{name}' extends itself ({})",
                visited.join(" -> ")
            ));
        }
        let mut layer: toml::Table = toml::from_str(&THEME_LIBRARY.source(&name, path)?)
            .map_err(|error| format!("theme '{name}': {}", error.to_string().trim()))?;
        next = take_name(&mut layer, "theme")?;
        visited.push(name);
        layers.push(layer);
    }
    for mut layer in layers.into_iter().rev() {
        if let Some(name) = take_name(&mut layer, "colors")? {
            apply_colors(&mut table, &name, path)?;
        }
        merge(&mut table, layer);
    }
    if let Some(name) = colors {
        apply_colors(&mut table, name, path)?;
    }
    toml::Value::Table(table)
        .try_into()
        .map_err(|error: toml::de::Error| format!("config: {}", error.to_string().trim()))
}

fn merge(base: &mut toml::Table, overlay: toml::Table) {
    for (key, value) in overlay {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(existing)), toml::Value::Table(incoming)) => {
                merge(existing, incoming);
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_themes_and_colors_render_across_clients() {
        let payloads = [
            serde_json::from_str::<serde_json::Value>(include_str!("../config/sample.json"))
                .unwrap_or_default(),
            serde_json::from_str::<serde_json::Value>(include_str!(
                "../tests/cases/antigravity/input.json"
            ))
            .unwrap_or_default(),
            json!({
                "product": "pi",
                "cwd": "/tmp",
                "model": { "id": "claude-sonnet-4-6", "display_name": "Sonnet 4.6" },
                "effort": { "level": "high" },
                "vcs": { "branch": "main" },
                "context_window": { "total_input_tokens": 12000, "context_window_size": 262_144, "used_percentage": 5 }
            }),
            json!({
                "app": { "cli_version": "0.180.0" },
                "thread": {
                    "id": "t1",
                    "name": "Refactor",
                    "model": { "id": "gpt-6.3", "display_name": "GPT-6.3", "reasoning_level": "medium" },
                    "workspace": { "cwd": "/tmp" },
                    "usage": { "context": { "context_window_size": 200_000, "used_tokens": 40_000, "used_percentage": 20 } }
                },
                "account": { "rate_limits": [{ "limit_id": "codex", "primary_limit": { "used_percent": 15, "window_minutes": 300 }, "secondary_limit": { "used_percent": 25, "window_minutes": 10080 } }] }
            }),
        ];
        for (color_name, _) in COLORS {
            let loaded = load(Source {
                path: None,
                theme: Some("power"),
                colors: Some(color_name),
            });
            assert!(
                loaded.is_ok(),
                "power + colors '{color_name}' must load cleanly"
            );
        }
        for (theme_name, _) in THEMES {
            let config = load(Source {
                path: None,
                theme: Some(theme_name),
                colors: Some("nord"),
            });
            assert!(
                config.is_ok(),
                "theme '{theme_name}' + colors 'nord' must load cleanly"
            );
            if let Ok(config) = config {
                for payload in &payloads {
                    for width in [80, 140] {
                        let rendered = crate::render::render(&config, payload, Some(width), None);
                        assert!(
                            rendered.is_ok(),
                            "theme '{theme_name}' must render at {width} cols"
                        );
                    }
                }
            }
        }
    }
}
