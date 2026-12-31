use crate::template::Scope;
use std::collections::BTreeMap;

pub type Palette = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorDepth {
    None,
    Ansi16,
    Indexed256,
    TrueColor,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Each bool is one independent SGR attribute"
)]
pub struct Style {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub reverse: bool,
    pub strikethrough: bool,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Ansi(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Debug)]
pub enum Token {
    Fixed(Style),
    Level(String),
    Case(String),
}

#[derive(Clone, Debug)]
pub struct StyleSpec(Vec<Token>);

impl Style {
    pub fn over(self, inner: Self) -> Self {
        Self {
            bold: self.bold || inner.bold,
            dim: self.dim || inner.dim,
            italic: self.italic || inner.italic,
            underline: self.underline || inner.underline,
            reverse: self.reverse || inner.reverse,
            strikethrough: self.strikethrough || inner.strikethrough,
            foreground: inner.foreground.or(self.foreground),
            background: inner.background.or(self.background),
        }
    }

    pub fn sgr(&self, depth: ColorDepth) -> String {
        let mut codes: Vec<String> = Vec::new();
        for (enabled, code) in [
            (self.bold, "1"),
            (self.dim, "2"),
            (self.italic, "3"),
            (self.underline, "4"),
            (self.reverse, "7"),
            (self.strikethrough, "9"),
        ] {
            if enabled {
                codes.push(code.to_owned());
            }
        }
        if depth != ColorDepth::None {
            if let Some(color) = self.foreground {
                codes.push(color.reduce(depth).code(false));
            }
            if let Some(color) = self.background {
                codes.push(color.reduce(depth).code(true));
            }
        }
        codes.join(";")
    }
}

impl Color {
    pub fn codex_name(self) -> String {
        const NAMES: [&str; 8] = [
            "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
        ];
        match self {
            Self::Ansi(8) | Self::Indexed(8) => "#808080".to_owned(),
            Self::Ansi(index) | Self::Indexed(index @ 0..=15) => {
                NAMES[usize::from(index % 8)].to_owned()
            }
            Self::Indexed(_) | Self::Rgb(..) => {
                let (red, green, blue) = self.rgb();
                format!("#{red:02x}{green:02x}{blue:02x}")
            }
        }
    }

    fn code(self, background: bool) -> String {
        let offset = if background { 10 } else { 0 };
        let extended = if background { 48 } else { 38 };
        match self {
            Self::Ansi(index) if index < 8 => (30 + offset + u16::from(index)).to_string(),
            Self::Ansi(index) => (90 + offset + u16::from(index) - 8).to_string(),
            Self::Indexed(index) => format!("{extended};5;{index}"),
            Self::Rgb(red, green, blue) => format!("{extended};2;{red};{green};{blue}"),
        }
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        const ANSI: [(u8, u8, u8); 16] = [
            (0, 0, 0),
            (205, 0, 0),
            (0, 205, 0),
            (205, 205, 0),
            (0, 0, 238),
            (205, 0, 205),
            (0, 205, 205),
            (229, 229, 229),
            (127, 127, 127),
            (255, 0, 0),
            (0, 255, 0),
            (255, 255, 0),
            (92, 92, 255),
            (255, 0, 255),
            (0, 255, 255),
            (255, 255, 255),
        ];
        let cube = |component: u8| {
            if component == 0 {
                0
            } else {
                55 + component * 40
            }
        };
        match self {
            Self::Ansi(index) | Self::Indexed(index @ 0..=15) => ANSI[usize::from(index)],
            Self::Indexed(index @ 16..=231) => {
                let value = index - 16;
                (cube(value / 36), cube(value / 6 % 6), cube(value % 6))
            }
            Self::Indexed(index) => {
                let level = 8 + (index - 232) * 10;
                (level, level, level)
            }
            Self::Rgb(red, green, blue) => (red, green, blue),
        }
    }

    fn reduce(self, depth: ColorDepth) -> Self {
        let level = |component: u8| match component {
            0..48 => 0,
            48..115 => 1,
            _ => (component - 35) / 40,
        };
        match (depth, self) {
            (ColorDepth::Indexed256, Self::Rgb(red, green, blue)) => {
                Self::Indexed(16 + 36 * level(red) + 6 * level(green) + level(blue))
            }
            (ColorDepth::Ansi16, Self::Rgb(..) | Self::Indexed(16..)) => {
                let (red, green, blue) = self.rgb();
                let distance = |candidate: Self| {
                    let (other_red, other_green, other_blue) = candidate.rgb();
                    [(red, other_red), (green, other_green), (blue, other_blue)]
                        .iter()
                        .map(|(left, right)| u32::from(left.abs_diff(*right)).pow(2))
                        .sum::<u32>()
                };
                (0..16)
                    .map(Self::Ansi)
                    .min_by_key(|candidate| distance(*candidate))
                    .unwrap_or(self)
            }
            _ => self,
        }
    }
}

impl ColorDepth {
    pub fn detect(setting: &str) -> Result<Self, String> {
        let variable = |name: &str| std::env::var(name).unwrap_or_default();
        match setting {
            "truecolor" => Ok(Self::TrueColor),
            "256" => Ok(Self::Indexed256),
            "none" => Ok(Self::None),
            "auto" if !variable("NO_COLOR").is_empty() || variable("TERM") == "dumb" => {
                Ok(Self::None)
            }
            "auto"
                if cfg!(windows)
                    || matches!(variable("COLORTERM").as_str(), "truecolor" | "24bit")
                    || variable("TERM").is_empty() =>
            {
                Ok(Self::TrueColor)
            }
            "auto" if variable("TERM").contains("256") => Ok(Self::Indexed256),
            "16" | "auto" => Ok(Self::Ansi16),
            other => Err(format!(
                "color_depth '{other}' is not auto, truecolor, 256, 16 or none"
            )),
        }
    }
}

impl StyleSpec {
    pub fn resolve(&self, scope: &Scope) -> Style {
        self.0
            .iter()
            .fold(Style::default(), |accumulated, token| match token {
                Token::Fixed(style) => accumulated.over(*style),
                Token::Level(variable) => scope
                    .lookup(variable)
                    .parse::<f64>()
                    .ok()
                    .and_then(|value| {
                        scope
                            .levels
                            .iter()
                            .rev()
                            .find(|(at, _)| *at <= value)
                            .map(|(_, style)| *style)
                    })
                    .map_or(accumulated, |style| accumulated.over(style)),
                Token::Case(variable) => {
                    let value = scope.lookup(variable);
                    scope
                        .cases
                        .get(&value)
                        .or_else(|| scope.cases.get("_"))
                        .map_or(accumulated, |style| accumulated.over(*style))
                }
            })
    }
}

pub fn parse_spec(source: &str, palette: &Palette) -> Result<StyleSpec, String> {
    source
        .split_whitespace()
        .map(|token| match token.split_once(':') {
            Some(("level", variable)) => Ok(Token::Level(variable.to_owned())),
            Some(("case", variable)) => Ok(Token::Case(variable.to_owned())),
            _ => fixed_token(token, palette).map(Token::Fixed),
        })
        .collect::<Result<Vec<_>, _>>()
        .map(StyleSpec)
}

pub fn parse_fixed(source: &str, palette: &Palette) -> Result<Style, String> {
    source
        .split_whitespace()
        .try_fold(Style::default(), |accumulated, token| {
            Ok(accumulated.over(fixed_token(token, palette)?))
        })
}

fn fixed_token(token: &str, palette: &Palette) -> Result<Style, String> {
    let mut style = Style::default();
    match token {
        "bold" => style.bold = true,
        "dim" => style.dim = true,
        "italic" => style.italic = true,
        "underline" => style.underline = true,
        "reverse" => style.reverse = true,
        "strikethrough" => style.strikethrough = true,
        "none" => {}
        _ => {
            let (background, name) = token.strip_prefix("bg:").map_or_else(
                || (false, token.strip_prefix("fg:").unwrap_or(token)),
                |name| (true, name),
            );
            let value = palette.get(name).map_or(name, String::as_str);
            if value == "none" {
                return Ok(style);
            }
            let color = parse_color(value).ok_or_else(|| {
                format!("unknown style '{token}' (not a colour, attribute or palette name)")
            })?;
            if background {
                style.background = Some(color);
            } else {
                style.foreground = Some(color);
            }
        }
    }
    Ok(style)
}

fn parse_color(name: &str) -> Option<Color> {
    if let Some(hex) = name.strip_prefix('#') {
        let channel = |range: std::ops::Range<usize>| {
            hex.get(range)
                .and_then(|digits| u8::from_str_radix(digits, 16).ok())
        };
        return match hex.len() {
            6 => Some(Color::Rgb(channel(0..2)?, channel(2..4)?, channel(4..6)?)),
            _ => None,
        };
    }
    if let Ok(index) = name.parse::<u8>() {
        return Some(Color::Indexed(index));
    }
    let (bright, base) = name
        .strip_prefix("bright_")
        .map_or((false, name), |base| (true, base));
    [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ]
    .iter()
    .zip(0_u8..)
    .find(|(candidate, _)| **candidate == base)
    .map(|(_, index)| Color::Ansi(index + if bright { 8 } else { 0 }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn style_parsing_reduction_and_dynamic_specs() {
        let palette = BTreeMap::from([
            ("accent".to_owned(), "#ff4a1c".to_owned()),
            ("clear".to_owned(), "none".to_owned()),
        ]);
        let parsed = parse_fixed("bold accent bg:208 clear", &palette);
        assert!(parsed.is_ok(), "valid style tokens must parse");
        if let Ok(style) = parsed {
            assert_eq!(
                (
                    style.sgr(ColorDepth::TrueColor).as_str(),
                    style.sgr(ColorDepth::Indexed256).as_str(),
                    style.sgr(ColorDepth::None).as_str(),
                ),
                ("1;38;2;255;74;28;48;5;208", "1;38;5;202;48;5;208", "1"),
                "SGR output must match truecolor, 256-color reduction, and colorless depth"
            );
        }
        assert!(
            parse_fixed("notacolor", &palette).is_err(),
            "unknown style token must return an error"
        );

        let variables = BTreeMap::from([
            ("percent".to_owned(), "75".to_owned()),
            ("state".to_owned(), "other".to_owned()),
        ]);
        let levels = vec![
            (0.0, parse_fixed("green", &palette).unwrap_or_default()),
            (50.0, parse_fixed("yellow", &palette).unwrap_or_default()),
            (90.0, parse_fixed("red", &palette).unwrap_or_default()),
        ];
        let cases = BTreeMap::from([
            (
                "approved".to_owned(),
                parse_fixed("green", &palette).unwrap_or_default(),
            ),
            (
                "_".to_owned(),
                parse_fixed("dim", &palette).unwrap_or_default(),
            ),
        ]);
        let scope = Scope {
            variables: &variables,
            payload: &json!({}),
            levels: &levels,
            cases: &cases,
            segment: "demo",
            unknown: None,
        };
        let spec = parse_spec("level:percent case:state", &palette);
        assert!(spec.is_ok(), "dynamic style spec must parse");
        if let Ok(spec) = spec {
            let resolved = spec.resolve(&scope);
            assert_eq!(
                (resolved.foreground, resolved.dim),
                (Some(Color::Ansi(3)), true),
                "level picks highest matching threshold and case falls back to _"
            );
        }
    }
}
