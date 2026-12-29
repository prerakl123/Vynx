//! The window: panels are Slint's, and editor text is images that we draw.
//!
//! An invisible text field, the bridge, sits at the cursor. While someone edits it has the
//! focus, and so gives us keys, input methods and screen-reader access; it never draws
//! anything. The other fields offer us each key first, for shortcuts.
//! No text is written here: every label comes from `strings`.

slint::slint! {
    #[edition = "1.19"]
    import { AboutSlint, Palette } from "std-widgets.slint";

    export global Colors {
        in property <color> background;
        in property <color> active-line;
        in property <color> cursor;
        in property <color> panel;
        in property <color> panel-text;
        in property <color> panel-text-active;
        in property <color> muted;
        in property <color> raised;
        in property <color> accent;
        in property <color> selection;
        in property <color> focus;
        in property <color> divider;
        in property <bool> dark;
    }

    export global Labels {
        in property <string> editor;
        in property <string> about;
        in property <string> about-text;
        in property <string> path-hint;
        in property <string> unsaved;
        in property <string> close-symbol;
        in property <string> find-hint;
        in property <string> project-hint;
        in property <string> replace-hint;
        in property <string> case-symbol;
        in property <string> case-label;
        in property <string> word-symbol;
        in property <string> word-label;
        in property <string> regex-symbol;
        in property <string> regex-label;
        in property <string> next-symbol;
        in property <string> next-label;
        in property <string> previous-symbol;
        in property <string> previous-label;
        in property <string> close-label;
        in property <string> replace-one;
        in property <string> replace-all;
        in property <string> terminal;
        in property <string> terminal-new;
        in property <string> terminal-new-label;
        in property <string> terminal-hide-label;
        in property <string> terminal-bell;
    }

    // For the tests of the layout: when `pass` changes, every text of ours says where it
    // is, and how wide it would like to be.
    export global Check {
        in property <int> pass;
        callback found(string, length, length, length, length, length);
    }

    export struct RowUi {
        source: image,
        active: bool,
    }

    export struct PaneUi {
        x: length,
        y: length,
        width: length,
        height: length,
        // How far the first row is above the top of the pane.
        offset: length,
        rows: [RowUi],
    }

    export struct CursorUi {
        x: length,
        y: length,
        width: length,
        height: length,
        // Of an outline; 0 for a filled cursor.
        border: length,
        // A block lets the letter below show through.
        strength: float,
        // Whether it is in the focused pane.
        live: bool,
    }

    export struct DividerUi {
        x: length,
        y: length,
        width: length,
        height: length,
        // Whether it moves left and right.
        sideways: bool,
    }

    export struct TabUi {
        title: string,
        close-label: string,
        active: bool,
        unsaved: bool,
    }

    // A piece of a line in a list.
    export struct PartUi {
        text: string,
        // Matched letters.
        hit: bool,
        quiet: bool,
    }

    export struct LineUi {
        parts: [PartUi],
        // At the right-hand end.
        hint: string,
        // All of it, for screen readers.
        label: string,
        indent: length,
        chosen: bool,
    }

    component PanelText inherits Text {
        color: Colors.panel-text;
        font-size: 12px;
        vertical-alignment: center;
        property <int> pass: Check.pass;
        changed pass => {
            Check.found(self.text, self.absolute-position.x, self.absolute-position.y, self.width, self.height,
                self.preferred-width);
        }
    }

    component Tab inherits Rectangle {
        in property <TabUi> tab;
        // What its dot means.
        in property <string> mark: Labels.unsaved;
        callback chosen;
        callback closed;
        width: 180px;
        background: tab.active ? Colors.background : Colors.panel;
        accessible-role: AccessibleRole.tab;
        accessible-label: tab.unsaved ? tab.title + ", " + root.mark : tab.title;
        accessible-item-selected: tab.active;
        accessible-action-default => { root.chosen(); }
        TouchArea {
            pointer-event(e) => {
                if e.kind == PointerEventKind.down {
                    if e.button == PointerEventButton.middle { root.closed(); } else { root.chosen(); }
                }
            }
        }
        PanelText {
            x: 12px;
            width: parent.width - 40px;
            height: 100%;
            text: tab.title;
            overflow: elide;
            color: tab.active ? Colors.panel-text-active : Colors.panel-text;
            accessible-role: none;
        }
        // A dot for unsaved changes; it becomes a cross under the mouse.
        close := TouchArea {
            x: parent.width - 28px;
            width: 28px;
            accessible-role: button;
            accessible-label: tab.close-label;
            accessible-action-default => { root.closed(); }
            clicked => { root.closed(); }
            if tab.unsaved && !close.has-hover: Rectangle {
                width: 8px;
                height: 8px;
                border-radius: 4px;
                background: Colors.panel-text;
            }
            if !tab.unsaved || close.has-hover: PanelText {
                text: Labels.close-symbol;
                font-size: 15px;
                color: close.has-hover ? Colors.panel-text-active : Colors.panel-text;
                accessible-role: none;
            }
        }
    }

    // A button that never takes the focus from the text.
    component Press inherits Rectangle {
        in property <string> text;
        in property <string> label: root.text;
        in property <bool> toggle;
        in property <bool> on;
        in property <bool> framed;
        in property <bool> focused;
        callback clicked;
        min-width: max(26px, words.preferred-width + 16px);
        height: 26px;
        border-radius: 4px;
        border-width: root.focused || root.framed || root.on ? 1px : 0px;
        border-color: root.focused ? Colors.focus : root.on ? Colors.accent : Colors.divider;
        background: touch.has-hover || root.on ? Colors.raised : root.framed ? Colors.panel : transparent;
        accessible-role: AccessibleRole.button;
        accessible-label: root.label;
        accessible-checkable: root.toggle;
        accessible-checked: root.on;
        accessible-action-default => { root.clicked(); }
        touch := TouchArea { clicked => { root.clicked(); } }
        words := PanelText {
            text: root.text;
            color: root.on ? Colors.accent : Colors.panel-text-active;
            horizontal-alignment: center;
            accessible-role: none;
        }
    }

    component Field inherits Rectangle {
        in-out property <string> text <=> input.text;
        in property <string> hint;
        in property <string> label: root.hint;
        // Returns whether the key was a shortcut, which the field must not see.
        callback key(KeyEvent) -> bool;
        callback edited;
        forward-focus: input;
        public function select-all() { input.select-all(); }
        height: 26px;
        border-radius: 4px;
        border-width: 1px;
        border-color: input.has-focus ? Colors.focus : Colors.divider;
        background: Colors.background;
        clip: true;
        TouchArea { mouse-cursor: MouseCursor.text; clicked => { input.focus(); } }
        // Nothing is said about a field that is not there.
        if input.text == "" && root.visible: PanelText {
            x: 8px;
            width: parent.width - 16px;
            height: 100%;
            text: root.hint;
            color: Colors.muted;
            overflow: elide;
            accessible-role: none;
        }
        FocusScope {
            // It only looks at the keys on their way to the field.
            enabled: false;
            capture-key-pressed(e) => { root.key(e) ? EventResult.accept : EventResult.reject }
            input := TextInput {
                property <length> shift: 8px;
                x: self.shift;
                width: max(root.width - 16px, self.preferred-width + 2px);
                height: 100%;
                single-line: true;
                font-size: 13px;
                vertical-alignment: center;
                color: Colors.panel-text-active;
                selection-background-color: Colors.selection;
                selection-foreground-color: Colors.panel-text-active;
                accessible-label: root.label;
                edited => { root.edited(); }
                cursor-position-changed(at) => {
                    // Long text scrolls with the cursor.
                    if at.x + self.shift > root.width - 8px {
                        self.shift = root.width - 8px - at.x;
                    } else if at.x + self.shift < 8px {
                        self.shift = 8px - at.x;
                    }
                }
            }
        }
    }

    component Line inherits Rectangle {
        in property <LineUi> line;
        callback clicked;
        height: 24px;
        background: line.chosen ? Colors.selection : touch.has-hover ? Colors.active-line : transparent;
        accessible-role: AccessibleRole.list-item;
        accessible-label: line.label;
        accessible-item-selected: line.chosen;
        accessible-action-default => { root.clicked(); }
        touch := TouchArea { clicked => { root.clicked(); } }
        HorizontalLayout {
            padding-left: 12px + line.indent;
            padding-right: 12px;
            spacing: 12px;
            Rectangle {
                horizontal-stretch: 1;
                min-width: 0px;
                preferred-width: 0px;
                clip: true;
                HorizontalLayout {
                    x: 0;
                    // A line that is one piece of text ends in … where it does not fit.
                    width: line.parts.length == 1 ? parent.width : self.preferred-width;
                    for part in line.parts: PanelText {
                        text: part.text;
                        overflow: line.parts.length == 1 ? elide : clip;
                        font-size: 13px;
                        font-weight: part.hit ? 700 : 400;
                        color: part.hit ? Colors.accent : part.quiet ? Colors.muted : Colors.panel-text-active;
                        accessible-role: none;
                    }
                }
            }
            if line.hint != "": PanelText {
                text: line.hint;
                accessible-role: none;
            }
        }
    }

    export component Shell inherits Window {
        preferred-width: 1100px;
        preferred-height: 720px;
        min-width: 320px;
        min-height: 200px;
        title: root.window-title;
        // The credit follows the theme, not the system.
        property <bool> dark: Colors.dark;
        changed dark => { Palette.color-scheme = root.dark ? ColorScheme.dark : ColorScheme.light; }
        background: Colors.panel;

        in property <string> window-title;
        in property <[TabUi]> tabs;
        in property <[PaneUi]> panes;
        in property <[CursorUi]> cursors;
        in property <[DividerUi]> dividers;
        in property <length> row-height: 20px;
        in property <float> display-scale: 1;
        in property <float> blink: 1;
        in property <string> status;
        in property <string> position;
        in property <bool> about-visible;

        // Which keys can follow those already pressed.
        in property <[LineUi]> next-keys;

        // One question at a time, above the editor. It never takes the focus by
        // itself unless it needs text.
        in property <string> question;
        in property <[string]> answers;
        in property <bool> wants-text;
        in-out property <string> answer-text <=> path.text;

        // The list for commands, files and other choices.
        in property <bool> list-visible;
        in property <string> list-hint;
        in property <string> list-note;
        in-out property <string> list-text <=> list-field.text;
        in property <[LineUi]> list-lines;

        // Search in the file or, with `results`, in the project.
        in property <bool> search-visible;
        in property <bool> replace-visible;
        in property <bool> results-visible;
        in-out property <string> find-text <=> find-field.text;
        in-out property <string> replace-text <=> replace-field.text;
        in property <bool> find-case;
        in property <bool> find-word;
        in property <bool> find-regex;
        in property <string> find-note;
        in property <[LineUi]> result-lines;
        out property <length> window-height: self.height;

        // The bridge follows the cursor, so that input-method windows open there.
        in property <length> caret-x;
        in property <length> caret-y;
        in-out property <string> page <=> bridge.text;
        out property <int> caret <=> bridge.cursor-position-byte-offset;
        out property <int> caret-anchor <=> bridge.anchor-position-byte-offset;
        property <Point> caret-in-page;

        // Terminals, below everything that is about the open file.
        in property <bool> terminal-visible;
        in property <length> terminal-height;
        in property <[TabUi]> terminal-tabs;
        in property <[RowUi]> terminal-rows;
        in property <length> terminal-row-height: 16px;
        in property <string> terminal-note;
        // Whether typing goes there.
        in property <bool> terminal-live;
        in property <length> terminal-caret-x;
        in property <length> terminal-caret-y;
        // The field of the terminal does for it what the bridge does for the editor.
        in-out property <string> terminal-page <=> shell.text;
        out property <int> terminal-caret <=> shell.cursor-position-byte-offset;
        property <Point> caret-in-terminal;

        out property <length> area-width: area.width;
        out property <length> area-height: area.height;

        callback resized;
        callback key(KeyEvent);
        // Which field, as `Place::field` in `app.rs` has it; returns whether it was used.
        callback field-key(int, KeyEvent) -> bool;
        callback edited;
        callback caret-moved;
        callback press(int, length, length, PointerEvent);
        callback drag(int, length, length);
        callback release;
        callback scroll(int, length, length);
        callback divider-moved(int, length, length);
        callback tab-chosen(int);
        callback tab-closed(int);
        callback answered(int);
        callback list-edited;
        callback list-clicked(int);
        callback list-scrolled(length);
        callback find-edited;
        callback result-clicked(int);
        callback results-scrolled(length);
        // A button for a command, by its name.
        callback command(string);
        callback terminal-key(KeyEvent);
        callback terminal-edited;
        callback terminal-pointer(length, length, PointerEvent);
        callback terminal-wheel(length, length, length, KeyboardModifiers);
        // By how much the panel should become smaller.
        callback terminal-dragged(length);
        callback terminal-chosen(int);
        callback terminal-closed(int);
        // A terminal has something new.
        callback terminal-news;
        // Work from another thread is waiting.
        callback messages;

        public function select(anchor: int, head: int) { bridge.set-selection-offsets(anchor, head); }
        public function focus-editor() { bridge.focus(); }
        public function focus-terminal() { shell.focus(); }
        public function select-terminal(at: int) { shell.set-selection-offsets(at, at); }
        public function focus-path() { path.focus(); path.select-all(); }
        public function focus-answers() { buttons.at = 0; buttons.focus(); }
        public function focus-list() { list-field.focus(); }
        public function focus-find() { find-field.focus(); find-field.select-all(); }
        public function focus-replace() { replace-field.focus(); replace-field.select-all(); }

        // The field knows how to reach the clipboard on every system.
        public function copy-text(text: string) {
            clipboard.text = text;
            clipboard.select-all();
            clipboard.copy();
            clipboard.text = "";
        }
        public function paste-text() -> string {
            clipboard.text = "";
            clipboard.paste();
            return clipboard.text;
        }
        clipboard := TextInput {
            width: 0px;
            height: 0px;
            single-line: false;
            visible: false;
        }

        VerticalLayout {
            Rectangle {
                height: 32px;
                clip: true;
                Flickable {
                    content-width: max(self.width, root.tabs.length * 181px);
                    HorizontalLayout {
                        alignment: start;
                        spacing: 1px;
                        for tab[i] in root.tabs: Tab {
                            tab: tab;
                            chosen => { root.tab-chosen(i); }
                            closed => { root.tab-closed(i); }
                        }
                    }
                }
            }
            Rectangle {
                height: root.question != "" ? 40px : 0px;
                visible: root.question != "";
                background: Colors.active-line;
                clip: true;
                HorizontalLayout {
                    padding: 7px;
                    padding-left: 12px;
                    spacing: 8px;
                    PanelText {
                        text: root.question;
                        color: Colors.panel-text-active;
                        accessible-live-region: AccessibleLiveness.polite;
                        horizontal-stretch: root.wants-text ? 0 : 1;
                        overflow: elide;
                    }
                    path := Field {
                        visible: root.wants-text && root.question != "";
                        horizontal-stretch: root.wants-text ? 1 : 0;
                        max-width: root.wants-text ? 2000px : 0px;
                        hint: Labels.path-hint;
                        label: root.question;
                        key(e) => { root.field-key(0, e) }
                    }
                    // One stop for the Tab key, which then goes from button to button.
                    buttons := FocusScope {
                        property <int> at;
                        horizontal-stretch: 0;
                        focus-on-click: false;
                        capture-key-pressed(e) => {
                            if e.text == Key.Backtab || (e.text == Key.Tab && e.modifiers.shift)
                                || e.text == Key.LeftArrow {
                                if self.at == 0 && root.wants-text { return reject; }
                                self.at = Math.mod(self.at - 1 + root.answers.length, root.answers.length);
                                return accept;
                            }
                            if e.text == Key.Tab || e.text == Key.RightArrow {
                                self.at = Math.mod(self.at + 1, root.answers.length);
                                return accept;
                            }
                            if e.text == Key.Return || e.text == " " {
                                root.answered(self.at);
                                return accept;
                            }
                            root.field-key(5, e) ? EventResult.accept : EventResult.reject
                        }
                        HorizontalLayout {
                            spacing: 8px;
                            for label[i] in root.answers: Press {
                                text: label;
                                framed: true;
                                focused: buttons.has-focus && buttons.at == i;
                                clicked => { root.answered(i); }
                            }
                        }
                    }
                }
            }
            area := Rectangle {
                clip: true;
                background: Colors.divider;
                vertical-stretch: 1;
                changed width => { root.resized(); }
                changed height => { root.resized(); }

                for pane[p] in root.panes: Rectangle {
                    x: pane.x;
                    y: pane.y;
                    width: pane.width;
                    height: pane.height;
                    clip: true;
                    background: Colors.background;
                    for row[i] in pane.rows: Rectangle {
                        x: 0;
                        y: i * root.row-height - pane.offset;
                        height: root.row-height;
                        width: 100%;
                        background: row.active ? Colors.active-line : transparent;
                        Image {
                            x: 0;
                            y: 0;
                            width: row.source.width * 1px / root.display-scale;
                            height: 100%;
                            source: row.source;
                            image-rendering: pixelated;
                            accessible-role: none;
                        }
                    }
                    touch := TouchArea {
                        mouse-cursor: text;
                        pointer-event(e) => {
                            if e.kind == PointerEventKind.down {
                                bridge.focus();
                                root.press(p, self.mouse-x, self.mouse-y, e);
                            } else if e.kind == PointerEventKind.up || e.kind == PointerEventKind.cancel {
                                root.release();
                            }
                        }
                        moved => { root.drag(p, self.mouse-x, self.mouse-y); }
                        scroll-event(e) => {
                            if e.modifiers.shift && e.delta-x == 0 {
                                root.scroll(p, e.delta-y, 0);
                            } else {
                                root.scroll(p, e.delta-x, e.delta-y);
                            }
                            accept
                        }
                    }
                }
                for divider[i] in root.dividers: TouchArea {
                    // Wider than it looks, to be easier to catch.
                    x: divider.x - (divider.sideways ? 2px : 0px);
                    y: divider.y - (divider.sideways ? 0px : 2px);
                    width: divider.width + (divider.sideways ? 4px : 0px);
                    height: divider.height + (divider.sideways ? 0px : 4px);
                    mouse-cursor: divider.sideways ? ew-resize : ns-resize;
                    moved => { root.divider-moved(i, self.x + self.mouse-x, self.y + self.mouse-y); }
                }
                for cursor in root.cursors: Rectangle {
                    property <color> paint:
                        Colors.cursor.with-alpha(cursor.live ? root.blink * cursor.strength : 0.35 * cursor.strength);
                    x: cursor.x;
                    y: cursor.y;
                    width: cursor.width;
                    height: cursor.height;
                    background: cursor.border > 0 ? transparent : self.paint;
                    border-width: cursor.border;
                    border-color: self.paint;
                }
                bridge := TextInput {
                    // Tiny, because the field's own cursor cannot be switched off and each
                    // blink repaints the whole field.
                    // Slint takes the focus away from a field outside the visible area, and the
                    // field is there for a moment when the cursor jumps.
                    x: clamp(root.caret-x - root.caret-in-page.x, 0px, area.width - 1px);
                    y: clamp(root.caret-y - root.caret-in-page.y, 0px, area.height - 1px);
                    width: 1px;
                    height: 1px;
                    single-line: false;
                    wrap: no-wrap;
                    color: transparent;
                    selection-background-color: transparent;
                    selection-foreground-color: transparent;
                    text-cursor-width: 0px;
                    accessible-label: Labels.editor;
                    key-pressed(e) => {
                        // The field must not edit by itself; its text is only a copy.
                        root.key(e);
                        accept
                    }
                    edited => { root.edited(); }
                    cursor-position-changed(at) => {
                        root.caret-in-page = at;
                        root.caret-moved();
                    }
                }
                if root.next-keys.length > 0: Rectangle {
                    x: parent.width - self.width - 12px;
                    y: parent.height - self.height - 12px;
                    width: min(300px, parent.width - 24px);
                    background: Colors.raised;
                    border-width: 1px;
                    border-color: Colors.divider;
                    border-radius: 6px;
                    height: root.next-keys.length * 24px + 12px;
                    for line[i] in root.next-keys: Line { line: line; y: 6px + i * 24px; x: 0; }
                }
                Rectangle {
                    visible: root.list-visible;
                    y: 8px;
                    width: min(620px, parent.width - 24px);
                    height: 38px + (root.list-note != "" ? 24px : 0px) + root.list-lines.length * 24px
                        + (root.list-lines.length > 0 ? 6px : 0px);
                    background: Colors.raised;
                    border-width: 1px;
                    border-color: Colors.divider;
                    border-radius: 6px;
                    // Clicks and the wheel must not reach the text below.
                    TouchArea {
                        scroll-event(e) => { root.list-scrolled(e.delta-y); accept }
                    }
                    list-field := Field {
                        visible: root.list-visible;
                        x: 6px;
                        y: 6px;
                        width: parent.width - 12px;
                        hint: root.list-hint;
                        key(e) => { root.field-key(1, e) }
                        edited => { root.list-edited(); }
                    }
                    Rectangle {
                        y: 36px;
                        height: root.list-lines.length * 24px;
                        accessible-role: AccessibleRole.list;
                        accessible-label: root.list-hint;
                        for line[i] in root.list-lines: Line {
                            x: 0;
                            y: i * 24px;
                            line: line;
                            clicked => { root.list-clicked(i); }
                        }
                    }
                    if root.list-visible && root.list-note != "": PanelText {
                        x: 12px;
                        y: parent.height - 24px;
                        width: parent.width - 24px;
                        height: 22px;
                        text: root.list-note;
                        color: Colors.muted;
                        overflow: elide;
                        accessible-live-region: AccessibleLiveness.polite;
                    }
                }
                if root.about-visible: Rectangle {
                    width: 340px;
                    height: 180px;
                    background: Colors.raised;
                    border-width: 1px;
                    border-color: Colors.panel-text;
                    border-radius: 6px;
                    TouchArea { clicked => { root.command("help.about"); } }
                    VerticalLayout {
                        padding: 20px;
                        spacing: 10px;
                        PanelText {
                            text: Labels.about-text;
                            font-size: 16px;
                            color: Colors.panel-text-active;
                            horizontal-alignment: center;
                        }
                        // Slint's free licence asks for this widget in particular.
                        AboutSlint {}
                    }
                }
            }
            Rectangle {
                height: !root.search-visible ? 0px : root.replace-visible ? 66px : 36px;
                visible: root.search-visible;
                clip: true;
                find-field := Field {
                    visible: root.search-visible;
                    x: 8px;
                    y: 5px;
                    width: max(100px, min(440px, root.width * 0.45));
                    hint: root.results-visible ? Labels.project-hint : Labels.find-hint;
                    key(e) => { root.field-key(root.results-visible ? 4 : 2, e) }
                    edited => { root.find-edited(); }
                }
                if root.search-visible: HorizontalLayout {
                    x: find-field.width + 14px;
                    y: 5px;
                    width: parent.width - self.x - 8px;
                    height: 26px;
                    spacing: 4px;
                    Press {
                        text: Labels.case-symbol;
                        label: Labels.case-label;
                        toggle: true;
                        on: root.find-case;
                        clicked => { root.command("search.case"); }
                    }
                    Press {
                        text: Labels.word-symbol;
                        label: Labels.word-label;
                        toggle: true;
                        on: root.find-word;
                        clicked => { root.command("search.word"); }
                    }
                    Press {
                        text: Labels.regex-symbol;
                        label: Labels.regex-label;
                        toggle: true;
                        on: root.find-regex;
                        clicked => { root.command("search.regex"); }
                    }
                    if !root.results-visible: Press {
                        text: Labels.previous-symbol;
                        label: Labels.previous-label;
                        clicked => { root.command("search.previous"); }
                    }
                    if !root.results-visible: Press {
                        text: Labels.next-symbol;
                        label: Labels.next-label;
                        clicked => { root.command("search.next"); }
                    }
                    PanelText {
                        text: root.find-note;
                        horizontal-stretch: 1;
                        min-width: 0px;
                        overflow: elide;
                        accessible-live-region: AccessibleLiveness.polite;
                    }
                    Press {
                        text: Labels.close-symbol;
                        label: Labels.close-label;
                        clicked => { root.command("search.close"); }
                    }
                }
                replace-field := Field {
                    visible: root.replace-visible;
                    x: 8px;
                    y: 35px;
                    width: find-field.width;
                    hint: Labels.replace-hint;
                    key(e) => { root.field-key(3, e) }
                }
                if root.replace-visible: HorizontalLayout {
                    x: find-field.width + 14px;
                    alignment: start;
                    width: parent.width - self.x;
                    y: 35px;
                    height: 26px;
                    spacing: 4px;
                    Press {
                        text: Labels.replace-one;
                        framed: true;
                        clicked => { root.command("search.replace_one"); }
                    }
                    Press {
                        text: Labels.replace-all;
                        framed: true;
                        clicked => { root.command("search.replace_all"); }
                    }
                }
            }
            if root.results-visible: Rectangle {
                height: root.result-lines.length * 24px;
                background: Colors.background;
                clip: true;
                accessible-role: AccessibleRole.list;
                accessible-label: Labels.project-hint;
                TouchArea { scroll-event(e) => { root.results-scrolled(e.delta-y); accept } }
                for line[i] in root.result-lines: Line {
                    x: 0;
                    y: i * 24px;
                    line: line;
                    clicked => { root.result-clicked(i); }
                }
            }
            Rectangle {
                height: root.terminal-visible ? root.terminal-height : 0px;
                visible: root.terminal-visible;
                clip: true;
                if root.terminal-visible: HorizontalLayout {
                    y: 1px;
                    height: 28px;
                    padding-right: 8px;
                    spacing: 4px;
                    Flickable {
                        horizontal-stretch: 1;
                        content-width: max(self.width, root.terminal-tabs.length * 181px);
                        HorizontalLayout {
                            alignment: start;
                            spacing: 1px;
                            for tab[i] in root.terminal-tabs: Tab {
                                tab: tab;
                                mark: Labels.terminal-bell;
                                chosen => { root.terminal-chosen(i); }
                                closed => { root.terminal-closed(i); }
                            }
                        }
                    }
                    PanelText { text: root.terminal-note; color: Colors.muted; }
                    Press {
                        y: 1px;
                        text: Labels.terminal-new;
                        label: Labels.terminal-new-label;
                        clicked => { root.command("terminal.new"); }
                    }
                    Press {
                        y: 1px;
                        text: Labels.close-symbol;
                        label: Labels.terminal-hide-label;
                        clicked => { root.command("view.hide_terminal"); }
                    }
                }
                Rectangle {
                    y: 29px;
                    height: parent.height - 29px;
                    background: Colors.background;
                    clip: true;
                    for row[i] in root.terminal-rows: Image {
                        x: 4px;
                        y: 2px + i * root.terminal-row-height;
                        width: row.source.width * 1px / root.display-scale;
                        height: root.terminal-row-height;
                        source: row.source;
                        image-rendering: pixelated;
                        accessible-role: none;
                    }
                    TouchArea {
                        mouse-cursor: text;
                        pointer-event(e) => {
                            if e.kind == PointerEventKind.down { shell.focus(); }
                            root.terminal-pointer(self.mouse-x - 4px, self.mouse-y - 2px, e);
                        }
                        scroll-event(e) => {
                            root.terminal-wheel(self.mouse-x - 4px, self.mouse-y - 2px, e.delta-y, e.modifiers);
                            accept
                        }
                    }
                    shell := TextInput {
                        // As small as the bridge, for the same reason.
                        x: clamp(root.terminal-caret-x + 4px - root.caret-in-terminal.x, 0px, parent.width - 1px);
                        y: clamp(root.terminal-caret-y + 2px - root.caret-in-terminal.y, 0px, parent.height - 1px);
                        width: 1px;
                        height: 1px;
                        single-line: false;
                        wrap: no-wrap;
                        color: transparent;
                        selection-background-color: transparent;
                        selection-foreground-color: transparent;
                        text-cursor-width: 0px;
                        accessible-label: Labels.terminal;
                        key-pressed(e) => {
                            root.terminal-key(e);
                            accept
                        }
                        edited => { root.terminal-edited(); }
                        cursor-position-changed(at) => { root.caret-in-terminal = at; }
                    }
                }
                // The edge shows where typing goes, and can be dragged.
                Rectangle {
                    y: 0;
                    height: 1px;
                    background: root.terminal-live ? Colors.focus : Colors.divider;
                }
                TouchArea {
                    y: 0;
                    height: 5px;
                    mouse-cursor: ns-resize;
                    moved => { root.terminal-dragged(self.mouse-y - self.pressed-y); }
                }
            }
            // Placed by hand: whether the position fits must not depend on the layout.
            Rectangle {
                height: 24px;
                about := PanelText {
                    x: parent.width - self.width - 12px;
                    width: self.preferred-width;
                    height: 100%;
                    text: Labels.about;
                    accessible-role: button;
                    accessible-label: self.text;
                    accessible-action-default => { root.command("help.about"); }
                    TouchArea { mouse-cursor: pointer; clicked => { root.command("help.about"); } }
                }
                // Where the cursor is gives way to a message that needs the room.
                place := PanelText {
                    property <bool> room:
                        words.preferred-width + self.preferred-width + about.preferred-width + 64px <= parent.width;
                    x: about.x - self.width - 20px;
                    width: self.room ? self.preferred-width : 0px;
                    height: 100%;
                    text: root.position;
                    visible: self.room;
                }
                words := PanelText {
                    x: 12px;
                    width: (place.room ? place.x : about.x) - 32px;
                    height: 100%;
                    text: root.status;
                    overflow: elide;
                    accessible-live-region: AccessibleLiveness.polite;
                }
            }
        }
    }
}
