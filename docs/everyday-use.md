# Everyday use

Short recipes for common tasks. Account ids such as `claude-work` are
placeholders. For every flag, see the [command reference](commands.md).

- [Add an account](#add-an-account)
- [Connect two accounts from the same provider](#connect-two-accounts-from-the-same-provider)
- [Sign in again](#sign-in-again)
- [Read the account table](#read-the-account-table)
- [Refresh quota](#refresh-quota)
- [Use the dashboard](#use-the-dashboard)
- [Run an agent](#run-an-agent)
- [Pause, edit or remove an account](#pause-edit-or-remove-an-account)
- [Update](#update)
- [Uninstall](#uninstall)

## Add an account

```bash
toly add claude claude-work --label "Work plan" --priority 10
```

This creates an isolated profile with no login, saves the account and starts the
provider's login. It does not copy your host credentials. Only
[selected entries](safety.md#what-is-shared) such as skills, MCP configuration
and developer tooling come from your home. Some logins
[cannot be separated](safety.md#what-is-not-separated). Without an id, the
account is named `claude`, then `claude-2`, and so on. A lower priority number is
preferred (default 50).

Add `--no-login` to register now and run `toly login claude-work` later.

In the dashboard, press `a` on the accounts screens, or choose
"Add an account" (`/add`) on the home. Everything has a default: choose the
provider with the arrows and press `enter`. `tab` or the up and down arrows change
line, and `esc` cancels. A `custom` account also asks for its login paths and
binary; label, priority, binary and extra paths are under "advanced". The account
is signed in right after, unless you set "log in" to "later". It does what
`toly add` does: when the name has a login left from a removed account, nothing is
added until you pick another name or change the "old login" line to delete it.

To reuse a login that a CLI already has, [import it](getting-started.md#bring-in-your-existing-logins)
instead.

To import in the dashboard, press `i` on the accounts screens, or
choose `/import` on the home. It lists the installed CLIs: mark them with `space`
and press `enter`. Those that bring a login start marked. One that would write over
a login left in a kept profile says so and starts unmarked; marking it writes over
that login. Otherwise it imports as `toly import` does, keeping the original
logins; `--refresh` and `--move-auth` are only on the command line.

> **Warning:** if you removed an account without `--purge`, its login stays in the
> profile. Adding the same id again for the same provider is
> refused unless you pass `--replace-login`, which deletes that login so that the
> new account starts logged out. Version 0.6.1 and earlier delete it without
> asking.

## Connect two accounts from the same provider

```bash
toly add claude claude-personal
toly add claude claude-work
toly ls claude
```

Sign in with a different subscription in each login flow. Check which identity an
account uses in the provider's own interface:

```bash
toly run claude claude-work
```

The same steps work for the other built-in providers. For Antigravity, each
profile asks for its own Google sign-in, and the active identity appears in the
Antigravity banner.

## Sign in again

```bash
toly login claude-work
```

If an account is known to need authentication and you start it with `run` from a
terminal, toly starts the login first.

## Read the account table

```bash
toly              # same as `toly ls`
toly ls claude
toly ls --json
```

| `STATE` | Meaning |
| --- | --- |
| `READY` | Nothing recorded blocks the default quota bucket. It also appears for accounts never probed, or when only a sub-model is blocked. |
| `COOLDOWN (<time left>)` | Blocked until the countdown ends. |
| `EXHAUSTED` | A recorded quota window has nothing left. |
| `AUTH` | The last probe said a login is needed. |
| `ERROR` | The last probe failed for another reason. |
| `DISABLED` | Excluded from automatic routing. |

`LOGIN` is `ok`, `required` or `unverified`.

| Quota text | Meaning |
| --- | --- |
| `43%` | Measured less than 15 minutes ago. |
| `~43%` | Older measurement. |
| `reset` | The recorded reset time has passed, so the quota is presumed restored. tayassu 0.6.1 followed it with a check mark. |
| `unknown` | The table has no percentage to show. |
| `(stale)` | The last probe failed; this is the previous value. |

A failed probe does not discard the cached quota. When the last probe failed,
`ls` prints the reason and a suggested next command under the account. How much
each provider reports is listed under
[quota sources](configuration.md#quota-sources).

## Refresh quota

```bash
toly probe                # every enabled account
toly probe claude         # enabled accounts of one provider
toly probe claude-work    # one account
```

Accounts are probed in parallel.

Each result is saved and printed as soon as its provider answers,
so lines follow completion order, not configuration order. If one result cannot
be saved, the others are still saved and the command fails at the end. `Ctrl-C`
keeps the results already printed, and probes stopped by it are not recorded as
account failures.

## Use the dashboard

```bash
toly            # at a terminal; there is no separate dash command
```

Without a command, `toly` opens the dashboard when standard input
and output are a terminal (and `TERM` is not `dumb`). In a pipe or a script it
lists the accounts, as `toly ls` does.

It opens on the [home](#home). A fixed top tab bar appears on every main screen
and sub-screen (`1 Home`, `2 Accounts`, `3 Sessions`, `4 Usage`, `5 Settings`,
`6 Doctor`):

- **Level 1 (top tab bar)**: toly starts with the tab bar focused. `←` / `→`
  or `h` / `l` switch tabs; `↓` / `j` / `Enter` / `Space` enter the screen; a screen's
  shortcut letter (such as `o` or `r`) works straight away. Press `1`–`6` from
  anywhere outside a text field to jump to a tab (focus stays on the tab bar),
  or `Esc` from a screen's first pane to return to it.
- **Inside screens**: `↑` / `↓` (or `j` / `k`) move in the focused list; `→` /
  `l` / `Enter` move into the next pane; `←` / `h` / `Esc` step back one level
  (and from the first pane focus the top tab bar). `Tab` / `Shift+Tab` remain
  available as an alternative.
- **Checkboxes and selectors**: checkboxes (`[x]` / `[ ]`) toggle only with
  `Space` or `Enter` (arrows never toggle them). Selectors (`‹ value ›`) never
  change while scrolling: press `Enter` or `Space` to lock (`◀ [ value ] ▶` with
  options underneath), `←` / `→` to cycle, `Enter` to save, or `Esc` to restore
  the old value.
- **Caching**: `3 Sessions`, `4 Usage`, and `6 Doctor` keep their last result in
  memory, render immediately with `updated Xs ago`, and refresh in the
  background without freezing input.

### Home

With full motion, ready armadillos take a few steps on arrival and then settle.
Each enabled account is one armadillo. The first account you connected is the main
one and always stays; the others show five at a time. Its posture gives the
state: open is ready, a ball is cooling down or out of quota, peeking needs a
login, trotting is being probed. Under each armadillo are its name and a compact
quota bar with plain state (`████░ 45%`, `login!`, `ready`, `not used`,
`cooldown`, `error`).

`←` / `→` (or `h` / `l`) select an armadillo, marked by a bar under it, and the
page follows. Below the mascots appear:

- **One highlighted recommendation line** (`★ RUN <account> · <quota>`) with
  inline actions (`[ Run ]`, `[ Continue last ]`, `[ Options… ]`).
- **One problem line** (when any account needs attention) with its direct fix
  button (for example `! agy-host needs login [ Log in ]`).
- **ACCOUNTS** actions underneath (details, add, import CLIs, probe quotas) with
  no hidden overflow. `Esc` returns to the recommended account, and another `Esc`
  focuses the top tab bar.

The banner names one problem at a time: a login, then a failed probe, then quota
running out, then a newer release.

- **The recommended agent** is the project's fallback chain, when `.toly.toml`
  sets one. Otherwise it is the first of: providers the project pins an account
  for, providers already run in this directory, and the rest, each in the order
  you connected the accounts. The account is the one
  [`toly where`](#run-an-agent) names for that agent.
- **Running an agent or logging in** gives the whole terminal to the same
  `toly run <provider>` (or `--chain <name>`) and `toly login <id>` you would
  type. The dashboard comes back when the command ends. See
  [Running from the dashboard](#running-from-the-dashboard).

| Key | Action |
| --- | --- |
| `1`–`6` | Switch between `Home`, `Accounts`, `Sessions`, `Usage`, `Settings`, and `Doctor`. |
| `↑` / `↓` (or `j` / `k`) | Choose an action. |
| `Enter` | Do the chosen action. |
| `o` | Run options, on the selected account when it is not the recommended one. |
| `←` / `→` (or `h` / `l`) | Select an account. |
| `a` / `i` / `r` | Add account / import installed CLIs / probe quotas. |
| `/` | Open the command palette. `Tab` completes a command. |
| `Tab` | Open universal search across accounts, actions and commands. |
| `Esc` | Clear search, return to the recommended account, or focus the top tab bar. |
| `?` | Show or close the list of keys. |
| `q` or `Ctrl-C` | Quit. `/quit` does too. |

### Accounts

Press `2` (or `/accounts`) to open the account table.

The list shows problems first, with plain-language states (`ready`, `login needed`,
`not measured`, `probe error`, `cooling down`, `out of quota`, `partial`,
`disabled`). For each account it shows the state, what is left of the five hour
and weekly quota, when each resets, and how long ago it was checked. A `~` marks
an old reading. Sort and filter controls appear under the table as `‹ value ›`
chips (`s` sort, `f` show filter, `p` provider filter). The lines under them
describe the selected account, with every quota bucket, active cooldown and
OpenRouter budget.

| Key | Action |
| --- | --- |
| `↑` / `↓` (or `j` / `k`) | Select an account. |
| `Home` / `End` | Select the first or last account. |
| `Enter` | Open account details. |
| `l` | Log in, then come back to this screen. |
| `Space` | Enable or disable the account. This is saved at once. |
| `r` | Probe every account, including disabled ones, and show the progress. |
| `s` | Cycle the sort order: state, configuration, priority, provider. |
| `f` | Cycle the filter: all, problems, ready. |
| `p` | Cycle the provider filter. |
| `a` | [Add an account](#add-an-account). |
| `i` | [Import installed CLIs](#add-an-account). |
| `?` | Show or close the list of keys. |
| `←`, `Esc` | Focus top tab bar. |
| `q` or `Ctrl-C` | Quit. |

Account details keep the `[2 Accounts]` top tab bar, show a compact card header
(account id, provider, state, and primary quota), and organize information into
four inner tabs: `[Quota]`, `Sessions (n)`, `Profile`, and `Stats`. Direct keys
act without an extra menu:

| Key in account details | Action |
| --- | --- |
| `←` / `→` (or `h` / `l`, `Tab`) | Switch inner tabs (`Quota`, `Sessions`, `Profile`, `Stats`). |
| `Enter` | Run the agent on this account. |
| `l` | Log in again. |
| `e` | Edit label and priority. |
| `d` | Enable or disable the account. |
| `x` | Remove the account (asks to confirm). |
| `m` / `g` | Toggle OpenCode models / cycle model scope on `Quota`. |
| `PgUp` / `PgDn` | Scroll quota or model lines. |
| `Esc` | Go back to the accounts list. |

### Sessions

Press `3` (or `/sessions`) to browse and resume recoverable sessions. Sessions
are grouped by project folder with collapsible `▾` / `▸` headers: the current
directory appears first and starts expanded; other folders start collapsed.

- `Enter` on a session resumes it on the owning account; `Enter` or `Space` on a
  folder header expands or collapses it.
- `/` searches within the loaded scope, `a` toggles current folder vs. all
  folders, `m` loads more recent sessions per account, `c` clears scope, and `r`
  reloads. Cached results appear at once while a background scan refreshes.

### Usage

Press `4` (or `/telemetry`) to inspect token spend, cache efficiency, and quota
use across periods:

- **Period bar** (`[Today] 7d 30d All`): press `p` to cycle or focus the bar and
  lock with `Enter` + `←` / `→`.
- **Group selector** (`group ‹ account ›`): press `g` or lock with `Enter` +
  `←` / `→` (`account`, `provider`, `model`, `day`, `week`, `month`, `mode`).
- **Four summary cards**: `SPEND` (at API prices), `TOKENS`, `CACHE HIT`, and
  `SESSIONS`, each with its delta against the preceding equal-length period.
- **Daily spend sparkline** at API prices and a breakdown table
  (`ACCOUNT  SES  TOKENS  HIT  SPEND  QUOTA USED`) with inline quota bars.
- `Enter` on a table row opens its detail view (recent sessions, token class
  breakdown, and daily trend); `←` / `Esc` returns to the table.

### Settings

Press `5` (or `/settings`) to open Settings. The left column lists eleven
categories (`Interface`, `Status line`, `Quota checks`, `Autocompact`,
`Routing`, `Profiles`, `Tools`, `Privacy`, `Updates`, `Background`,
`Advanced`); the
right column shows grouped items with the selected item's description below a
divider.

- **Profiles → Sync from your home** (on by default): before each run, a
  profile takes the changes made to your home's settings (MCP servers, hooks,
  permissions, plugins), removals included, keeping what the profile changed
  itself. Same as `toly config set config-sync`; see
  [`toly config sync`](commands.md#config).
- **Tools** lists the MCP servers in your home's files and the skills in
  toly's store, with a column for each CLI you have an account for. `←→`
  picks a CLI and `space` turns the server or skill on or off there, in your
  home's file and every profile, as [`toly mcp`](commands.md#mcp) and
  [`toly skill`](commands.md#skill) do. A skill a CLI already has of its own
  shows `own` and is left alone. `[ Add server… ]` and `[ Add skill… ]` take
  what you would type after `toly mcp add` or `toly skill add` (for example
  `mem --secret API_TOKEN=~/tok -- npx -y mem-server`); `[ Sync profiles ]`
  runs `toly mcp sync --apply`.

- **Autocompact** renders an inline cost-per-turn vs. context-size chart right
  below the policy controls (marking where compaction saves cost, or reporting
  how many more clean sessions are needed when fewer than 3 are recorded).
  `[ Calibrate ]` renders the before → after per-model diff inline with
  `[ Save ]` / `[ Discard ]`.
- **Routing** opens the unified Routing screen (`[5 Settings]` tab bar), showing
  project (`.toly.toml`) vs. global (`config.toml`) policy `‹ ›` selectors, the
  live selection queue per provider (`1 claude-host 45% ──▶ 2 claude-alt 0% ✗`),
  and inline fallback chains (`name: claude ▶ codex [ Edit ]`).
- **Updates** checks for new `toly` releases, switches release channel
  (`stable` / `preview`), updates provider CLIs, and notes that uninstall is
  CLI-only (`toly uninstall`).
- **Background** manages the `systemd --user` probe timer and shell wrappers /
  completions (`/setup` opens directly here; `/update` opens `Updates`).

| Key | Action |
| --- | --- |
| `↑` / `↓` (or `j` / `k`) | Move between categories or settings. |
| `→` / `l` / `Enter` | Enter the items pane from categories; lock a `‹ value ›` selector or activate a button. |
| `Space` | Toggle checkboxes (`[x]` / `[ ]`) or lock a selector. |
| `←` / `→` (while locked) | Cycle options (`Enter` saves, `Esc` restores old value). |
| `←` / `h` / `Esc` | Return from items to categories, or from categories to the top tab bar. |

### Running from the dashboard

`Enter` on a run line starts it with the defaults. `o` (or `[ Options… ]`) opens
the two-column Run options screen (keeping the `[1 Home]` top tab bar):

| Field (left column) | Choices |
| --- | --- |
| Agent | Providers with an enabled account (`‹ ›` lock-to-edit). |
| Target | Automatic routing, one account, or a fallback chain from `config.toml`. |
| Model | The default bucket, or another one measured on those accounts. |
| Policy | The default, shown with where it comes from, or one policy for this run. |
| Arguments | Passed to the agent, quoted as in a shell. `Ctrl-U` clears the line. |
| Probe quota | Checkbox (`Space`/`Enter`) matching `--require-quota`. |

The right column updates live as fields change, replacing the old separate dry
run screen (`toly run --dry-run` in the CLI is unchanged): **WILL RUN** shows
the chosen account, remaining quota and reset time; **WHY** explains the policy
reason and lists skipped accounts with why each was skipped (when an account
needs login, press `L` to jump straight to login); **COMMAND** shows the exact
`toly run` command line. `[ Launch ]` starts the run and `[ Cancel ]` returns.

A short handoff screen names the agent and the account, unless animations are off.
The agent then has the terminal exactly as with `toly run`, and `Ctrl-C` goes to
it without closing the dashboard.

When the agent stops at a usage limit that toly detects, nothing else is
started: the summary shows the cooldown, and the next run goes to another
account. See [rate limits](advanced.md#rate-limits).

Every run ends on a summary: how the agent exited and for how long it ran, the
accounts used, any cooldown, why nothing else was tried, and the quota of the last
account, which is read again while the summary is open. **Back to home** is
selected first, and `Esc` does the same. You can also run it again or open the
accounts. Output printed by the agent stays on the shell screen, which you see
after quitting.

The dashboard does not clear cooldowns; see
[manual cooldowns](advanced.md#manual-cooldowns) for the command.

The dashboard needs a terminal of at least 80x24 and shows a notice
below that. It uses the Mata theme, dark or light according to the
[`theme` setting](configuration.md#top-level-keys). It uses 256 colours when the
terminal does not announce 24-bit colour, and none when `NO_COLOR` is set. It
needs no special font. `animations` controls the armadillos, which stay still over
SSH unless you ask for movement, and `mouse` lets the wheel move the selection.

During a probe you ask for, each account is refreshed as soon as
its provider answers, and the dashboard shows how many have finished.

### Automatic refresh

While it is open, the dashboard probes each enabled account again
when its last reading gets old, so you do not have to press anything. This runs
the same probes as `toly probe`, one account at a time each, without a status
message. They wait while a probe you asked for is running, and no new one starts
while an agent has the terminal.

| Provider | Starting interval |
| --- | --- |
| `agy`, `codex`, `copilot`, `opencode` | 5 minutes |
| `claude` | 10 minutes |

The intervals are deliberately long, to reduce the chance of a provider
rejecting frequent requests. For a reading right away, choose Probe quotas, or
press `r` on the accounts screens. An account read recently, by any
command, is not read again when the dashboard opens. After a failed probe the
wait doubles each time, up to 30 minutes, and a success restores it. A failed
refresh is recorded like any failed probe: the last quota is kept.
[`[refresh]`](configuration.md#refresh) changes the intervals or turns this off.

### Quota from Claude Code sessions

Claude Code tells its status line how much of your plan is used.
toly can take that reading from the sessions it launches, which costs no extra
query. It is off by default:

```bash
toly config set statusline-enabled on
```

With it on, `toly run` passes `--settings` to `claude` with a status line that
runs toly, for that session only. No file of yours is changed.

- Your own status line still runs, with the same input, and shows its output as
  before, along with its other options such as `padding`. toly looks for it in
  the project's `.claude/settings.local.json` and `.claude/settings.json`, then
  the account's profile, then `~/.claude/settings.json` (not for accounts with
  `isolate_tools`). Without one, toly shows the account and what is left.
- If you pass `--settings` yourself, toly leaves the session alone. `--dry-run`
  does not list the added option.
- Only the 5-hour and weekly limits arrive, only for Claude Pro, Max and Ultra
  plans, and only after the first response of a session
  ([Claude Code docs](https://code.claude.com/docs/en/statusline)). Per-model
  limits still come from probes.
- The reading has no time of its own and may be old, so toly saves it only when
  it moved forward: the limit reset since, or more of it is used. The periodic
  probe stays, and is delayed only when the reading covers every limit recorded
  for the account.
- A reading removes a [detected cooldown](advanced.md#rate-limits) only
  when it includes every window the cooldown is judged by and at least one of
  them moved forward.
- Claude Code runs a status line only in trusted folders and in interactive
  sessions, and not at all with `disableAllHooks`. Sessions started without
  `toly run` report nothing.

An open dashboard in another terminal picks the saved reading up right away.

### Quota from agy sessions

The same setting also covers `agy`, which sends its quota to its
status line. `agy` has no option to set one for a single session, so toly edits
`.gemini/antigravity-cli/settings.json` **in the account's toly profile**, never
the one in your home. Other settings are kept, and a file that is a link or not
plain JSON is left alone.

- If the profile has an enabled status line, it still runs with the same input and
  shows its output. Without one, the built-in line stays and toly adds a line
  with what is left below it
  ([`agy` docs](https://antigravity.google/docs/cli/statusline/)).
- toly keeps the entry it replaced. After you turn the setting off, the next
  `toly run` of that account puts it back. A status line you changed meanwhile
  stays.
- The input also holds your account email. toly reads only the quota and saves
  nothing else.
- Readings follow the same rule as for Claude: saved only when they moved
  forward. A reading may arrive only after a prompt finishes.
- The documentation shows only one of the limit names toly reads, and this
  bridge has not been tried with a signed-in account yet. Unknown names are
  ignored, and probes keep working.

### Status bar across providers

With `statusline-enabled` on, toly renders the same unified status bar in
Claude Code, `agy`, Codex (MCP footer), GitHub Copilot CLI (`$COPILOT_HOME/settings.json`
`statusLine` command), and `OpenCode` (TUI plugin).

- For Copilot CLI, toly edits `settings.json` only inside the account's toly
  profile, keeps any existing `statusLine` entry (such as `padding` or
  `refreshInterval`) to run your own command or restore it when disabled, and
  leaves symlinks or invalid JSON untouched. Because Copilot CLI's status line
  input does not carry plan quota, the bar shows the account's last probed
  quota alongside local session telemetry.
- Every quota style (`percent`, `ascii`, `blocks`, `compact`) labels whether the
  percentage is `left` or `used` and, with `statusline-reset on`, shows
  `(resets in ...)`.
- When a live reading hits a usage limit (0% left / 100% used), toly records a
  cooldown immediately without interrupting the session and shows
  `limit reached · resets HH:MM · next run: <id>` in the status bar (omitting
  `next run` when no other account is eligible).
- Optional session telemetry (`statusline-telemetry on`) uses plain labels:
  `cache`, `context`, `turns`, and `cost`.
- When `autocompact` is `observe` or `adaptive`, all status bar providers show
  only plain actionable compaction advice (`consider compacting` / `compact advised`)
  backed by conservative evidence; marginal, insufficient-history, and
  speculative-payback cases are suppressed by default.
- Diagnostics (`statusline-compact-diagnostics`), qualified estimated savings
  (`statusline-compact-savings`), break-even estimates
  (`statusline-compact-break-even`), token breakdown (`statusline-metric-tokens`),
  and TTFT latency (`statusline-metric-ttft`) are explicit opt-ins. See
  [`[statusline]`](configuration.md#statusline).

## Run an agent

```bash
toly run claude                                # let toly pick the account
toly run claude -- "explain this repository"   # arguments for the CLI go after --
toly run claude-work                           # a specific account
toly run claude claude-work                    # the same, naming the provider
toly run claude --dry-run                      # explain the choice, start nothing
toly where claude                              # the same explanation
```

`r` and `x` are short aliases of `run`. How an account is chosen is described in
[routing](advanced.md#how-an-account-is-chosen). When the provider CLI exits with
an error, `toly run` exits with the same status. A
[rate limit](advanced.md#rate-limits) is saved as a cooldown for the next run.

### Paid usage

Some plans can go on past their limit at your cost. When a probe
finds that an account's included limit is used up and paid usage could cover it,
toly asks before running it. Spending takes typing `y` and pressing Enter; `Esc`,
`Ctrl-C` or just Enter mean no, and the answer is not remembered.

- When toly chooses the account, it asks only if no other account has included
  quota left. The first such account by priority is offered.
- It also asks for an account you name or whose conversation you resume.
- Without a terminal, such as in a script, the account is not run.
- `--require-quota` never offers paid usage, and neither does a cooldown you set
  with `toly cooldown`.
- Claude and Codex accounts report paid usage to toly. For Codex it is the account's
  credits; they count as unable to pay while a spend control or a workspace limit is
  reached. **Codex spends existing credits by itself** once the included usage runs
  out, so a session that reaches the limit while running goes on with them without
  toly asking.

toly decides from the last probe. It does not ask when it has no such reading, for
example after the usage screen fallback, or when a session reaches its limit while
it runs. It cannot cap what a session spends: set a spend limit with the
provider.

## First run of the dashboard

When no account is configured, `toly` opens a four-step guided setup: the
import checklist, whether to share anonymous usage (token counts, quota drops,
model, effort and plan tier; never prompts, code, file names, account names or
times of day; changeable later in `5 Settings`), whether the armadillo looks
right (answering no uses text instead; changeable later in `5 Settings`), and a
guided summary listing what was imported (`✓` / `!`), a direct
`[ Log in to <id> now ]` button when any imported account needs sign-in, a
`[ Go to Home ]` button, and a quick overview of tabs `1`–`6`. No update check
runs until the setup is finished. `s` skips a step and `Esc` leaves the setup.
Finishing or leaving it is remembered, so it does not open again; quitting with
`Ctrl-C` is not. It never opens when there is an account.

## Settings in the dashboard

Press `5` (or `/settings`) to open [Settings](#settings). Theme, animations,
mouse, status-line choices, and refresh apply immediately; update checks apply
on the next start. Environment variables such as `NO_COLOR` still take
precedence. Settings also warns when older accounts still
[share as when they were added](safety.md#what-is-shared).

## Doctor in the dashboard

Press `6` (or `/doctor`) to run the checks of
[`toly doctor`](commands.md#doctor) in the background (reusing the cached result
while refreshing) and list findings, errors first, then warnings. Under the list
the selected finding is shown in full, with what can be done about it when there
is a sure answer. `r` checks again. The screen changes nothing.

## Updates and background setup in the dashboard

Updates, provider CLI updates, background probe timer setup, and shell
integration all live inside `5 Settings` under **Updates** (`/update`) and
**Background** (`/setup`). Release checks run in the background only when
requested; installing a newer `toly` release closes the dashboard once the
binary is replaced. Uninstalling is CLI-only: run `toly uninstall` in your
shell.

## Pause, edit or remove an account

```bash
toly disable claude-work        # keep it, but skip it in automatic routing
toly enable claude-work
toly rename claude-work work    # rename the account id, keeping its login and state
toly edit work --label "Work" --priority 5
```

`toly run work` still starts a disabled account, because naming it
overrides routing.

After a rename, update the old ID in each project's `.toly.toml` if it
appears in `[preferred_accounts]` or `[autocompact.accounts]`.

In the dashboard, open an account and press `e` to edit its name, label,
and priority there. `tab` changes field, `enter` saves and `esc` discards. It
changes the same configuration as `toly edit` / `toly rename`.

### Removing an account

> **Warning:** `--purge` permanently deletes the account's profile directory,
> including its login and anything the provider CLI stored there, such as session
> history.

```bash
toly rm claude-work             # forget the account, keep the profile files
toly rm claude-work --purge     # or: forget it and delete the profile directory
```

Run only one of these two. `toly rm` asks for no confirmation. If you already
removed an account without `--purge`, `toly doctor` lists the leftover profile
as orphaned.

`rm`, with or without `--purge`, is refused while a
`toly run` session (including the shell wrappers) is using the account. Close
the agent first; there is no override flag. Records left by processes that have
exited do not block. In tayassu 0.6.1, `rm` does not check for sessions.

Even with that check, only `run` sessions are tracked. Before removing an
account, close these yourself: `toly login` (including the login started by
`add`), probes, a provider CLI started directly against the profile directory,
background processes an agent left behind, and an agent that outlived a killed
`toly` process.

In the dashboard, open an account and choose "Remove..." in its
detail. It starts on "Cancel". You can keep the profile folder, or delete it after
typing the account's name; its path and size are shown. Both do what `toly rm`
does, with and without `--purge`.

## Update

```bash
toly update --check     # only report whether a newer release exists
toly update             # download, verify the SHA-256 checksum, replace the binary
```

`toly update` updates toly only. To run the provider CLIs' own updaters:

```bash
toly providers update --dry-run
toly providers update
```

If you use background probing, read
[updates and the probe timer](advanced.md#updates-and-the-probe-timer).

## Uninstall

```bash
toly uninstall --dry-run     # list what would be removed
toly uninstall               # remove shell hooks, systemd units and the binary
```

Configuration, state and profiles are kept. The command asks for confirmation;
`--yes` skips it.

> **Warning:** `toly uninstall --purge` also deletes the configuration, the
> state and **every account profile, with its credentials**. Close every agent
> first and read the [safety notes](safety.md#commands-that-delete-data).

`--purge` is refused while any `toly run` session (including
the shell wrappers) is live. The error names each affected account and nothing is
removed. `--yes` only skips the confirmation, and there is no override flag.
Records left by processes that have exited do not block. The check is repeated
after the confirmation, and a `run` started during the deletion does not launch
an agent. `uninstall` without `--purge` keeps your profiles and does not check.
In tayassu 0.6.1, `--purge` does not check for sessions.

The check has the same limits as the one in
[removing an account](#removing-an-account): close everything listed there
yourself, and do not start a `login` or a probe while purging.

Restart your shell afterwards to drop wrapper functions that are already loaded.
