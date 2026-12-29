//! The settings of the editor itself.

use crate::{Keymap, Kind, Layers, Schema, Setting, Value};

fn presets() -> Kind {
    Kind::Choice(Keymap::preset_names().map(Into::into).collect())
}

fn text(v: &str) -> Value {
    Value::Str(v.to_owned())
}

impl Schema {
    /// A schema with the built-in settings; components add theirs with [`Schema::register`].
    pub fn builtin() -> Schema {
        use Value::{Bool, Float, Int};
        let new =
            |id: &'static str, kind, default, english: &'static str| Setting::new(id, kind, default, english);
        let personal = Layers::PERSONAL;
        let all = [
            new("editor.tab_size", Kind::Int { min: 1, max: 16 }, Int(4), "Columns that a tab takes up.")
                .words("tab width indent indentation"),
            new("editor.insert_spaces", Kind::Bool, Bool(true), "Indent with spaces instead of tabs.")
                .words("tabs spaces indent indentation soft"),
            new("editor.font_family", Kind::String, text("monospace"), "Font of the editor text.")
                .words("typeface letters")
                .layers(personal),
            new(
                "editor.font_size",
                Kind::Number { min: 6.0, max: 72.0 },
                Float(14.0),
                "Size of the editor text.",
            )
            .words("text bigger smaller larger zoom")
            .layers(personal),
            new(
                "editor.line_height",
                Kind::Number { min: 1.0, max: 3.0 },
                Float(1.4),
                "Line height as a multiple of the font size.",
            )
            .words("line spacing")
            .layers(personal),
            new(
                "editor.line_numbers",
                Kind::choice(&["on", "off", "relative"]),
                text("on"),
                "Numbers beside the lines.",
            )
            .words("gutter"),
            new(
                "cursor.style",
                Kind::choice(&["bar", "block", "underline", "outline"]),
                text("bar"),
                "Shape of the text cursor.",
            )
            .words("caret shape pointer")
            .layers(personal),
            new(
                "cursor.width",
                Kind::Int { min: 1, max: 8 },
                Int(2),
                "Thickness of a bar, underline or outline cursor in pixels.",
            )
            .words("caret thickness")
            .layers(personal),
            new("cursor.blink", Kind::Bool, Bool(true), "Make the cursor blink.")
                .words("caret flash flashing")
                .layers(personal),
            new("cursor.glide", Kind::Bool, Bool(true), "Move the cursor smoothly to its new place.")
                .words("caret smooth animation slide")
                .layers(personal),
            new("cursor.stretch", Kind::Bool, Bool(false), "Smear the cursor along its way on long jumps.")
                .words("caret smear trail tail animation")
                .layers(personal),
            new("motion.enabled", Kind::Bool, Bool(true), "Show animations and transitions.")
                .words("animation effects reduce disable transitions")
                .layers(personal),
            new(
                "performance.preset",
                Kind::choice(&["auto", "saver", "balanced", "maximum"]),
                text("auto"),
                "How much memory and processing to use.",
            )
            .words("speed slow fast memory battery power")
            .layers(personal),
            new(
                "files.autosave",
                Kind::choice(&["off", "after_delay", "on_focus_change"]),
                text("off"),
                "When changed files are saved by themselves.",
            )
            .words("auto save automatically"),
            new("files.trailing_newline", Kind::Bool, Bool(true), "End saved files with a new line.")
                .words("final newline end of file eol"),
            new("appearance.theme", Kind::String, text("dark"), "Name of the colour theme.")
                .words("color colour dark light mode contrast look")
                .layers(personal),
            new(
                "appearance.display_language",
                Kind::String,
                text("en"),
                "Language of menus and messages; packs are in the languages folder.",
            )
            .words("display language translation locale menus")
            .layers(personal),
            new("keys.preset", presets(), text("default"), "Base set of shortcuts.")
                .words("keyboard shortcuts keymap bindings hotkeys")
                .layers(personal),
            new(
                "terminal.shell",
                Kind::String,
                text(""),
                "Program run in the terminal; empty for the system's.",
            )
            .words("shell console command line bash powershell")
            .needs_trust(),
            new(
                "terminal.history_lines",
                Kind::Int { min: 0, max: 100_000 },
                // Three terminals with a full history take 40 MB in a wide window.
                Int(3000),
                "Lines a new terminal keeps above its screen. 1000 lines take up to 4 MB.",
            )
            .words("scrollback buffer scroll back memory console")
            .layers(personal),
            new(
                "terminal.font_size",
                Kind::Number { min: 0.0, max: 72.0 },
                Float(0.0),
                "Size of the terminal's text; 0 for the size of the editor text.",
            )
            .words("console text bigger smaller larger zoom")
            .layers(personal),
            new(
                "terminal.clipboard_write",
                Kind::Bool,
                Bool(false),
                "Let programs in the terminal put text on the clipboard. They can never read it.",
            )
            .words("copy osc 52 console")
            .layers(personal)
            .needs_trust(),
        ];
        let mut schema = Schema::new();
        for setting in all {
            // A test loads this schema, so a bad declaration cannot ship.
            let added = schema.register(setting);
            debug_assert!(added.is_ok(), "{added:?}");
        }
        schema
    }
}
