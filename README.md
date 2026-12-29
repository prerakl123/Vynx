# Vynx: plan and trackers

This is the `docs/plan` branch. It is kept apart from the code and never merged into `main`.

| File | What it is for |
|---|---|
| [docs/PLAN.md](docs/PLAN.md) | The full plan |
| [docs/DESIGN_PROMPT.md](docs/DESIGN_PROMPT.md) | Prompts for design tools, and the handoff files needed back |
| [docs/STATUS.md](docs/STATUS.md) | Where work paused, how to resume, and lessons learned |
| [docs/UI_REFERENCE.md](docs/UI_REFERENCE.md) | What the design concepts show, and how they fit what is built |
| [tracking/decisions.csv](tracking/decisions.csv) | Every decision, with alternatives, reason and status |
| [tracking/tasks.csv](tracking/tasks.csv) | Work items by milestone |
| [tracking/budgets.csv](tracking/budgets.csv) | Time, memory and size limits, with latest results |
| [tracking/components.csv](tracking/components.csv) | Components and which mode preinstalls them |
| [tracking/experience.csv](tracking/experience.csv) | Look-and-feel details with defaults and low-end behaviour |
| [tools/lsp_memory.py](tools/lsp_memory.py) | Script behind the language-server memory figures |

## Rules

- Do not change the meaning of an accepted decision. Add a new row and mark the old one `superseded by D-xxx`.
- Decision statuses: `proposed` (needs the owner's yes), `accepted`, `open` (needs an experiment or answer).
- Tasks move `todo` → `doing` → `done`, with the commit or evidence in `notes`.
