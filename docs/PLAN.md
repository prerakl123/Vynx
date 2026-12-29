# Plan: a native, modular IDE

Name: **Vynx**. Written 2026-12-28. Identifiers like D-004 refer to rows in `tracking/decisions.csv`.

## 1. Summary

Build a Rust IDE as a small core plus downloadable components. The user picks a mode (Lite, Python, Remote and so on) during onboarding, and only that mode's components are installed. The interface and the engine are always separate, so remote work uses the same path as local work instead of being added later.

Six conclusions shape everything else:

1. **The core can be small; language intelligence is the memory problem.** In our test, the Python language servers ranged from 66 MB to 432 MB on the same project (section 3). Which server a mode picks matters more than any optimisation in our own code.
2. **500 MB is realistic for Lite and Remote modes, and for local Python with a lean server.** It is not realistic for every language running locally. On such machines, heavy projects belong on a remote host.
3. **The interface must work without a GPU.** An old Pentium often has no usable modern graphics driver. Zed requires Vulkan on Linux and DirectX 11 on Windows, so this is a real gap to fill.
4. **Matching PyCharm across the board is not a sensible first goal.** Start with excellent Python plus excellent remote, then widen through components.
5. **The small footprint looks achievable.** Three bare editor prototypes held a 100 MB file in 14–25 MB of memory. VS Code used 893 MB with one ordinary file open (section 3).
6. **Agents are first-class users.** Any AI agent, cloud or local, can use the IDE's own code intelligence through open protocols, and none is required.

## 2. Who it is for, and what it competes with

**First user:** a developer on a modest laptop, writing Python, whose heavier work runs on a server reached by SSH.

**Position:** *The full IDE for the machine you actually have, and for the agents working beside you.*

| Product | Relevant fact | What it means for us |
|---|---|---|
| VS Code | Electron. Its Marketplace terms limit use to Microsoft's own products | Extensibility is the bar to match; its Marketplace is not available to us |
| PyCharm | Core features are free; SSH/WSL/Docker remote development is Pro | Remote for everyone is a clear difference |
| JetBrains remote | Current GoLand docs ask for at least 4 vCPUs and 8 GB RAM on the *host* | A small host agent opens up cheap servers |
| JetBrains Fleet | Stopped in December 2025; JetBrains said it could not find a distinct niche for it | "Lighter all-rounder" is not enough. Keep the position narrow |
| Zed | Rust, very fast, SSH remote, debugger, WASM extensions. Needs a capable GPU | Strongest competitor. Do not compete on speed with a good GPU; compete on low-end hardware, modularity and IDE depth |
| Lapce | Rust, remote-first design; user reports of rough edges | Closest architecture. Study its proxy design and its stability problems |
| ecode | C++, native and lightweight, with LSP, debugger, Git and terminal | Shows small native editors are feasible, and that light weight alone does not win users |

**Not in the first releases:** real-time collaboration, our own AI model or assistant, running VS Code extensions, mobile, and 32-bit CPUs. AI support arrives as components, never as part of the core (section 11).

## 3. Can it fit in 500 MB?

Measured on 2026-12-28 on a 4-core Linux container, using Django (about 534,000 lines of Python). Each server opened one large file, answered one hover request where supported, and was sampled for 40 seconds. Memory is PSS for the whole process tree.

| Process | Memory at end | Note |
|---|---:|---|
| Ruff 0.17.8 | 25 MB | Lint and format only; returned no hover information |
| ty 1.5.0 | 66 MB | Answered hover |
| Pyright 1.1.414 | 209 MB (peak 280 MB) | Answered hover; needs Node.js |
| Pyrefly 1.5.3 | 432 MB | Answered hover |
| Node.js, idle | 34 MB | An empty process, before any extension |

**Limits of this test:** one run, one project, one file, default settings. Servers do different amounts of background indexing, so this shows idle cost after opening a project, not general quality. Usage will grow as more files open. Repeat it with `tools/lsp_memory.py`.

### Compared with rivals

| Editor | Memory | Download | Installed |
|---|---:|---:|---:|
| VS Code 1.151.1, Django open, one file, no extensions, AI features off | 893 MB after 42 s | 263 MB | 965 MB |
| Zed 1.33.0 | Not measured; needs a GPU driver | 99 MB | Not measured |
| PyCharm 2026.3.1, stopped at its licence screen, no project open | 1,013 MB | 1,453 MB | 4,074 MB |

The PyCharm memory figure is from first launch only, before accepting its licence, so it is not a like-for-like comparison with a project open. VS Code ran on a virtual display without a GPU, which can raise its memory use, so expect a lower figure on a normal desktop. Our rule is to use **no more than a quarter of VS Code's idle memory in the same test** (D-034), and to publish the test so others can repeat it.

### M0 results

The same bare editor was built three ways (code on `feature/m0-ui-toolkit`). Each opened a 100 MB, 2.7-million-line file at 1366×768, drew on the CPU, and was limited to 120 MB of memory and one fifth of a modern CPU core.

| | Own layer only | Slint only | **Combined** |
|---|---:|---:|---:|
| Start, with the file open | 304 ms | 312 ms | 388 ms |
| Memory after scrolling | 23 MB | 16 MB | 17 MB |
| CPU time per key press | 0.31 ms | 0.57 ms | 1.40 ms |
| CPU time per scroll step | 1.38 ms | 2.93 ms | 2.96 ms |
| CPU use, soft blinking cursor | 0.51% | 1.12% | 1.38% |
| CPU use, still cursor | 0.01% | 0.02% | 0.17% |

*Combined* also draws menus, a search box, a 199-item file list and a status bar, which the others do not. Start is measured to first drawing for the own layer, and to the event loop starting for the other two. Every build kept up with the test's pace.

**Limits:** this imitates a slow machine by rationing a modern processor. A real old Pentium does each piece of work more slowly; at a guess of five times slower, a combined scroll step would take about 15 ms against a 16 ms target, which is tight. These prototypes also have no highlighting, language support or saving. Real hardware must confirm the result.

### What a 500 MB machine means

"500 MB machine" has to include the operating system. We assume a light 64-bit Linux desktop that leaves roughly 250–300 MB free. Windows 10 and 11 need more than 500 MB themselves, so the smallest tier is Linux only.

| Tier | Machine | What we promise | Our memory limit |
|---|---|---|---|
| T0 | 500 MB RAM, 2 old 64-bit cores, no GPU, Linux | Lite, Remote, or Python with a lean server and open-files indexing | 120 MB for interface + engine |
| T1 | 4 GB RAM, 2–4 cores | Any single-language mode locally | 250 MB, excluding language servers |
| T2 | 16 GB or more | Full mode, several languages, deep indexing | No fixed limit; caches grow with free memory |

These limits are targets for the real product. The minimum CPU is baseline x86-64 (no AVX), with faster code paths chosen at run time.

## 4. Architecture

```
┌──────────── user's machine ────────────┐        ┌── same machine, or remote host ──┐
│  UI process                            │        │  Engine (no display needed)      │
│  windows, editor view, themes, input   │◄──────►│  files, search, index, Git,      │
│  local copy of open files              │protocol│  terminals, tasks, settings      │
└────────────────────────────────────────┘        └───────┬──────────┬───────────────┘
                                                          │          │
                                             sandboxed WASM     separate processes
                                             components         language servers,
                                                                debuggers, kernels
```

**Rust for everything we write (D-001).** Go has a good server story, but its garbage collector and thin desktop-UI ecosystem hurt the part that matters most here. One language also lets the interface and engine share code.

**Interface and engine always separate (D-002).** They talk through one versioned protocol: over an in-process channel on T0 to save memory, over a local pipe normally, and over SSH for remote. Remote support is therefore exercised every time anyone uses the IDE.

**Typing never waits for the engine (D-003).** The interface holds the open text and draws keystrokes immediately, then sends numbered edits to the engine. Results based on an old edit number are adjusted or dropped.

**CPU drawing first, GPU optional (D-004, D-027).** Only changed regions are redrawn, and only visible lines are drawn, so file length does not matter. On capable machines the same glyph cache feeds a GPU path for 120 Hz displays.

**UI toolkit: Slint for panels, our own drawing for editor text (D-040, accepted).** The combined prototype puts an invisible native text field under our drawing. It supplies typing, input methods and screen-reader access, while we draw every visible character.

| Check | Result |
|---|---|
| Input methods | Pass. Korean was typed through IBus; composition showed live and the finished text reached the document |
| Screen-reader access | Pass at the system interface: a test client read the menus, file list, editor text, current line and cursor. Not yet tried with a real screen reader and a person |
| Mixed scripts | Pass. Hindi, Arabic, Chinese, Japanese, accents and emoji drew correctly, with the cursor in the right place in mixed Arabic and English |
| Speed and memory under T0 limits | Pass (section 3) |
| Licence | Usable free of charge, with two conditions below |

What the test taught us:

- **We must move the cursor ourselves.** Slint's field handles Home and End differently on right-to-left lines when it is hidden.
- **Slint's own cursor blink cannot be switched off directly.** It kept repainting the editor and used 0.55% CPU when idle, over our limit. Shrinking the hidden field cut this to 0.17%, which meets the 0.5% limit but not the 0.1% target.
- **Code lines need a fixed left-to-right base direction.** By default, a line starting with Arabic was reordered as right-to-left.

#### How it compared with the alternatives

Three toolkits drew the same window and ran the same test under T0 limits. Figures are the middle of three runs.

| | **Slint + own text** | Qt 6 Widgets (C++) | Floem 0.3 |
|---|---:|---:|---:|
| CPU time per key press | 1.6 ms | **0.9 ms** | 4.2 ms |
| CPU time per scroll step | 3.2 ms | **2.8 ms** | 4.0 ms |
| Time between scroll steps (16 ms planned) | 16.4 ms | **16.0 ms** | 21.5 ms |
| CPU use, soft blinking cursor | **1.7%** | 2.5% | 13% |
| CPU use, still cursor | 0.18% | 0.05% | **0.03%** |
| Memory after scrolling | **21 MB** | 27 MB | 32 MB, or 94 MB where graphics drivers are installed |
| Size to ship | **19 MB** | 55 MB of libraries | 24 MB |
| Korean input | Works | Not tested | Works |
| Screen reader can read text and cursor | Yes | Not tested | No: the field was found, but not its text |
| Licence | Free with credit, or GPL | LGPL | MIT |

Scores from 1 to 5, weighted for this project. The measurements are facts; the scores and weights are our judgement.

| Need | Weight | Slint | Qt | Floem |
|---|---:|---:|---:|---:|
| Low-end speed | 25 | 4 | 5 | 2 |
| Memory | 15 | 5 | 4 | 4 |
| Screen readers and input methods | 20 | 5 | 4 | 3 |
| Rust, one small program | 15 | 5 | 1 | 5 |
| Maturity on desktop | 10 | 3 | 5 | 2 |
| Licence freedom | 10 | 3 | 3 | 5 |
| Useful extras | 5 | 3 | 3 | 5 |
| **Weighted score** | 100 | **4.25** | 3.75 | 3.40 |
| With all needs equal | | **4.00** | 3.57 | 3.71 |
| Ignoring the Rust requirement | | 4.12 | **4.24** | 3.12 |

- **Slint wins for a Rust project.** Qt would win narrowly only if we wrote the interface in C++. Its speed lead is under a millisecond per key press.
- **Floem is the one to watch.** It has an MIT licence, built-in translations, windowless testing and a way for AI agents to drive the app. It loses today because it repaints the whole window for each cursor blink and does not give text to screen readers. We look again if both change, or if Slint fails on Windows or macOS (T-034).

Ruled out before testing, from their current code:

| Toolkit | Reason |
|---|---|
| GPUI 0.3 | The released code and main branch have only GPU renderers; a CPU renderer has been proposed |
| egui 0.38 | Its standard window layer needs a GPU driver |
| Masonry and Xilem 0.5 | Its window layer draws through a GPU interface |
| iced 0.14 | No screen-reader support in the released version |

GTK, FLTK and others were not benchmarked.

**Slint's free licence** asks for a visible Slint credit in the About screen or on the download page, and forbids exposing Slint's own interface to others. So components describe their panels through our own small format, never Slint directly (D-041). That also keeps us free to replace Slint later.

Later (2026-12-29): the recommended prototype builds, opens and runs its timed test on hosted Windows, macOS and Linux machines, and typing on Ubuntu 26.04 GNOME Wayland was smooth. On that desktop empty input-method updates arrived on keypresses; the editor should ignore unchanged ones.

Not tested yet: look and feel on Windows and macOS, input methods outside Linux X11, high-density screens and mouse selection.

**Consequences of having no webview.** Markdown preview must be drawn natively. Notebook outputs that are HTML or JavaScript (Plotly, widgets) cannot display inside the IDE; they will show a static image where one exists, or open in the browser. This is the biggest visible cost of the no-webview rule.

## 5. Components

The core contains only what every mode needs: windows, text editing, files, search, settings, themes, the command palette, and the component manager. Everything else is a component.

### Three kinds

| Kind | Used for | Isolation |
|---|---|---|
| Data | Themes, keymaps, snippets, file-type mappings, modes | No code at all |
| WASM | Third-party logic, integrations, tool adapters | Sandboxed; must request permissions |
| Process | Language servers, debuggers, Jupyter kernels, heavy first-party features | Separate process; can be killed and restarted |

Rust has no stable binary interface for plugins, so downloadable native features run as separate processes, not loaded libraries. The exception is compiled syntax grammars, which have a stable C interface; only signed first-party builds are loaded directly.

Every component declares a description, version, download size, expected memory, permissions, settings, what activates it, and which protocol versions it supports. Downloads are signed and checksummed, and can be installed from a file on offline machines. A component is not loaded until something needs it, such as opening a `.py` file.

### Languages are split into parts

A "Python" entry is a bundle. Each part can be installed, disabled, replaced or configured separately:

| Part | Role | Python example |
|---|---|---|
| Mapping | Which files belong to the language: extensions, names, first line, overrides | `.py`, `.pyi`, `SConstruct` |
| Grammar | Highlighting, folding, structure | tree-sitter-python |
| Indexer | Project-wide symbols and references | Python symbol indexer |
| Intelligence | Completion, types, refactoring | ty (default), Pyright, Pyrefly |
| Lint and format | Diagnostics and formatting | Ruff |
| Environment | Interpreters and packages | venv, uv, conda |
| Debugger | Breakpoints and stepping | debugpy |
| Test runner | Find and run tests | pytest, unittest |

Users can also map unusual file types to any installed language, globally or per project.

**Index depth is a setting per language and project:** `off`, `open files`, `project`, or `project + dependencies`. Each choice shows disk and memory use. Other controls cover excluded folders, CPU share, memory ceiling, pausing on battery, and where the index lives. Indexes sit on disk and are read on demand, so they do not have to fit in memory.

### Display language packs

The IDE's own language is a component too (D-042). To avoid confusion, the interface calls these **display languages** and the coding ones **programming languages**.

| A pack contains | Notes |
|---|---|
| Translated menus, settings, messages and onboarding | English is built in and fills any gaps |
| Regional formats | Dates, numbers, plurals, sorting and first day of the week |
| Layout direction | Mirrored panels for Arabic, Hebrew and similar; code itself stays left to right |
| Optional extras, each separate | Fonts for that script, spelling dictionary for comments, translated help |

- **What stays in the core:** drawing every script, input methods and screen-reader support. People can type and read their own language before installing any pack, provided the system has a font for it.
- **Onboarding** starts in the system's language when a pack exists, with a language picker on the first screen.
- **Packs are data only**, so they are safe to share and the community can write them. Each third-party component carries its own translations.
- **Built in from M1:** every visible text goes through a translation key from the start, because adding this later means touching every screen. An automatic check uses a fake, longer language to catch missed texts and cramped layouts.
- **Kept in English:** command names in scripts, log files and error codes, so searches and support work everywhere. The message beside a code is translated.

First packs are planned for M4, chosen by where testers are.

### VS Code extensions

We will not run them (D-009). They need a JavaScript runtime, which conflicts with the project's main rule, and the Microsoft Marketplace terms exclude other products. We can import themes, snippets and keymaps where their licences allow. Reusing the standard LSP and DAP protocols gives us most language support without extensions.

## 6. Modes and onboarding

A mode is a small text file: a description, a component list, and default settings. Modes are not separate editions; there is one product, and any mode can be changed later.

| Mode | Description shown to the user | Smallest tier |
|---|---|---|
| Lite | A fast editor with highlighting, search and a terminal. Nothing runs in the background. | T0 |
| Remote | Your screen here, your code and tools on another machine over SSH. | T0 |
| Python | Completion, environments, tests, debugging and linting for Python. | T0 with reduced indexing |
| Web | HTML, CSS, JavaScript and TypeScript, with formatting and debugging. | T1 |
| Systems | Rust, Go, C and C++, with build tasks and native debugging. | T1 |
| Data | Python plus notebooks, table viewing and database connections. | T1 |
| Agent | Work alongside AI coding agents, with review, permissions and parallel tasks. | T1, or T0 when agents run on a remote host |
| Full | Every first-party component. | T2 |
| Custom | Start from the bare core and choose everything yourself. | T0 |

The exact contents are in `tracking/components.csv`. The host agent used on remote servers is installed automatically and is not a mode users choose.

**Onboarding, one short pass:**

1. **Choose a display language**, preset from the system.
2. **Check the machine** locally: memory, cores, graphics, and which other editors are installed. Nothing is sent anywhere.
3. **Bring your setup** from another editor, or start fresh (section 12).
4. **Choose a mode.** One is recommended with a reason, such as "This machine has 1 GB of memory, so we suggest Lite or Remote." Each card shows its description, contents, download size and expected memory.
5. **Adjust components.** Tick or untick; totals update as you go.
6. **Pick a look and keys.** Live theme and cursor preview; keep your old shortcuts or use ours.
7. **AI, if you want it.** Choose a cloud agent, a local model, or none. The default is none.
8. **Start working** while downloads continue. The editor is usable straight away.

"Skip" gives Lite. Later, opening a file the IDE cannot fully support shows one quiet offer to add that language. Modes can be switched without reinstalling, set per project, exported, and shared with a team. Switching mode turns components off but never deletes them without asking.

## 7. Settings

**Every setting is typed and described once.** That description produces the settings screen, search, validation, documentation and completion in the settings file. Components add their own settings the same way, so nothing is configurable only through hidden text.

**Order, with later layers winning:** defaults → mode → user → this machine → remote host → project → folder → language. Any setting can show its value at each layer and which one won.

**Scope:** editor, appearance, keys, languages, indexing, performance, remote hosts, terminal, Git, debugging, tests, tasks, cursor and motion, sound, AI and agents, privacy and updates, and components.

**Performance settings:** `Auto`, `Saver`, `Balanced` and `Maximum` presets, each expanding to individual controls such as memory ceiling, indexing threads, animation and drawing method.

**Usability:** plain-text TOML files, live changes without restart, search by everyday words, a "changed only" view, undo, profiles, and import/export. Sync is through a file or Git repository first.

**Safety:** a project's settings cannot run programs, change tool paths or grant permissions until the user trusts that project.

## 8. Load-time limits

Each kind of configuration has a target and a hard limit, listed with all other limits in `tracking/budgets.csv`. The main ones, for the T0 reference machine with a warm disk cache:

| What loads | Target | Hard limit |
|---|---:|---:|
| All settings layers, from cache | 5 ms | 10 ms |
| All settings layers, cache rebuilt | 30 ms | 60 ms |
| Keymap | 3 ms | 8 ms |
| Theme, including switching | 10 ms | 16 ms |
| File-type mappings, all languages | 2 ms | 5 ms |
| Mode file | 2 ms | 5 ms |
| Component list, 100 installed | 10 ms | 20 ms |
| Start to usable editor | 400 ms | 800 ms |
| Key press to drawn text (95th percentile) | 16 ms | 33 ms |

**How they are enforced:**

- Every loader ships with a benchmark. A new kind of configuration cannot be merged without a row in the budget file.
- On each change, automated checks compare CPU instruction counts, which stay steady on shared build machines. A rise over 5% needs a written reason.
- Real times and memory run nightly on fixed hardware. Passing a hard limit blocks a release.
- T0 is imitated with a memory-limited, CPU-limited container for daily work. That does not reproduce an old processor, so a real low-end machine is needed before Beta.
- `Help > Startup report` shows users the cost of every config file and component, and names the slowest.

**How they are met:** text settings compile to a binary cache that is rebuilt only when a file changes; component details are read from one combined index; components load on first use.

The numbers are initial engineering targets. M0 and M1 will show which need changing, and each change is recorded as a decision.

## 9. Remote development

1. The user picks a host from their existing SSH configuration.
2. The IDE connects with the system's own `ssh`, so keys, jump hosts and hardware tokens already work (D-007).
3. It uploads a single self-contained agent to the user's home folder if the matching version is missing. No administrator rights and no internet access on the server are needed.
4. Files, search, indexing, language servers, terminals, Git and debugging run on the host. Drawing and typing stay local.
5. If the connection drops, the agent keeps terminals and tasks alive, and the IDE reconnects to them. Unsaved text stays safe on both sides.

Also planned: automatic port forwarding, per-host components and settings, and visible host memory use. Hosts start with Linux on x86-64 and ARM64. WSL and containers reuse the same agent afterwards.

**Targets:** agent under 60 MB of memory when idle, excluding language servers; typing speed unaffected at 200 ms of network delay; reconnection within 3 seconds of the network returning at 100 ms of delay, and 3.5 seconds at 200 ms (D-046).

### Results of the remote typing experiment

A test client typed 40 keys a second into a 1 MB file held on a "remote" host, over the real system `ssh`, while a tool on the host also suggested changes. Network packets were really delayed, including outages. Code is on `feature/m0-remote-typing`.

| Connection | Key press to text ready (95th percentile) | Host confirms the edit | Completion list arrives |
|---|---:|---:|---:|
| Nearby, 2 ms delay | 0.22 ms | 3 ms | 3 ms |
| Slow, 200 ms delay | 0.24 ms | 201 ms | 204 ms |
| Slow and uneven, up to 160 ms extra | 0.26 ms | 303 ms | 319 ms |
| Slow, with a 10 MB transfer running | 0.23 ms | 254 ms | 254 ms |
| Slow, one fifth of a CPU core | 0.24 ms | 201 ms | 204 ms |

Delays are for the round trip; the last two columns are typical values.

- **Typing does not feel the network.** Without a local copy, every key would take at least 200 ms to appear.
- **Nothing was lost or mixed up.** Both copies were identical at the end of every run, including outages of 1 to 12 seconds with typing throughout. Suggested changes never damaged what was being typed.
- **Completion does feel the network.** It cannot beat the delay, so the IDE should show local suggestions at once and add the host's when they arrive.

| Reconnecting after an outage | Time after the network returned |
|---|---:|
| 100 ms delay | 1.1 to 1.6 s |
| 200 ms delay, 1 to 3 s outage | 0.6 to 1.1 s |
| 200 ms delay, 5 to 12 s outage | 2.1 to 3.0 s |

**What it taught us:**

- **SSH is slow to connect.** It needs about 13 round trips, so 2.8 s at 200 ms of delay. No option we tried shortens it. The IDE therefore keeps the old connection open and races new ones against it (D-045). With a single attempt at a time, it took 3.4 s.
- **Large transfers need a limit.** Without one, completion took 0.9 s typically and 2.5 s at worst while 10 MB was moving. Allowing 256 KB on its way at a time brought this to 0.25 s, with almost no loss of transfer speed (D-044).
- **A hidden buffering trap.** Rust's standard copy function held small messages back until more data arrived. Relays must pass data on immediately.

**Not tested:** random packet loss, several files at once, and a real host far away.

**Security:** the agent opens no network port, all traffic stays inside SSH, and the remote host is not trusted to run anything on the local machine.

## 10. Interactive themes

A theme is data, never code, so it is safe to share and quick to load.

- **Basic:** interface and syntax colours, fonts, spacing, icons, corner shape, density.
- **Reactive:** elements respond to events such as test results, debug mode, Git branch, remote host or time of day. Example: the window edge turns amber on a production server.
- **Motion:** short transitions and cursor effects from a fixed set.
- **Theme studio:** click any part of the interface to change its colour live, with contrast checks.

Motion turns off under `Saver`, on battery if chosen, when the system asks for reduced motion, or when drawing misses its time limit. Accessible light, dark and high-contrast themes ship first.

## 11. AI agents

Two open protocols cover both directions (D-028), so no vendor is built in:

- **Agents inside the IDE:** the Agent Client Protocol (ACP), created by Zed and also adopted by JetBrains. Any agent that supports it can run in our agent panel. Agents without it still work in the terminal.
- **The IDE as a tool for agents:** an MCP server offering symbol search, references, diagnostics, renames, tests, debugging and Git. Agents can then ask precise questions instead of reading whole files. It works for agents running outside the IDE too.

**Cloud and local models are equal choices.** Cloud agents use the user's own account. Local models run through Ollama, LM Studio or llama.cpp, which offer a compatible interface (D-030). The IDE finds a running server and suggests only models that fit the free memory. A 500 MB machine cannot run a useful coding model, so there the model runs on the remote host.

**Working with agents safely:**

- **Permissions** per project for reading, editing, running commands and network access. The strictest useful setting is the default.
- **Separate working copies**, so several agents can work in parallel without touching the user's files.
- **Checkpoints** before each agent step, with one-click undo.
- **Review queue** to accept or reject changes by file or block, with test results beside them.
- **Activity log** of commands, file changes and, when the provider reports it, cost.
- **Secrets** such as `.env` files are withheld unless allowed.

**Built for agents as well as people:** every IDE action has a command-line form with structured output, and the engine runs without a window. On a remote host, agents keep working after the laptop closes. Agents run at lower priority, so they never slow down typing.

**Privacy:** everything is off until a provider is chosen (D-029). A single offline switch blocks all cloud AI.

## 12. Moving from another IDE

At first run, and later from the menu, the IDE looks for other editors and shows what it can bring over (D-031). Reading is one-way; the old setup is never changed.

| Order | Editors |
|---|---|
| First (M2) | VS Code, VSCodium, Cursor, Windsurf; PyCharm, IntelliJ IDEA and other JetBrains IDEs |
| Next (M4) | Vim and Neovim, Sublime Text, Zed, Visual Studio, Eclipse; Emacs shortcuts |

**What comes over:** shortcuts including personal changes, matching settings, theme and fonts, snippets, recent projects, and run configurations where they translate. Installed extensions become suggestions for matching components.

**Shortcuts:**

- Presets for VS Code, JetBrains, Vim, Sublime Text, Emacs and Visual Studio, plus our own Vynx layout.
- Any preset can be the base, with personal changes on top. Presets adapt to Ctrl or ⌘.
- Conflicts are listed with a choice, including those with system shortcuts.
- "What was this in PyCharm?" search finds a command by its old name or shortcut.
- If someone keeps pressing a shortcut from their old editor that does nothing here, the IDE offers once to add it. This is tracked only on the machine and can be turned off.

A report after import lists what was brought over, what changed and what could not be. Saved passwords and tokens are never read.

## 13. Look and feel

All 37 details, with defaults, low-end behaviour and milestone, are in `tracking/experience.csv`. They include every point from the notes supplied on 2026-12-28.

**Cursor:** soft eased blink, solid the instant a key is pressed; a glide with no bounce that changes course mid-flight; an optional stretch on long jumps; and bar, block, underline or outline shapes with configurable width, colour, glow and speed. Each part can be set separately, turned off, or set by a theme.

**Rules:**

1. Typing always wins. A key press moves any running animation straight to its final state.
2. No motion lasts over 150 ms, apart from the blink (D-025).
3. Nothing moves when nothing is happening. The cursor turns solid after 10 seconds without input, so an idle window uses almost no power (D-026).
4. One switch turns off all motion, and the system's reduced-motion setting is respected.
5. The IDE never interrupts typing with a dialog.

**Clean by default (D-072, D-073).** The first design concepts share a lot with VS Code and PyCharm. They are where the interface starts, not where it ends. The direction from there is the opposite of clutter: as few clickable things on screen as possible, with everything else one step away, so that beginners and experts are equally at home. The work is T-041, with ideas in rows E-30 to E-37, such as bars that slide in at the screen edge, controls that appear only in context, and simple, standard and full levels. One rule limits it: nothing may be reachable by hovering alone.

**Where we changed the supplied advice:**

| Advice | What we do | Why |
|---|---|---|
| Draw text only through a custom GPU shader | GPU where available, CPU otherwise | GPU-only would exclude the low-end machines this is for |
| 8–10 ms from key press to screen | 8 ms target to finished drawing at 120 Hz, 16 ms on T0 | The display adds its own delay, which we cannot control. A 60 Hz screen alone refreshes every 16.7 ms |
| Backdrop blur and translucency | Only with a GPU and system support | Costly to draw on a CPU |
| Lock-free ring buffers between threads | Ordinary channels first; change if measurements call for it | Simpler, with the same goal of never blocking typing |
| Ligatures | Supported, off by default | Many developers dislike them |

## 14. Installing and removing

**Install:** no admin rights by default, small core first, components after. File associations, the PATH command and "Open with" entries are each optional.

| System | Formats | System-specific work |
|---|---|---|
| Windows 10 and 11 | Per-user installer, winget, portable zip | Code signing to avoid security warnings, x64 and ARM64, silent install |
| macOS | Disk image, Homebrew | Signing and Apple notarisation, Intel and Apple silicon |
| Linux | Archive, `.deb`, `.rpm`, AppImage | X11 and Wayland; packages must declare needed libraries (our test failed at first without `libxkbcommon-x11`) |

Flatpak comes later, because its sandbox makes it harder to reach compilers and SSH.

**Removal:** the IDE records every file and system change it makes (D-032), so removal can be complete.

1. Show what exists and its size: program, components, indexes and caches, settings, and agents on remote hosts.
2. Choose what goes. Program and caches are ticked; settings are kept unless ticked.
3. Offer to export settings as a file.
4. Offer to remove remote agents from hosts that can be reached, and list the rest.
5. Restore previous file associations and remove the PATH entry.

There are no surveys or delays. Projects are never touched. The same choices exist on the command line for managed computers.

**Testing:** every build is installed, launched, updated and removed on clean Windows, macOS and Linux machines, comparing the system before and after. Hosted Mac build machines cover this without owning a Mac. Trackpad feel, display sharpness and animation still need a person with a Mac before Beta. Signing on macOS needs a paid Apple developer membership, and Windows signing needs a certificate, so both are costs to plan for before public releases.

## 15. Milestones

Each milestone ends on evidence, not a date. Calendar estimates need your weekly hours and whether others will contribute (section 19).

| Milestone | Delivers | Done when |
|---|---|---|
| **M0 Prove it** | Two UI toolkit experiments and a protocol experiment | The chosen toolkit passes under T0 limits with input methods and screen-reader access (*done, D-040 accepted*). The protocol experiment passes (*done*). **All experiments are done**; builds for all three systems work (*done*); the design prototype and the owner decisions in section 19 remain |
| **M1 Editor** | Core editor, cursor and motion, command-line engine, settings, keymaps, themes, search, terminal, budget checks | We can edit this project in it all day without losing data |
| **M2 Components** | Component manager, language parts, modes, onboarding, LSP, import from VS Code and JetBrains, install and removal on three systems | A new user goes from download to a working Python setup without reading documentation |
| **M3 Remote and agents (Alpha)** | SSH agent, reconnection, remote terminals and languages; agent panel and MCP server | A full working day on a remote host, including dropped connections; an AI agent completes and tests a change there, reviewed in the IDE |
| **M4 Python IDE (Beta)** | Debugging, tests, environments, Git, refactoring; inline completion, local models, GPU drawing; Windows and macOS polish | Outside testers can use it as their main Python IDE; T0 confirmed on real hardware |
| **M5 1.0** | Accessibility, stable component interface, signed updates, documentation | No known data-loss bugs; all hard limits met on every platform |
| **After 1.0** | Web, Systems and Data modes, notebooks, component registry, WSL and containers | Ordered by user demand |

Linux comes first through M3, with Windows and macOS built automatically from M1 so portability problems appear early.

**Smallest version worth showing people:** M3. A tiny native editor with solid SSH remote work and safe agent support is already useful and distinctive.

## 16. Releases

- **Channels:** Nightly (automatic), Preview (every few weeks), Stable. One yearly long-term release only after 1.0 and only if users ask.
- **Versions:** semantic versioning, `0.x` until M5. The remote protocol and component interface have their own version numbers.
- **Compatibility:** the IDE always installs the matching agent on hosts. After 1.0, components keep working for at least one major version.
- **Packages:** see section 14. Updates are signed and can be rolled back.
- **No paid or cut-down builds planned.** Modes cover differing needs.

## 17. Name

**Chosen by the owner: Vynx** (D-037). It is short, memorable and works as a command name.

Names are protected by *trademark*, not copyright. This is what we could check on 2026-12-28:

| Check | Result |
|---|---|
| crates.io, PyPI and npm | `vynx` is free on all three |
| Code editors or developer tools called Vynx | None found |
| Software companies called Vynx | **Several**, including Vynx Solutions (AI and web development), Vynx in Argentina (AI automation), Vynx in Brazil, VYNX Group (telecom and software) and VynX Solutions Hub in Peru |
| Similar names | Vynix (software), and developer tools Fynix and Nyx |
| Trademark registers, domains and app stores | **Not checked**; not reachable from here |

**What this means:**

- **Legal:** other software businesses already use the name, so registering it could be harder and an objection is possible. Search the USPTO, EUIPO, India and WIPO registers before any public release.
- **Search:** ranking for "Vynx" alone will compete with those companies. Always pair it with the subject: **Vynx IDE**. `vynx-ide` is also free on all three package registries.
- **Cost of changing:** low until the first release. The name stays in one place in the code until the legal check is done.

Fallback names with no matching product found: Codefinch, Quillfinch, Codetern.

**Search visibility:** use one consistent line, "Vynx IDE: a lightweight native IDE", and publish pages for what people really search for, such as "lightweight PyCharm alternative", "IDE for low RAM", "IDE for local AI agents" and "remote Python IDE over SSH", backed by repeatable benchmarks.

## 18. Risks

| Risk | Why it matters | Response |
|---|---|---|
| Scope | IDEs of this breadth are built by large funded teams | Python and remote first; milestone gates; everything else is a component |
| UI toolkit falls short on Windows, macOS or real old hardware | Forces a rewrite later | M0 passed on Linux; build on all systems from M1; components never touch Slint directly |
| Text input, fonts, screen readers | Often neglected in native toolkits, and essential for many users | Part of the M0 test, not left until the end |
| Requirements keep growing | Agents, import, motion and installers were all added in planning; each delays the first usable version | New ideas go into the trackers with a milestone; M1 stays limited to the editor itself |
| AI agents cause damage or leak code | They can edit files and run commands | Permissions, separate copies, checkpoints, and off by default |
| Language servers exceed small machines | We do not control their memory | Lean defaults, memory ceilings, remote hosting |
| Too many small components | Confusing choices and many combinations to test | Modes hide the detail; only modes are fully tested as sets |
| Malicious components | Developer machines are valuable targets | Signing, sandboxing, permissions, project trust |
| Few extensions at first | People stay with VS Code | LSP and DAP reuse, theme and keymap import, strong first-party set |
| Ownership | Some employment contracts claim side projects, even on personal equipment | Read your contract before publishing |

## 19. Decisions needed from you

1. **Focus:** is Python plus remote right for the first release? *Recommended: yes.*
2. **Name:** Vynx is in use by several software companies. Keep it and run a trademark check before release, or pick a cleaner name now? *Recommended: keep it for now, and check before the first release.*
3. **Licence and money:** open source, and will you want to charge for something? *Recommended: Apache-2.0, keeping the option of paid team services.* Slint's free licence allows this, with a visible credit.
4. **People and time:** solo or with contributors, and how many hours a week? This decides whether calendar dates are possible.

5. **Mac access:** do you know anyone with a Mac who could try Beta builds?

M0 is already under way; it does not depend on these answers.

## 20. Repository and moving between machines

One GitHub repository, [prerakl123/Vynx](https://github.com/prerakl123/Vynx), public for now by the owner's choice (D-038). Work is split by branch prefix (D-035):

| Prefix | Holds |
|---|---|
| `main` | Reviewed code only |
| `docs/` | This plan and the trackers, on `docs/plan`. Never merged into `main` |
| `feature/` | New work |
| `test/` | Tests and benchmarks |
| `fix/` | Bug fixes |
| `release/` | Release preparation |

**Protection has a limit.** Branch protection controls who can *change* a branch, not who can *read* it. While the repository is public, anyone can read this plan. To restrict it to chosen people later, make the repository private, or move `docs/` to its own private repository (D-036). Anything already copied by others stays public.

To continue on another machine, clone the repository and check out `docs/plan`.

## Sources

- Zed: [system requirements](https://zed.dev/docs/system-requirements), [Windows](https://zed.dev/docs/windows.html), [debugger](https://zed.dev/blog/debugger)
- JetBrains: [remote host requirements](https://www.jetbrains.com/help/go/prerequisites.html.md), [the future of Fleet](https://blog.jetbrains.com/fleet/2025/12/the-future-of-fleet/), [unified PyCharm](https://blog.jetbrains.com/pycharm/2025/04/unified-pycharm/), [PyCharm features](https://jetbrains.com/PyCharm)
- [Lapce releases](https://www.github.com/lapce/lapce/releases/latest), [ecode](https://github.com/SpartanJ/ecode)
- Microsoft: [Marketplace terms](https://www-0.nuget.org/policies/Terms), [coverage of their effect on other editors](https://www.devclass.com/development/2025/04/08/vs-code-extension-marketplace-wars-cursor-users-hit-roadblocks/1629343)
- Agent Client Protocol: [Zed](https://zed.dev/acp), [Thoughtworks Radar](https://www.thoughtworks.com/radar/platforms/agent-client-protocol-acp); local models: [Martin Fowler's site on local coding models](https://martinfowler.com/articles/exploring-gen-ai/local-models-for-coding-factors.html)
- Slint: [backends and renderers](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/); toolkit accessibility: [2025 survey of Rust GUI libraries](https://app.daily.dev/posts/a-2025-survey-of-rust-gui-libraries-gyvdgqpur) (a year old; M0 retests this)
- Name: [Vynx Solutions](https://github.com/vynx-solutions), [Vynx, Argentina](https://tracxn.com/d/companies/vynx/__QQ-XkFeidaT4ZIkQRAKqznJHuc5extvrDRVY0itLiyc), [Vynx, Brazil](https://www.zoominfo.com/c/vynx/430372927), [VYNX Group](https://vynxgroup.com/), [VynX Solutions Hub](https://vynx.group/)

Competitor details come mostly from search summaries of these pages, so recheck them before quoting publicly.
