The plan and trackers live on the `docs/plan` branch, not here. Before proposing work, read:

    git show docs/plan:docs/PLAN.md
    git show docs/plan:tracking/decisions.csv

(Use `origin/docs/plan` in a fresh clone.)

- Record each design choice in `tracking/decisions.csv` on `docs/plan`, and update `tracking/tasks.csv` with the commit that did the work.
- Do not treat `proposed` or `open` decisions as settled.
- Never merge `docs/` branches into `main`, or copy planning documents into other branches.
- Branch prefixes are limited to `docs/`, `feature/`, `test/`, `fix/` and `release/`. Ask the owner before adding one. Keep top-level directories few.
- Check changes to startup, config loading, typing or memory against `tracking/budgets.csv`.
- The IDE itself must not use Electron, a webview, or a JavaScript runtime.
- Do not copy code from Zed's GPL-licensed crates while the licence decision (D-019) is open.
