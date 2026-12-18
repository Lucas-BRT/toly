You are the lead designer of the Toly TUI redesign (plan: `docs/design/ux-redesign-plan.md`, inventory: `docs/design/tui-feature-inventory.md`). The owner looked at the implemented build full screen (attached screenshot, about 220x55) and said it is **too cluttered**. Before any more implementation, build a **clickable prototype** so we can agree on the design first.

Write no Rust and run no cargo in this session. Edit nothing outside `docs/design/prototype/`.

## What is wrong in the screenshot (owner + reviewer)

1. The accounts panel reads like a log: 8 accounts x 3-4 quota windows as loose lines, no aligned columns, no grouping, no spacing between accounts.
2. Repetition everywhere: "5m ago", "left" and "Resets" on every window line; the recommended account's quota appears twice (summary line and "Recommended account quota" table).
3. ASCII meters `[###..]` instead of real bars.
4. The armadillo is still small and floats; it was meant to be a large hero.
5. The same error is shown three times (orange line in the panel, red line above the footer, the state word).
6. About 40% of the screen at the bottom is still empty while the right side is crammed.
7. Weak hierarchy: everything is the same weight and the same muted colour.

## Product reminders

- Primary user: a developer with 2–4 accounts (the screenshot has 8; design for both). Job number one: launch an agent fast, with the agent, account and reason visible, one Enter.
- Keep every capability listed in the inventory; no new features. Keep the plan's navigation model (section 4) unless the prototype shows a clear reason to change it, and say so.
- Aesthetic: Claude Code / Codex: clean, no boxes around everything, hierarchy by weight, dim and colour-as-meaning, aligned columns, generous but purposeful spacing. Not btop-style bordered panels.
- The armadillo is a large hero whose pose shows the recommended account's state (ready, ball when cooling down or out of quota, peeking when login is needed, trotting while probing). Use the real art from `crates/toly-mascot` (read `art.rs`/`pose.rs`; it is pixel art rendered with half-block characters `▀▄█` in true colour) and scale it up for the large layouts.

## Rendering assumptions (owner decision)

Toly is a developer tool used on the developer's own machine, not over SSH. Assume a modern local terminal: **24-bit colour and full Unicode**. Use Unicode freely: eighth blocks `▏▎▍▌▋▊▉█` for precise meters, `▁▂▃▄▅▆▇█` sparklines, braille for charts, thin rules `─ │ ╭ ╮ ╰ ╯` sparingly (dividers, the occasional modal), glyphs such as `● ○ ◐ ✕ ▸ ›`. Avoid Nerd Font private-use icons and emoji (font-dependent, unreliable width). Every glyph must be exactly one cell wide. 80x24 stays the minimum and must remain usable; **120x40 and 200x55 are the primary designs**. A `NO_COLOR` variant only needs to stay readable, not pretty.

Use the real theme colours from `apps/toly/src/tui/theme.rs` (the Mata palette: background `#171c16`, ink `#e8e2cc`, muted `#9aa388`, line `#3b4533`, accent `#e0ac4a`, leaf `#8fb573`, and the warn/danger/selection values there). You may propose adjustments to the palette if it improves hierarchy; show them side by side.

## Deliverable

A self-contained static prototype in `docs/design/prototype/`:

- `index.html` (plus optional `.css`/`.js` next to it; no CDN, no network, no build step) that renders **terminal screens as exact character grids**: monospace, one `<span>` run per style, fixed cell size, so what we see is what ratatui can draw.
- A size switch (80x24 / 120x40 / 200x55) and a screen switch covering **every screen**: Launch, Accounts (list + one account detail), Sessions, Usage (overview + detail), Options (run options), Summary (after a run, including a rate-limit case), Settings (at least Interface, Status line, Autocompact, Tools), Routing (settings + chain editor), Doctor, Welcome/Import, Menu (`/`) and Help (`?`) overlays, plus the confirm-remove dialog.
- Realistic fixture data: one variant with 2 accounts and one with 8 accounts mixing providers (claude, codex, agy with gemini and claude+gpt windows, copilot, opencode) and states (ready, partial, cooldown, exhausted, login required, probe error, disabled, never checked).
- Keyboard: arrows/Enter/Esc/digits/`/`/`?` should move between screens and selections roughly as the real app would, so the owner can click or type through the main flows (launch, choose another account, resume, add account, change a setting).
- A short `README.md` in the folder: how to open it, the design decisions (grid per tier, type scale by weight/dim, colour roles, meter style, how repetition is removed, where the hero goes, how errors are shown once), and a list of changes this implies for `docs/design/ux-redesign-plan.md` (do not edit the plan itself yet).

Keep the prototype honest: no proportional fonts, no pixel-positioned elements outside the grid, no effects a terminal cannot do (no gradients inside a cell, no rounded panels except box-drawing characters, no images except the mascot drawn with half blocks).

Keep exploration lean. Finish with a short summary of the key design choices and anything you need the owner to decide.
