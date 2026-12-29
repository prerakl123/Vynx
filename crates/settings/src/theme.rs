//! Themes: colours under names that say what they are for.

use crate::{
    Cost, Detail, Problem, ProblemKind, Value,
    cache::{self, Content, Unit, Writer},
    problem::nearest,
    settings::{File, parse},
};
use std::path::{Path, PathBuf};

const BUILTIN: &[(&str, &str)] = &[
    ("dark", include_str!("../data/themes/dark.toml")),
    ("light", include_str!("../data/themes/light.toml")),
    ("high-contrast", include_str!("../data/themes/high-contrast.toml")),
];
const MAX_CHAIN: usize = 8;

macro_rules! tokens {
    ($($token:ident => $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Token { $($token),* }

        impl Token {
            pub const ALL: &[Token] = &[$(Token::$token),*];

            /// The name used in theme files.
            pub fn name(self) -> &'static str {
                match self { $(Token::$token => $name),* }
            }
        }
    };
}

tokens! {
    SurfacePrimary => "surface.primary",
    SurfaceSecondary => "surface.secondary",
    SurfaceRaised => "surface.raised",
    SurfaceSelection => "surface.selection",
    SurfaceLineHighlight => "surface.line_highlight",
    SurfaceMatch => "surface.match",
    SurfaceMatchActive => "surface.match_active",
    TextPrimary => "text.primary",
    TextSecondary => "text.secondary",
    TextMuted => "text.muted",
    TextAccent => "text.accent",
    BorderDefault => "border.default",
    BorderFocus => "border.focus",
    CursorPrimary => "cursor.primary",
    StatusError => "status.error",
    StatusWarning => "status.warning",
    StatusInfo => "status.info",
    StatusSuccess => "status.success",
    SyntaxKeyword => "syntax.keyword",
    SyntaxString => "syntax.string",
    SyntaxNumber => "syntax.number",
    SyntaxComment => "syntax.comment",
    SyntaxFunction => "syntax.function",
    SyntaxType => "syntax.type",
    SyntaxVariable => "syntax.variable",
    SyntaxConstant => "syntax.constant",
    SyntaxOperator => "syntax.operator",
    SyntaxPunctuation => "syntax.punctuation",
    SyntaxAttribute => "syntax.attribute",
    TerminalBlack => "terminal.black",
    TerminalRed => "terminal.red",
    TerminalGreen => "terminal.green",
    TerminalYellow => "terminal.yellow",
    TerminalBlue => "terminal.blue",
    TerminalMagenta => "terminal.magenta",
    TerminalCyan => "terminal.cyan",
    TerminalWhite => "terminal.white",
    TerminalBrightBlack => "terminal.bright_black",
    TerminalBrightRed => "terminal.bright_red",
    TerminalBrightGreen => "terminal.bright_green",
    TerminalBrightYellow => "terminal.bright_yellow",
    TerminalBrightBlue => "terminal.bright_blue",
    TerminalBrightMagenta => "terminal.bright_magenta",
    TerminalBrightCyan => "terminal.bright_cyan",
    TerminalBrightWhite => "terminal.bright_white",
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// Reads `#rgb`, `#rrggbb` or `#rrggbbaa`.
    pub fn parse(text: &str) -> Option<Color> {
        let hex = text.strip_prefix('#')?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        match hex.len() {
            3 => {
                let n = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok().map(|v| v * 17);
                Some(Color { r: n(0)?, g: n(1)?, b: n(2)?, a: 255 })
            }
            6 => Some(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: 255 }),
            8 => Some(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: byte(6)? }),
            _ => None,
        }
    }

    /// This colour as seen on top of an opaque one.
    pub fn over(self, below: Color) -> Color {
        let a = u32::from(self.a);
        let mix = |top: u8, low: u8| ((u32::from(top) * a + u32::from(low) * (255 - a) + 127) / 255) as u8;
        Color { r: mix(self.r, below.r), g: mix(self.g, below.g), b: mix(self.b, below.b), a: 255 }
    }

    /// Relative luminance as WCAG defines it.
    fn luminance(self) -> f64 {
        let part = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(self.r) + 0.7152 * part(self.g) + 0.0722 * part(self.b)
    }

    /// The WCAG contrast ratio between two opaque colours, from 1 to 21.
    pub fn contrast(self, other: Color) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

#[derive(Debug)]
pub struct ContrastIssue {
    pub text: Token,
    pub surface: Token,
    pub ratio: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub appearance: Appearance,
    colors: [Color; Token::ALL.len()],
}

pub struct LoadedTheme {
    pub theme: Theme,
    pub problems: Vec<Problem>,
    pub from_cache: bool,
    /// Files looked for, including missing ones.
    pub costs: Vec<Cost>,
}

impl Theme {
    pub fn color(&self, token: Token) -> Color {
        self.colors[token as usize]
    }

    /// The names of the themes that come with the editor.
    pub fn builtin_names() -> impl Iterator<Item = &'static str> {
        BUILTIN.iter().map(|b| b.0)
    }

    /// Loads a theme by name: `<dir>/<name>.toml` if there is one, else built in.
    /// Never fails: the built-in dark theme fills every gap.
    pub fn load(name: &str, dir: Option<&Path>, cache_path: Option<&Path>) -> LoadedTheme {
        let mut key = Writer::default();
        key.str("theme");
        for (_, text) in BUILTIN {
            key.u32(crc32fast::hash(text.as_bytes()));
        }
        key.str(name);
        key.bytes(dir.map_or(&[], |d| d.as_os_str().as_encoded_bytes()));
        let key = key.into_bytes();
        let cached = cache_path.and_then(|c| cache::load::<File>(c, &key));
        let had_cache = cached.is_some();
        let mut loader = Loader {
            dir,
            cached: cached.unwrap_or_default(),
            used: Vec::new(),
            problems: Vec::new(),
            dirty: false,
            reused: had_cache,
        };
        let theme = loader.resolve(name);
        if let Some(path) = cache_path
            && (loader.dirty || !loader.reused)
        {
            cache::store(path, &key, loader.used.iter().map(|(n, u)| (n.as_str(), u)));
        }
        let costs = loader.used.iter().filter_map(|(n, unit)| Some(unit.cost(&loader.path(n)?))).collect();
        LoadedTheme { theme, problems: loader.problems, from_cache: loader.reused, costs }
    }

    /// Text colours that are harder to read than `minimum` (4.5 is WCAG AA).
    pub fn contrast_issues(&self, minimum: f64) -> Vec<ContrastIssue> {
        use Token::*;
        const TEXT: &[Token] = &[
            TextPrimary,
            TextSecondary,
            TextMuted,
            TextAccent,
            StatusError,
            StatusWarning,
            StatusInfo,
            StatusSuccess,
            SyntaxKeyword,
            SyntaxString,
            SyntaxNumber,
            SyntaxComment,
            SyntaxFunction,
            SyntaxType,
            SyntaxVariable,
            SyntaxConstant,
            SyntaxOperator,
            SyntaxPunctuation,
            SyntaxAttribute,
        ];
        let base = Color { a: 255, ..self.color(SurfacePrimary) };
        let mut out = Vec::new();
        for surface in [
            SurfacePrimary,
            SurfaceSecondary,
            SurfaceRaised,
            SurfaceSelection,
            SurfaceLineHighlight,
            SurfaceMatch,
            SurfaceMatchActive,
        ] {
            let behind = self.color(surface).over(base);
            for &text in TEXT {
                // Panels and popups hold interface text; selections hold code.
                let shown = match surface {
                    SurfacePrimary => true,
                    SurfaceSecondary | SurfaceRaised => matches!(text, TextPrimary | TextSecondary),
                    _ => text == TextPrimary || text.name().starts_with("syntax."),
                };
                let ratio = self.color(text).over(behind).contrast(behind);
                if shown && ratio < minimum {
                    out.push(ContrastIssue { text, surface, ratio });
                }
            }
        }
        out
    }
}

struct Loader<'a> {
    dir: Option<&'a Path>,
    cached: Vec<(String, Unit<File>)>,
    /// Theme files looked for, including missing ones, so that creating one counts.
    used: Vec<(String, Unit<File>)>,
    problems: Vec<Problem>,
    dirty: bool,
    reused: bool,
}

impl Loader<'_> {
    /// A name is a file name, never a path.
    fn path(&self, name: &str) -> Option<PathBuf> {
        let plain = !name.is_empty()
            && name.len() <= 64
            && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'));
        self.dir.filter(|_| plain).map(|d| d.join(format!("{name}.toml")))
    }

    /// The user's theme file of this name, if it exists.
    fn file(&mut self, name: &str) -> Option<PathBuf> {
        let path = self.path(name)?;
        let found = self.cached.iter().position(|c| c.0 == name);
        let old = found.map(|i| self.cached.swap_remove(i).1);
        let (unit, kept) = Unit::reuse(old, &path, &mut self.dirty, parse);
        self.reused &= kept;
        let exists = unit.stamp.is_some();
        self.used.push((name.to_owned(), unit));
        exists.then_some(path)
    }

    fn resolve(&mut self, name: &str) -> Theme {
        // From the chosen theme down to its base.
        let mut chain: Vec<(PathBuf, File)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut next = Some(name.to_owned());
        while let Some(wanted) = next.take() {
            // A file may extend the built-in theme it replaces.
            let repeated = seen.contains(&wanted);
            let repeats_itself = seen.last() == Some(&wanted);
            let builtin = BUILTIN.iter().find(|b| b.0 == wanted);
            if repeated && !(repeats_itself && builtin.is_some()) || chain.len() >= MAX_CHAIN {
                self.problem(&chain, ProblemKind::ThemeLoop, &wanted);
                break;
            }
            let file = if repeated { None } else { self.file(&wanted) };
            let (path, data) = match (file, builtin) {
                (Some(path), _) => {
                    let data = &self.used[self.used.len() - 1].1.data;
                    (path, File { entries: data.entries.clone(), problems: data.problems.clone() })
                }
                (None, Some(b)) => (PathBuf::new(), parse(Content::Text(b.1.into()))),
                (None, None) => {
                    self.problem(&chain, ProblemKind::UnknownTheme, &wanted);
                    break;
                }
            };
            seen.push(wanted);
            next = data.entries.iter().find(|e| e.name == "extends").and_then(|e| {
                let parent = e.value.as_str().map(str::to_owned);
                if parent.is_none() {
                    let mut p = Problem::new(e.line, "extends", ProblemKind::WrongType, Detail::ThemeName);
                    p.file = path.clone();
                    self.problems.push(p);
                }
                parent
            });
            chain.push((path, data));
        }
        self.build(name, chain)
    }

    fn problem(&mut self, chain: &[(PathBuf, File)], kind: ProblemKind, detail: &str) {
        let mut problem = Problem::new(0, "", kind, detail);
        problem.file = chain.last().map(|c| c.0.clone()).unwrap_or_default();
        self.problems.push(problem);
    }

    fn build(&mut self, name: &str, mut chain: Vec<(PathBuf, File)>) -> Theme {
        // A theme without a base, or with a broken one, gets the fitting built-in
        // one: something must lie underneath.
        if chain.last().is_none_or(|c| !c.0.as_os_str().is_empty()) {
            let light = chain.iter().any(|(_, f)| appearance(f) == Some(Appearance::Light));
            let base = if light { "light" } else { "dark" };
            let text = BUILTIN.iter().find(|b| b.0 == base).map_or("", |b| b.1);
            chain.push((PathBuf::new(), parse(Content::Text(text.into()))));
        }
        let mut theme = Theme {
            name: name.to_owned(),
            appearance: Appearance::Dark,
            colors: [Color::default(); Token::ALL.len()],
        };
        for (path, file) in chain.iter().rev() {
            theme.appearance = appearance(file).unwrap_or(theme.appearance);
            let mut problems = file.problems.clone();
            for entry in &file.entries {
                let problem = |kind, detail: &str| Problem::new(entry.line, &*entry.name, kind, detail);
                let text = entry.value.as_str();
                let Some(color) = entry.name.strip_prefix("colors.") else {
                    match &*entry.name {
                        "extends" => {}
                        "appearance" if appearance(file).is_some() => {}
                        "appearance" => problems.push(problem(ProblemKind::BadChoice, "dark, light")),
                        _ => problems.push(problem(ProblemKind::UnknownField, "")),
                    }
                    continue;
                };
                let Some(&token) = Token::ALL.iter().find(|t| t.name() == color) else {
                    let mut p = problem(ProblemKind::UnknownColor, "");
                    p.suggestion = nearest(color, Token::ALL.iter().map(|t| t.name()));
                    problems.push(p);
                    continue;
                };
                match text.and_then(Color::parse) {
                    Some(value) => theme.colors[token as usize] = value,
                    None => {
                        let got = text.map_or(Detail::OtherValue, Detail::from);
                        problems.push(Problem { detail: got, ..problem(ProblemKind::BadColor, "") });
                    }
                }
            }
            self.problems.extend(problems.into_iter().map(|p| Problem { file: path.clone(), ..p }));
        }
        theme
    }
}

fn appearance(file: &File) -> Option<Appearance> {
    let entry = file.entries.iter().find(|e| e.name == "appearance")?;
    match entry.value {
        Value::Str(ref s) if s == "dark" => Some(Appearance::Dark),
        Value::Str(ref s) if s == "light" => Some(Appearance::Light),
        _ => None,
    }
}
