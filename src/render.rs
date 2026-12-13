use crate::command::{self, Outputs};
use crate::config::{Config, LevelConfig};
use crate::segments;
use crate::snapshot::Snapshot;
use crate::style::{self, ColorDepth, Palette, Style};
use crate::template::{self, Scope, Span, Unknown};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;

struct Rendered {
    priority: i64,
    urgent: bool,
    spans: Vec<Span>,
    shorter: Vec<Vec<Span>>,
    link: String,
    right: bool,
}

fn levels(configs: &[LevelConfig], palette: &Palette) -> Result<Vec<(f64, Style)>, String> {
    let mut levels = configs
        .iter()
        .map(|level| Ok((level.at, style::parse_fixed(&level.style, palette)?)))
        .collect::<Result<Vec<_>, String>>()?;
    levels.sort_by(|left, right| left.0.total_cmp(&right.0));
    Ok(levels)
}

struct RenderContext<'a> {
    config: &'a Config,
    snapshot: &'a Snapshot,
    payload: &'a Value,
    outputs: &'a Outputs<'a>,
    global_levels: &'a [(f64, Style)],
    unknown: Option<&'a RefCell<Vec<Unknown>>>,
}

fn segment_cases(
    name: &str,
    cases: &BTreeMap<String, String>,
    palette: &Palette,
) -> Result<BTreeMap<String, Style>, String> {
    cases
        .iter()
        .map(|(value, source)| Ok((value.clone(), style::parse_fixed(source, palette)?)))
        .collect::<Result<BTreeMap<_, _>, String>>()
        .map_err(|error| format!("segment '{name}': {error}"))
}

fn render_segment(name: &str, context: &RenderContext<'_>) -> Result<Option<Rendered>, String> {
    let config = context.config;
    let segment = config.segment(name)?;
    let kind = segment.kind.as_deref().unwrap_or(name);
    let variables = segments::variables(
        kind,
        name,
        segment,
        config,
        (context.snapshot, context.outputs),
    )?;
    let segment_levels = match &segment.levels {
        Some(configs) => levels(configs, &config.palette)?,
        None => context.global_levels.to_vec(),
    };
    let cases = segment_cases(name, &segment.cases, &config.palette)?;
    let scope = Scope {
        variables: &variables,
        payload: context.payload,
        levels: &segment_levels,
        cases: &cases,
        segment: name,
        unknown: context.unknown,
    };
    let base = match &segment.style {
        Some(source) => style::parse_spec(source, &config.palette)
            .map_err(|error| format!("segment '{name}': {error}"))?
            .resolve(&scope),
        None => Style::default(),
    };
    let form = |source: &str| {
        render_form(source, &scope, base, &config.palette)
            .map_err(|error| format!("segment '{name}': {error}"))
    };
    let Some(spans) = form(segment.format.as_deref().unwrap_or(""))? else {
        return Ok(None);
    };
    let mut shorter = Vec::new();
    for source in segment.shorter.iter().rev() {
        shorter.extend(form(source)?);
    }
    let link = match &segment.link {
        Some(source) => render_link(source, &scope, &config.palette)
            .map_err(|error| format!("segment '{name}' link: {error}"))?,
        None => String::new(),
    };
    let urgent = segment
        .urgent
        .as_deref()
        .map(form)
        .transpose()?
        .flatten()
        .is_some();
    Ok(Some(Rendered {
        priority: segment.priority.unwrap_or(50),
        urgent,
        spans,
        shorter,
        link,
        right: false,
    }))
}

fn render_form(
    source: &str,
    scope: &Scope,
    base: Style,
    palette: &Palette,
) -> Result<Option<Vec<Span>>, String> {
    let nodes = template::parse(source, palette)?;
    let mut spans = Vec::new();
    let fill = template::render(&nodes, scope, base, &mut spans);
    Ok((fill.visible() && !spans.is_empty()).then_some(spans))
}

fn render_link(source: &str, scope: &Scope, palette: &Palette) -> Result<String, String> {
    let mut link_spans = Vec::new();
    template::render(
        &template::parse(source, palette)?,
        scope,
        Style::default(),
        &mut link_spans,
    );
    let mut link = String::new();
    for character in link_spans.iter().flat_map(|span| span.text.chars()) {
        if character == ' ' {
            link.push_str("%20");
        } else {
            link.push(character);
        }
    }
    Ok(link)
}

fn trailing_powerline_width(segments: &[Rendered], powerline: Option<&str>) -> usize {
    match powerline {
        Some(glyph)
            if segments
                .last()
                .and_then(|segment| segment.spans.last())
                .and_then(|span| span.style.background)
                .is_some() =>
        {
            unicode_width::UnicodeWidthStr::width(glyph)
        }
        _ => 0,
    }
}

fn fit(
    rendered: &mut Vec<Rendered>,
    limit: usize,
    separator_width: usize,
    powerline: Option<&str>,
) {
    while rendered.len() > 1 {
        let right_count = rendered.iter().filter(|segment| segment.right).count();
        let left_count = rendered.len() - right_count;
        let gap = usize::from(left_count > 0 && right_count > 0) * 2;
        let left_trailing = trailing_powerline_width(&rendered[..left_count], powerline);
        let right_trailing = trailing_powerline_width(&rendered[left_count..], powerline);
        let total = rendered
            .iter()
            .map(|segment| template::width(&segment.spans))
            .sum::<usize>()
            + separator_width * (left_count.saturating_sub(1) + right_count.saturating_sub(1))
            + gap
            + left_trailing
            + right_trailing;
        if total <= limit {
            break;
        }
        let lowest = |candidate: fn(&Rendered) -> bool| {
            rendered
                .iter()
                .enumerate()
                .filter(|(_, segment)| candidate(segment))
                .min_by_key(|(index, segment)| {
                    (segment.urgent, segment.priority, std::cmp::Reverse(*index))
                })
                .map(|(index, _)| index)
        };
        if let Some(index) = lowest(|segment| !segment.shorter.is_empty()) {
            if let Some(spans) = rendered[index].shorter.pop() {
                rendered[index].spans = spans;
            }
        } else if let Some(index) = lowest(|_| true) {
            rendered.remove(index);
        }
    }
}

pub struct RenderedLine {
    pub left: Vec<Span>,
    pub right: Vec<Span>,
}

struct Layout {
    columns: Option<usize>,
    separator: Vec<Span>,
    separator_width: usize,
    rows: Vec<(Vec<Rendered>, Vec<Rendered>)>,
}

fn render_separator(context: &RenderContext<'_>) -> Result<Vec<Span>, String> {
    let no_variables = BTreeMap::new();
    let no_cases = BTreeMap::new();
    let scope = Scope {
        variables: &no_variables,
        payload: context.payload,
        levels: context.global_levels,
        cases: &no_cases,
        segment: "",
        unknown: context.unknown,
    };
    let mut separator = Vec::new();
    template::render(
        &template::parse(&context.config.separator, &context.config.palette)
            .map_err(|error| format!("separator: {error}"))?,
        &scope,
        Style::default(),
        &mut separator,
    );
    Ok(separator)
}

fn layout(
    config: &Config,
    payload: &Value,
    columns: Option<usize>,
    unknown: Option<&RefCell<Vec<Unknown>>>,
) -> Result<Layout, String> {
    let snapshot = Snapshot::from_value(payload);
    let columns = columns.or(snapshot.terminal_width);
    let global_levels = levels(&config.levels, &config.palette)?;
    let outputs = command::outputs(config, &snapshot.cwd, payload);
    let context = RenderContext {
        config,
        snapshot: &snapshot,
        payload,
        outputs: &outputs,
        global_levels: &global_levels,
        unknown,
    };
    let separator = render_separator(&context)?;
    let powerline = config.powerline.as_deref();
    let separator_width = powerline.map_or_else(
        || template::width(&separator),
        unicode_width::UnicodeWidthStr::width,
    );
    let mut rows = Vec::new();
    for line in &config.lines {
        let mut rendered = Vec::new();
        let mut right = false;
        for name in line {
            if name == "fill" {
                right = true;
            } else if let Some(mut segment) = render_segment(name, &context)? {
                segment.right = right;
                rendered.push(segment);
            }
        }
        if let Some(columns) = columns {
            fit(
                &mut rendered,
                columns.saturating_sub(config.reserve_columns),
                separator_width,
                powerline,
            );
        }
        let (right_segments, left_segments): (Vec<Rendered>, Vec<Rendered>) =
            rendered.into_iter().partition(|segment| segment.right);
        if !left_segments.is_empty() || !right_segments.is_empty() {
            rows.push((left_segments, right_segments));
        }
    }
    Ok(Layout {
        columns,
        separator,
        separator_width,
        rows,
    })
}

fn powerline_transition(segment: &Rendered, next: Option<&Rendered>, glyph: &str) -> Option<Span> {
    let left = segment.spans.last().and_then(|span| span.style.background);
    let right = next
        .and_then(|next| next.spans.first())
        .and_then(|span| span.style.background);
    if left.is_some() || (next.is_some() && right.is_some()) {
        Some(Span {
            text: glyph.to_owned(),
            style: Style {
                foreground: left,
                background: right,
                ..Style::default()
            },
        })
    } else if next.is_some() {
        Some(Span {
            text: " ".to_owned(),
            style: Style::default(),
        })
    } else {
        None
    }
}

pub fn render_lines(
    config: &Config,
    payload: &Value,
    columns: Option<usize>,
    unknown: Option<&RefCell<Vec<Unknown>>>,
) -> Result<Vec<RenderedLine>, String> {
    let computed = layout(config, payload, columns, unknown)?;
    let powerline = config.powerline.as_deref();
    Ok(computed
        .rows
        .into_iter()
        .map(|(left_segments, right_segments)| RenderedLine {
            left: join_spans(&left_segments, powerline, &computed.separator),
            right: join_spans(&right_segments, powerline, &computed.separator),
        })
        .collect())
}

fn join_spans(rendered: &[Rendered], powerline: Option<&str>, separator: &[Span]) -> Vec<Span> {
    let mut spans = Vec::new();
    for (index, segment) in rendered.iter().enumerate() {
        spans.extend(segment.spans.iter().cloned());
        let next = rendered.get(index + 1);
        match powerline {
            Some(glyph) => {
                if let Some(transition) = powerline_transition(segment, next, glyph) {
                    spans.push(transition);
                }
            }
            None if next.is_some() => spans.extend(separator.iter().cloned()),
            None => {}
        }
    }
    spans
}

pub fn render(
    config: &Config,
    payload: &Value,
    columns: Option<usize>,
    unknown: Option<&RefCell<Vec<Unknown>>>,
) -> Result<String, String> {
    let depth = style::ColorDepth::detect(&config.color_depth)?;
    let computed = layout(config, payload, columns, unknown)?;
    let separator_text = template::to_ansi(&computed.separator, depth);
    let lines: Vec<String> = computed
        .rows
        .into_iter()
        .map(|row| {
            compose(
                &row,
                config,
                computed.columns,
                (&separator_text, computed.separator_width),
                depth,
            )
        })
        .filter(|text| !text.is_empty())
        .collect();
    Ok(lines.join("\n"))
}

fn join(
    rendered: &[Rendered],
    powerline: Option<&str>,
    (separator, separator_width): (&str, usize),
    depth: ColorDepth,
) -> (String, usize) {
    let mut output = String::new();
    let mut width = 0;
    for (index, segment) in rendered.iter().enumerate() {
        width += template::width(&segment.spans);
        let body = template::to_ansi(&segment.spans, depth);
        if segment.link.is_empty() {
            output.push_str(&body);
        } else {
            let _ = write!(output, "\x1b]8;;{}\x1b\\{body}\x1b]8;;\x1b\\", segment.link);
        }
        let next = rendered.get(index + 1);
        match powerline {
            Some(glyph) => {
                if let Some(transition) = powerline_transition(segment, next, glyph) {
                    width += unicode_width::UnicodeWidthStr::width(transition.text.as_str());
                    output.push_str(&template::to_ansi(&[transition], depth));
                }
            }
            None if next.is_some() => {
                output.push_str(separator);
                width += separator_width;
            }
            None => {}
        }
    }
    (output, width)
}

fn compose(
    (left_segments, right_segments): &(Vec<Rendered>, Vec<Rendered>),
    config: &Config,
    columns: Option<usize>,
    separator: (&str, usize),
    depth: ColorDepth,
) -> String {
    let powerline = config.powerline.as_deref();
    let (mut text, left_width) = join(left_segments, powerline, separator, depth);
    let (right_text, right_width) = join(right_segments, powerline, separator, depth);
    if !right_text.is_empty() {
        let used = left_width + right_width;
        let available = columns.map_or(0, |columns| columns.saturating_sub(config.reserve_columns));
        let minimum = usize::from(!text.is_empty()) * 2;
        text.push_str(&" ".repeat(available.saturating_sub(used).max(minimum)));
        text.push_str(&right_text);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{self, Source};

    fn contrast(left: (u8, u8, u8), right: (u8, u8, u8)) -> f64 {
        let luminance = |(red, green, blue): (u8, u8, u8)| {
            [(red, 0.2126), (green, 0.7152), (blue, 0.0722)]
                .iter()
                .map(|(channel, weight)| {
                    let value = f64::from(*channel) / 255.0;
                    weight
                        * if value <= 0.04045 {
                            value / 12.92
                        } else {
                            ((value + 0.055) / 1.055).powf(2.4)
                        }
                })
                .sum::<f64>()
        };
        let (left, right) = (luminance(left), luminance(right));
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
    }

    fn unreadable(source: Source, payload: &Value) -> Result<Vec<String>, String> {
        let mut config = config::load(source)?;
        for segment in config.segments.values_mut() {
            segment.command = segment.command.as_ref().map(|_| "echo 99".to_owned());
            segment.cache_seconds = None;
        }
        let paper = style::parse_fixed("paper", &config.palette)?.foreground;
        let mut failures = Vec::new();
        for line in render_lines(&config, payload, None, None)? {
            for span in line.left.iter().chain(&line.right) {
                let (foreground, background) = if span.style.reverse {
                    (span.style.background.or(paper), span.style.foreground)
                } else {
                    (span.style.foreground, span.style.background.or(paper))
                };
                let (Some(foreground), Some(background)) = (foreground, background) else {
                    continue;
                };
                let named = |color| matches!(color, style::Color::Ansi(_));
                let ratio = contrast(foreground.rgb(), background.rgb());
                if span.text.contains(char::is_alphanumeric)
                    && !named(foreground)
                    && !named(background)
                    && ratio < 4.5
                {
                    failures.push(format!("{source:?} '{}' {ratio:.2}", span.text));
                }
            }
        }
        Ok(failures)
    }

    #[test]
    fn every_theme_is_readable_in_every_color_scheme() -> Result<(), String> {
        let sample: Value = serde_json::from_str(include_str!("../config/sample.json"))
            .map_err(|error| error.to_string())?;
        let mut busy = sample.clone();
        for (pointer, value) in [
            ("/context_window/used_percentage", Value::from(91)),
            ("/context_window/remaining_percentage", Value::from(9)),
            ("/rate_limits/five_hour/used_percentage", Value::from(92)),
            ("/rate_limits/seven_day/used_percentage", Value::from(60)),
            ("/prompt_cache/warm", Value::from(false)),
            ("/pr/review_state", Value::from("changes_requested")),
        ] {
            *busy
                .pointer_mut(pointer)
                .ok_or_else(|| format!("the sample has no {pointer}"))? = value;
        }
        let mut failures = Vec::new();
        for (theme, _) in config::THEMES {
            for colors in
                std::iter::once(None).chain(config::COLORS.iter().map(|(name, _)| Some(*name)))
            {
                for payload in [&sample, &busy] {
                    let source = Source {
                        path: None,
                        theme: Some(theme),
                        colors,
                    };
                    failures.extend(unreadable(source, payload)?);
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }

    #[test]
    fn width_fitting_shrinks_before_dropping_and_respects_urgency() {
        let span = |text: &str| {
            vec![Span {
                text: text.to_owned(),
                style: Style::default(),
            }]
        };
        let mut segments = vec![
            Rendered {
                priority: 90,
                urgent: false,
                spans: span("alpha-long"),
                shorter: vec![span("a")],
                link: String::new(),
                right: false,
            },
            Rendered {
                priority: 10,
                urgent: true,
                spans: span("ALERT"),
                shorter: Vec::new(),
                link: String::new(),
                right: false,
            },
            Rendered {
                priority: 50,
                urgent: false,
                spans: span("middle-long"),
                shorter: vec![span("mid")],
                link: String::new(),
                right: true,
            },
        ];
        fit(&mut segments, 21, 1, None);
        let texts: Vec<&str> = segments
            .iter()
            .map(|segment| segment.spans[0].text.as_str())
            .collect();
        assert_eq!(
            texts,
            vec!["alpha-long", "ALERT", "mid"],
            "lower-priority non-urgent segment should shrink before dropping"
        );
        fit(&mut segments, 8, 1, None);
        let texts: Vec<&str> = segments
            .iter()
            .map(|segment| segment.spans[0].text.as_str())
            .collect();
        assert_eq!(
            texts,
            vec!["a", "ALERT"],
            "urgent segment must outrank non-urgent segments when dropping"
        );
    }
}
