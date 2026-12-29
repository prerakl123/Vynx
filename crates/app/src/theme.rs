//! Colours, named by what they are for. A theme file will fill this in later.

pub type Color = [u8; 3];

pub struct Theme {
    /// Whether buttons and fields should be dark too.
    pub dark: bool,
    pub background: Color,
    pub text: Color,
    pub line_number: Color,
    pub active_line: Color,
    pub active_line_number: Color,
    pub selection: Color,
    pub cursor: Color,
    /// Marks text that an input method has not finished yet.
    pub composing: Color,
    pub panel: Color,
    pub panel_text: Color,
    pub panel_text_active: Color,
    pub divider: Color,
    /// Best first; the first one that is installed is used.
    pub fonts: &'static [&'static str],
    pub font_size: f32,
    pub line_height: f32,
}

pub const DARK: Theme = Theme {
    dark: true,
    background: [0x1e, 0x21, 0x27],
    text: [0xd7, 0xda, 0xe0],
    line_number: [0x6b, 0x72, 0x80],
    active_line: [0x25, 0x29, 0x31],
    active_line_number: [0xb4, 0xba, 0xc6],
    selection: [0x2f, 0x4a, 0x73],
    cursor: [0xff, 0xb4, 0x54],
    composing: [0xff, 0xb4, 0x54],
    panel: [0x16, 0x18, 0x1d],
    panel_text: [0x9a, 0xa2, 0xb1],
    panel_text_active: [0xe6, 0xe9, 0xef],
    divider: [0x0d, 0x0e, 0x12],
    fonts: &[
        "JetBrains Mono",
        "DejaVu Sans Mono",
        "Cascadia Mono",
        "Consolas",
        "Menlo",
        "Noto Sans Mono",
        "Liberation Mono",
    ],
    font_size: 14.0,
    line_height: 20.0,
};
