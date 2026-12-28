# Design prompts for Vynx

Paste these into one design tool chat, in order. Prompt 1 sets the style, so choose a direction before moving on. If the tool forgets earlier work, paste Prompt 1 again with your chosen direction.

| Prompt | Produces |
|---|---|
| 1 | Product brief, style and main window |
| 2 | Editor details, command palette and search |
| 3 | AI agents |
| 4 | First run, modes, components and settings |
| 5 | Remote work, Git, debugging, tests and terminal |
| 6 | Themes, states, small screens and uninstall |
| 7 | Handoff files for implementation |

## Already used Prompt 1?

Paste this instead of starting again:

```text
One change to the brief: this is a multi-language IDE, not a Python one. Use a mixed project called "orders-api" with a Python service (api/), a TypeScript React web app (web/) and a small Rust worker (worker/). Show Python and TypeScript files side by side in the main window, and check that the syntax colours work for both. The status bar shows the active toolchain for the current file's language. Keep the visual direction as it is.
```

## Prompt 1: brief, style and main window

```text
Design a desktop code editor (IDE) called Vynx. It is a native app for Windows, macOS and Linux, not a website. Think of the depth of PyCharm with the calm of a small, fast tool.

WHO IT IS FOR
A developer on a modest laptop, working across several languages in one project, most often Python, JavaScript and TypeScript, and also Rust, Go, C++ or Java, whose heavier work runs on a server over SSH, often with AI coding agents working alongside. They look at this screen for eight hours a day.

WHAT IT SHOULD FEEL LIKE
Quiet, precise, quick, a little warm. The code is the brightest thing on screen; the interface recedes. Dense enough for experts but never cramped. Distinctive without decoration.
Avoid: a VS Code or JetBrains lookalike, purple-blue gradients, glowing "AI" effects, glass panels everywhere, oversized rounded cards, web-page layouts, emoji as icons, mascots.

HARD LIMITS (the design must be buildable)
- It must look finished with flat fills, 1px borders and simple shadows only. Blur and translucency are optional extras and never carry meaning.
- It is drawn natively, so avoid effects that only work in a browser. No video, no animated backgrounds.
- Base spacing unit 4px. Interface text 12-13px, code 14px with 20px line height.
- Fonts must be free to redistribute: one interface family, one monospace family.
- Every colour is a named role (surface.base, surface.raised, text.primary, text.muted, border.hairline, accent.primary, status.error, syntax.keyword and so on), never a one-off value.
- Text contrast at least 4.5:1. Never use colour alone to carry meaning.
- Every action works from the keyboard, with a clear focus outline.
- Labels must survive being 40% longer in other languages. The layout must also work mirrored for right-to-left languages, while code stays left to right.
- Movement lasts at most 150ms, can be interrupted, and can be turned off.

DELIVER NOW
Three clearly different visual directions for the main window at 1440x900, dark theme. Give each a name and one sentence of reasoning. One may start from a near-black neutral with a single amber accent (#FFB454). Then stop and let me choose.

THE MAIN WINDOW CONTAINS
- Custom title bar: project name, Git branch, remote host indicator, a search field that opens the command palette, run and debug buttons, native window controls.
- Slim activity bar: Files, Search, Git, Run and debug, Tests, Agents, Remote, Components.
- Project tree with file icons, Git status marks and a highlighted active file.
- Two editor panes side by side, with tabs showing unsaved, pinned and preview states.
- In the active editor: breadcrumbs, line numbers, a pinned function header, fold arrows, Git change marks, one error with a wavy underline, a soft active-line highlight, matching brackets, an active indent guide, a minimap and thin scrollbars.
- Bottom panel with tabs: Terminal, Problems, Output, Debug console, Tests.
- Right panel, collapsed by default: Agents or Outline.
- Status bar: branch, errors and warnings, background task progress, line and column, indentation, file encoding, language, the active toolchain for that language (a Python environment, a Node version, a Rust toolchain), remote host, memory used by the IDE.

Use believable content: a mixed-language project called "orders-api" with a Python service (api/app/services/pricing.py, api/tests/test_pricing.py), a TypeScript web app (web/src/components/OrderTable.tsx, web/package.json) and a small Rust worker (worker/src/main.rs). In the main window, show a Python file in the left pane and a TypeScript React file in the right one, so the syntax colours are proven on both. Write real-looking code, not placeholder text. No language should look like the default: nothing in the layout may assume Python.
```

## Prompt 2: editor details, command palette and search

```text
Continue in the chosen direction. Same colours, type, spacing and sample project. Design these at full size, and show close-ups where detail matters.

COMMAND PALETTE (the heart of the app; give it the most care)
One floating panel near the top centre, about 640px wide. Show each as its own frame:
1. Just opened: recent files and frequent actions, before anything is typed.
2. Finding a file: "prsvc" matching api/app/services/pricing.py, and "ordtab" matching web/src/components/OrderTable.tsx, with matched letters highlighted, and the path and Git status shown.
3. Running a command: each row has an icon, name, category and its current shortcut on the right. Make Ctrl and Cmd versions.
4. Prefix modes with visible hints: files, > commands, @ symbols in this file, # symbols in the project, : go to line, ? ask an agent.
5. A command that needs more input, such as "Rename branch", stepping forward inside the same panel with a way back.
6. No results, with useful suggestions. Also the loading state for a slow remote search.
7. Searching by an old name: typing "Reformat Code" finds our "Format file" and labels it "PyCharm name".

SHORTCUT HINTS
A small, non-blocking panel at the bottom that appears after pressing Ctrl+K and lists the possible next keys.

EDITOR DETAILS
- Completion list with type icons and a documentation panel beside it.
- Hover card with type, description and links.
- Function parameter hints; inline type hints; inline error message at the end of a line.
- Quick-fix menu.
- Greyed inline AI suggestion with "Tab to accept".
- Multiple cursors; a rounded selection; the brief flash after copy and paste.
- Rename in place across files, with a preview.
- Cursor shapes: bar, block, underline, outline. Show soft blink as key frames, and the glide between two positions.
- Text being composed in Korean or Japanese, underlined, with its candidate window.

SEARCH
- Find and replace inside one file.
- Project-wide search with filters, grouped results and a replace preview.

MARKDOWN PREVIEW
Beside its source file.
```

## Prompt 3: AI agents

```text
Continue in the same style. Design how people work with AI coding agents in Vynx.

PRINCIPLES
The person stays in charge. Agents are workers with tasks, not a chat companion. Always show what an agent is doing, what it may do, and how to undo it. Agents come from different companies or run locally; treat all equally and use neutral placeholder names. Never use sparkle icons or glowing effects. Agent activity must be easy to tell from the person's own edits, and never by colour alone.

SCREENS
1. Agents panel, narrow (360px): list of tasks with state: Queued, Working, Needs you, Ready for review, Done, Failed, Stopped. Each shows agent name, task title, time, files changed and where it runs (this machine or a remote host).
2. Agents overview, full width: several agents in parallel, each in its own separate copy of the project, with "Needs you" items first.
3. New task: a text box, attached files and symbols as chips, choice of agent and model, choice of permissions, where to run, and whether to use a separate copy.
4. Task in progress: a step-by-step timeline of plan, files read, edits, commands and test runs. Steps are collapsed by default. Include pause, stop and "send a note" while it works.
5. Permission request: the agent wants to run a command. Show the exact command, folder and reason, with Allow once, Always allow in this project, and Deny. Make a stronger version for risky actions such as deleting files or using the network. It must not steal focus from typing.
6. Review: changes across several files in side-by-side and inline views; accept or reject by block, by file or all; test results beside them; a comment on a line sent back to the agent.
7. Checkpoints: a timeline of saved points with preview and "Go back to here".
8. Conflict: the person and an agent changed the same lines.
9. Agent settings: connected agents, cloud accounts, local model servers with how much memory each model needs against what is free, permissions per project, and an "Offline: block all cloud AI" switch.
10. Activity log: commands, file changes, and cost when known.
11. Inline request: select code, press a shortcut, type an instruction, and see the change in place.
12. Empty states: no agent set up; the machine is too small for local models and a remote host is suggested; connection lost while an agent keeps working remotely.

In the main window, also show the smallest hint that agents are working: a status bar item and marks in the project tree.
```

## Prompt 4: first run, modes, components and settings

```text
Continue in the same style. Design setup and customisation.

FIRST RUN (one window, eight short steps, "Skip" always visible, progress shown)
1. Choose display language, preset from the system.
2. Machine check: memory, processor, graphics, other editors found. Say that nothing is sent anywhere.
3. Bring your setup: detected VS Code and PyCharm cards, with checkboxes for shortcuts, settings, theme, snippets and recent projects.
4. Choose a mode: Lite, Remote, Python, Web, Systems, Data, Agent, Full, Custom. Each card has a one-line description, download size and expected memory. One is recommended, with the reason: "This machine has 4 GB of memory".
5. Adjust components: a grouped checklist with totals for download, disk and memory that update.
6. Look and keys: live preview of themes, cursor style and shortcut layout (Vynx, VS Code, JetBrains, Vim).
7. AI: a cloud agent, a local model, or none. None is selected by default.
8. Ready: the editor is usable while downloads continue quietly.
Also design the import report: what came over, what changed, what could not.

COMPONENT MANAGER
- Browse, installed and updates views, with search and filters.
- Component page: description, publisher, size, memory used, permissions requested, settings and versions.
- A programming language shown as a bundle whose parts can be switched separately: file mapping, highlighting, indexer, code intelligence, linting, environment, debugger, tests. Show Python and JavaScript/TypeScript side by side, because their parts differ, plus a rarely used language with only a few parts available.
- Index depth choice: off, open files, project, project and dependencies, with the disk and memory cost of each.
- Display language packs as their own section.
- States: not installed, downloading, installed, update ready, disabled, failed, offline.

SETTINGS
- Search first, categories on the left, one clear column of settings.
- Controls for: switch, choice, number with unit, text, colour, font, list, key shortcut.
- Each setting can show where its value comes from (default, mode, user, machine, host, project, folder, language) and reset it.
- "Changed only" filter, and a button to open the settings as a text file.
- Performance page: Auto, Saver, Balanced, Maximum, with a live memory view.
- Shortcut editor: search by name or by pressing keys, conflicts highlighted, and which editor each layout came from.
- Startup report: a simple timeline showing what took time when opening.
- "Do you trust this project?" prompt.
```

## Prompt 5: remote work, Git, debugging, tests and terminal

```text
Continue in the same style.

REMOTE
- Host picker from the user's SSH settings, with recent hosts and folders.
- Connecting in clear steps, including first-time setup on the server.
- Remote window: an unmistakable but calm sign of which machine this is, plus a stronger version for hosts marked "production".
- Connection lost: typing continues, unsaved work is safe, reconnecting shown quietly.
- Host panel: memory and processor use, running tasks, forwarded ports.
- Failures: wrong key, host unreachable, disk full. Say what happened and what to do.

GIT
- Changes list with staging by file and block, commit box, branch switcher.
- Side-by-side and inline differences.
- History graph, file history, line-by-line author notes.
- Three-way merge for conflicts.

DEBUGGING
- Paused at a breakpoint: highlighted line, values shown inline, variables tree, call stack, watches, breakpoints list, debug toolbar and console.
- The same view for a JavaScript app running in a browser, and one debug session covering the Python service and the web app together.
- Run configuration editor, with a Python, a Node and a Rust example.

TESTS
- Test tree grouping pytest, Vitest and cargo test results in one place, with passed, failed, skipped and running; a failure with expected against actual; run icons beside the code.

TERMINAL
- Several terminals with tabs and splits, a clickable error path, and a running task.

NOTEBOOKS AND DATA
- A Python notebook with code, a table and an image. For interactive output, show a clear "Open in browser" placeholder.
- A table viewer for large files with sort and filter.
```

## Prompt 6: themes, states, small screens and uninstall

```text
Continue in the same style.

THEMES
- The main window in dark, light and high contrast.
- Two more themes with real character, to prove the colour roles work.
- Theme studio: click any part of the window to change its colour live, with contrast warnings.
- Reactive examples: window edge while debugging, tests failing, and connected to production.

LOW-END VERSION
The main window at 1366x768 on a machine with 500 MB of memory: no minimap, no movement, no shadows beyond a border. It must look intentional, not stripped.

OTHER SIZES
2560x1440 with three editor panes, 150% scaling, and a narrow 1000px window where panels collapse in a sensible order.

MIRRORED
The main window and settings in Arabic, with code still left to right. Also the settings page in German to test long labels.

STATES FOR EVERY COMMON CONTROL
Default, hover, pressed, focused, selected, disabled, loading, error, for: button, icon button, text field, switch, checkbox, radio, dropdown, tab, tree row, list row, menu item, tooltip, badge, progress, notification, dialog, scrollbar and splitter.

FEEDBACK
Quiet notifications, background progress in the status bar, empty states, crash recovery ("Your unsaved work was restored"), update ready, and offline.

WINDOW STYLES
The title bar on Windows 11, macOS and Linux.

UNINSTALL
One honest window: what will be removed and its size, keep settings or not, export settings, and remove Vynx from remote hosts. No guilt, no survey.

BRAND
App icon at 16, 32, 128 and 512px, readable at 16px, and a file icon set for Python, JavaScript, TypeScript, Rust, Go, C++, HTML, CSS, JSON, TOML, YAML, Markdown, image, folder and unknown.
```

## Prompt 7: handoff

```text
Prepare the chosen design for an engineer building it natively in Rust with the Slint toolkit. Web code is useful only as a visual reference. Provide:

1. tokens.json: every colour role with values for each theme, font families, sizes, weights and line heights, spacing, corner radii, border widths, shadows and movement timings.
2. A component sheet: each control with exact sizes, padding, spacing, colour roles and all states.
3. Every screen as PNG at 1x and 2x, named area-screen-state-theme, such as palette-files-results-dark.png.
4. Icons as single-colour SVG on a 16px grid, plus the app icon.
5. Layout rules: minimum, default and maximum sizes of each panel, and the order in which they collapse.
6. A movement table: what moves, start, end, duration, curve, and what happens with movement turned off.
7. A list of keyboard focus order for the main window, command palette and review screen.
8. Names and licences of all fonts and icons used.
9. Known gaps: anything you were unsure about or did not design.

Check before finishing: every colour used is a named role, no screen depends on blur, text contrast passes in every theme, and all screens use the same components.
```
