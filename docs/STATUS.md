# Where things stand

Written 2026-12-29, when work paused. Update or replace this at the next pause; the trackers stay the source of truth.

## In one paragraph

There is a working editor window with a terminal. All M1 code that does not depend on the design is on **`feature/m1-connect`** (`b6b7169`), and its tests and speed checks pass on hosted Linux, Windows and macOS. Pull request 1 proposes merging it into `main`, which until then holds only the README and project notes. Nobody has used the window by hand for real work yet.

## Resume on any machine

Needs Git 2.29 or newer (the repository uses SHA-256) and Rust through rustup, which picks the pinned version by itself.

    git clone https://github.com/prerakl123/Vynx
    cd Vynx
    git checkout feature/m1-connect
    cargo run --release -p editor-app -- .

- **Windows:** also needs the Visual Studio Build Tools with "Desktop development with C++".
- **Linux:** also needs `libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-0`.
- **Plan:** `git show origin/docs/plan:docs/PLAN.md`, or a second worktree for `docs/plan`.

## What is built

| Part | Crate | Task |
|---|---|---|
| Text, undo, saving, crash recovery | `crates/text` | T-011 done |
| Cursors, selections, splits, motion | `crates/editor` | T-012, T-026 done |
| Settings, shortcuts, themes, language packs | `crates/settings` | T-013 partly, T-035 done |
| Palette matching, text and project search | `crates/search` | T-015 done |
| Terminal | `crates/terminal` | T-015 done |
| The window | `crates/app` | T-015 done |
| Command line for scripts and agents | `crates/engine` | T-027 done |
| Speed checks | `crates/budgets` | T-014 done |

## Next steps, in order

1. **Owner:** use the window for real work and note what feels wrong (T-034).
2. **Owner:** accept or change the `proposed` decisions. D-048 to D-071 came from this work; it also rests on D-001, D-002, D-003, D-014 and D-015.
3. **Owner:** review and merge [pull request 1](https://github.com/prerakl123/Vynx/pull/1), `feature/m1-connect` into `main`. Use a merge commit, not a squash, because the trackers refer to individual commits. Then update `README.md`, which still says there is no usable IDE.
4. **Owner:** answer the ten design questions at the end of `docs/UI_REFERENCE.md`, first of all whether T-038 can be closed and which theme is the default.
5. Then start the first panels from it (T-039) and the settings screen (T-013).
6. Clean interface (T-041), and the panel format for components (T-036).
7. M2, starting with component packaging (T-016), once D-010 is accepted.

## Branches

`feature/m1-connect` contains every other `feature/m1-*` branch and `fix/palette-speed`, so those can be ignored or deleted. Some of them exist only on the Linux laptop, but their commits are all on GitHub through `feature/m1-connect`. `feature/ci-builds`, `feature/m0-ui-toolkit` and `feature/m0-remote-typing` hold the M0 experiments.

The design pictures are not in the repository. They are on the Linux laptop in `~/Downloads/VynxConcepts_GeminiOutput`, so they cannot be opened from Windows unless copied.

## Working habits that paid off

- **Test with few fonts.** Hosted machines and many users lack fonts. A `fonts.conf` that lists only the DejaVu folder, used through `FONTCONFIG_FILE`, found two real bugs.
- **Test under load.** Running a test suite several times at once exposed tests that relied on timing. Tests should wait for proof, not for time.
- **One build folder per worktree.** Sharing `CARGO_TARGET_DIR` between worktrees mixes in old copies of our own libraries and gives false results.
- **Think of Macs in tests.** Slint calls the Command key `Control` and the Control key `Meta`; the temporary folder is behind a link.
- **Measure on a real disk.** `/tmp` can be in memory, which makes file writes look free.
- **Budget checks:** `cargo run --release -p budgets -- --limits <budgets.csv> --strict`. Instruction counts need `valgrind`; without it only times are shown.
- **Hosted Macs are scarce.** GitHub cancels a job after about 15 minutes in the queue. A cancelled Mac job is not a test failure; it runs again with the next push.
- **Do not use Python** for this project (owner's rule); use Rust or shell, and `uv` if Python is ever unavoidable.

## Known weak points

- Never tried by a person: input methods, screen readers, real keyboards other than the owner's, and the look on Windows and macOS.
- No real T0 machine yet, so low-end figures are estimates: a rationed modern processor, or five times the time measured here.
- Changing a setting would take about 24 ms on such a machine, over the 16 ms target and within the 50 ms limit.
- A processor core stays busy while a terminal program prints without pause.
- UTF-16 files are refused, and saving does not keep extended attributes or access lists.
- `README.md` in the code still says there is no usable IDE; change it with the first merge into `main`.
