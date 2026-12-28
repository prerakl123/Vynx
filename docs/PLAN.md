# Plan: a native, modular IDE

Working name: **Codefinch**. Written 2026-12-28. Identifiers like D-004 refer to rows in `tracking/decisions.csv`.

## 1. Summary

Build a Rust IDE as a small core plus downloadable components. The user picks a mode (Lite, Python, Remote and so on) during onboarding, and only that mode's components are installed. The interface and the engine are always separate, so remote work uses the same path as local work instead of being added later.

Five conclusions shape everything else:

1. **The core can be small; language intelligence is the memory problem.** In our test, the Python language servers ranged from 66 MB to 432 MB on the same project (section 3). Which server a mode picks matters more than any optimisation in our own code.
2. **500 MB is realistic for Lite and Remote modes, and for local Python with a lean server.** It is not realistic for every language running locally. On such machines, heavy projects belong on a remote host.
3. **The interface must work without a GPU.** An old Pentium often has no usable modern graphics driver. Zed requires Vulkan on Linux and DirectX 11 on Windows, so this is a real gap to fill.
4. **Matching PyCharm across the board is not a sensible first goal.** Start with excellent Python plus excellent remote, then widen through components.
5. **The largest technical unknown is the UI toolkit.** Milestone M0 settles it with measurements before product code is written.

## 2. Who it is for, and what it competes with

**First user:** a developer on a modest laptop, writing Python, whose heavier work runs on a server reached by SSH.

**Position:** *The full IDE for the machine you actually have.*

| Product | Relevant fact | What it means for us |
|---|---|---|
| VS Code | Electron. Its Marketplace terms limit use to Microsoft's own products | Extensibility is the bar to match; its Marketplace is not available to us |
| PyCharm | Core features are free; SSH/WSL/Docker remote development is Pro | Remote for everyone is a clear difference |
| JetBrains remote | Current GoLand docs ask for at least 4 vCPUs and 8 GB RAM on the *host* | A small host agent opens up cheap servers |
| JetBrains Fleet | Stopped in December 2025; JetBrains said it could not find a distinct niche for it | "Lighter all-rounder" is not enough. Keep the position narrow |
| Zed | Rust, very fast, SSH remote, debugger, WASM extensions. Needs a capable GPU | Strongest competitor. Do not compete on speed with a good GPU; compete on low-end hardware, modularity and IDE depth |
| Lapce | Rust, remote-first design; user reports of rough edges | Closest architecture. Study its proxy design and its stability problems |
| ecode | C++, native and lightweight, with LSP, debugger, Git and terminal | Shows small native editors are feasible, and that light weight alone does not win users |

**Not in the first releases:** real-time collaboration, a built-in AI assistant, running VS Code extensions, mobile, and 32-bit CPUs. AI can arrive later as an ordinary component, never as part of the core.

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

"500 MB machine" has to include the operating system. We assume a light 64-bit Linux desktop that leaves roughly 250–300 MB free. Windows 10 and 11 need more than 500 MB themselves, so the smallest tier is Linux only.

| Tier | Machine | What we promise | Our memory limit |
|---|---|---|---|
| T0 | 500 MB RAM, 2 old 64-bit cores, no GPU, Linux | Lite, Remote, or Python with a lean server and open-files indexing | 120 MB for interface + engine |
| T1 | 4 GB RAM, 2–4 cores | Any single-language mode locally | 250 MB, excluding language servers |
| T2 | 16 GB or more | Full mode, several languages, deep indexing | No fixed limit; caches grow with free memory |

These limits are targets, not results. M0 tests whether 120 MB is achievable. The minimum CPU is baseline x86-64 (no AVX), with faster code paths chosen at run time.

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

**CPU drawing first, GPU optional (D-004).** Only changed regions are redrawn. GPU drawing switches on when a suitable driver is present.

**UI toolkit is open (D-005).** Two candidates go head to head in M0:

- **Slint:** has a documented CPU renderer with partial redraw, and better reported accessibility and input-method support than most Rust toolkits. Risks: licence terms (GPLv3, royalty-free or paid) and whether a custom code-editor surface fits well.
- **Own thin layer** from existing crates (winit, softbuffer, a CPU rasteriser, parley or cosmic-text, taffy, AccessKit): full control and likely the smallest. Risk: months of extra widget work.

GPUI and Floem are not in the first round: GPUI is built around the GPU, and Floem had reported input-method and accessibility gaps. Slint is the favourite unless it misses the limits, because it saves the most work.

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
| Full | Every first-party component. | T2 |
| Custom | Start from the bare core and choose everything yourself. | T0 |

The exact contents are in `tracking/components.csv`. The host agent used on remote servers is installed automatically and is not a mode users choose.

**Onboarding, one short pass:**

1. **Check the machine** (memory, cores, graphics) locally. Nothing is sent anywhere.
2. **Choose a mode.** One is recommended with a reason, such as "This machine has 1 GB of memory, so we suggest Lite or Remote." Each card shows its description, contents, download size and expected memory.
3. **Adjust components.** Tick or untick; totals update as you go.
4. **Pick a look and keys.** Live theme preview; VS Code, JetBrains or Vim keys; optional settings import.
5. **Start working** while downloads continue. The editor is usable straight away.

"Skip" gives Lite. Later, opening a file the IDE cannot fully support shows one quiet offer to add that language. Modes can be switched without reinstalling, set per project, exported, and shared with a team. Switching mode turns components off but never deletes them without asking.

## 7. Settings

**Every setting is typed and described once.** That description produces the settings screen, search, validation, documentation and completion in the settings file. Components add their own settings the same way, so nothing is configurable only through hidden text.

**Order, with later layers winning:** defaults → mode → user → this machine → remote host → project → folder → language. Any setting can show its value at each layer and which one won.

**Scope:** editor, appearance, keys, languages, indexing, performance, remote hosts, terminal, Git, debugging, tests, tasks, privacy and updates, and components.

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

**Targets:** agent under 60 MB of memory when idle, excluding language servers; typing speed unaffected at 200 ms of network delay; reconnection within 3 seconds of the network returning.

**Security:** the agent opens no network port, all traffic stays inside SSH, and the remote host is not trusted to run anything on the local machine.

## 10. Interactive themes

A theme is data, never code, so it is safe to share and quick to load.

- **Basic:** interface and syntax colours, fonts, spacing, icons, corner shape, density.
- **Reactive:** elements respond to events such as test results, debug mode, Git branch, remote host or time of day. Example: the window edge turns amber on a production server.
- **Motion:** short transitions and cursor effects from a fixed set.
- **Theme studio:** click any part of the interface to change its colour live, with contrast checks.

Motion turns off under `Saver`, on battery if chosen, when the system asks for reduced motion, or when drawing misses its time limit. Accessible light, dark and high-contrast themes ship first.

## 11. Milestones

Each milestone ends on evidence, not a date. Calendar estimates need your weekly hours and whether others will contribute (section 14).

| Milestone | Delivers | Done when |
|---|---|---|
| **M0 Prove it** | Two UI toolkit experiments and a protocol experiment | One toolkit opens a 100 MB file, scrolls and types within limits, without a GPU, under 120 MB; D-005 is decided |
| **M1 Editor** | Core editor, settings, keymaps, themes, search, terminal, budget checks | We can edit this project in it all day without losing data |
| **M2 Components** | Component manager, language parts, modes, onboarding, LSP | A new user goes from download to a working Python setup without reading documentation |
| **M3 Remote (Alpha)** | SSH agent, reconnection, remote terminals and languages | A full working day on a remote host, including dropped connections |
| **M4 Python IDE (Beta)** | Debugging, tests, environments, Git, refactoring; Windows and macOS | Outside testers can use it as their main Python IDE; T0 confirmed on real hardware |
| **M5 1.0** | Accessibility, stable component interface, signed updates, documentation | No known data-loss bugs; all hard limits met on every platform |
| **After 1.0** | Web, Systems and Data modes, notebooks, component registry, WSL and containers | Ordered by user demand |

Linux comes first through M3, with Windows and macOS built automatically from M1 so portability problems appear early.

**Smallest version worth showing people:** M3. A tiny native editor with solid SSH remote work is already useful and distinctive.

## 12. Releases

- **Channels:** Nightly (automatic), Preview (every few weeks), Stable. One yearly long-term release only after 1.0 and only if users ask.
- **Versions:** semantic versioning, `0.x` until M5. The remote protocol and component interface have their own version numbers.
- **Compatibility:** the IDE always installs the matching agent on hosts. After 1.0, components keep working for at least one major version.
- **Packages:** plain archive first, then AppImage, `.deb`, Windows installer and macOS disk image. Updates are signed and can be rolled back.
- **No paid or cut-down builds planned.** Modes cover differing needs.

## 13. Name

Names are protected by *trademark*, not copyright, and no name is immune. What you need is a name nobody else is using for software, that you could register yourself. Distinctive invented words are also easier to rank in search.

**Recommendation: Codefinch.** Finches are small and light, and Darwin's finches are known for adapting to their niche, which is what modes do. It is easy to say and spell, and "code" signals the subject.

| Name | crates.io / PyPI / npm | Web search | View |
|---|---|---|---|
| **Codefinch** | Free on all three | No matching product found | **Recommended** |
| Quillfinch | Free on all three | No matching product found | Good backup; less obviously about code |
| Codetern | Free on all three | No matching product found | Fine; may be heard as "code turn" |
| Codewren | Free on all three | Close to CodeWright, an old code editor | Avoid; Wren is also a programming language |
| Featheride | Free on all three | Similar "Feather" projects exist | Avoid; can be read as "feather ride" |
| Nimbra | Free on all three | Registered software trademark, and a Rust email app | Rejected |

**Not yet checked:** web domains, GitHub account names, app stores, and official trademark registers (USPTO, EUIPO, India and WIPO). Check these before any public use, with a trademark professional before spending on branding. Until then the name lives in one place in the code, so changing it stays cheap.

**Search visibility:** use one consistent line, "Codefinch: a lightweight native IDE", and publish pages for what people really search for, such as "lightweight PyCharm alternative", "IDE for low RAM" and "remote Python IDE over SSH", backed by repeatable benchmarks.

## 14. Risks

| Risk | Why it matters | Response |
|---|---|---|
| Scope | IDEs of this breadth are built by large funded teams | Python and remote first; milestone gates; everything else is a component |
| UI toolkit cannot do it | Forces a rewrite later | M0 decides before product code |
| Text input, fonts, screen readers | Often neglected in native toolkits, and essential for many users | Part of the M0 test, not left until the end |
| Language servers exceed small machines | We do not control their memory | Lean defaults, memory ceilings, remote hosting |
| Too many small components | Confusing choices and many combinations to test | Modes hide the detail; only modes are fully tested as sets |
| Malicious components | Developer machines are valuable targets | Signing, sandboxing, permissions, project trust |
| Few extensions at first | People stay with VS Code | LSP and DAP reuse, theme and keymap import, strong first-party set |
| Ownership | Some employment contracts claim side projects, even on personal equipment | Read your contract before publishing |

## 15. Decisions needed from you

1. **Focus:** is Python plus remote right for the first release? *Recommended: yes.*
2. **Name:** go with Codefinch as the working name? *Recommended: yes, pending the legal checks.*
3. **Licence and money:** open source, and will you want to charge for something? *Recommended: Apache-2.0, keeping the option of paid team services.* Slint's terms must be checked against this choice.
4. **People and time:** solo or with contributors, and how many hours a week? This decides whether calendar dates are possible.

M0 can start without the answers to 3 and 4.

## 16. Moving between machines

Everything is plain Markdown, CSV and Git, with no dependence on this cloud session. Once the project is in a private GitHub repository, moving to a personal laptop is a `git clone`. Build tools will be pinned in the repository in M0, so each machine gets the same versions.

## Sources

- Zed: [system requirements](https://zed.dev/docs/system-requirements), [Windows](https://zed.dev/docs/windows.html), [debugger](https://zed.dev/blog/debugger)
- JetBrains: [remote host requirements](https://www.jetbrains.com/help/go/prerequisites.html.md), [the future of Fleet](https://blog.jetbrains.com/fleet/2025/12/the-future-of-fleet/), [unified PyCharm](https://blog.jetbrains.com/pycharm/2025/04/unified-pycharm/), [PyCharm features](https://jetbrains.com/PyCharm)
- [Lapce releases](https://www.github.com/lapce/lapce/releases/latest), [ecode](https://github.com/SpartanJ/ecode)
- Microsoft: [Marketplace terms](https://www-0.nuget.org/policies/Terms), [coverage of their effect on other editors](https://www.devclass.com/development/2025/04/08/vs-code-extension-marketplace-wars-cursor-users-hit-roadblocks/1629343)
- Slint: [backends and renderers](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/); toolkit accessibility: [2025 survey of Rust GUI libraries](https://app.daily.dev/posts/a-2025-survey-of-rust-gui-libraries-gyvdgqpur) (a year old; M0 retests this)
- Names: [Nimbra trademark](https://markinton.com/trademark/nimbra-75698640), [Nimbra email app](https://producthunt.com/products/nimbra), [CodeWright](https://www.wikipedia.org/wiki/CodeWright)

Competitor details come mostly from search summaries of these pages, so recheck them before quoting publicly.
