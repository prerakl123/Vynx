# UI reference: the first design concepts

Written 2026-12-29 from 22 concept images and the document that came with them, all made with Gemini from [DESIGN_PROMPT.md](DESIGN_PROMPT.md). All 22 images were looked at. Use this instead of opening them again.

**The owner's framing (D-072, D-073):**

- These designs resemble VS Code and PyCharm in many ways. They are the **starting point**, not the final design. Expect the look to move away from them.
- With this many panels, and windows inside windows, the interface gets cluttered. We are to work towards the opposite: as clean as possible, with fewer clickable things visible at once (for example controls that hide and slide in at an edge), suiting as many kinds of users as possible. That work is **T-041**; section 7 is its raw material.

## 1. How to use this

| You want | Go to |
|---|---|
| The right picture | Section 2 |
| Layout of one screen | Section 3 |
| A colour, size or timing | Section 4 |
| Whether something was designed at all | Section 5 |
| Where not to copy the designs | Section 6 |
| Making it less cluttered | Section 7 |
| What to build next, and what to ask the owner | Section 8 |

Pictures are in `~/Downloads/VynxConcepts_GeminiOutput` and are not in the repository. All are 2688x1512 PNGs named `Gemini_Generated_Image_<id>.png`. Below, an id and number stand for the file: `4b1aac` is the file with no number, `4b1aac(1)` is `..._4b1aac2cee7925af (1).png`.

| Short id | Full id in the file name | Files |
|---|---|---|
| 4b1aac | `4b1aac2cee7925af` | 3 |
| 7c61cd | `7c61cd9bb58b9178` | 3 |
| 889455 | `889455ea66143d55` | 4 |
| 45d8 | `45d8a48cae1c6256` | 4 |
| fe2df9 | `fe2df9eef57385a5` | 4 |
| 5426 | `5426e51eec909ada` | 4 |

**Rules for trusting a picture:**

- The large grey star at the bottom right of every picture is the image tool's watermark, not part of the design.
- Code inside the pictures is mostly gibberish. Take layout and colour from it, never syntax behaviour or content.
- Numbers on screen (memory, download sizes, timings, costs, versions) are invented. They are not targets.
- The four-point star at the bottom right of every picture is the generator's watermark, not part of the design.
- Headings such as "GIT PANEL" or "TOP DEBUG TOOLBAR" often label the drawing and are not interface text.
- The document is the chat that produced the pictures, with no pictures in it. Images were matched to prompts by content. Its descriptions claim more than the pictures show.

**Visual direction.** The owner continued with Direction 1, "Obsidian Amber": near-black blue-grey surfaces, one warm amber accent, flat fills, 1px borders, small radii, a sans interface font and a monospace code font. Amber marks the active tab (2px top line), the active activity item (2px side bar), primary buttons, matched letters and remote or production state. Every other screen is dense: title bar, activity bar, side panel, editor, bottom panel and status bar, often all at once.

## 2. Image index

Trust: **high** = layout and labels readable and consistent; **medium** = layout usable, some garbled or impossible detail; **low** = idea only.

| File | Screen | Prompt | Theme | Most useful for | Trust |
|---|---|---|---|---|---|
| 4b1aac | Main window, Direction 1 (titled "Vynx Carbon & Amber") | 1 | Neutral dark, amber | **Main window layout** | Medium: code garbled; two title rows |
| 4b1aac(1) | Main window, Direction 2 (inferred) | 1 | Sage green | Alternative not chosen; layout toggle buttons | Low |
| 4b1aac(2) | Main window, Direction 3 (inferred) | 1 | Terracotta | Alternative not chosen | Low |
| 7c61cd | Palette, all states, on a light presentation sheet | 2 | Dark panels | **Palette** | High, except the `?` frame |
| 7c61cd(1) | Editor details sheet | 2 | Obsidian | **Completion, hover, hints, quick fix, cursors, IME** | High |
| 7c61cd(2) | Project search, find and replace, Markdown preview, chord hints | 2 | Obsidian | **Search, preview, real colours** | High |
| 889455 | Agents panel, task timeline, inline edit, permission popup | 3 | Obsidian | **Agent panel and permissions** | Medium: code garbled |
| 889455(1) | Agents overview and new task | 3 | Obsidian | Task cards, new task form | Medium: two Search icons in the activity bar |
| 889455(2) | Review, conflict, checkpoints | 3 | Obsidian | **Review and conflict** | High |
| 889455(3) | Agent settings, activity log, permissions, empty states | 3 | Obsidian | Content lists | Medium: several screens squeezed into one |
| 45d8 | First run, step 4, and import report | 4 | Obsidian | Onboarding | High for step 4; modes do not match the plan |
| 45d8(1) | Component manager | 4 | Obsidian | Language bundles, states, index depth | Medium: garbled heading |
| 45d8(2) | Settings (Performance) and trust prompt | 4 | Obsidian | **Settings screen** | High |
| 45d8(3) | Shortcut editor and startup report | 4 | Obsidian | Shortcut table | Medium: timings impossible |
| fe2df9 | Remote: hosts, connecting, failures, production banner | 5 | Obsidian | Remote | Medium: `df` output shows 55% beside "disk full" |
| fe2df9(1) | Git: changes, three-way merge, history, blame | 5 | Obsidian | Git | High |
| fe2df9(2) | Debugging, tests, run configurations | 5 | Obsidian | Debug and test panels | Medium: toolbar overlaps tabs; code garbled |
| fe2df9(3) | Notebook, table viewer, split terminals | 5 | Obsidian | Notebook, table, terminals | Medium: repeated table rows |
| 5426 | Themes, theme studio, reactive window states | 6 | Five themes | Reactive states | Low for theme colours (thumbnail text garbled) |
| 5426(1) | 1366x768, 1000px and 2560x1440 | 6 | Obsidian | Collapse ideas only | Low: garbled, shows what was to be removed |
| 5426(2) | Control states, Arabic mirrored, German, notifications | 6 | Obsidian | German labels, notifications | Medium for those; low for states and mirroring |
| 5426(3) | Title bars, uninstall, app and file icons | 6 | Obsidian | Uninstall | High for uninstall; icons are pictures only |

## 3. Screens

Sizes are logical px estimated from pixels, assuming code lines are 20px (which makes the window about 1650px wide, not the 1440 asked for). Allow 15%. "Stated" values are from the document's layout table.

### 3.1 Main window (4b1aac)

```text
┌ traffic lights ............... title ...........................................┐ 50
│ project [remote] | branch | run run-debug bug | [ search ⌘P ] | ≡ ⇄ [SSH chip] │ 50
├──┬───────────────┬────────────────────────┬────────────────────────┬───────────┤
│AB│ PROJECT TREE …│ tab pricing.py ×     … │ tab OrderTable.tsx × … │ rail      │ tabs 38
│  │ v ORDERS-API  │ breadcrumbs            │ breadcrumbs            │ Agents    │ 25
│  │   rows        │ pinned "def ..." line  │ code            |mini  │ Outline   │ 40
│  │               │ gutter|code     |mini  │                        │ (vertical │
│  │ > OUTLINE     ├────────────────────────┴────────────────────────┤  labels)  │
│⚙ │               │ Terminal Problems Output Debug Tests   + 🗑 ^ × │           │ 170
├──┴───────────────┴─────────────────────────────────────────────────┴───────────┤
│ >< | branch | errors | indexing 84%      Ln Col | spaces | UTF-8 | Python | SSH | RAM │ 30
└────────────────────────────────────────────────────────────────────────────────┘
 50   285                  625                      625                  45
```

| Region | Estimate | Stated |
|---|---|---|
| Activity bar | 50 | 32 |
| Project tree | 285 | default 260, 180 to 420 |
| Tree row | 27 | 22, indent 12 |
| Editor tab | 38 | 32 |
| Bottom panel | 170 | default 240, min 140, max 70% |
| Status bar | 30 | not stated |
| Right panel | rail 45, collapsed | default 360, 240 to 480 |
| Editor pane | 625 | min 280, half each |

- **States shown:** active tab with amber top line; active tree row; Git letter `M` and dots; amber change bar in the gutter; wavy error with the message below the line; fold chevrons; active line; minimap; horizontal scrollbar; indexing spinner.
- **Missing although asked for:** pinned and preview tab states; visible matching brackets.
- **Later screens differ** and are closer to the chosen colours (7c61cd(2), 889455): one title bar row (logo, project chip, branch chip, centred search, Run, Debug, SSH chip, agents badge), tabs for several files, no right rail, and dot separators in the status bar.
- **Collapse order (stated):** agents panel, then sidebar (below 1000px), then bottom panel, then second editor pane (below 640px). The activity bar never collapses.

### 3.2 Command palette (7c61cd)

```text
[search icon] query ...................... [ mode name or count ]
Files  > Commands  @ Symbols  # Project  : Go to line  ? Ask agent
RECENT FILES        path ..................................[branch]
FREQUENT ACTIONS    > name ...............................[shortcut]
```

- Stated 640 wide, floating top centre, radius and 1px border; rows about 24px (estimate).
- **States:** just opened; file matches with coloured Git letters and amber matched letters; commands with shortcut keycaps; `@` symbols with kind badges and an "active" mark; `:42` with "Line 42 of pricing.py (Current: 14, Total: 184)"; `?` agent (garbled); rename branch with back arrow, field, explanation and two buttons; no results with "Did you mean"; remote search with a thin progress bar and file count; old name "Reformat Code" finding "Format file".
- **Ideas worth keeping:** mode name shown at the right of the field; prefix hints under the field with the current one highlighted; suggestions when nothing matches.
- **Not as asked:** no icons or category column; Ctrl and Cmd shown together instead of two versions; the alias badge says "Reformat", not "PyCharm name"; no `#` frame. Matched letters are highlighted on the wrong characters in places.

### 3.3 Shortcut hints (7c61cd(2), 7c61cd(1))

One row near the bottom centre: `[Ctrl+K] ...  C: Git commit · D: Git diff · F: Format selection · R: Rename · S: Git status · W: Close tab · Esc: Cancel`. We already have a corner panel instead.

### 3.4 Editor details (7c61cd(1))

| Item | Design |
|---|---|
| Completion | List (icon, signature, `[kind]` at right), selected row amber tint; documentation panel joined to its right |
| Hover card | Signature in bold, summary, footer links "Go to definition (⌘Click) · View 12 usages · Docs" |
| Parameter hint | Small box under the call, current parameter bold |
| Inline type | `subtotal: Decimal`, smaller and muted |
| Inline error | Wavy underline plus icon and message after the line |
| Quick fix | Menu of rows with a bulb icon; first selected |
| AI suggestion | Pill "Tab to accept · next" under the text. The suggestion is **not** visibly greyed |
| Multiple cursors | Amber bars on three lines |
| Selection | Rounded amber tint with border |
| Copy flash | Amber outline with a glow and "[Copied 3 lines]" (do not copy the glow or the label) |
| Rename | New name boxed in place; panel "4 occurrences across 2 files", "Enter to refactor, Esc to cancel", "Preview refactoring" box. No preview drawn |
| Cursor shapes | Bar, block, underline, outline, plus blink and glide diagrams |
| IME | Wavy underline on composing text, numbered candidate row below |

### 3.5 Search and Markdown preview (7c61cd(2))

```text
┌ title bar ────────────────────────────────────────────────────────┐
│AB│ SEARCH  Aa ab .*   │ tabs: README ● | pricing.py 📌 | OrderTable │ README (Preview) × │
│  │ Search [        ]  │ Find [   ] Replace [   ] Aa .* 1 of 4  × │ rendered headings, │
│  │ Replace [       ]  │        ^ v  Replace  Replace All         │ lists, code blocks │
│  │ [Replace All][Preview]                                        │                    │
│  │ v Filters: include [ ], exclude [ ]                           │                    │
│  │ 3 matches in 1 file; file group; "line 4: ..." with highlight │                    │
│  └─ about 450 wide ───┘                                          │                    │
│ chord hints across the bottom                                                          │
└ status bar ────────────────────────────────────────────────────────┘
```

Shows the unsaved dot and pinned tab states. The project search is a **side panel** and file find is at the **top** of the editor; both conflict with D-065 (section 6).

### 3.6 Agents

**Panel, task and inline edit (889455):** side panel about 380 wide with `+ New Task`, `Activity Log`; "Active tasks" cards (state word with icon, title, agent, place, age, files, inline buttons); "Recent and completed" one line each. All seven states appear: Needs you, Working, Ready for review, Done, Failed, Stopped, Queued. Right pane: task tab with Pause, Stop, Send note, then a timeline (done ticks, an amber permission block with Command, Folder, Reason, and `Allow once (Enter)`, `Always allow in project`, `Deny (Esc)`, pending circles). Agent edit in the editor: label `[Agent-105: draft]`, `Accept (Tab)`, `Reject (Esc)`, `Comment`, added lines with `+`. Inline request box at the bottom with model picker. A second, corner permission popup repeats the request. Status: "Agents: 1 working, 1 needs review".

**Overview and new task (889455(1)):** count pills; two-column grid of cards with a coloured header strip per state; risky command in a red box ("Risky action: Deletes files in /tmp"); new-task form as a right drawer: description, context chips with `×` and "Add file/symbol", agent and model choices, permission profile, "Run on separate copy", execution host, Start and Cancel.

**Review, conflict, checkpoints (889455(2)):** left column: changed files with checkboxes and `+/-`, test results, checkpoint timeline with `Preview` and `Go back to here`. Top bar: Accept All, Reject All, Send back with comments. Middle: inline diff with `Accept block`, `Reject block`, `Comment` and a comment box. Right: conflict view with both versions and `Use Human version`, `Use Agent version`, `Merge & Edit manually`.

**Settings, log, empty states (889455(3)):** tabs (Agents and models, Activity and cost, Permissions, Resources); offline switch at the top; local models with memory needed against free; activity timeline with cost and Export; permission rows; connection-lost and "no local agent" cards.

Not shown: agent marks in the project tree.

### 3.7 First run and import (45d8)

Own window: header with "Step 4 of 8 · Skip Setup (Esc)"; eight-step progress bar; recommendation line "This machine has 4 GB RAM, 4 CPU cores"; two-column radio cards (description, download, install, memory); `Back`, `Continue to Components (Enter)`, `Skip & Use Defaults`. A right column summarises steps 1 to 3 and the import report (imported, adjusted, could not import). Steps 5 to 8 are not drawn. Cards shown: Lite, Remote, "Python Service", "Web App", Systems, "Full IDE"; Data, Agent and Custom are missing.

### 3.8 Component manager (45d8(1))

Header with search; tabs Browse, Installed, Updates, Index Settings. Three columns: list with type filter and state badges (Installed, Update ready, Not installed, Downloading 42%, Disabled, Failed with reason) and language packs; three bundle columns (Python, JavaScript/TypeScript, Clojure with "Not available" parts) with one checkbox per part; index depth radio cards with memory and disk, then language packs.

### 3.9 Settings, trust, shortcuts, startup (45d8(2), 45d8(3))

```text
┌ Settings ── [ search ] ───────── Changed only | Open as file | Reset All ┐
│ categories │ section title                     │ trust card (separate):  │
│  ~260      │ one column of rows: label, control,│ path, source,          │
│            │ right: origin badge + Reset        │ Trust / Parent / Restricted
└────────────┴────────────────────────────────────┴─────────────────────────┘
```

- Categories: General, Editor & Typography, Formatting & Linting, Keybindings, Component Manager, Performance, Security & Privacy, AI & Agents, Terminal, Git & Remote.
- Controls: segmented profile (Auto, Saver, Balanced, Maximum), memory bar with legend, number with unit, switch, dropdown, colour swatch with hex, radio, list with "Add pattern". Origins shown: Default, Mode, User, Machine, Project, Folder (not Host or Language).
- **Shortcut editor:** search with "Capture keys", preset dropdown, filters (All, User, Conflicts, Unassigned), table Action / Keybinding / Conflict / Source, conflict rows with `Resolve`.
- **Startup report:** stepped bars with a label and note each. The figures are fiction.

### 3.10 Remote (fe2df9)

Production: full-width amber strip "PRODUCTION HOST · host · path · Write operations will prompt confirmation · Running tasks: 3", a "Production" chip in the title bar and a status item. Left: host list with state words, then host panel (CPU, memory, disk bars, forwarded ports, processes). Cards: five connection steps with tick, spinner and circle, and Cancel; host unreachable with Reason and What to do; connection lost ("Typing continues locally... Reconnecting in 3s (Attempt 2/5)", `Work offline`, `Reconnect now`); disk full. No "wrong key" card; no ordinary (non-production) remote window.

### 3.11 Git (fe2df9(1))

Three columns. Left: branch, sync counts, commit box, `Commit` and `Commit & Push`, staged and unstaged lists with per-file and per-block stage and discard, branches, file history count. Middle: three-way merge (Yours, Base, Theirs, `Accept Yours`, `Accept Theirs`) over an editable result, `Apply`, `Abort`. Right: history graph, blame list. No side-by-side or inline difference view.

### 3.12 Debugging and tests (fe2df9(2))

Floating-looking toolbar at top centre (state, Step Over, Into, Out, Restart, Stop, each with its key) and a line naming both debug targets; run configuration dropdown. Two editors with breakpoint dots, highlighted paused line and inline values. Bottom split: left tabs Variables, Call Stack, Watches, Breakpoints, Debug Console; right tabs Tests (count in the tab), Problems, Output, Terminal, with pytest, Vitest and cargo groups and one failure showing expected and actual with location. Run configurations: a small list of three with `Save & Debug`, not an editor form. No skipped or running tests.

### 3.13 Notebook, table, terminal (fe2df9(3))

Left: notebook with markdown, numbered cells, table output, chart image, and "Interactive Output: Open in browser". Top right: table viewer with filter box, sort dropdown, sortable headers, "Rows 1-24 of 142,803", Prev and Next. Bottom right: terminal tabs with a state icon and word ("running", "failed", "idle"), `+ New Terminal`, two splits, underlined `file:line:col` path.

### 3.14 Themes and states (5426, 5426(2))

- Five themes as thumbnails only: Obsidian Amber, Sand & Ink (light), Stark Obsidian (high contrast), Forest Moss & Zinc, Cedar & Earth.
- Theme studio: selected part, role, inherited role, hex and pipette, contrast list with `Auto-fix`, role list, export. The clickable window itself is not drawn.
- **Reactive states:** 2px window border plus a labelled tab at the top: amber "PAUSED AT BREAKPOINT · file:line" with a small toolbar; red "TEST FAILURE · file:line"; production strip with hatched corners.
- **Control states:** the grid has 8 states by 18 controls, but only Button and Icon Button are filled. Focused = amber border; error = red border; disabled = dim; loading = spinner; progress = segmented bar.
- **Notifications:** small card with a coloured left edge and `×`; crash recovery card with `Keep restored files (Enter)` and `View changes`; one status line for indexing, offline and update.

### 3.15 Sizes, mirroring, window styles, uninstall, brand

- **5426(1):** low-end drops to 11px interface and 12px code on 18px lines and says "Lite Engine (No background indexing)", but still draws a minimap. At 1000px the activity bar shortens and status items become pills. 2560x1440 has three panes.
- **5426(2):** Arabic mirrors the activity bar, tree and breadcrumbs; code stays left to right. Arabic settings were not made. German labels fit in a two-column form.
- **5426(3):** title bars for Windows, macOS and GNOME with a centred search. Uninstall (680 wide): sizes, "Keep user settings" checkbox, `Export settings`, "Remove remote daemon from SSH hosts", `Uninstall Vynx (Enter)`, `Cancel (Esc)`. App icon is an angular amber "V" at 512, 128, 32 and 16. File icons for the 15 kinds asked (YAML is labelled "gaml").

## 4. Visual tokens

**STATED** = written in the document or in a picture. **ESTIMATED** = measured from pixels. Nothing here is a file we can load.

### 4.1 Dark "Obsidian Amber" (STATED)

| Design role | Value | Our token | Note |
|---|---|---|---|
| surface.base | #0B0D11 | surface.primary | ESTIMATED in later pictures: #0C0F14 to #0D1015 |
| surface.raised | #12151C | surface.secondary (panels) | Pictures agree (#12151C) |
| surface.overlay | #181D26 | surface.raised (palette, popups) | |
| surface.sunken | #08090C | **none** | Text fields |
| surface.active_line | #161A22 | surface.line_highlight | |
| surface.selection | #242018 | surface.selection | Only 1.20:1 against base; ours is 1.44:1 |
| border.hairline | #1F232B | border.default | |
| border.focus | #FFB454 | border.focus | |
| border.subtle, border.strong | #161920, #2D3543 | **none** | |
| accent.primary | #FFB454 | text.accent, cursor.primary | |
| accent.hover, active, muted | #FFC475, #E69E45, #40301B | **none** | |
| text.primary / secondary / muted | #E4E6EA / #A1A6B0 / #6C727D | same names | muted fails contrast |
| text.disabled, on_accent | #424750, #0B0D11 | **none** | |
| status.error / warning / success / info | #D45242 / #E5823B / #62B262 / #4A90E2 | same names | |
| status.*_bg | #2C1715, #2A1D13, #122515, #131F2D | **none** | |
| syntax keyword / string / function / type | #E29F6F / #A3BE8C / #D99E44 / #74B2A8 | same names | |
| syntax number / comment / constant | #D08770 / #5C6370 / #D19A66 | same names | comment fails |
| syntax punctuation / variable | #ABB2BF / #E4E6EA | same names | |

Ours that the design lacks: `syntax.operator`, `syntax.attribute`, `surface.match`, `surface.match_active`, and all 16 `terminal.*`. The studio picture uses #888E96 for muted text, not #6C727D.

### 4.2 Light "Sand & Ink" and high contrast (STATED)

| Role | Light | High contrast |
|---|---|---|
| surface base / raised / overlay / sunken | #F6F4EE / #ECE9DF / #E2DEC9 / #EFECE4 | #000000 / #000000 / #0B0B0B / #000000 |
| active_line / selection | #E6E2D6 / #F4E7CE | #1A1A1A / #332200 |
| border hairline / focus / subtle / strong | #D4CEBD / #D97706 / #DFD9C9 / #B8AE97 | #FFFFFF / #FFB454 / #888888 / #FFFFFF |
| accent primary / hover / active / muted | #D97706 / #B45309 / #92400E / #FEF3C7 | #FFB454 / #FFC475 / #E69E45 / #40301B |
| text primary / secondary / muted / disabled / on_accent | #1E2228 / #4A525D / #737D8C / #A1ABB8 / #FFFFFF | #FFFFFF / #DDDDDD / #BBBBBB / #777777 / #000000 |
| status error / warning / success / info | #B91C1C / #D97706 / #15803D / #1D4ED8 | #FF4444 / #FFB454 / #44FF44 / #4488FF |
| syntax keyword / string / function / type | #B45309 / #15803D / #92400E / #0369A1 | #FFB454 / #44FF44 / #FFFF66 / #44FFFF |
| syntax number / comment / constant / punct / variable | #C2410C / #6B7280 / #0369A1 / #374151 / #1F2937 | #FF9944 / #AAAAAA / #FF44FF / #FFFFFF / #FFFFFF |

Light status backgrounds: #FEE2E2, #FEF3C7, #DCFCE7, #DBEAFE. Forest Moss & Zinc (#111815, #161F1B) and Cedar & Earth (#171310, #1E1713) have no full set of values.

### 4.3 Contrast (computed, WCAG, limit 4.5:1)

"Surfaces" are base, raised, overlay, sunken, active line and selection; the figure is the lowest to highest.

**Dark, failing:**

| Text | Ratio | Passing replacement (lowest ratio) |
|---|---|---|
| text.muted #6C727D | 3.35 to 4.12 | #888E96 (4.91) |
| syntax.comment #5C6370 | 2.68 to 3.29 | #888F9D (4.99) |
| status.error #D45242 | 3.93 on selection, 4.09 overlay, 4.22 active, 4.42 raised; passes only base and sunken | #E5695B (5.02) |
| error on error_bg | 4.10 | #E5695B (5.24) |
| text.disabled #424750 | 1.74 to 2.13 | exempt in WCAG, but hard to see |
| border.hairline on base, raised | 1.23, 1.16 | fine for dividers, not as the only edge of a control |

Dark passing: primary 12.98 to 15.93; secondary 6.64 to 8.15; accent 9.20 to 11.29; other syntax 5.70 or better; on_accent 8.65 to 12.41.

**Light, failing (much worse):**

| Text | Ratio | Passing replacement (lowest ratio) |
|---|---|---|
| accent and warning #D97706 | 2.36 to 2.90 | #8F3F06 (5.39) |
| white on accent #D97706 | 3.19 | white on #B45309 (5.02) |
| warning on warning_bg | 2.86 | #92400E (6.37) |
| text.muted #737D8C | 3.08 to 3.79 | #555C69 (4.97) |
| keyword #B45309 | 3.71 to 4.57 | #8F3F06 (5.39) |
| string, success #15803D | 3.71 to 4.56 | #116532 (5.30) |
| number #C2410C | 3.83 to 4.71 | #9A3412 (5.40) |
| comment #6B7280 | 3.57 to 4.40 | #525C6B (5.01) |
| type, constant #0369A1 | 4.39 on overlay only | #075985 (5.59) |

**High contrast:** passes except disabled #777777 (3.42 to 4.69) and error #FF4444 at 4.50 on selection (borderline). The prompt's picture claims 7.5:1 throughout, which these two do not meet.

The theme studio picture's own figures are wrong: it says 5.8 for primary on #12151C (is 14.62), 4.6 for #888E96 (is 5.53) and 3.1 for error (is 4.42). Our three built-in themes are the safer base.

### 4.4 Type, spacing, shape, motion

| Item | STATED | Ours today |
|---|---|---|
| Interface font | Inter (OFL) | System default |
| Code font | JetBrains Mono (OFL) | System monospace |
| Sizes | caption 10, small 12, base 13, code 14, header 16, title 20 | 12, 13, 16; code 14 |
| Line heights | 16, 18, code 20, header 22 | code 1.4 × size = 20 |
| Weights | 400, 500, 600, 700 | 400, 700 |
| Spacing | 4, 8, 12, 16, 20, 24, 32, 48, 64 | 4, 8, 12 |
| Radii | 0, 2, 4, 6, pill | 4, 6 |
| Borders | hairline 1, focus 1.5, active 2 | 1 |
| Shadows | **not given** (only "drop-shadow" on popovers) | none |
| Durations | 80, 120, 150 ms; off = 0 | motion switch exists |
| Easing | cubic-bezier(0.16, 1, 0.3, 1) | cursor uses its own glide |

Movement table (STATED): palette 110 ms (from "0% scale"); cursor glide 80 ms; pane resize follows the drag; panel open 120 ms width change; copy flash 140 ms; completion 70 ms. Each becomes instant with motion off.

Component sizes (STATED): primary and secondary button 28 high, 12 side padding; icon button 24 or 28; text field 28, 8 padding; switch 28x16 with 12 thumb; checkbox 14, radius 2; dropdown 26; editor tab 32; tree row 22, indent 12; tooltip up to 320 wide, padding 6x10; splitter 1px line with a 16px handle.

ESTIMATED from 4b1aac, which is neutral rather than the stated blue-black: chrome #15161A to #16151A, editor and terminal #0D0E10 to #0E0F11. From 7c61cd(2): panel #12151C, status #13161D, button #2A313B, field #1D2228. From 45d8(2): primary button about #FBB158, selected category #312A20.

## 5. Coverage against the prompts

| Prompt | Delivered | Missing or wrong |
|---|---|---|
| 1 Main window | Three directions, one chosen; all main regions | Pinned and preview tabs; 1440x900; main window never redrawn with the final tokens. "Not a lookalike" not met |
| 2 Editor, palette, search | Nearly every item | `#` mode frame; separate Ctrl and Cmd versions; icons and category in command rows; "PyCharm name" label; replace preview; rename preview; greyed suggestion |
| 3 Agents | All 12 screens in some form | Side-by-side review view; agent marks in the tree; screen 9 and empty states only as cards |
| 4 Setup and settings | Mode step, import report, component manager, settings, trust, shortcuts, startup | First-run steps 5 to 8 as screens (1 to 3 only summarised); Data, Agent, Custom cards; component versions and settings; offline state; Host and Language origins; key-shortcut control inside settings |
| 5 Remote, Git, debug, tests, terminal, data | Most | Wrong-key failure; side-by-side and inline Git differences; line-by-line blame beside code; run configuration editor; skipped and running tests; run icons beside code (garbled) |
| 6 Themes, states, sizes | All headings appear | Full-window themes (thumbnails only); most control states (16 of 18 rows show no states beyond a sample); Arabic settings; a low-end window without minimap; empty states |
| 7 Handoff | Text in the document only | **No handoff files at all** |

**Prompt 7 items:**

| # | Asked | Exists |
|---|---|---|
| 1 | tokens.json | Text in the document: three themes, no shadows. No file |
| 2 | Component sheet | A table of about ten controls, partial states |
| 3 | PNG of every screen at 1x and 2x, named | None. Only a table of intended names; the pictures are multi-screen composites with random names |
| 4 | SVG icons and app icon | Four path strings in text (file, search, git, debug). No SVG files, no app icon |
| 5 | Layout rules | Table (4.4 and 3.1) |
| 6 | Movement table | Table |
| 7 | Focus order | Short list for main window, palette, review |
| 8 | Fonts and licences | Inter and JetBrains Mono (OFL); icons "custom, MIT / Apache-2.0" |
| 9 | Known gaps | Two only (font rendering, input methods); far fewer than the real gaps |

**Answers:**

- **T-038 (design prototype):** **not finished as the prompts define it**, because the Prompt 7 handoff is missing. As a concept prototype (D-072) it is enough. Recommendation: the owner accepts it as concept-complete and closes T-038, with tokens and component sizes taken from this file and fixed during T-039. More rounds with an image generator are unlikely to give usable handoff files.
- **T-039 (panels and theme tokens):** **can start** (recommendation), beginning with the theme and the existing controls. Not as a straight transcription: fix the contrast failures and decide the questions in section 8 first where they apply.
- **T-013 settings screen:** **can start.** 45d8(2) plus section 4.4 is enough for layout and controls, and the engine is done. Missing control states have to be designed by us.

## 6. Conflicts, each with a recommendation

| # | Conflict | Recommendation |
|---|---|---|
| 1 | Main window is very close to VS Code (activity bar, tree, tabs, corner remote button, Outline, layout toggles); Prompt 1 said to avoid this | Recommended: take colour and component style now; take structure only where a feature needs it. Diverge through section 7 |
| 2 | D-065: one bar at the bottom for file and project search. Designs use a side panel and a top find bar | Keep D-065. Move include and exclude filters and grouping by file into our bottom bar |
| 3 | Permission and agent buttons bind Enter, Tab and Esc (`Allow once (Enter)`, `Accept (Tab)`), which would steal typing; the prompt forbids taking focus | Keys act only when the request has focus; reach it with a shortcut. Never default a risky action to Enter |
| 4 | `Uninstall Vynx (Enter)` makes the destructive action the default | Default to Cancel |
| 5 | Contrast failures (4.3) | Use the passing replacements; add any new theme to the existing contrast check |
| 6 | Glow on the copy flash; emoji-style bulb in first run | Flat fill flash; our own icons |
| 7 | Palette opens by scaling from 0% | Fade or appear at once: scaling costs CPU redraw |
| 8 | Blink drawn as "150ms fade"; glide as a fixed curve | Keep D-026 and E-02 as built |
| 9 | Colour alone in places: tree Git dots, memory bar segments | Add letters or labels |
| 10 | Python, Rust and Go file icons copy project logos and a mascot | Draw neutral letter icons; check licences before using any logo |
| 11 | Modes renamed ("Python Service", "Web App", "Full IDE") and three missing | Keep the names in PLAN section 6 |
| 12 | Python intelligence shown as Pyright | ty is the proposed default (D-022, not settled) |
| 13 | Left pane, toolchain and notebook are always Python | Fine as sample content; keep labels and defaults language-neutral |
| 14 | "Offline: block all cloud AI & remote telemetry" implies telemetry exists | Say "block all cloud AI" |
| 15 | ⌘K is "Git commit" in the palette sheet but a prefix key in the hints; ours uses `mod+k` as a prefix | Keep our keymap; ignore shortcuts in pictures |
| 16 | Custom title bar with search and run buttons | Keep the system frame for now (E-13 is M4) |
| 17 | Terminal drawn under the editors only, as one tab of five. Ours spans the window with its own tabs | Keep ours. Add Problems and other tabs only when they have content |
| 18 | Selection #242018 is barely visible | Use a stronger selection colour |
| 19 | Amber is accent, warning-like and production | Keep warning and production marked by icon and words as well |
| 20 | Dashboards of cards (agent overview, agent settings, remote) read like web pages and put several screens in one | One subject per screen; lists before cards |
| 21 | Bundling Inter and JetBrains Mono adds size and load work | Check `tracking/budgets.csv` before bundling; system fonts until then |

No design needs a webview: rich notebook output is correctly a browser link (D-000). Blur appears only as an optional Windows effect in the document.

**Compared with what is built** (`feature/m1-connect`): tabs (180x32), a question bar, editor panes, a bottom search bar with results, a bottom terminal with tabs, a 24px status line (message, position, About), a palette 620 wide, a next-keys corner panel and an About box. No title bar of our own, activity bar, project tree, breadcrumbs, minimap or settings screen. The About entry carries Slint's required credit and must stay reachable. **Today's window is already far less cluttered than the concept.**

## 7. Clutter audit (feeds T-041)

Counted on 4b1aac, as things that look clickable. A picture cannot show what really responds, so treat totals as estimates.

| Region | Count | What |
|---|---:|---|
| Window controls | 3 | Close, minimise, maximise |
| Toolbar row | 8 | Branch, run, run with debug, debug, search, two unlabelled icons, SSH chip |
| Activity bar | 9 | Eight views and settings |
| Right rail | 2 | Agents, Outline |
| Project tree | 17 | Menu, 15 rows, Outline header |
| Left editor | 19 | Tab, close, menu, 5 breadcrumbs, pinned line, 7 fold arrows, minimap, 2 scrollbars |
| Right editor | 11 | Tab, close, 3 buttons, 5 breadcrumbs, minimap |
| Bottom panel | 10 | 5 tabs and 5 buttons |
| Status bar | 10 | Remote corner, branch, problems, indexing, position, spaces, encoding, toolchain, SSH, memory |
| **Total** | **89** | **71** without window controls and tree rows |

**Worst offenders**

1. **The same thing in several places:** remote host 4 times (title text, chip, corner button, status), branch 3, run and debug 3 buttons, search twice.
2. **Three stacked bars above the code** in each pane (tabs, breadcrumbs, pinned line), under two title rows.
3. **Activity bar:** 9 permanent icons with no labels.
4. **Status bar:** 10 items, most rarely needed.
5. **Bottom panel:** five tabs and five buttons shown although only the terminal has content.
6. **Unlabelled icons** (the two in the toolbar, "compare").

**Proposal (recommendation; try on real users first)**

| Item | Resting view | On hover or at an edge | On focus or in context | Palette and keys only |
|---|---|---|---|---|
| Title and toolbar row | Remove; system frame | | Run and stop while something runs | Search, branch switch |
| Activity bar | Hidden | Slides in at the left edge | When the side panel is open | Each view has a command |
| Project tree | Closed unless pinned | | Opens on `Ctrl+B`, can close after picking | |
| Tree and panel menus | | Row or header hover | Row or header focus | |
| Tabs | Active and unsaved tabs | Close button; others at the top edge (option) | Full list while switching | Editor list |
| Breadcrumbs, pinned line | One merged line, only after scrolling past the definition | Full path | | Go to symbol |
| Fold arrows | Only on folded lines | Gutter hover | Cursor line | Fold commands |
| Minimap | Off | | Marks in the scrollbar during search | Toggle |
| Scrollbars | Hidden at rest | Wider on hover | While scrolling | "Always show" setting |
| Bottom panel tabs and buttons | Panel closed | Buttons on header hover | Tabs only for panels with content | New, close, maximise |
| Status bar | Problems if any, production or remote host, unsaved or offline warnings | Position, spaces, encoding, language, toolchain, memory | Progress only while working | Each item's picker |
| Agents | One status item only while tasks exist | | Permission requests appear | Panel, new task |

This leaves roughly 5 to 8 chrome controls at rest against 71.

**Reaching hidden things without hover** (required, D-073):

| Hidden item | Keyboard | Touch | Screen reader | Motion off and T0 |
|---|---|---|---|---|
| Any sliding bar | A command and shortcut reveals it and moves focus in; `Esc` returns | Tap a thin, always-present handle or a "more" button at that edge | Stays in the accessibility tree while hidden | Appears and goes at once |
| Row, tab and header buttons | Focus the row, then the menu key or `Shift+F10`; `Ctrl+W` closes a tab | Long press opens the same menu | Exposed as actions of the row or tab | No fade |
| Status items | One command focuses the status bar; arrows move | "More" button at its end | All items readable; messages still announced | Instant |
| Side and bottom panels | `Ctrl+B`, `Ctrl+J`, `Ctrl+backtick` | Edge handle | Named landmarks; opening announced | No slide |
| Fold arrows, breadcrumbs | Commands | Tap the gutter or the line | Fold state said on the line | Same |

Rules for all of it:

- A setting "Always show all controls", and keyboard users are never required to know a shortcut: everything is in the palette.
- Edge reveal waits a moment before opening so it does not fire by accident, stays while focus is inside, and never covers the line being typed.
- Slides take at most 150 ms, are interruptible, and typing ends them (D-025). On T0 and with reduced motion things appear at once.
- **Never hide:** the production mark, permission requests, errors, unsaved state, connection loss.
- In the current Slint code `visible: false` hides things. Check whether that also removes them from screen readers before using it for reveal.
- Offer levels (simple, standard, full; E-34) and test the control count in CI (E-37).

## 8. Build order and open questions

**Smallest useful step first** (recommendation):

1. Add an "amber" theme file with our token names and the passing colours. No layout change.
2. Restyle existing pieces: tab active line, shortcut keycaps in palette rows, spacing and radii from 4.4.
3. Palette: width 640, mode name at the right, prefix hints, recent files before typing.
4. Quiet defaults first: hide status items that are not needed, add the "Always show" setting and the control-count test.
5. Status items open their palette pickers (theme, language, position).
6. Settings screen (T-013): search, categories, one column, origin and reset, "Changed only", open as file.
7. Project tree as an on-demand side panel (`view.side_panel`), without an activity bar.
8. Trust prompt and first-run steps, as their milestones arrive (T-019).
9. Problems tab, breadcrumbs and completion with M2 (T-017); agents, Git, debugging and remote screens with M3 and M4.

**Questions for the owner**

1. Is amber (Direction 1) to be the default, or one theme beside our current dark?
2. Accept the concept as T-038 done, and drop the Prompt 7 files?
3. Activity bar: none, hidden at the edge, or always there?
4. Is the project tree open at first start?
5. Which interface level is the default: simple or standard?
6. Keep the system title bar, or draw our own later?
7. Keep D-065 as is, now that there is a side-panel search design to compare?
8. Bundle Inter and JetBrains Mono, or use system fonts?
9. Should production state tint the whole window edge?
10. Are the two extra themes (Forest, Cedar) wanted?
