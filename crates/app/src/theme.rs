//! The colours of the window, ready to draw with. They all come from a theme file.

use editor_settings::{Appearance, Theme as Named, Token};

pub type Color = [u8; 3];

#[derive(Clone, PartialEq, Debug)]
pub struct Theme {
    pub name: String,
    /// Whether the few controls that are not ours should be dark too.
    pub dark: bool,
    pub background: Color,
    pub text: Color,
    pub line_number: Color,
    pub active_line: Color,
    pub active_line_number: Color,
    pub selection: Color,
    /// Search results, and the one the cursor is at.
    pub found: Color,
    pub found_here: Color,
    pub cursor: Color,
    /// Marks text that an input method has not finished yet.
    pub composing: Color,
    pub panel: Color,
    pub panel_text: Color,
    pub panel_text_active: Color,
    pub muted: Color,
    pub raised: Color,
    pub accent: Color,
    pub divider: Color,
    pub focus: Color,
    /// The 16 colours that programs in the terminal choose from.
    pub terminal: [Color; 16],
}

impl From<&Named> for Theme {
    fn from(theme: &Named) -> Self {
        // Mixed once here, because drawing without transparency is quicker.
        let base = editor_settings::Color { a: 255, ..theme.color(Token::SurfacePrimary) };
        let color = |token| {
            let c = theme.color(token).over(base);
            [c.r, c.g, c.b]
        };
        Self {
            name: theme.name.clone(),
            dark: theme.appearance == Appearance::Dark,
            background: color(Token::SurfacePrimary),
            text: color(Token::TextPrimary),
            line_number: color(Token::TextMuted),
            active_line: color(Token::SurfaceLineHighlight),
            active_line_number: color(Token::TextPrimary),
            selection: color(Token::SurfaceSelection),
            found: color(Token::SurfaceMatch),
            found_here: color(Token::SurfaceMatchActive),
            cursor: color(Token::CursorPrimary),
            composing: color(Token::CursorPrimary),
            panel: color(Token::SurfaceSecondary),
            panel_text: color(Token::TextSecondary),
            panel_text_active: color(Token::TextPrimary),
            muted: color(Token::TextMuted),
            raised: color(Token::SurfaceRaised),
            accent: color(Token::TextAccent),
            divider: color(Token::BorderDefault),
            focus: color(Token::BorderFocus),
            terminal: TERMINAL.map(color),
        }
    }
}

/// In the order of their numbers.
const TERMINAL: [Token; 16] = [
    Token::TerminalBlack,
    Token::TerminalRed,
    Token::TerminalGreen,
    Token::TerminalYellow,
    Token::TerminalBlue,
    Token::TerminalMagenta,
    Token::TerminalCyan,
    Token::TerminalWhite,
    Token::TerminalBrightBlack,
    Token::TerminalBrightRed,
    Token::TerminalBrightGreen,
    Token::TerminalBrightYellow,
    Token::TerminalBrightBlue,
    Token::TerminalBrightMagenta,
    Token::TerminalBrightCyan,
    Token::TerminalBrightWhite,
];
