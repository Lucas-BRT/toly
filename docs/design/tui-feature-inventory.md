# Toly feature inventory and use cases (develop)

Purpose: one place to plan the next TUI from. It lists what the `develop`
version of Toly does today, who uses it for what, and which of that already has
a screen.

Sources: `docs/*.md`, `toly --help` of the current build, and the code under
`apps/toly/src` (screens, command palette, `Screen` enum). Behaviour was read,
not re-run screen by screen. Section 5 states what was and was not found in
the TUI code.
`develop` is about 130 commits ahead of the last `preview` tag, so some rows are
Unreleased: Settings → Tools, `toly mcp`, `toly skill`, config sync, account
rename, exact request counts, Copilot entitlement.

## 1. What Toly is

A Linux tool that keeps several subscription accounts of AI coding CLIs side by
side, tracks quota and cooldowns, and starts the CLI with an account that is
available.

- Providers: `agy`, `claude`, `codex`, `copilot`, `opencode`, `custom`.
- Core objects: **account** (provider + id + isolated profile), **quota window**
  (per bucket, with reset time), **cooldown**, **session** (resumable
  conversation), **policy** and **fallback chain**, **project file**
  (`.toly.toml`), **setting** (`config.toml`).
- Entry points: `toly` alone (dashboard in a terminal, `toly ls` otherwise),
  about 25 subcommands, shell wrappers, a systemd probe timer, status lines
  inside the agents.
- Platform: Linux x86_64 and ARM64. Terminal of at least 80x24.

## 2. Use cases

Each use case lists how it is done today and what the TUI offers. "CLI" means a
command; "TUI" means a dashboard screen.

| # | I want to… | Today | TUI coverage |
| --- | --- | --- | --- |
| UC1 | Start working with the best account right now | `toly run <provider>` | Home: recommended run line, `Enter` |
| UC2 | See why an account was or was not picked | `toly where`, `run --dry-run` | Run options: WILL RUN, WHY, COMMAND |
| UC3 | Run a specific account, chain, model bucket or policy once | `run` flags | Run options (`o`) |
| UC4 | Continue yesterday's conversation, on whichever account owned it | `toly resume --last/--list` | Sessions screen; Home "Continue last" |
| UC5 | Set up Toly the first time from logins I already have | `toly import`, `login`, `probe` | Welcome (4 steps), Accounts → import |
| UC6 | Add another account of the same provider | `toly add` | Home/Accounts `a` |
| UC7 | See what is left on every account and when it resets | `toly ls`, `probe` | Home herd, Accounts list and detail |
| UC8 | Fix an account that needs login or errored | `toly login`, `doctor` | Home problem line, Accounts `l`, Doctor |
| UC9 | Pause, rename, relabel, reprioritise or remove an account | `disable`, `edit`, `rename`, `rm` | Accounts list and detail (`Space`, `e`, `d`, `x`) |
| UC10 | Pin a project to an account or chain, or change the policy | `toly use`, `.toly.toml` | Routing screen (project and global) |
| UC11 | Build fallback chains across providers | `config.toml` | Routing → chains editor |
| UC12 | Know why the next run will go to another account | rate-limit cooldown, status bar | Routing queue, Run summary, Accounts detail |
| UC13 | Keep quota readings fresh without thinking | `toly auto probe`, timer | Auto refresh while open; Settings → Background |
| UC14 | Understand token spend, cache hits and compaction | `toly telemetry …` | Usage screen; Settings → Autocompact |
| UC15 | Tune when agents compact their context | `config set autocompact`, `telemetry calibrate` | Settings → Autocompact (chart, Calibrate) |
| UC16 | See quota and session metrics inside the agent | `statusline-*` settings | Settings → Status line |
| UC17 | Give every CLI the same MCP servers and skills | `toly mcp`, `toly skill`, `config sync` | Settings → Tools, Profiles |
| UC18 | Check the installation is healthy | `toly doctor [--strict]` | Doctor screen (read-only) |
| UC19 | Update Toly and the provider CLIs | `toly update`, `providers update` | Settings → Updates |
| UC20 | Install completion and opt in to shell wrappers | `toly setup shell`, `activate` | Settings → Background |
| UC21 | Script or automate (cron, CI, pipes) | `ls --json`, `auto run`, `task` | none, by design |
| UC22 | Park an account by hand | `toly cooldown set/clear` | none ("the dashboard does not clear cooldowns") |
| UC23 | Remove Toly and its data | `toly uninstall [--purge]` | none, CLI-only by design |
| UC24 | Move from tayassu | `toly migrate` | none, CLI-only |
| UC25 | Decide whether to pay for usage past a limit | prompt before `run` | Launch flow asks too (`confirm_paid_usage`) |

## 3. Capabilities by domain

### 3.1 Accounts and profiles

- Create (`add`), adopt existing logins (`import`, with `--dry-run`,
  `--refresh`, `--provider`, `--exclude`, `--move-auth`, `--replace-login`),
  re-authenticate (`login`), edit (`label`, `priority`, `name`), rename keeping
  the profile, enable/disable, remove with or without `--purge`.
- Per-account options at creation: `--binary`, `--isolate-tools`,
  `--isolate-keyring`, `--share <PATH>`, `--no-login`.
- Safety rules: refusal to remove or rename while a `toly run` session is live;
  no overwrite of a leftover login without `--replace-login`; typed account name
  to purge from the dashboard.
- Isolation by provider: env var (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`,
  `COPILOT_HOME`) or a profile `HOME`. Not a sandbox; some logins cannot be
  separated (documented in `docs/safety.md`).
- Account states: `READY`, `COOLDOWN`, `EXHAUSTED`, `AUTH`, `ERROR`,
  `DISABLED`; login `ok / required / unverified`.

### 3.2 Quota and cooldowns

- Probe per provider: agy (`/usage` JSON), claude (`get_usage`, fallback to the
  usage screen), codex (app server), copilot (server interface; entitlement and
  used request counts), opencode (connections, model list, OpenCode Go and
  OpenRouter usage endpoints, free-tier request counts). `custom`: none.
- Buckets (default plus per-model, for example sonnet/opus/haiku, claude/gemini
  for agy, OpenCode models). `--model` selects one.
- Freshness markers: `43%` fresh, `~43%` old, `reset` presumed restored,
  `(stale)` last probe failed, `unknown`.
- Cooldowns: detected on CLI exit (stderr) and from live status-line readings;
  cleared by later readings; manual `cooldown set/clear` (hidden command).
- Paid usage: Claude and Codex report whether paid usage could continue; Toly
  asks (`y` + Enter) before spending. Never with `--require-quota`.
- Background refresh: dashboard re-probes stale accounts (5 min for most
  providers, 10 for claude, exponential back-off to 30 min after failures);
  systemd user timer (`setup`, `auto probe`, default 15 min); `probe --notify`.

### 3.3 Routing

- Selection order: named account → chain → resumed conversation's account →
  project preference → policy.
- Policies: `priority`, `most-quota`, `soonest-reset`.
- Chains: user chains in `config.toml`; built-ins `all-priority`, `all-quota`.
- Project file `.toly.toml`: `default_policy`, `fallback_chain`,
  `[preferred_accounts]`; global policy in `config.toml`.
- `--require-quota`: probe first, accept only measured quota; may add `--model`.
- `auto run`: unattended pick with measured quota.
- Dry run / `where`: chosen account, reason, notes on skipped accounts, binary
  and environment that would be set.
- Args on another provider, OpenCode specifics, custom providers.

### 3.4 Running and sessions

- `toly run` (aliases `r`, `x`): starts the CLI with the chosen profile; same
  exit status; rate limit becomes a cooldown for the next run.
- Dashboard run: hand the terminal to the agent, come back to a **summary**
  (exit status, duration, accounts used, cooldown, refreshed quota; back / run
  again / accounts).
- `toly resume`: list, `--last`, `--all`, `--limit`, `--json`; resumes on the
  owning account; sessions grouped by folder.
- Not implemented (roadmap): failover during a session, continuing a session on
  another account (`docs/design/session-handoff.md`).
- Hidden/experimental: `toly task` (staged agent tasks from a TOML file;
  start/step/run/status/resume/cancel/rm). See `docs/roadmap.md`.

### 3.5 Telemetry and autocompact

- Local session telemetry: tokens, cache hit, context occupancy, turns, cost
  (API-price estimate), compaction events, `telemetry.db`.
- Views: totals, `sessions`, `history`, `report`, `overhead` (rules, MCP
  schemas, skills), `calibrate [--preset economic|balanced|focus] [--apply]`;
  `--group-by provider|account|model|day|month|mode`; `--json`.
- Autocompact modes: `native`, `observe`, `adaptive` (Codex live compaction via
  the control socket when BRT recommends it); per-run override.
- Opt-in anonymous sharing of numeric quota samples (`telemetry-share`).

### 3.6 Status line bridge

- Unified bar in claude, agy, codex, copilot, opencode when
  `statusline-enabled` is on; per-provider toggles.
- Options: direction (left/used), style (percent/ascii/blocks/compact), colour
  mode, reset countdown, telemetry metrics (hit, ctx, tokens, cost, ttft,
  turns, compact warning), compaction diagnostics, savings, break-even.
- Side effect: live readings feed quota and cooldowns.

### 3.7 Tools sharing (MCP and skills)

- `toly mcp add/rm/ls/sync`: one definition written in each CLI's own format,
  `--secret KEY=FILE` wrapper, remote servers with headers.
- `toly skill add/rm/ls`: store in `~/.local/share/toly/skills`, linked into
  each CLI.
- `toly config sync`: three-way merge of the home's shared settings into every
  profile; automatic before `run` unless `config-sync` is off.
- Doctor reports MCP drift between profiles and home, and conflicts between
  CLIs.

### 3.8 Maintenance

- `doctor [--strict]`: binaries, shared links, orphaned profiles, credential
  modes, corrupted config/state/telemetry, MCP drift, legacy sharing.
- `update [--check]`, `providers update [--dry-run]`, update notice (once per
  24 h, `update-check`), release channels `stable`/`preview`.
- `setup` (probe units, completion, shell wrappers), `activate bash|zsh|fish`.
- `uninstall [--purge] [--dry-run] [--yes]`, `migrate` from tayassu.

### 3.9 Outside the TUI

`toly-server` (release mirror, telemetry intake, quota dashboard at `/quota`,
landing page) and the `toly-mascot` crate (the armadillo renderer the Home
herd uses). Not part of the TUI plan except for the mascot.

## 4. What the dashboard has today

Screens (`Screen` enum): Welcome, Home, Accounts (list, detail, add, import,
edit, remove, probe progress), Options (run options), Summary (post-run),
Routing (settings and chains editor), Settings, Doctor, Sessions, Telemetry
(Usage). Plus overlays: command palette, universal search, help, update and
maintenance flows, launch handoff.

| Screen | Contents |
| --- | --- |
| Welcome | 4 steps: import checklist, anonymous-sharing opt-in, mascot yes/no, summary with login buttons. Skippable, shown once, never with accounts. |
| Home | One armadillo per enabled account (posture = state, compact quota bar); first account always visible, others paged; recommended run line, one problem line, account actions; `/` palette, `Tab` search. |
| Accounts | List sorted problems-first with state, 5 h and weekly quota, resets, age; sort/filter/provider chips; selected-account detail. Detail has 4 tabs: Quota, Sessions, Profile, Stats; actions log in, edit, toggle, remove, OpenCode models. |
| Options | Left: Agent, Target, Model, Policy, Arguments, Probe quota. Right (live): WILL RUN, WHY, COMMAND. Launch / Cancel. |
| Summary | Result of a run; back to home, run again, accounts. |
| Routing | Project policy, default chain, per-provider preferred account, global policy; selection queue per provider; chains list and editor. |
| Settings | 11 categories: Interface, Status line, Quota checks, Autocompact, Routing, Profiles, Tools, Privacy, Updates, Background, Advanced. |
| Sessions | Folder-grouped, collapsible; search, current/all folders, load more, reload; cached then refreshed. |
| Usage | Period bar (Today/7d/30d/All), group selector, 4 cards with deltas, daily sparkline, breakdown table with quota bars, row detail. |
| Doctor | Findings (errors, then warnings) with full text and advice; `r` rechecks; read-only. |

Palette commands (15): `/run /resume /accounts /telemetry /add /import /login
/probe /routing /doctor /settings /setup /update /help /quit`.

Cross-cutting behaviour the new design must keep or consciously change:

- Two navigation levels: top-level destinations (digits `1`–`6`) and the
  screen's own panes. On the `feat/tui-rail-layout` branch the top level is a
  left rail driven by `↑↓`.
- Checkboxes toggle only with `Space`/`Enter`; selectors lock with
  `Enter`/`Space`, cycle with `←→`, save with `Enter`, restore with `Esc`.
- Cached screens (Sessions, Usage, Doctor) render at once and refresh in the
  background with `updated Xs ago`.
- A probe asked for shows per-account progress; auto refresh is silent.
- Running an agent hands over the whole terminal and returns to a summary;
  `Ctrl-C` goes to the agent.
- Destructive actions start on Cancel; purge needs the typed account name.
- One banner problem at a time: login, failed probe, quota running out, newer
  release.
- Theme (dark/light), 256-colour fallback, `NO_COLOR`, animations off over SSH,
  optional mouse wheel, minimum 80x24 with a notice below it.
- Quit with `q` or `Ctrl-C`; `Esc` never quits.

## 5. Gaps worth deciding on

Capabilities with no TUI path today:

1. **Manual cooldown** set/clear (UC22). Doctor and Accounts show cooldowns but
   cannot change them.
2. **Account creation options**: the add form already has binary, tool
   isolation and extra shared paths (an "advanced" group hidden by default).
   `--isolate-keyring` and `--no-login`: not found in the form.
3. **Import options**: the dashboard import is a per-CLI checklist; no
   `--dry-run` preview, `--refresh` or `--move-auth` found.
4. **Telemetry views** `history`, `report`, `overhead` and `--json` export:
   Usage covers totals, groups and detail. No screen found for the
   model-window / compaction-trigger report or the fixed-overhead breakdown.
5. **`config sync` dry preview** (prints each change before `--apply`): the
   Tools screen has `[ Sync profiles ]`, which applies.
6. **`ls --json`, `auto run`, `task`, `activate`, `migrate`, `uninstall`**:
   scripting or one-off by nature. Decide explicitly that they stay CLI-only.
7. **`.toly.toml` comments are lost** on rewrite by either the CLI or the
   Routing screen; known limitation.

Planned in `docs/roadmap.md` and likely to need screens:

- Limit handling during a live session: detect, then offer same-account-other
  provider hand-over, wait for the reset, or paid usage.
- Continue a session on another account (`toly resume <session> --account`,
  Sessions screen action).
- Staged tasks (`toly task`): status list, approvals, resume.
- Quota spent outside Toly (web, IDE) noted in intervals.

## 6. Constraints for the new TUI

- Terminal-only, Rust, `ratatui`; at least 80x24, no special font, works at 16
  colours and with `NO_COLOR`.
- Every screen must work from cached data first; none may block input on a
  probe, scan or update.
- Never write to the terminal while an agent owns it; the log is off in the
  dashboard.
- Every action in section 2 marked "TUI" must keep a path; section 5 lists
  what could gain one.
- Tests: new behaviour comes with TDD tests; layout is covered by snapshot and
  invariant tests (`tui/snapshots`, `testing.rs`).

## 7. Open questions for the redesign

1. Is the dashboard a launcher (Home first, few destinations) or a console that
   shows everything at once?
2. Should account state, quota and recommended action live on one persistent
   surface, with other screens as drill-downs?
3. Which section 5 gaps become screens, and which stay CLI-only on purpose?
4. Which of the six top-level destinations should merge? Routing is now reached
   from Settings and the palette, and Doctor is read-only; both are candidates
   to become panels rather than destinations.
5. How do the hand-over and wait-for-reset flows (roadmap) fit, given the agent
   currently owns the terminal when a limit hits?
