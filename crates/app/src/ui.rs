//! The window: panels are Slint's, and editor text is images that we draw.
//!
//! An invisible text field, the bridge, sits at the cursor. It has the focus, and so
//! gives us keys, input methods and screen-reader access; it never draws anything.
//! No text is written here: every label comes from `strings`.

slint::slint! {
    #[edition = "1.19"]
    import { Button, LineEdit, Palette } from "std-widgets.slint";

    export global Colors {
        in property <color> background;
        in property <color> active-line;
        in property <color> cursor;
        in property <color> panel;
        in property <color> panel-text;
        in property <color> panel-text-active;
        in property <color> divider;
        in property <bool> dark;
    }

    export global Labels {
        in property <string> editor;
        in property <string> about;
        in property <string> about-text;
        in property <string> slint-credit;
        in property <string> path-hint;
        in property <string> unsaved;
        in property <string> close-symbol;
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
        height: length,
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

    component PanelText inherits Text {
        color: Colors.panel-text;
        font-size: 12px;
        vertical-alignment: center;
    }

    component Tab inherits Rectangle {
        in property <TabUi> tab;
        callback chosen;
        callback closed;
        width: 180px;
        background: tab.active ? Colors.background : Colors.panel;
        accessible-role: AccessibleRole.tab;
        accessible-label: tab.unsaved ? tab.title + ", " + Labels.unsaved : tab.title;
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

    export component Shell inherits Window {
        preferred-width: 1100px;
        preferred-height: 720px;
        min-width: 320px;
        min-height: 200px;
        title: root.window-title;
        // Buttons and fields follow the theme, not the system.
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

        // One question at a time, above the editor. It never takes the focus by
        // itself unless it needs text.
        in property <string> question;
        in property <[string]> answers;
        in property <bool> wants-text;
        in-out property <string> answer-text;

        // The bridge follows the cursor, so that input-method windows open there.
        in property <length> caret-x;
        in property <length> caret-y;
        in-out property <string> page <=> bridge.text;
        out property <int> caret <=> bridge.cursor-position-byte-offset;
        out property <int> caret-anchor <=> bridge.anchor-position-byte-offset;
        property <Point> caret-in-page;

        out property <length> area-width: area.width;
        out property <length> area-height: area.height;

        callback resized;
        callback key(KeyEvent);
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
        callback about;
        // Work from another thread is waiting.
        callback messages;

        public function select(anchor: int, head: int) { bridge.set-selection-offsets(anchor, head); }
        public function focus-editor() { bridge.focus(); }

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
            if root.question != "": FocusScope {
                height: 40px;
                key-pressed(e) => {
                    if e.text == Key.Escape {
                        root.answered(-1);
                        return accept;
                    }
                    reject
                }
                Rectangle { background: Colors.active-line; }
                HorizontalLayout {
                    padding: 5px;
                    padding-left: 12px;
                    spacing: 8px;
                    PanelText {
                        text: root.question;
                        color: Colors.panel-text-active;
                        accessible-live-region: AccessibleLiveness.polite;
                        horizontal-stretch: root.wants-text ? 0 : 1;
                        overflow: elide;
                    }
                    if root.wants-text: LineEdit {
                        placeholder-text: Labels.path-hint;
                        accessible-label: root.question;
                        text <=> root.answer-text;
                        accepted => { root.answered(0); }
                        init => { self.focus(); }
                    }
                    for label[i] in root.answers: Button {
                        text: label;
                        clicked => { root.answered(i); }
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
                    x: cursor.x;
                    y: cursor.y;
                    width: 2px;
                    height: cursor.height;
                    background: Colors.cursor.with-alpha(cursor.live ? root.blink : 0.35);
                }
                bridge := TextInput {
                    // Tiny, because the field's own cursor cannot be switched off and each
                    // blink repaints the whole field.
                    x: root.caret-x - root.caret-in-page.x;
                    y: root.caret-y - root.caret-in-page.y;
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
                if root.about-visible: Rectangle {
                    width: 340px;
                    height: 110px;
                    background: Colors.panel;
                    border-width: 1px;
                    border-color: Colors.panel-text;
                    border-radius: 6px;
                    TouchArea { clicked => { root.about(); } }
                    VerticalLayout {
                        padding: 20px;
                        spacing: 10px;
                        PanelText {
                            text: Labels.about-text;
                            font-size: 16px;
                            color: Colors.panel-text-active;
                            horizontal-alignment: center;
                        }
                        PanelText { text: Labels.slint-credit; horizontal-alignment: center; }
                    }
                }
            }
            HorizontalLayout {
                height: 24px;
                padding-left: 12px;
                padding-right: 12px;
                spacing: 20px;
                PanelText {
                    text: root.status;
                    horizontal-stretch: 1;
                    overflow: elide;
                    accessible-live-region: AccessibleLiveness.polite;
                }
                PanelText { text: root.position; }
                PanelText {
                    text: Labels.about;
                    accessible-role: button;
                    accessible-label: self.text;
                    accessible-action-default => { root.about(); }
                    TouchArea { mouse-cursor: pointer; clicked => { root.about(); } }
                }
            }
        }
    }
}
