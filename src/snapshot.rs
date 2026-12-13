use crate::segments::{display, lookup, now_seconds};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    Claude,
    Antigravity,
    Pi,
    Codex,
    Grok,
}

impl Client {
    pub fn detect(payload: &Value) -> Self {
        match lookup(payload, "product").and_then(Value::as_str) {
            Some("antigravity") => return Self::Antigravity,
            Some("pi") => return Self::Pi,
            _ => {}
        }
        if payload.get("thread").is_some_and(Value::is_object) {
            Self::Codex
        } else if payload.get("schema_version").is_some() {
            Self::Grok
        } else if payload.get("conversation_id").is_some() || payload.get("quota").is_some() {
            Self::Antigravity
        } else {
            Self::Claude
        }
    }

    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "claude" => Ok(Self::Claude),
            "agy" | "antigravity" => Ok(Self::Antigravity),
            "pi" => Ok(Self::Pi),
            "codex" => Ok(Self::Codex),
            "grok" => Ok(Self::Grok),
            other => Err(format!(
                "unknown client '{other}' (expected claude, agy, pi, codex, or grok)"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Antigravity => "agy",
            Self::Pi => "pi",
            Self::Codex => "codex",
            Self::Grok => "grok",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ModelSnapshot {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub effort: String,
    pub fast: String,
    pub thinking: String,
    pub agent: String,
    pub output_style: String,
}

#[derive(Clone, Debug, Default)]
pub struct ContextSnapshot {
    pub used_percentage: Option<f64>,
    pub remaining_percentage: Option<f64>,
    pub total_input_tokens: Option<f64>,
    pub total_output_tokens: Option<f64>,
    pub window_size: Option<f64>,
    pub auto_compact_threshold_percent: Option<f64>,
    pub over_200k: String,
    pub current_input: f64,
    pub current_cache_creation: f64,
    pub current_cache_read: f64,
}

#[derive(Clone, Debug, Default)]
pub struct CacheSnapshot {
    pub warm: Option<bool>,
    pub ttl: String,
    pub expires_at: Option<f64>,
    pub hit_ratio: Option<f64>,
    pub requests: String,
    pub misses: String,
    pub miss_cause: String,
    pub writes: Option<f64>,
    pub recache: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct CostSnapshot {
    pub total_usd: Option<f64>,
    pub duration_ms: Option<f64>,
    pub api_duration_ms: Option<f64>,
    pub added: String,
    pub removed: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LimitWindow {
    pub used_percentage: Option<f64>,
    pub resets_at: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct LimitsSnapshot {
    pub five_hour: LimitWindow,
    pub seven_day: LimitWindow,
    pub spend: LimitWindow,
    pub spend_used: Option<f64>,
    pub spend_limit: Option<f64>,
    pub spend_period: String,
}

#[derive(Clone, Debug, Default)]
pub struct PullRequestSnapshot {
    pub number: String,
    pub kind: String,
    pub url: String,
    pub state: String,
}

#[derive(Clone, Debug, Default)]
pub struct GitSnapshot {
    pub branch: String,
    pub worktree: String,
    pub original_branch: String,
    pub repo: String,
    pub host: String,
    pub added_dirs: String,
}

#[derive(Clone, Debug, Default)]
pub struct AgentSnapshot {
    pub state: String,
    pub mode: String,
    pub sandbox: String,
    pub subagents: String,
    pub tasks: String,
    pub artifacts: String,
    pub pending: String,
    pub confirm: String,
    pub tier: String,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub terminal_width: Option<usize>,
    pub version: String,
    pub cwd: String,
    pub project_dir: String,
    pub session_name: String,
    pub session_id: String,
    pub transcript_path: String,
    pub model: ModelSnapshot,
    pub context: ContextSnapshot,
    pub cache: CacheSnapshot,
    pub cost: CostSnapshot,
    pub limits: LimitsSnapshot,
    pub pull_request: PullRequestSnapshot,
    pub vim_mode: String,
    pub git: GitSnapshot,
    pub agent: AgentSnapshot,
}

fn text(payload: &Value, path: &str) -> String {
    lookup(payload, path).map_or_else(String::new, display)
}

fn number(payload: &Value, path: &str) -> Option<f64> {
    lookup(payload, path).and_then(Value::as_f64)
}

fn first_text(payload: &Value, paths: &[&str]) -> String {
    paths
        .iter()
        .find_map(|path| {
            let value = text(payload, path);
            (!value.is_empty()).then_some(value)
        })
        .unwrap_or_default()
}

fn first_number(payload: &Value, paths: &[&str]) -> Option<f64> {
    paths.iter().find_map(|path| number(payload, path))
}

fn positive_count(payload: &Value, path: &str) -> String {
    lookup(payload, path)
        .and_then(Value::as_u64)
        .filter(|count| *count > 0)
        .map_or_else(String::new, |count| count.to_string())
}

fn strip_effort_suffix(name: &str, effort: &str) -> String {
    if effort.is_empty() {
        return name.to_owned();
    }
    name.strip_suffix(')')
        .and_then(|trimmed| trimmed.rsplit_once(" ("))
        .filter(|(_, label)| {
            label.eq_ignore_ascii_case(effort)
                || (effort == "xhigh" && label.eq_ignore_ascii_case("extra"))
                || (effort == "extra" && label.eq_ignore_ascii_case("xhigh"))
        })
        .map_or_else(|| name.to_owned(), |(prefix, _)| prefix.to_owned())
}

fn env_enabled(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        let trimmed = value.trim();
        !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case("0")
            && !trimmed.eq_ignore_ascii_case("false")
            && !trimmed.eq_ignore_ascii_case("no")
    })
}

fn detect_provider(payload: &Value) -> String {
    let explicit = first_text(
        payload,
        &["model.provider", "provider", "thread.model.provider"],
    );
    if !explicit.is_empty() {
        return explicit;
    }
    if env_enabled("CLAUDE_CODE_USE_BEDROCK") {
        "Bedrock".to_owned()
    } else if env_enabled("CLAUDE_CODE_USE_VERTEX") || env_enabled("GOOGLE_GENAI_USE_VERTEXAI") {
        "Vertex".to_owned()
    } else if env_enabled("CLAUDE_CODE_USE_FOUNDRY") {
        "Foundry".to_owned()
    } else {
        String::new()
    }
}

fn parse_model(payload: &Value) -> ModelSnapshot {
    let raw_effort = first_text(
        payload,
        &[
            "effort.level",
            "model.effort",
            "thread.model.reasoning_level",
        ],
    );
    let effort = if matches!(raw_effort.as_str(), "none" | "off") {
        String::new()
    } else {
        raw_effort
    };
    let raw_name = first_text(
        payload,
        &[
            "model.display_name",
            "thread.model.display_name",
            "thread.model.id",
        ],
    );
    ModelSnapshot {
        id: first_text(payload, &["model.id", "thread.model.id"]),
        name: strip_effort_suffix(&raw_name, &effort),
        provider: detect_provider(payload),
        effort,
        fast: text(payload, "fast_mode"),
        thinking: text(payload, "thinking.enabled"),
        agent: text(payload, "agent.name"),
        output_style: text(payload, "output_style.name"),
    }
}

fn current_usage_tokens(payload: &Value) -> (f64, f64, f64) {
    let pick = |paths: &[&str]| first_number(payload, paths).unwrap_or(0.0);
    (
        pick(&[
            "context_window.current_usage.input_tokens",
            "context_window.session_usage.input_tokens",
            "thread.usage.total.other_input_tokens",
        ]),
        pick(&[
            "context_window.current_usage.cache_creation_input_tokens",
            "context_window.session_usage.cache_creation_input_tokens",
            "thread.usage.total.cache_write_input_tokens",
        ]),
        pick(&[
            "context_window.current_usage.cache_read_input_tokens",
            "context_window.session_usage.cache_read_input_tokens",
            "thread.usage.total.cache_read_input_tokens",
        ]),
    )
}

fn parse_context(payload: &Value) -> ContextSnapshot {
    let window_size = first_number(
        payload,
        &[
            "context_window.context_window_size",
            "thread.usage.context.context_window_size",
        ],
    );
    let used_tokens = first_number(
        payload,
        &[
            "thread.usage.context.used_tokens",
            "context_window.context_tokens",
        ],
    );
    let used_percentage = first_number(
        payload,
        &[
            "context_window.used_percentage",
            "thread.usage.context.used_percentage",
        ],
    )
    .or(match (used_tokens, window_size) {
        (Some(used), Some(size)) if size > 0.0 => Some(used * 100.0 / size),
        _ => None,
    });
    let (current_input, current_cache_creation, current_cache_read) = current_usage_tokens(payload);
    ContextSnapshot {
        used_percentage,
        remaining_percentage: number(payload, "context_window.remaining_percentage")
            .or_else(|| used_percentage.map(|percent| (100.0 - percent).max(0.0))),
        total_input_tokens: first_number(
            payload,
            &[
                "context_window.total_input_tokens",
                "context_window.context_tokens",
                "context_window.session_input_tokens",
                "thread.usage.context.used_tokens",
                "thread.usage.total.total_input_tokens",
            ],
        ),
        total_output_tokens: first_number(
            payload,
            &[
                "context_window.total_output_tokens",
                "context_window.session_output_tokens",
                "thread.usage.total.output_tokens",
            ],
        ),
        window_size,
        auto_compact_threshold_percent: number(
            payload,
            "context_window.auto_compact_threshold_percent",
        ),
        over_200k: text(payload, "exceeds_200k_tokens"),
        current_input,
        current_cache_creation,
        current_cache_read,
    }
}

fn parse_cache(payload: &Value) -> CacheSnapshot {
    CacheSnapshot {
        warm: lookup(payload, "prompt_cache.warm").and_then(Value::as_bool),
        ttl: text(payload, "prompt_cache.ttl"),
        expires_at: number(payload, "prompt_cache.expires_at"),
        hit_ratio: number(payload, "prompt_cache.hit_ratio"),
        requests: text(payload, "prompt_cache.requests"),
        misses: text(payload, "prompt_cache.misses"),
        miss_cause: match lookup(payload, "prompt_cache.last_miss_cause.causes") {
            Some(Value::Array(causes)) => causes.iter().map(display).collect::<Vec<_>>().join(", "),
            _ => String::new(),
        },
        writes: number(payload, "prompt_cache.cache_write_tokens"),
        recache: number(payload, "prompt_cache.recache_tokens_if_cold"),
    }
}

fn parse_cost(payload: &Value) -> CostSnapshot {
    CostSnapshot {
        total_usd: first_number(
            payload,
            &[
                "cost.total_cost_usd",
                "cost.total_usd",
                "thread.usage.cost.total_cost_usd",
            ],
        ),
        duration_ms: number(payload, "cost.total_duration_ms"),
        api_duration_ms: number(payload, "cost.total_api_duration_ms"),
        added: text(payload, "cost.total_lines_added"),
        removed: text(payload, "cost.total_lines_removed"),
    }
}

fn matches_quota_window(bucket_id: &str, prefix: &str, reset_seconds: Option<f64>) -> bool {
    let is_seven =
        bucket_id.contains("weekly") || bucket_id.contains("7d") || bucket_id.contains("seven");
    let is_five =
        bucket_id.contains("5h") || bucket_id.contains("five") || bucket_id.contains("5_hour");
    match prefix {
        "seven" => {
            is_seven || (!is_five && reset_seconds.is_some_and(|seconds| seconds > 86_400.0))
        }
        "five" => {
            is_five
                || (!is_seven
                    && reset_seconds.is_some_and(|seconds| seconds > 0.0 && seconds <= 21_600.0))
        }
        _ => false,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Unix timestamps are well within f64 exact integer range"
)]
pub fn quota_bucket(payload: &Value, model_id: &str, prefix: &str, now: f64) -> LimitWindow {
    let Some(buckets) = lookup(payload, "quota").and_then(Value::as_object) else {
        return LimitWindow::default();
    };
    let lower_model = model_id.to_ascii_lowercase();
    let family = lower_model
        .split(['-', '_', '/', ' '])
        .next()
        .filter(|name| !name.is_empty());
    let mut selected: Option<(bool, f64, Option<f64>)> = None;
    for (bucket_id, entry) in buckets {
        if entry
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let reset_seconds = entry.get("reset_in_seconds").and_then(Value::as_f64);
        let lower = bucket_id.to_ascii_lowercase();
        if !matches_quota_window(&lower, prefix, reset_seconds) {
            continue;
        }
        let Some(used) = entry
            .get("remaining_fraction")
            .and_then(Value::as_f64)
            .map(|fraction| (((1.0 - fraction) * 1e8).round() / 1e6).clamp(0.0, 100.0))
        else {
            continue;
        };
        let resets_at = entry
            .get("reset_time")
            .and_then(Value::as_str)
            .and_then(|timestamp| timestamp.parse::<jiff::Timestamp>().ok())
            .map(|timestamp| timestamp.as_second() as f64)
            .or_else(|| {
                reset_seconds
                    .filter(|seconds| *seconds > 0.0)
                    .map(|seconds| now + seconds)
            });
        let family_match = family.is_some_and(|name| lower.contains(name));
        let better = selected.is_none_or(|(current_match, current_used, _)| {
            (family_match && !current_match)
                || (family_match == current_match && used > current_used)
        });
        if better {
            selected = Some((family_match, used, resets_at));
        }
    }
    selected.map_or_else(LimitWindow::default, |(_, used, resets_at)| LimitWindow {
        used_percentage: Some(used),
        resets_at,
    })
}

fn codex_rate_limits(payload: &Value) -> (LimitWindow, LimitWindow) {
    let Some(snapshots) = lookup(payload, "account.rate_limits").and_then(Value::as_array) else {
        return (LimitWindow::default(), LimitWindow::default());
    };
    let preferred: Vec<&Value> = snapshots
        .iter()
        .filter(|entry| entry.get("limit_id").and_then(Value::as_str) == Some("codex"))
        .collect();
    let pool: Vec<&Value> = if preferred.is_empty() {
        snapshots.iter().collect()
    } else {
        preferred
    };
    let windows: Vec<&Value> = pool
        .iter()
        .flat_map(|entry| [entry.get("primary_limit"), entry.get("secondary_limit")])
        .flatten()
        .filter(|window| window.is_object())
        .collect();
    let has_lengths = windows.iter().any(|window| {
        window
            .get("window_minutes")
            .and_then(Value::as_f64)
            .is_some()
    });
    let find_minutes = |minutes: f64| {
        windows.iter().copied().find(|window| {
            window
                .get("window_minutes")
                .and_then(Value::as_f64)
                .is_some_and(|value| (value - minutes).abs() < 1.0)
        })
    };
    let (five, seven) = if has_lengths {
        (find_minutes(300.0), find_minutes(10_080.0))
    } else {
        let first = pool.first().copied();
        (
            first.and_then(|entry| entry.get("primary_limit")),
            first.and_then(|entry| entry.get("secondary_limit")),
        )
    };
    let convert = |window: Option<&Value>| {
        window.map_or_else(LimitWindow::default, |window| LimitWindow {
            used_percentage: window.get("used_percent").and_then(Value::as_f64),
            resets_at: window
                .get("resets_at")
                .and_then(Value::as_f64)
                .filter(|value| *value > 0.0),
        })
    };
    (convert(five), convert(seven))
}

fn rate_window(payload: &Value, key: &str) -> LimitWindow {
    LimitWindow {
        used_percentage: number(payload, &format!("rate_limits.{key}.used_percentage")),
        resets_at: number(payload, &format!("rate_limits.{key}.resets_at"))
            .filter(|resets_at| *resets_at > 0.0),
    }
}

fn parse_limits(payload: &Value, model_id: &str, now: f64) -> LimitsSnapshot {
    let (codex_five, codex_seven) = codex_rate_limits(payload);
    let resolve = |key: &str, prefix: &str, codex_fallback: LimitWindow| {
        let native = rate_window(payload, key);
        if native.used_percentage.is_some() || native.resets_at.is_some() {
            native
        } else if codex_fallback.used_percentage.is_some() || codex_fallback.resets_at.is_some() {
            codex_fallback
        } else {
            quota_bucket(payload, model_id, prefix, now)
        }
    };
    LimitsSnapshot {
        five_hour: resolve("five_hour", "five", codex_five),
        seven_day: resolve("seven_day", "seven", codex_seven),
        spend: rate_window(payload, "spend_limit"),
        spend_used: number(payload, "rate_limits.spend_limit.used_usd"),
        spend_limit: number(payload, "rate_limits.spend_limit.limit_usd"),
        spend_period: text(payload, "rate_limits.spend_limit.period"),
    }
}

fn parse_git(payload: &Value) -> GitSnapshot {
    let owner = text(payload, "workspace.repo.owner");
    let repository = text(payload, "workspace.repo.name");
    GitSnapshot {
        branch: first_text(
            payload,
            &["worktree.branch", "workspace.branch", "vcs.branch"],
        ),
        worktree: first_text(payload, &["workspace.git_worktree", "worktree.name"]),
        original_branch: text(payload, "worktree.original_branch"),
        repo: if owner.is_empty() || repository.is_empty() {
            String::new()
        } else {
            format!("{owner}/{repository}")
        },
        host: text(payload, "workspace.repo.host"),
        added_dirs: match lookup(payload, "workspace.added_dirs") {
            Some(Value::Array(directories)) if !directories.is_empty() => {
                directories.len().to_string()
            }
            _ => String::new(),
        },
    }
}

fn parse_agent(payload: &Value) -> AgentSnapshot {
    let running_subagents = lookup(payload, "subagents")
        .and_then(Value::as_array)
        .map_or(0, |items| {
            items
                .iter()
                .filter(|item| {
                    item.get("status")
                        .and_then(Value::as_str)
                        .is_none_or(|status| status == "running")
                })
                .count()
        });
    AgentSnapshot {
        state: first_text(payload, &["agent_state", "thread.agent.state"]),
        mode: first_text(payload, &["cycle_mode", "thread.approval.policy"]),
        sandbox: text(payload, "sandbox.enabled"),
        subagents: if running_subagents > 0 {
            running_subagents.to_string()
        } else {
            String::new()
        },
        tasks: positive_count(payload, "task_count"),
        artifacts: positive_count(payload, "artifact_count"),
        pending: positive_count(payload, "pending_input_count"),
        confirm: text(payload, "tool_confirmation_pending"),
        tier: text(payload, "plan_tier"),
    }
}

impl Snapshot {
    pub fn from_value(payload: &Value) -> Self {
        let now = now_seconds();
        let model = parse_model(payload);
        let cwd = first_text(
            payload,
            &["workspace.current_dir", "cwd", "thread.workspace.cwd"],
        );
        let project_dir = first_text(
            payload,
            &[
                "workspace.project_dir",
                "workspace.repo_root",
                "thread.workspace.cwd",
            ],
        );
        Self {
            terminal_width: lookup(payload, "terminal_width")
                .and_then(Value::as_u64)
                .and_then(|width| usize::try_from(width).ok())
                .filter(|width| *width > 0),
            version: first_text(payload, &["version", "app.cli_version"]),
            cwd,
            project_dir,
            session_name: first_text(
                payload,
                &["session_name", "conversation_title", "thread.name"],
            ),
            session_id: first_text(payload, &["session_id", "conversation_id", "thread.id"]),
            transcript_path: text(payload, "transcript_path"),
            limits: parse_limits(payload, &model.id, now),
            model,
            context: parse_context(payload),
            cache: parse_cache(payload),
            cost: parse_cost(payload),
            pull_request: PullRequestSnapshot {
                number: text(payload, "pr.number"),
                kind: text(payload, "pr.kind"),
                url: text(payload, "pr.url"),
                state: text(payload, "pr.review_state"),
            },
            vim_mode: text(payload, "vim.mode"),
            git: parse_git(payload),
            agent: parse_agent(payload),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn detects_and_normalizes_all_four_harnesses() {
        let claude = json!({
            "model": { "id": "claude-opus-5", "display_name": "Opus 5 (high)" },
            "effort": { "level": "high" }
        });
        assert_eq!(Client::detect(&claude), Client::Claude, "detects claude");
        let parsed = Snapshot::from_value(&claude);
        assert_eq!(
            (parsed.model.name.as_str(), parsed.model.effort.as_str()),
            ("Opus 5", "high"),
            "strips duplicate effort suffix from model display name"
        );

        let codex = json!({
            "thread": {
                "id": "t1",
                "name": "Ship it",
                "model": { "id": "gpt-6", "reasoning_level": "none" },
                "workspace": { "cwd": "/tmp" },
                "usage": { "context": { "context_window_size": 200_000, "used_tokens": 50_000 } }
            },
            "account": {
                "rate_limits": [{
                    "limit_id": "codex",
                    "primary_limit": { "used_percent": 30, "window_minutes": 300 },
                    "secondary_limit": { "used_percent": 65, "window_minutes": 10_080 }
                }]
            }
        });
        assert_eq!(Client::detect(&codex), Client::Codex, "detects codex");
        let parsed = Snapshot::from_value(&codex);
        assert_eq!(
            (
                parsed.model.effort.as_str(),
                parsed.context.used_percentage,
                parsed.limits.five_hour.used_percentage,
                parsed.limits.seven_day.used_percentage,
            ),
            ("", Some(25.0), Some(30.0), Some(65.0)),
            "normalizes codex reasoning none, context percentage, and rate limit windows"
        );

        let pi = json!({ "product": "pi", "cwd": "/tmp", "vcs": { "branch": "main" } });
        assert_eq!(Client::detect(&pi), Client::Pi, "detects pi");
        assert_eq!(
            Snapshot::from_value(&pi).git.branch,
            "main",
            "reads pi branch"
        );

        let antigravity = json!({ "conversation_id": "c1", "subagents": [{ "status": "running" }, { "status": "done" }] });
        assert_eq!(
            Client::detect(&antigravity),
            Client::Antigravity,
            "detects antigravity"
        );
        assert_eq!(
            Snapshot::from_value(&antigravity).agent.subagents,
            "1",
            "counts only running subagents"
        );
    }

    #[test]
    fn detects_and_normalizes_grok_status_line() {
        let grok = json!({
            "schema_version": 1,
            "cwd": "/tmp/repo",
            "model": { "id": "grok-4", "display_name": "Grok 4" },
            "workspace": {
                "current_dir": "/tmp/repo",
                "branch": "feat/grok",
                "repo": { "host": "github.com", "owner": "xai-org", "name": "grok-build" }
            },
            "context_window": {
                "context_window_size": 200_000,
                "context_tokens": 50_000,
                "auto_compact_threshold_percent": 85,
                "session_usage": { "input_tokens": 20, "output_tokens": 10, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 80 }
            }
        });
        assert_eq!(Client::detect(&grok), Client::Grok, "detects grok");
        let parsed = Snapshot::from_value(&grok);
        assert_eq!(
            (
                parsed.git.branch.as_str(),
                parsed.git.repo.as_str(),
                parsed.context.used_percentage,
                parsed.context.auto_compact_threshold_percent,
                parsed.context.current_cache_read,
            ),
            (
                "feat/grok",
                "xai-org/grok-build",
                Some(25.0),
                Some(85.0),
                80.0
            ),
            "normalizes grok status line context fields"
        );
    }
}
