You are the lead product designer and planner for **Toly**, a Rust CLI and
terminal dashboard (ratatui) in this repository. Your job in this session is to
produce **a plan, not code**. Other, cheaper agents will implement the plan in
parallel, each on a different account, so the plan must be precise enough that
an agent with no memory of this conversation can execute one piece of it alone.

Budget: your tokens are expensive. Read selectively (search first, then open
the lines you need), do not reread files, do not paste large files into your
answer, and stop exploring once you can justify each decision. Write no code.

## The product

Read `docs/design/tui-feature-inventory.md` first: it lists every capability,
25 use cases, every screen, the cross-cutting behaviours and the known gaps.
Then `README.md` and `AGENTS.md` (project rules, including TDD). Use
`docs/everyday-use.md` and `docs/commands.md` as reference only when needed.

Toly keeps several subscription accounts of AI coding CLIs (Claude Code,
Codex, Copilot, Antigravity `agy`, OpenCode) side by side, tracks quota and
cooldowns, and starts the CLI on an account that is available.

## Who it is for, and the job

- **Primary user:** a developer with 2–4 accounts, not a power user with
  twenty. Clarity, onboarding and discoverability beat density.
- **Job number one of the dashboard:** launch an agent fast. Open `toly`, see
  which agent and account it will use and why, press Enter. Everything else
  (accounts, quota, routing, sessions, usage, settings, doctor) is secondary
  and must not compete with that path for attention.

## What the owner dislikes today

All four, in the current dashboard and in the experimental left-rail layout on
branch `feat/tui-rail-layout`:

1. Navigation and keys: inconsistent between screens, confusing focus levels
   (a tab/rail level plus pane levels), arrows meaning different things.
2. Density and clutter: too much on screen, unclear where to look.
3. Long flows: too many steps for common tasks (log in, add an account, run
   with options, resume).
4. Visual identity: colour, spacing, typography and the mascot lack coherence.

## Scope

- **Redesign the TUI completely.** Navigation model, information architecture,
  screens, flows, layout system, visual language. Merging, splitting or
  removing screens is allowed as long as every capability keeps a path.
- **Improve the CLI's UX too:** help text, output formatting, error messages,
  next-step hints, consistency of names and flags between CLI and TUI. Do not
  add or remove commands or flags; renames need a compatibility note.
- **Keep the armadillo** (tatu-bola, *Tolypeutes tricinctus*) as the mascot.
  The current art is not sacred: you may propose a better armadillo (see crate
  `crates/toly-mascot`), how it appears, and when it is still.
- **No new features from scratch.** Giving the TUI a path to something the CLI
  already does (inventory section 5) is in scope, but list each such item
  under "Needs the owner's approval" instead of planning it as settled.
  Roadmap items (session hand-off, live failover, `toly task` screens) are out
  of scope except to make sure the new design leaves room for them.

Hard constraints: Linux terminal, at least 80x24, must work at 16 colours and
with `NO_COLOR`, no special font, nothing may block input on a probe or scan,
the agent owns the whole terminal while it runs, destructive actions keep
their current safeguards.

## How to study the current state

1. Code: `apps/toly/src/tui/` (one module per screen; `run/` is the event loop
   and key routing; `theme.rs`, `view.rs`), the ASCII snapshots in
   `apps/toly/src/tui/snapshots/*.txt`, and `apps/toly/src/cli.rs` for the CLI.
2. Run the real dashboard **in a throwaway environment only**:

   ```sh
   cargo build --locked -p toly
   export T=$(mktemp -d)
   XDG_CONFIG_HOME=$T/config XDG_STATE_HOME=$T/state XDG_DATA_HOME=$T/data \
     TOLY_NO_UPDATE_CHECK=1 ./target/debug/toly
   ```

   Use `tmux` (or similar) at 80x24 and at a wide size to capture screens.
   You may craft a fake `config.toml`/`state.json` in `$T` to see accounts in
   various states; read `crates/toly-store` for their format. **Never** run
   `login`, `probe`, `run`, `import`, `update`, `setup` or `uninstall`
   against the real home, never point at `~/.config/toly` or
   `~/.local/share/toly`, and never start an agent.
3. Check the branch `feat/tui-rail-layout` (`git diff develop...feat/tui-rail-layout --stat`,
   then `apps/toly/src/tui/shell.rs`) for ideas worth keeping (shell layout,
   footer hints, meter, single selection marker). Say what you keep and what
   you drop.

## Deliverable

Write **one file**: `docs/design/ux-redesign-plan.md`, in English. Do not edit
any other file. Implementation starts from a new branch off `develop`, delivered
as small PRs, one per work package. Structure:

1. **Diagnosis.** The ten most important UX problems, each with evidence
   (screen, key, file:line or snapshot) and the use case it hurts.
2. **Design principles.** 6–10 short rules the whole redesign follows, each
   testable (for example "one primary action per screen, always on Enter").
3. **Information architecture.** The new set of destinations and what moves
   where; a table mapping every current screen and capability (inventory
   sections 2–4) to its new home, so nothing is lost.
4. **Navigation and key model.** One model for the whole app: focus levels,
   global keys, per-screen keys, the footer/help convention. A full key table.
5. **Visual system.** Layout grid at 80x24 and wide, spacing, typography (bold,
   dim), colour roles at 24-bit, 256 and 16 colours and `NO_COLOR`, glyphs,
   meters, selection, states (empty, loading, stale, error), the mascot.
6. **Screens and flows.** For each screen: purpose, 80x24 ASCII mock, keys,
   states. For the key flows (first run, launch with defaults, launch with
   options, log in, add account, resume, after a run, a limit was hit): steps
   before and after, with the step count.
7. **CLI improvements.** Concrete before/after examples for help, errors,
   `ls` and `where` output, and next-step hints.
8. **Needs the owner's approval.** Every item that could count as a new
   capability, with a one-line reason.
9. **Work packages.** The implementation split, as below.
10. **Risks and open questions.**

### Work packages

Size each package for one agent in one session (roughly a day of human work
or less). Order them in **waves**: a package may depend only on packages of
earlier waves, and packages of the same wave must touch **disjoint files** so
they can run in parallel without merge conflicts. Wave 1 should be the shared
foundation (layout shell, theme roles, key routing, test helpers) so later
screens do not reinvent it.

For each package give:

- **ID and title**, wave, dependencies.
- **Goal** in two sentences, and the use cases it serves.
- **Files it owns** (create or edit) and files it must not touch.
- **Acceptance criteria** a reviewer can check, including the 80x24 and
  `NO_COLOR` behaviour.
- **Tests:** the project requires TDD. Name the tests to write first, and the
  snapshots to add or regenerate (`UPDATE_SNAPSHOTS=1`).
- **Verification commands:** `cargo fmt`,
  `cargo clippy --locked --workspace --all-targets -- -D warnings`,
  `cargo nextest run --locked --workspace` (not `cargo test`).
- **Difficulty:** `judgement` (design decisions, tricky state or key routing)
  or `mechanical` (follows an established pattern), so the dispatcher can pick
  the model.
- **Prompt:** a self-contained prompt for the implementing agent, ready to
  paste: context, the relevant part of this plan restated (it will not read the
  whole plan), constraints, file ownership, tests first, and "open a PR to
  `develop` titled …; do not touch other files".

End your answer with a short summary: number of packages and waves, the
critical path, and the three decisions you are least sure about.
