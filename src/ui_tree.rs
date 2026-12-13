use crate::render::RenderedLine;
use crate::style::{Color, Style};
use crate::template::Span;
use serde_json::{Map, Value, json};

const MAX_NODES: usize = 256;
const MAX_JSON_BYTES: usize = 64 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024;
const MAX_DEPTH: usize = 16;

fn flatten_line(line: &RenderedLine) -> Vec<Span> {
    let mut spans = line.left.clone();
    if !line.right.is_empty() {
        if !spans.is_empty() {
            spans.push(Span {
                text: "  ".to_owned(),
                style: Style::default(),
            });
        }
        spans.extend(line.right.iter().cloned());
    }
    spans
}

fn preserve_gaps(text: &str, all_spaces: bool) -> String {
    if all_spaces {
        return text.replace(' ', "\u{a0}");
    }
    if !text.contains("  ") && !text.starts_with(' ') && !text.ends_with(' ') {
        return text.to_owned();
    }
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut previous_space = true;
    while let Some(character) = characters.next() {
        if character == ' ' {
            let next_space = characters.peek().is_none_or(|next| *next == ' ');
            if previous_space || next_space {
                output.push('\u{a0}');
            } else {
                output.push(' ');
            }
            previous_space = true;
        } else {
            output.push(character);
            previous_space = false;
        }
    }
    output
}

fn effective_colors(style: Style, use_color: bool) -> (Option<String>, Option<String>) {
    if !use_color {
        return (None, None);
    }
    let (foreground, background) = if style.reverse {
        (style.background, style.foreground)
    } else {
        (style.foreground, style.background)
    };
    let foreground_name = foreground
        .map(Color::codex_name)
        .or_else(|| style.dim.then(|| "#808080".to_owned()));
    let background_name = background.map(Color::codex_name);
    (foreground_name, background_name)
}

fn span_node(span: &Span, use_color: bool, all_spaces: bool) -> Value {
    let text = preserve_gaps(&span.text, all_spaces);
    let (foreground, _) = effective_colors(span.style, use_color);
    let mut props = Map::new();
    if let Some(color) = foreground {
        props.insert("color".to_owned(), Value::String(color));
    }
    if span.style.bold {
        props.insert("weight".to_owned(), json!("bold"));
    }
    if span.style.italic {
        props.insert("italic".to_owned(), json!(true));
    }
    if span.style.underline {
        props.insert("underline".to_owned(), json!(true));
    }
    if props.is_empty() {
        Value::String(text)
    } else {
        json!({ "type": "text", "props": props, "children": [text] })
    }
}

fn row_node(spans: &[Span], use_color: bool, has_background: bool) -> Value {
    if !has_background {
        let children: Vec<Value> = spans
            .iter()
            .map(|span| span_node(span, use_color, false))
            .collect();
        return json!({ "type": "text", "children": children });
    }
    let mut children = Vec::new();
    let mut current_background: Option<String> = None;
    let mut group: Vec<Value> = Vec::new();
    for span in spans {
        let (_, background) = effective_colors(span.style, use_color);
        if background != current_background {
            if let Some(color) = current_background.take() {
                children.push(json!({
                    "type": "row",
                    "props": { "gap": 0, "background": color },
                    "children": std::mem::take(&mut group),
                }));
            }
            current_background = background;
        }
        let in_row = current_background.is_some();
        let node = span_node(span, use_color, in_row);
        if in_row {
            group.push(node);
        } else {
            children.push(node);
        }
    }
    if let Some(color) = current_background {
        children.push(json!({
            "type": "row",
            "props": { "gap": 0, "background": color },
            "children": group,
        }));
    }
    json!({ "type": "text", "children": children })
}

pub fn build(lines: &[RenderedLine], use_color: bool) -> Value {
    if lines.is_empty() {
        return Value::Null;
    }
    let rows: Vec<Vec<Span>> = lines.iter().map(flatten_line).collect();
    let has_background = use_color
        && rows
            .iter()
            .flatten()
            .any(|span| effective_colors(span.style, true).1.is_some());
    let tree = if rows.len() == 1 {
        row_node(&rows[0], use_color, has_background)
    } else if has_background {
        let children: Vec<Value> = rows
            .iter()
            .map(|row| row_node(row, use_color, true))
            .collect();
        json!({ "type": "col", "props": { "gap": 0 }, "children": children })
    } else {
        let mut children = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                children.push(Value::String("\n".to_owned()));
            }
            children.extend(row.iter().map(|span| span_node(span, use_color, false)));
        }
        json!({ "type": "text", "children": children })
    };
    if within_limits(&tree) {
        tree
    } else {
        plain_fallback(&rows)
    }
}

fn measure(value: &Value, depth: usize) -> (usize, usize, usize) {
    match value {
        Value::Null => (0, 0, depth),
        Value::String(text) => (1, text.len(), depth),
        Value::Object(map) => {
            let mut nodes = 1;
            let mut text_bytes = 0;
            let mut max_depth = depth;
            if let Some(children) = map.get("children").and_then(Value::as_array) {
                for child in children {
                    let (child_nodes, child_bytes, child_depth) = measure(child, depth + 1);
                    nodes += child_nodes;
                    text_bytes += child_bytes;
                    max_depth = max_depth.max(child_depth);
                }
            }
            (nodes, text_bytes, max_depth)
        }
        _ => (1, 0, depth),
    }
}

fn within_limits(tree: &Value) -> bool {
    let (nodes, text_bytes, depth) = measure(tree, 0);
    nodes <= MAX_NODES
        && text_bytes <= MAX_TEXT_BYTES
        && depth <= MAX_DEPTH
        && serde_json::to_string(tree).is_ok_and(|text| text.len() <= MAX_JSON_BYTES)
}

fn plain_fallback(rows: &[Vec<Span>]) -> Value {
    let mut joined = String::new();
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            joined.push('\n');
        }
        for span in row {
            joined.push_str(&span.text);
        }
    }
    let mut truncated = String::new();
    for character in joined.chars() {
        if truncated.len() + character.len_utf8() > MAX_TEXT_BYTES {
            break;
        }
        truncated.push(character);
    }
    Value::String(truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_grouped_rows_preserves_gaps_and_truncates_oversized_trees() {
        assert_eq!(build(&[], true), Value::Null, "empty lines return null");
        assert_eq!(
            preserve_gaps(" a  b ", false),
            "\u{a0}a\u{a0}\u{a0}b\u{a0}",
            "leading, trailing, and repeated spaces become non-breaking"
        );
        let bg_style = Style {
            background: Some(Color::Rgb(16, 32, 48)),
            foreground: Some(Color::Ansi(7)),
            bold: true,
            ..Style::default()
        };
        let span = |text: &str, style: Style| Span {
            text: text.to_owned(),
            style,
        };
        let rows = vec![
            RenderedLine {
                left: vec![span(" one ", bg_style), span("two", bg_style)],
                right: vec![span("plain", Style::default())],
            },
            RenderedLine {
                left: vec![span("row2", bg_style)],
                right: Vec::new(),
            },
        ];
        let grouped = build(&rows, true);
        assert_eq!(
            (
                &grouped["type"],
                &grouped["children"][0]["children"][0]["type"],
                &grouped["children"][0]["children"][0]["props"]["background"],
            ),
            (&json!("col"), &json!("row"), &json!("#102030")),
            "multi-row backgrounds emit a col with grouped hex background rows"
        );
        let oversized = vec![RenderedLine {
            left: (0..300)
                .map(|index| span(&format!("s{index}"), bg_style))
                .collect(),
            right: Vec::new(),
        }];
        assert!(
            build(&oversized, true).is_string(),
            "trees exceeding MAX_NODES must fall back to a plain string"
        );
    }
}
