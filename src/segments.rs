use crate::command::Outputs;
use crate::config::{Config, SegmentConfig};
use crate::snapshot::{LimitWindow, Snapshot};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Variables = BTreeMap<String, String>;

pub fn lookup<'a>(payload: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .filter(|key| !key.is_empty())
        .try_fold(payload, |value, key| match value {
            Value::Object(map) => map.get(key),
            Value::Array(items) => key.parse::<usize>().ok().and_then(|index| items.get(index)),
            _ => None,
        })
}

pub fn display(value: &Value) -> String {
    match value {
        Value::Null | Value::Bool(false) => String::new(),
        Value::Bool(true) => "true".to_owned(),
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Display values round toward zero, and float-to-int casts saturate"
)]
const fn whole(value: f64) -> i64 {
    value as i64
}

fn put(variables: &mut Variables, key: &str, value: String) {
    variables.insert(key.to_owned(), value);
}

fn floor_text(value: Option<f64>) -> String {
    value.map_or_else(String::new, |value| whole(value.floor()).to_string())
}

fn thousands(value: Option<f64>) -> String {
    value.map_or_else(String::new, |tokens| {
        whole((tokens / 1000.0).round()).to_string()
    })
}

pub fn now_seconds() -> f64 {
    std::env::var("CHYRON_NOW")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |elapsed| elapsed.as_secs_f64())
        })
}

fn local_time_zone() -> &'static jiff::tz::TimeZone {
    static ZONE: OnceLock<jiff::tz::TimeZone> = OnceLock::new();
    ZONE.get_or_init(|| {
        let localtime = Path::new("/etc/localtime");
        let read = || {
            let bytes = std::fs::read(localtime).ok()?;
            let target = std::fs::read_link(localtime).unwrap_or_default();
            let target = target.to_string_lossy();
            let name = target
                .split_once("zoneinfo/")
                .map_or("Local", |(_, name)| name);
            jiff::tz::TimeZone::tzif(name, &bytes).ok()
        };
        std::env::var_os("TZ")
            .is_none()
            .then(read)
            .flatten()
            .unwrap_or_else(jiff::tz::TimeZone::system)
    })
}

fn local_time(epoch_seconds: f64, format: &str) -> String {
    let Ok(timestamp) = jiff::Timestamp::from_second(whole(epoch_seconds)) else {
        return String::new();
    };
    let zoned = timestamp.to_zoned_datetime(local_time_zone().clone());
    let format = if epoch_seconds - now_seconds() > 86_400.0 && !format.contains("%a") {
        format!("%a {format}")
    } else {
        format.to_owned()
    };
    let mut output = String::new();
    if write!(output, "{}", zoned.strftime(&format)).is_ok() {
        output
    } else {
        String::new()
    }
}

pub fn compact_duration(seconds: f64) -> String {
    let seconds = whole(seconds.max(0.0));
    match seconds {
        86_400.. => format!("{}d{}h", seconds / 86_400, seconds % 86_400 / 3600),
        3600.. => format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60),
        60.. => format!("{}m", seconds / 60),
        _ => format!("{seconds}s"),
    }
}

fn bar(percent: f64, segment: &SegmentConfig, config: &Config) -> String {
    let bar_config = segment.bar.clone().unwrap_or_default();
    let bar_width = bar_config.width.or(config.bar.width).unwrap_or(5);
    let full = bar_config
        .full
        .or_else(|| config.bar.full.clone())
        .unwrap_or_default();
    let empty = bar_config
        .empty
        .or_else(|| config.bar.empty.clone())
        .unwrap_or_default();
    let width_as_float = f64::from(u32::try_from(bar_width).unwrap_or(u32::MAX));
    let filled = usize::try_from(whole((percent * width_as_float / 100.0).floor()))
        .unwrap_or(0)
        .min(bar_width);
    let mut output = full.repeat(filled);
    output.push_str(&empty.repeat(bar_width - filled));
    output
}

fn basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn or_question_mark(value: &str) -> String {
    if value.is_empty() {
        "?".to_owned()
    } else {
        value.to_owned()
    }
}

pub fn variables(
    kind: &str,
    name: &str,
    segment: &SegmentConfig,
    config: &Config,
    (snapshot, outputs): (&Snapshot, &Outputs),
) -> Result<Variables, String> {
    let mut variables = Variables::new();
    match kind {
        "model" => model(&mut variables, segment, config, snapshot),
        "context" => context(&mut variables, segment, config, snapshot),
        "cache" => cache(&mut variables, snapshot),
        "cost" => cost(&mut variables, snapshot),
        "limits" => limits(&mut variables, segment, config, snapshot),
        "pr" => pull_request(&mut variables, snapshot),
        "vim" => vim(&mut variables, snapshot),
        "version" => put(
            &mut variables,
            "version",
            or_question_mark(&snapshot.version),
        ),
        "directory" => directory(&mut variables, snapshot),
        "git" => git(&mut variables, segment, snapshot),
        "agent" => agent(&mut variables, snapshot),
        "session" => {
            put(&mut variables, "name", snapshot.session_name.clone());
            put(
                &mut variables,
                "id",
                snapshot.session_id.chars().take(8).collect(),
            );
            put(
                &mut variables,
                "transcript",
                snapshot.transcript_path.clone(),
            );
        }
        "time" => put(
            &mut variables,
            "now",
            local_time(now_seconds(), &config.time_format),
        ),
        "text" => {}
        "command" => put(
            &mut variables,
            "output",
            outputs.get(name).cloned().transpose()?.unwrap_or_default(),
        ),
        other => return Err(format!("segment '{name}' has unknown type '{other}'")),
    }
    Ok(variables)
}

fn model(variables: &mut Variables, segment: &SegmentConfig, config: &Config, snapshot: &Snapshot) {
    let info = &snapshot.model;
    put(variables, "name", or_question_mark(&info.name));
    put(variables, "id", info.id.clone());
    put(variables, "provider", info.provider.clone());
    let effort_rank: Option<u8> = match info.effort.as_str() {
        "low" => Some(1),
        "medium" => Some(2),
        "high" => Some(3),
        "xhigh" | "extra" => Some(4),
        "max" => Some(5),
        _ => None,
    };
    put(
        variables,
        "effort_rank",
        effort_rank.map_or_else(String::new, |rank| rank.to_string()),
    );
    put(
        variables,
        "effort_bar",
        effort_rank.map_or_else(String::new, |rank| {
            bar(f64::from(rank) * 20.0, segment, config)
        }),
    );
    put(variables, "effort", info.effort.clone());
    put(variables, "fast", info.fast.clone());
    put(variables, "thinking", info.thinking.clone());
    put(variables, "agent", info.agent.clone());
    put(variables, "output_style", info.output_style.clone());
}

fn compact_window(
    info: &crate::snapshot::ContextSnapshot,
    exact: f64,
    input_tokens: f64,
    window: i64,
) -> Option<i64> {
    (window > 0).then(|| {
        std::env::var("CLAUDE_CODE_AUTO_COMPACT_WINDOW")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .or_else(|| {
                info.auto_compact_threshold_percent
                    .zip(info.window_size)
                    .filter(|(threshold, size)| *threshold > 0.0 && *size > 0.0)
                    .map(|(threshold, size)| (size * threshold / 100.0).round())
            })
            .or_else(|| {
                if exact < 5.0 || input_tokens <= 0.0 {
                    return None;
                }
                let lowest = input_tokens * 100.0 / (exact + 0.5);
                let highest = input_tokens * 100.0 / (exact - 0.5);
                [100_000.0, 50_000.0, 25_000.0, 10_000.0, 5_000.0, 1_000.0]
                    .into_iter()
                    .map(|step: f64| (lowest / step).ceil() * step)
                    .find(|candidate| *candidate <= highest)
            })
            .map_or(window, whole)
            .min(window)
    })
}

fn context(
    variables: &mut Variables,
    segment: &SegmentConfig,
    config: &Config,
    snapshot: &Snapshot,
) {
    let info = &snapshot.context;
    let exact = info.used_percentage.unwrap_or(0.0);
    let percent = exact.floor();
    let input_tokens = info.total_input_tokens.unwrap_or(0.0);
    let input = whole(input_tokens);
    let output = whole(info.total_output_tokens.unwrap_or(0.0));
    let window = info.window_size.map_or(200_000, whole);
    put(variables, "percent", whole(percent).to_string());
    put(
        variables,
        "remaining",
        floor_text(info.remaining_percentage),
    );
    put(variables, "bar", bar(percent, segment, config));
    put(variables, "used", ((input + output) / 1000).to_string());
    put(
        variables,
        "window",
        if window <= 0 {
            String::new()
        } else if window >= 1_000_000 {
            format!("{}M", window / 1_000_000)
        } else {
            format!("{}k", window / 1000)
        },
    );
    put(variables, "input", input.to_string());
    put(variables, "output", output.to_string());
    put(variables, "over_200k", info.over_200k.clone());
    let compact = compact_window(info, exact, input_tokens, window);
    put(
        variables,
        "compact",
        compact.map_or_else(String::new, |value| value.to_string()),
    );
    put(
        variables,
        "compact_left",
        compact.map_or_else(String::new, |value| value.saturating_sub(input).to_string()),
    );
}

fn cache(variables: &mut Variables, snapshot: &Snapshot) {
    let context = &snapshot.context;
    let total = context.current_input + context.current_cache_creation + context.current_cache_read;
    put(
        variables,
        "hit",
        if total == 0.0 {
            String::new()
        } else {
            floor_text(Some(context.current_cache_read * 100.0 / total))
        },
    );
    let info = &snapshot.cache;
    let warm = match info.warm {
        Some(true) => "warm".to_owned(),
        Some(false) => "cold".to_owned(),
        None => String::new(),
    };
    let remaining = info
        .expires_at
        .map(|expires| whole(expires - now_seconds()))
        .filter(|remaining| *remaining > 0);
    let countdown = remaining.map(|seconds| format!("{}:{:02}", seconds / 60, seconds % 60));
    let status = countdown.clone().unwrap_or_else(|| warm.clone());
    put(variables, "warm", warm);
    put(variables, "ttl", info.ttl.clone());
    put(variables, "expires_in", countdown.unwrap_or_default());
    put(variables, "status", status);
    put(
        variables,
        "expires_minutes",
        remaining.map_or_else(String::new, |seconds| (seconds / 60).to_string()),
    );
    put(
        variables,
        "session_hit",
        floor_text(info.hit_ratio.map(|ratio| ratio * 100.0)),
    );
    put(variables, "misses", info.misses.clone());
    put(variables, "requests", info.requests.clone());
    put(variables, "miss_cause", info.miss_cause.clone());
    put(variables, "recache", thousands(info.recache));
    put(variables, "writes", thousands(info.writes));
}

fn cost(variables: &mut Variables, snapshot: &Snapshot) {
    let info = &snapshot.cost;
    let usd = format!("{:.2}", info.total_usd.unwrap_or(0.0));
    put(
        variables,
        "usd",
        if usd == "0.00" { String::new() } else { usd },
    );
    put(
        variables,
        "duration",
        info.duration_ms.map_or_else(String::new, |milliseconds| {
            compact_duration(milliseconds / 1000.0)
        }),
    );
    put(
        variables,
        "api_duration",
        info.api_duration_ms
            .map_or_else(String::new, |milliseconds| {
                compact_duration(milliseconds / 1000.0)
            }),
    );
    put(
        variables,
        "per_hour",
        info.duration_ms
            .map(|milliseconds| milliseconds / 3_600_000.0)
            .filter(|hours| *hours >= 1.0 / 60.0)
            .zip(info.total_usd)
            .map_or_else(String::new, |(hours, usd)| format!("{:.2}", usd / hours)),
    );
    put(
        variables,
        "api_share",
        floor_text(
            info.api_duration_ms
                .zip(info.duration_ms.filter(|total| *total > 0.0))
                .map(|(api, total)| api * 100.0 / total),
        ),
    );
    put(variables, "added", info.added.clone());
    put(variables, "removed", info.removed.clone());
}

fn spend_window(period: &str) -> Option<f64> {
    match period {
        "daily" => Some(86_400.0),
        "weekly" => Some(7.0 * 86_400.0),
        "monthly" => Some(30.0 * 86_400.0),
        _ => None,
    }
}

fn limits(
    variables: &mut Variables,
    segment: &SegmentConfig,
    config: &Config,
    snapshot: &Snapshot,
) {
    let now = now_seconds();
    let info = &snapshot.limits;
    for (prefix, limit, window_seconds) in [
        ("five", info.five_hour, Some(5.0 * 3600.0)),
        ("seven", info.seven_day, Some(7.0 * 86_400.0)),
        ("spend", info.spend, spend_window(&info.spend_period)),
    ] {
        put_limit_window(
            variables,
            prefix,
            limit,
            (window_seconds, now),
            (segment, config),
        );
    }
    put(
        variables,
        "spend_used",
        info.spend_used
            .map_or_else(String::new, |usd| format!("{usd:.2}")),
    );
    put(
        variables,
        "spend_limit",
        info.spend_limit
            .map_or_else(String::new, |usd| format!("{usd:.2}")),
    );
    put(variables, "spend_period", info.spend_period.clone());
}

fn put_limit_window(
    variables: &mut Variables,
    prefix: &str,
    limit: LimitWindow,
    (window_seconds, now): (Option<f64>, f64),
    (segment, config): (&SegmentConfig, &Config),
) {
    let upcoming = limit.resets_at.filter(|resets_at| *resets_at > now);
    let elapsed = window_seconds.zip(upcoming).map(|(window, resets_at)| {
        ((window - (resets_at - now)) * 100.0 / window).clamp(0.0, 100.0)
    });
    put(
        variables,
        &format!("{prefix}_percent"),
        floor_text(limit.used_percentage),
    );
    put(
        variables,
        &format!("{prefix}_bar"),
        limit
            .used_percentage
            .map_or_else(String::new, |used| bar(used, segment, config)),
    );
    put(variables, &format!("{prefix}_elapsed"), floor_text(elapsed));
    put(
        variables,
        &format!("{prefix}_pace"),
        limit
            .used_percentage
            .zip(elapsed)
            .map_or_else(String::new, |(used, elapsed)| {
                format!("{:+}", whole((used - elapsed).round()))
            }),
    );
    put(
        variables,
        &format!("{prefix}_reset"),
        limit.resets_at.map_or_else(String::new, |resets_at| {
            local_time(resets_at, &config.time_format)
        }),
    );
    put(
        variables,
        &format!("{prefix}_reset_in"),
        upcoming
            .map(|resets_at| resets_at - now)
            .map_or_else(String::new, compact_duration),
    );
}

fn pull_request(variables: &mut Variables, snapshot: &Snapshot) {
    let info = &snapshot.pull_request;
    put(
        variables,
        "label",
        match (info.number.is_empty(), info.kind.as_str()) {
            (true, _) => String::new(),
            (false, "mr") => "MR".to_owned(),
            (false, _) => "PR".to_owned(),
        },
    );
    put(variables, "number", info.number.clone());
    put(variables, "kind", info.kind.clone());
    put(variables, "url", info.url.clone());
    put(variables, "state", info.state.clone());
}

fn vim(variables: &mut Variables, snapshot: &Snapshot) {
    let mode = &snapshot.vim_mode;
    put(
        variables,
        "short",
        match mode.as_str() {
            "NORMAL" => "N".to_owned(),
            "INSERT" => "I".to_owned(),
            "VISUAL" => "V".to_owned(),
            "VISUAL LINE" => "VL".to_owned(),
            other => other.to_owned(),
        },
    );
    put(variables, "mode", mode.clone());
}

fn abbreviate_home_for(current: &str, home: &str, windows: bool) -> String {
    let is_separator = |character: char| character == '/' || (windows && character == '\\');
    let home = home.trim_end_matches(is_separator);
    if home.is_empty() {
        return current.to_owned();
    }
    let mut current_chars = current.chars();
    for expected in home.chars() {
        let Some(actual) = current_chars.next() else {
            return current.to_owned();
        };
        let matches = if windows {
            (is_separator(expected) && is_separator(actual))
                || expected.eq_ignore_ascii_case(&actual)
        } else {
            actual == expected
        };
        if !matches {
            return current.to_owned();
        }
    }
    let rest = current_chars.as_str();
    if rest.is_empty() {
        "~".to_owned()
    } else if rest.starts_with(is_separator) {
        format!("~{rest}")
    } else {
        current.to_owned()
    }
}

fn abbreviate_home(current: &str, home: &str) -> String {
    abbreviate_home_for(current, home, cfg!(windows))
}

fn directory(variables: &mut Variables, snapshot: &Snapshot) {
    let home = std::env::home_dir().unwrap_or_default();
    put(variables, "name", basename(&snapshot.cwd));
    put(
        variables,
        "path",
        abbreviate_home(&snapshot.cwd, &home.to_string_lossy()),
    );
    put(variables, "project", basename(&snapshot.project_dir));
}

fn agent(variables: &mut Variables, snapshot: &Snapshot) {
    let info = &snapshot.agent;
    put(variables, "state", info.state.clone());
    put(variables, "mode", info.mode.clone());
    put(variables, "sandbox", info.sandbox.clone());
    put(variables, "subagents", info.subagents.clone());
    put(variables, "tasks", info.tasks.clone());
    put(variables, "artifacts", info.artifacts.clone());
    put(variables, "pending", info.pending.clone());
    put(variables, "confirm", info.confirm.clone());
    put(variables, "tier", info.tier.clone());
}

#[derive(Default)]
struct GitStatus {
    dirty: String,
    staged: String,
    untracked: String,
    ahead: String,
    behind: String,
}

fn segment_needs_git_status(segment: &SegmentConfig) -> bool {
    let Some(format) = segment.format.as_deref() else {
        return true;
    };
    std::iter::once(format)
        .chain(segment.shorter.iter().map(String::as_str))
        .chain(segment.urgent.as_deref())
        .chain(segment.link.as_deref())
        .any(|text| {
            ["dirty", "staged", "untracked", "ahead", "behind"]
                .iter()
                .any(|name| text.contains(name))
        })
}

fn count_text(count: u64) -> String {
    if count > 0 {
        count.to_string()
    } else {
        String::new()
    }
}

fn parse_git_porcelain(output: &str) -> GitStatus {
    let mut staged = 0_u64;
    let mut unstaged = 0_u64;
    let mut untracked = 0_u64;
    let mut ahead = 0_u64;
    let mut behind = 0_u64;
    for line in output.lines() {
        if let Some(counts) = line.strip_prefix("# branch.ab ") {
            let mut parts = counts.split_whitespace();
            ahead = parts
                .next()
                .and_then(|value| value.strip_prefix('+'))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            behind = parts
                .next()
                .and_then(|value| value.strip_prefix('-'))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        } else if line.starts_with("? ") {
            untracked += 1;
        } else if line.starts_with("u ") {
            unstaged += 1;
        } else if let Some(rest) = line.strip_prefix("1 ").or_else(|| line.strip_prefix("2 ")) {
            let mut characters = rest.chars();
            if characters.next().is_some_and(|mark| mark != '.') {
                staged += 1;
            }
            if characters.next().is_some_and(|mark| mark != '.') {
                unstaged += 1;
            }
        }
    }
    let dirty = if staged > 0 || unstaged > 0 || untracked > 0 {
        "*".to_owned()
    } else {
        String::new()
    };
    GitStatus {
        dirty,
        staged: count_text(staged),
        untracked: count_text(untracked),
        ahead: count_text(ahead),
        behind: count_text(behind),
    }
}

fn git_status(directory: &str) -> GitStatus {
    if directory.is_empty() || !Path::new(directory).is_dir() {
        return GitStatus::default();
    }
    let Ok(mut child) = Command::new("git")
        .args([
            "--no-optional-locks",
            "-C",
            directory,
            "status",
            "--porcelain=v2",
            "--branch",
        ])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return GitStatus::default();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return GitStatus::default();
    };
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let mut buffer = String::new();
        let _ = stdout.read_to_string(&mut buffer);
        let _ = sender.send(buffer);
    });
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                return GitStatus::default();
            }
            let output = receiver
                .recv_timeout(Duration::from_millis(50))
                .unwrap_or_default();
            return parse_git_porcelain(&output);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let _ = child.kill();
    let _ = child.wait();
    GitStatus::default()
}

fn git(variables: &mut Variables, segment: &SegmentConfig, snapshot: &Snapshot) {
    let info = &snapshot.git;
    let mut branch = info.branch.clone();
    let mut worktree = info.worktree.clone();
    if branch.is_empty() || worktree.is_empty() {
        let (detected_branch, detected_worktree) = vcs_info(&snapshot.cwd);
        if branch.is_empty() {
            branch = detected_branch;
        }
        if worktree.is_empty() {
            worktree = detected_worktree;
        }
    }
    let status = if !branch.is_empty() && segment_needs_git_status(segment) {
        git_status(&snapshot.cwd)
    } else {
        GitStatus::default()
    };
    put(variables, "branch", branch);
    put(variables, "dirty", status.dirty);
    put(variables, "staged", status.staged);
    put(variables, "untracked", status.untracked);
    put(variables, "ahead", status.ahead);
    put(variables, "behind", status.behind);
    put(variables, "repo", info.repo.clone());
    put(variables, "host", info.host.clone());
    put(variables, "worktree", worktree);
    put(variables, "original_branch", info.original_branch.clone());
    put(variables, "added_dirs", info.added_dirs.clone());
}

fn vcs_info(directory: &str) -> (String, String) {
    let (jj_branch, jj_workspace) = jj_info(directory);
    let (git_branch, git_worktree) = git_info(directory);
    let branch = if jj_branch.is_empty() {
        git_branch
    } else {
        jj_branch
    };
    let worktree = if git_worktree.is_empty() {
        jj_workspace
    } else {
        git_worktree
    };
    (branch, worktree)
}

fn git_info(directory: &str) -> (String, String) {
    let mut current = (!directory.is_empty()).then(|| Path::new(directory));
    while let Some(path) = current {
        let dot_git = path.join(".git");
        let (git_directory, worktree) = if dot_git.is_dir() {
            (Some(dot_git), String::new())
        } else {
            std::fs::read_to_string(&dot_git)
                .ok()
                .and_then(|contents| {
                    let target = path.join(contents.strip_prefix("gitdir:")?.trim());
                    let worktree_name = target
                        .parent()
                        .filter(|parent| parent.file_name().is_some_and(|name| name == "worktrees"))
                        .and_then(|_| target.file_name())
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                    Some((Some(target), worktree_name))
                })
                .unwrap_or((None, String::new()))
        };
        if let Some(git_directory) = git_directory {
            let head = std::fs::read_to_string(git_directory.join("HEAD")).unwrap_or_default();
            let head = head.trim();
            let branch = head
                .strip_prefix("ref: refs/heads/")
                .map_or_else(|| head.chars().take(7).collect(), str::to_owned);
            return (branch, worktree);
        }
        current = path.parent();
    }
    (String::new(), String::new())
}

fn read_varint(bytes: &[u8], position: &mut usize) -> Option<u64> {
    let mut value = 0_u64;
    let mut shift = 0_u32;
    loop {
        let byte = *bytes.get(*position)?;
        *position += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

fn pb_bytes_fields(bytes: &[u8]) -> Vec<(u64, &[u8])> {
    let mut position = 0;
    let mut fields = Vec::new();
    while position < bytes.len() {
        let Some(tag) = read_varint(bytes, &mut position) else {
            break;
        };
        let field_number = tag >> 3;
        match tag & 7 {
            0 => {
                if read_varint(bytes, &mut position).is_none() {
                    break;
                }
            }
            1 => position = position.saturating_add(8),
            2 => {
                let Some(length) =
                    read_varint(bytes, &mut position).and_then(|value| usize::try_from(value).ok())
                else {
                    break;
                };
                let Some(slice) = bytes.get(position..position.saturating_add(length)) else {
                    break;
                };
                fields.push((field_number, slice));
                position += length;
            }
            5 => position = position.saturating_add(4),
            _ => break,
        }
    }
    fields
}

fn pb_ref_target_commit(bytes: &[u8]) -> Option<&[u8]> {
    for (field, value) in pb_bytes_fields(bytes) {
        if field == 1 && !value.is_empty() {
            return Some(value);
        }
        if field == 3 {
            for (term_field, term_value) in pb_bytes_fields(value) {
                if term_field == 2 {
                    for (entry_field, commit_id) in pb_bytes_fields(term_value) {
                        if entry_field == 1 && !commit_id.is_empty() {
                            return Some(commit_id);
                        }
                    }
                }
            }
        }
    }
    None
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn jj_repo_directory(dot_jj: &Path) -> Option<PathBuf> {
    let repo = dot_jj.join("repo");
    if repo.is_dir() {
        Some(repo)
    } else {
        std::fs::read_to_string(&repo)
            .ok()
            .map(|relative| dot_jj.join(relative.trim()))
            .filter(|path| path.is_dir())
    }
}

fn jj_view_bytes(dot_jj: &Path, repo: &Path) -> Option<(Vec<u8>, String)> {
    let checkout = std::fs::read(dot_jj.join("working_copy/checkout")).ok()?;
    let mut operation_id: Option<&[u8]> = None;
    let mut workspace_name = "default".to_owned();
    for (field, value) in pb_bytes_fields(&checkout) {
        if field == 2 {
            operation_id = Some(value);
        } else if field == 3
            && let Ok(name) = std::str::from_utf8(value)
            && !name.is_empty()
        {
            name.clone_into(&mut workspace_name);
        }
    }
    let operation_hex = latest_jj_op_head(repo).or_else(|| operation_id.map(hex_encode))?;
    let operation = std::fs::read(repo.join("op_store/operations").join(&operation_hex)).ok()?;
    let view_id = pb_bytes_fields(&operation)
        .into_iter()
        .find(|(field, _)| *field == 1)
        .map(|(_, value)| hex_encode(value))?;
    let view = std::fs::read(repo.join("op_store/views").join(view_id)).ok()?;
    Some((view, workspace_name))
}

fn latest_jj_op_head(repo: &Path) -> Option<String> {
    std::fs::read_dir(repo.join("op_heads/heads"))
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.file_name().to_string_lossy().into_owned()))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, name)| name)
}

fn jj_info(directory: &str) -> (String, String) {
    let mut current = (!directory.is_empty()).then(|| Path::new(directory));
    while let Some(path) = current {
        let dot_jj = path.join(".jj");
        if dot_jj.is_dir() {
            let Some(repo) = jj_repo_directory(&dot_jj) else {
                return (String::new(), String::new());
            };
            let Some((view, workspace_name)) = jj_view_bytes(&dot_jj, &repo) else {
                return (String::new(), String::new());
            };
            return jj_extract_branch(&view, &workspace_name);
        }
        current = path.parent();
    }
    (String::new(), String::new())
}

fn jj_extract_branch(view: &[u8], workspace_name: &str) -> (String, String) {
    let mut wc_commit: Option<&[u8]> = None;
    let mut git_head: Option<&[u8]> = None;
    let mut bookmarks: Vec<(String, &[u8])> = Vec::new();
    for (field, value) in pb_bytes_fields(view) {
        match field {
            8 => {
                let mut name = "";
                let mut commit: Option<&[u8]> = None;
                for (sub_field, sub_value) in pb_bytes_fields(value) {
                    if sub_field == 1 {
                        name = std::str::from_utf8(sub_value).unwrap_or("");
                    } else if sub_field == 2 {
                        commit = Some(sub_value);
                    }
                }
                if name == workspace_name {
                    wc_commit = commit;
                }
            }
            9 => git_head = pb_ref_target_commit(value),
            5 => {
                let mut name = "";
                let mut target: Option<&[u8]> = None;
                for (sub_field, sub_value) in pb_bytes_fields(value) {
                    if sub_field == 1 {
                        name = std::str::from_utf8(sub_value).unwrap_or("");
                    } else if sub_field == 2 {
                        target = pb_ref_target_commit(sub_value);
                    }
                }
                if !name.is_empty()
                    && let Some(commit) = target
                {
                    bookmarks.push((name.to_owned(), commit));
                }
            }
            _ => {}
        }
    }
    let find_bookmark = |target: Option<&[u8]>| {
        target.and_then(|commit| {
            bookmarks
                .iter()
                .find(|(_, bookmark_commit)| *bookmark_commit == commit)
                .map(|(name, _)| name.clone())
        })
    };
    let branch = find_bookmark(wc_commit)
        .or_else(|| find_bookmark(git_head))
        .or_else(|| wc_commit.map(|commit| hex_encode(commit).chars().take(7).collect()))
        .unwrap_or_default();
    let workspace = if workspace_name == "default" {
        String::new()
    } else {
        workspace_name.to_owned()
    };
    (branch, workspace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::quota_bucket;
    use serde_json::json;

    const HOME_CASES: [(&str, &str, bool, &str); 7] = [
        (
            "/home/clayton/project",
            "/home/clay",
            false,
            "/home/clayton/project",
        ),
        ("/home/clay/project", "/home/clay/", false, "~/project"),
        (
            r"C:\Users\clay\project",
            r"C:\Users\clay",
            true,
            r"~\project",
        ),
        ("C:/Users/clay/project", r"C:\Users\clay", true, "~/project"),
        (
            r"c:\users\clay\project",
            r"C:\Users\clay\",
            true,
            r"~\project",
        ),
        ("c:/Users/clay", r"C:\Users\clay", true, "~"),
        (
            r"C:\Users\clayton\project",
            r"C:\Users\clay",
            true,
            r"C:\Users\clayton\project",
        ),
    ];

    #[test]
    fn segment_edge_cases() {
        for (current, home, windows, expected) in HOME_CASES {
            assert_eq!(
                abbreviate_home_for(current, home, windows),
                expected,
                "abbreviate_home_for({current}, {home}, {windows}) must respect separators, case, and boundaries"
            );
        }
        let payload = json!({
            "model": { "id": "gemini-4-neon-high" },
            "quota": {
                "claude-5h": { "remaining_fraction": 0.10, "reset_in_seconds": 3600 },
                "gemini-5h": { "remaining_fraction": 0.80, "reset_in_seconds": 3600 }
            }
        });
        let limit = quota_bucket(&payload, "gemini-4-neon-high", "five", 1_000.0);
        assert_eq!(
            floor_text(limit.used_percentage),
            "20",
            "quota_bucket must prefer the active model family over higher usage in another family"
        );
        let root = std::env::temp_dir().join(format!("chyron-wt-{}", std::process::id()));
        let git_dir = root.join("repo/.git/worktrees/feature-x");
        let worktree_dir = root.join("wt");
        assert!(
            std::fs::create_dir_all(&git_dir).is_ok()
                && std::fs::create_dir_all(&worktree_dir).is_ok()
                && std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/feat/branch\n").is_ok()
                && std::fs::write(
                    worktree_dir.join(".git"),
                    format!("gitdir: {}\n", git_dir.display()),
                )
                .is_ok(),
            "temporary worktree fixture should be created"
        );
        let (branch, worktree) = git_info(&worktree_dir.display().to_string());
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            (branch.as_str(), worktree.as_str()),
            ("feat/branch", "feature-x"),
            "git_info must detect branch and worktree name from .git file"
        );
    }

    #[test]
    fn git_status_and_provider_variables() {
        let parsed = parse_git_porcelain(
            "# branch.ab +2 -1\n1 M. N... 100644 100644 100644 a b src/a.rs\n1 .M N... 100644 100644 100644 a b src/b.rs\n? untracked.txt\n",
        );
        assert_eq!(
            [
                parsed.dirty.as_str(),
                parsed.staged.as_str(),
                parsed.untracked.as_str(),
                parsed.ahead.as_str(),
                parsed.behind.as_str(),
                Snapshot::from_value(
                    &json!({"model": {"display_name": "Opus", "provider": "Vertex"}})
                )
                .model
                .provider
                .as_str(),
            ],
            ["*", "1", "1", "2", "1", "Vertex"],
            "git porcelain fields and explicit model provider must be extracted"
        );
    }

    #[test]
    fn jj_protobuf_pace_cache_and_effort_variables() {
        let field = |number: u8, payload: &[u8]| {
            let mut encoded = vec![(number << 3) | 2, u8::try_from(payload.len()).unwrap_or(0)];
            encoded.extend_from_slice(payload);
            encoded
        };
        let commit = [0xaa, 0xbb, 0xcc, 0xdd];
        let wc_entry = [field(1, b"feature-ws"), field(2, &commit)].concat();
        let bookmark_entry = [field(1, b"feat/jj"), field(2, &field(1, &commit))].concat();
        let view = [field(8, &wc_entry), field(5, &bookmark_entry)].concat();
        let fallback_view = field(8, &[field(1, b"default"), field(2, &commit)].concat());
        assert_eq!(
            (
                jj_extract_branch(&view, "feature-ws"),
                jj_extract_branch(&fallback_view, "default"),
            ),
            (
                ("feat/jj".to_owned(), "feature-ws".to_owned()),
                ("aabbccd".to_owned(), String::new()),
            ),
            "jj_extract_branch resolves bookmark/workspace and falls back to 7-char hex"
        );

        let now = now_seconds();
        let payload = json!({
            "model": { "id": "m", "display_name": "Model" },
            "effort": { "level": "xhigh" },
            "context_window": { "current_usage": { "input_tokens": 20, "cache_read_input_tokens": 80 } },
            "prompt_cache": { "warm": true, "expires_at": now + 125.0, "hit_ratio": 0.85 },
            "rate_limits": {
                "five_hour": { "used_percentage": 80.0, "resets_at": now + 9000.0 },
                "spend_limit": { "used_percentage": 50.0, "used_usd": 25.0, "limit_usd": 50.0, "period": "monthly" }
            }
        });
        let snapshot = Snapshot::from_value(&payload);
        let config = crate::config::load(crate::config::Source::default());
        assert!(config.is_ok(), "default config loads");
        if let Ok(config) = config {
            let empty = Outputs::new();
            let segment = SegmentConfig::default();
            let load = |kind| {
                variables(kind, kind, &segment, &config, (&snapshot, &empty)).unwrap_or_default()
            };
            let (model_vars, cache_vars, limit_vars) =
                (load("model"), load("cache"), load("limits"));
            assert_eq!(
                (
                    model_vars["effort_rank"].as_str(),
                    cache_vars["hit"].as_str(),
                    cache_vars["warm"].as_str(),
                    cache_vars["expires_minutes"].as_str(),
                    limit_vars["five_pace"].as_str(),
                    limit_vars["spend_used"].as_str(),
                    limit_vars["spend_limit"].as_str(),
                ),
                ("4", "80", "warm", "2", "+30", "25.00", "50.00"),
                "model effort, cache metrics, 5h pace, and spend must match"
            );
        }
    }
}
