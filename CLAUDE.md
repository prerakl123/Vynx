Read README.md, then docs/PLAN.md and tracking/decisions.csv before proposing work.

- Record each design choice in tracking/decisions.csv in the same commit as the change; update tracking/tasks.csv too.
- Do not treat `proposed` or `open` decisions as settled.
- Changes affecting startup, config load, typing or memory must be checked against tracking/budgets.csv.
- The IDE itself must not use Electron, a webview, or a JavaScript runtime.
- Do not copy code from Zed's GPL-licensed crates while the licence decision (D-019) is open.
