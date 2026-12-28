# Codefinch (working name)

A native, lightweight, modular IDE with first-class remote development. No Electron, no webview, no JavaScript UI.

**Status:** planning. No product code exists yet. Next step: milestone M0 in the plan.

| File | What it is for |
|---|---|
| [docs/PLAN.md](docs/PLAN.md) | The full plan: scope, architecture, modes, settings, remote, milestones, risks |
| [tracking/decisions.csv](tracking/decisions.csv) | Every decision, with alternatives, reason and status |
| [tracking/budgets.csv](tracking/budgets.csv) | Time and memory limits that builds must meet |
| [tracking/components.csv](tracking/components.csv) | Component catalogue and which mode preinstalls what |
| [tracking/tasks.csv](tracking/tasks.csv) | Work items by milestone |
| [tools/lsp_memory.py](tools/lsp_memory.py) | Script behind the language-server memory figures in the plan |

## Working rules

- Never edit the meaning of an accepted decision. Add a new row and set the old row's status to `superseded by D-xxx`.
- Decision statuses: `proposed` (needs the owner's yes), `accepted`, `open` (needs an experiment or answer), `superseded by D-xxx`.
- A task moves `todo` → `doing` → `done`. Put the commit or evidence in `notes`.
- Everything needed to continue lives in this repository, so any machine or session can pick it up from a clone.
