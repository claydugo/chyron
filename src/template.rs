use crate::segments::{compact_duration, display, lookup};
use crate::style::{ColorDepth, Palette, Style, StyleSpec, parse_spec};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    Shown,
    Present,
    Absent,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Fill {
    variables: usize,
    filled: usize,
    guard_failed: bool,
}

impl Fill {
    pub const fn visible(self) -> bool {
        !self.guard_failed && (self.variables == 0 || self.filled > 0)
    }
}

impl std::ops::AddAssign for Fill {
    fn add_assign(&mut self, other: Self) {
        self.variables += other.variables;
        self.filled += other.filled;
        self.guard_failed |= other.guard_failed;
    }
}

pub struct Unknown {
    pub name: String,
    pub segment: String,
    pub hint: String,
}

#[derive(Clone, Debug)]
pub enum Node {
    Text(String),
    Variable {
        name: String,
        guard: Guard,
        filters: Vec<Filter>,
    },
    Styled(Vec<Self>, StyleSpec),
    Optional(Vec<Self>),
}

#[derive(Clone, Debug)]
pub enum Filter {
    Human,
    Duration { milliseconds: bool },
    Round(usize),
    Percent,
    Upper,
    Lower,
    Cut(usize),
    Pad(usize),
    LeftPad(usize),
    Minimum(f64),
    Maximum(f64),
    Or(String),
    Equal(String),
    NotEqual(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

pub struct Scope<'a> {
    pub variables: &'a BTreeMap<String, String>,
    pub payload: &'a Value,
    pub levels: &'a [(f64, Style)],
    pub cases: &'a BTreeMap<String, Style>,
    pub segment: &'a str,
    pub unknown: Option<&'a RefCell<Vec<Unknown>>>,
}

impl Scope<'_> {
    fn record(&self, name: &str) {
        if let Some(unknown) = self.unknown {
            unknown.borrow_mut().push(Unknown {
                name: name.to_owned(),
                segment: self.segment.to_owned(),
                hint: crate::config::hint(name, self.variables.keys().map(String::as_str)),
            });
        }
    }

    pub fn lookup(&self, name: &str) -> String {
        let value = match (name.strip_prefix('.'), name.strip_prefix("env.")) {
            (Some(path), _) => lookup(self.payload, path).map_or_else(
                || {
                    self.record(name);
                    String::new()
                },
                display,
            ),
            (None, Some(variable)) => std::env::var(variable).unwrap_or_default(),
            (None, None) => self.variables.get(name).cloned().unwrap_or_else(|| {
                self.record(name);
                String::new()
            }),
        };
        if value.contains(char::is_control) {
            value
                .chars()
                .filter(|character| !character.is_control())
                .collect()
        } else {
            value
        }
    }
}

pub fn parse(source: &str, palette: &Palette) -> Result<Vec<Node>, String> {
    let characters: Vec<char> = source.chars().collect();
    let mut position = 0;
    parse_sequence(&characters, &mut position, None, palette)
        .map_err(|error| format!("{error} in format \"{source}\""))
}

fn flush(text: &mut String, nodes: &mut Vec<Node>) {
    if !text.is_empty() {
        nodes.push(Node::Text(std::mem::take(text)));
    }
}

fn closing(characters: &[char], start: usize, target: char, error: &str) -> Result<usize, String> {
    characters
        .get(start..)
        .and_then(|rest| rest.iter().position(|candidate| *candidate == target))
        .map(|length| start + length)
        .ok_or_else(|| error.to_owned())
}

fn parse_variable(characters: &[char], position: &mut usize) -> Result<Node, String> {
    let start = *position + 1;
    let end = closing(characters, start, '}', "missing '}'")?;
    let inner: String = characters[start..end].iter().collect();
    let inner = inner.trim();
    let mut parts = inner.split('|');
    let first = parts.next().unwrap_or_default().trim();
    let (guard, name) = [('?', Guard::Present), ('!', Guard::Absent)]
        .into_iter()
        .find_map(|(prefix, guard)| Some((guard, first.strip_prefix(prefix)?.trim())))
        .unwrap_or((Guard::Shown, first));
    if name.is_empty() {
        return Err("empty variable '{}'".to_owned());
    }
    let filters = parts.map(parse_filter).collect::<Result<Vec<_>, _>>()?;
    *position = end + 1;
    Ok(Node::Variable {
        name: name.to_owned(),
        guard,
        filters,
    })
}

fn parse_filter(source: &str) -> Result<Filter, String> {
    let (name, argument) = source
        .split_once(':')
        .map_or((source.trim(), None), |(name, argument)| {
            (name.trim(), Some(argument))
        });
    let count = || {
        argument
            .and_then(|value| value.trim().parse::<usize>().ok())
            .ok_or_else(|| format!("filter '{name}' needs a whole number, as in {name}:8"))
    };
    let number = || {
        argument
            .and_then(|value| value.trim().parse::<f64>().ok())
            .ok_or_else(|| format!("filter '{name}' needs a number, as in {name}:50"))
    };
    match name {
        "human" => Ok(Filter::Human),
        "duration" => Ok(Filter::Duration {
            milliseconds: argument.is_some_and(|unit| unit.trim() == "ms"),
        }),
        "round" => Ok(Filter::Round(argument.map_or(Ok(0), |_| count())?)),
        "percent" => Ok(Filter::Percent),
        "upper" => Ok(Filter::Upper),
        "lower" => Ok(Filter::Lower),
        "cut" => count().map(Filter::Cut),
        "pad" => count().map(Filter::Pad),
        "lpad" => count().map(Filter::LeftPad),
        "min" => number().map(Filter::Minimum),
        "max" => number().map(Filter::Maximum),
        "or" => Ok(Filter::Or(argument.unwrap_or_default().to_owned())),
        "eq" => Ok(Filter::Equal(argument.unwrap_or_default().to_owned())),
        "ne" => Ok(Filter::NotEqual(argument.unwrap_or_default().to_owned())),
        other => Err(format!(
            "unknown filter '{other}' (human, duration, round, percent, upper, lower, cut, pad, lpad, min, max, or, eq, ne)"
        )),
    }
}

fn human(value: f64) -> String {
    let magnitude = value.abs();
    let (scaled, suffix) = if magnitude >= 1e9 {
        (value / 1e9, "G")
    } else if magnitude >= 1e6 {
        (value / 1e6, "M")
    } else if magnitude >= 1e3 {
        (value / 1e3, "k")
    } else {
        (value, "")
    };
    if suffix.is_empty() || scaled.abs() >= 10.0 {
        format!("{scaled:.0}{suffix}")
    } else {
        let rounded = format!("{scaled:.1}");
        format!("{}{suffix}", rounded.trim_end_matches(".0"))
    }
}

fn apply(value: String, filter: &Filter) -> String {
    let number = value.trim().parse::<f64>().ok();
    match filter {
        Filter::Or(fallback) if value.is_empty() => fallback.clone(),
        Filter::Equal(expected) if value != *expected => String::new(),
        Filter::NotEqual(unwanted) if value == *unwanted => String::new(),
        _ if value.is_empty() => value,
        Filter::Human => number.map_or(value, human),
        Filter::Duration { milliseconds } => number.map_or(value, |number| {
            compact_duration(if *milliseconds {
                number / 1000.0
            } else {
                number
            })
        }),
        Filter::Round(places) => number.map_or(value, |number| format!("{number:.places$}")),
        Filter::Percent => number.map_or(value, |number| format!("{:.0}", number * 100.0)),
        Filter::Upper => value.to_uppercase(),
        Filter::Lower => value.to_lowercase(),
        Filter::Cut(0) => String::new(),
        Filter::Cut(columns) if value.width() > *columns => {
            let mut cut = String::new();
            let mut used = 0;
            for character in value.chars() {
                let width = character.width().unwrap_or(0);
                if used + width + 1 > *columns {
                    break;
                }
                used += width;
                cut.push(character);
            }
            cut.push('…');
            cut
        }
        Filter::Pad(columns) => {
            let mut padded = " ".repeat(columns.saturating_sub(value.width()));
            padded.insert_str(0, &value);
            padded
        }
        Filter::LeftPad(columns) => {
            let mut padded = " ".repeat(columns.saturating_sub(value.width()));
            padded.push_str(&value);
            padded
        }
        Filter::Minimum(limit) if number.is_some_and(|number| number < *limit) => String::new(),
        Filter::Maximum(limit) if number.is_some_and(|number| number > *limit) => String::new(),
        _ => value,
    }
}

fn parse_styled(
    characters: &[char],
    position: &mut usize,
    palette: &Palette,
) -> Result<Node, String> {
    *position += 1;
    let children = parse_sequence(characters, position, Some(']'), palette)?;
    if characters.get(*position) != Some(&'(') {
        return Err("expected '(style)' after ']'".to_owned());
    }
    let start = *position + 1;
    let end = closing(characters, start, ')', "missing ')' after style")?;
    let source: String = characters[start..end].iter().collect();
    *position = end + 1;
    Ok(Node::Styled(children, parse_spec(&source, palette)?))
}

fn parse_sequence(
    characters: &[char],
    position: &mut usize,
    terminator: Option<char>,
    palette: &Palette,
) -> Result<Vec<Node>, String> {
    let mut nodes = Vec::new();
    let mut text = String::new();
    while let Some(&character) = characters.get(*position) {
        if Some(character) == terminator {
            *position += 1;
            flush(&mut text, &mut nodes);
            return Ok(nodes);
        }
        match character {
            '\\' => {
                let escaped = characters.get(*position + 1).ok_or("trailing backslash")?;
                text.push(*escaped);
                *position += 2;
            }
            '{' => {
                flush(&mut text, &mut nodes);
                nodes.push(parse_variable(characters, position)?);
            }
            '[' => {
                flush(&mut text, &mut nodes);
                nodes.push(parse_styled(characters, position, palette)?);
            }
            '(' => {
                flush(&mut text, &mut nodes);
                *position += 1;
                nodes.push(Node::Optional(parse_sequence(
                    characters,
                    position,
                    Some(')'),
                    palette,
                )?));
            }
            ']' | ')' | '}' => {
                return Err(format!(
                    "unmatched '{character}' at column {} (write \\{character} for the character)",
                    *position + 1
                ));
            }
            _ => {
                text.push(character);
                *position += 1;
            }
        }
    }
    if let Some(terminator) = terminator {
        return Err(format!("missing '{terminator}'"));
    }
    flush(&mut text, &mut nodes);
    Ok(nodes)
}

pub fn render(nodes: &[Node], scope: &Scope, style: Style, spans: &mut Vec<Span>) -> Fill {
    let mut fill = Fill::default();
    for node in nodes {
        match node {
            Node::Text(text) => push(spans, text, style),
            Node::Variable {
                name,
                guard,
                filters,
            } => {
                let value = filters.iter().fold(scope.lookup(name), apply);
                match guard {
                    Guard::Present => fill.guard_failed |= value.is_empty(),
                    Guard::Absent => fill.guard_failed |= !value.is_empty(),
                    Guard::Shown => {
                        fill.variables += 1;
                        if !value.is_empty() {
                            fill.filled += 1;
                            push(spans, &value, style);
                        }
                    }
                }
            }
            Node::Styled(children, spec) => {
                fill += render(children, scope, style.over(spec.resolve(scope)), spans);
            }
            Node::Optional(children) => {
                let mut inner = Vec::new();
                let inner_fill = render(children, scope, style, &mut inner);
                if inner_fill.visible() {
                    fill.variables += inner_fill.variables;
                    fill.filled += inner_fill.filled;
                    for span in inner {
                        push(spans, &span.text, span.style);
                    }
                }
            }
        }
    }
    fill
}

fn push(spans: &mut Vec<Span>, text: &str, style: Style) {
    if text.is_empty() {
        return;
    }
    match spans.last_mut() {
        Some(last) if last.style == style => last.text.push_str(text),
        _ => spans.push(Span {
            text: text.to_owned(),
            style,
        }),
    }
}

pub fn to_ansi(spans: &[Span], depth: ColorDepth) -> String {
    let mut output = String::new();
    for span in spans {
        let codes = span.style.sgr(depth);
        if codes.is_empty() {
            output.push_str(&span.text);
        } else {
            let _ = write!(output, "\x1b[{codes}m{}\x1b[0m", span.text);
        }
    }
    output
}

pub fn width(spans: &[Span]) -> usize {
    spans.iter().map(|span| span.text.width()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn template_filters_guards_and_errors() {
        let palette = Palette::new();
        let variables = BTreeMap::from([
            ("tokens".to_owned(), "118400".to_owned()),
            ("ratio".to_owned(), "0.954".to_owned()),
            ("title".to_owned(), "hello\x1b[31mworld".to_owned()),
            ("flag".to_owned(), "1".to_owned()),
            ("empty".to_owned(), String::new()),
        ]);
        let unknown = RefCell::new(Vec::new());
        let scope = Scope {
            variables: &variables,
            payload: &json!({ "nested": { "items": ["first"] } }),
            levels: &[],
            cases: &BTreeMap::new(),
            segment: "demo",
            unknown: Some(&unknown),
        };
        let parsed = parse(
            "{tokens|human} {ratio|percent}% {title|cut:8} {empty|or:fallback} {.nested.items.0}( {?flag}ok)( {!flag}hidden) {toknes}",
            &palette,
        );
        assert!(parsed.is_ok(), "valid format string must parse");
        if let Ok(nodes) = parsed {
            let mut spans = Vec::new();
            let fill = render(&nodes, &scope, Style::default(), &mut spans);
            assert!(fill.visible(), "filled template must be visible");
            assert_eq!(
                spans[0].text, "118k 95% hello[3… fallback first ok ",
                "filters, control stripping, JSON path, and guards must render cleanly"
            );
        }
        let recorded = unknown.borrow();
        assert_eq!(recorded.len(), 1, "misspelled variable must be recorded");
        assert!(
            recorded[0].hint.contains("tokens"),
            "typo hint should suggest close variable name: {}",
            recorded[0].hint
        );
        for bad in ["{unclosed", "oops]", "[text]", "{x|bogus}", "{x|cut:abc}"] {
            assert!(
                parse(bad, &palette).is_err(),
                "malformed format '{bad}' must return an error"
            );
        }
    }
}
