# Command reference

`toly [COMMAND]`. Without a command it runs `dash` in an
interactive terminal and `ls` otherwise; tayassu 0.6.1 always ran `ls`. Every
command accepts
`-h`/`--help`; `-V`/`--version` prints the version.

Providers are `agy`, `claude`, `codex`, `copilot`, `opencode` and `custom`
(`antigravity`, `claude-code` and `github-copilot` are accepted aliases). Account
ids use ASCII letters, digits, `-` and `_`, up to 64 characters, and are stored in
lower case.

| Command | Purpose |
| --- | --- |
| [`ls`](#ls) | Show accounts, quota and cooldowns. |
| [`toly`](#the-dashboard) | Interactive dashboard (no subcommand, at a terminal). |
| [`probe`](#probe) | Refresh quota and login state. |
| [`add`](#add), [`import`](#import), [`login`](#login) | Create and authenticate accounts. |
| [`edit`, `enable`, `disable`](#edit-enable-disable), [`rm`](#rm) | Change or remove accounts. |
| [`run`](#run), [`where`](#where), [`auto`](#auto), [`use`](#use) | Route and start agents. |
| [`setup`](#setup), [`activate`](#activate) | Probe timer, completion and wrappers. |
| [`config`](#config), [`cooldown`](#cooldown) | Settings and manual cooldowns. |
| [`mcp`](#mcp) | Install MCP servers in every CLI and account. |
| [`doctor`](#doctor) | Diagnose problems. |
| [`update`](#update), [`providers update`](#providers-update), [`migrate`](#migrate), [`uninstall`](#uninstall) | Maintenance. |

## ls

`toly ls [PROVIDER] [--model <BUCKET>] [--list-models] [--json]`

| Option | Effect |
| --- | --- |
| `--model <BUCKET>` | Evaluate state and quota for one bucket. |
| `--list-models` | List discovered OpenCode models and their quota. Cannot be used with `--model`. |
| `--json` | Print accounts, statuses and quota windows as JSON. |

Reads saved data only. See
[reading the account table](everyday-use.md#read-the-account-table).

## The dashboard

`toly` alone, in an interactive terminal (outside one, it prints `toly ls`).
There is no `dash` subcommand. A top tab bar (`1 Home`, `2 Accounts`,
`3 Sessions`, `4 Usage`, `5 Settings`, `6 Doctor`) appears across all main
screens and sub-screens. toly starts with it focused (`←` / `→` switch tabs,
`↓` / `Enter` / `Space` enter the screen); `1`–`6` jump directly and `Esc` from a first
pane returns to it. `/setup` opens `5 Settings → Background`, `/update` opens
`5 Settings → Updates`, and uninstall is CLI-only (`toly uninstall`). Screens
and keys are described in [everyday use](everyday-use.md#use-the-dashboard).

## probe

`toly probe [ACCOUNT|PROVIDER] [--notify]`

Without a target, probes every enabled account. A provider name selects its
enabled accounts; an account id selects that account even if disabled. `--notify`
uses `notify-send` when a previously recorded cooldown has cleared.

Results are saved and printed one by one as they finish.

## add

`toly add <PROVIDER> [ID] [options]`

| Option | Default | Effect |
| --- | --- | --- |
| `--label <TEXT>` | `<provider> (<id>)` | Label shown in tables. |
| `--priority <0-255>` | `50` | Lower is preferred. |
| `--binary <BINARY>` | provider's command | Executable name or path to run for this account. |
| `--isolate-tools` | off | [Turn off the default sharing](safety.md#isolating-tooling) of your tools with this account. |
| `--isolate-keyring` | off | [Block desktop keyring / D-Bus access](safety.md#what-is-not-separated) (`DBUS_SESSION_BUS_ADDRESS=disabled:` and stripped `GNOME_KEYRING_CONTROL`). |
| `--share <PATH>` | none | Also link this path, relative to your home, into the profile; repeatable. For `agy` and `opencode`. |
| `--replace-login` | off | Delete the login saved in a profile folder left from before under this name. |
| `--no-login` | off | Do not start the login. |

The account is created with `sharing = "allowlist"`: it
[shares your tools](safety.md#what-is-shared) and needs its own provider login. For providers where toly
[cannot separate every login](safety.md#what-is-not-separated), `add` prints a
note.

Fails if the id exists. It also fails when the profile directory
for this provider and id, left from before, holds a login, unless
`--replace-login` is given to delete it. Version 0.6.1 and earlier delete such a
login without asking.

## import

`toly import [options]` (alias `discover`)

Looks for the built-in provider CLIs on `PATH`, in `~/.local/bin` and in
`~/.opencode/bin`, and creates `<provider>-host` accounts. Accounts that already
exist are skipped.

| Option | Default | Effect |
| --- | --- | --- |
| `--provider <P>` | all found | Import only this provider; repeatable. |
| `--exclude <P>` | none | Skip this provider; repeatable. |
| `--dry-run` | off | Show the plan and change nothing. |
| `--refresh` | off | Copy files again for accounts already registered, overwriting the copies in the profile. |
| `--move-auth` | off | Delete certain host files after copying. **Read the [warning](safety.md#import---move-auth) first.** |
| `--replace-login` | off | Write over a login saved in a profile folder left from an earlier account. |
| `--priority <0-255>` | `50` | Priority for newly created accounts. |

A CLI whose account was removed without `--purge`, so that its
profile still holds a login, is skipped unless `--replace-login` is given.
`--dry-run` says so too. Version 0.6.1 and earlier write over that login without
asking.

## login

`toly login <ID>`

Starts the provider's login inside the account profile, then probes the account.

## edit, rename, enable, disable

- `toly edit <ID> [--name <NEW_ID>] [--label <TEXT>] [--priority <0-255>] [--share-between-accounts <SPEC>]`;
  at least one option is required.
- `toly rename <ID> <NEW_ID>` renames the account identifier while keeping its
  profile directory, saved login, and quota/cooldown state (refused if `<NEW_ID>`
  already exists or if the account has an active session).
- `toly enable <ID>` and `toly disable <ID>` include or exclude the account
  from automatic routing.

## rm

`toly rm <ID> [--purge]`

Removes the account from the configuration and state. Without `--purge`, the
profile directory is kept; with it, the directory is deleted. No confirmation is
asked.

Refused while the account has a live `toly run` session. See
[removing an account](everyday-use.md#removing-an-account) for what is not
tracked.

## run

`toly run [PROVIDER|ACCOUNT] [ACCOUNT] [options] [-- ARGS...]`
(aliases `r`, `x`)

| Option | Default | Effect |
| --- | --- | --- |
| `--account <ID>` | routed | Use this account. |
| `--chain <NAME>` | project chain, if no provider is given | Use a [fallback chain](advanced.md#fallback-chains). |
| `--model <BUCKET>` | `default` | [Bucket](advanced.md#quota-buckets) whose limits are checked. |
| `--policy <NAME>` | project, then global | `priority`, `most-quota` or `soonest-reset`. |
| `--dry-run` | off | Explain the selection and do not start the agent. |
| `--require-quota` | off | Probe first and [require measured quota](advanced.md#requiring-measured-quota). Not with a named account. |
| `--autocompact <MODE>` | from config | Override autocompact mode (`native`, `observe`, `adaptive`) for this run. |

In `adaptive` mode, Toly requests live Codex compaction over the local app-server
control socket when BRT recommends it. Telemetry counts a successful trigger
only after Codex confirms compaction for the requested thread.

`ARGS` after `--` go to the provider CLI. Without a named account, you need a
provider, `--chain` or a project chain.

A [rate limit](advanced.md#rate-limits) ends the run with the agent's status and
saves a cooldown, so the next run goes to another account. `--no-failover` is
still accepted for old shell wrappers and changes nothing.

## where

`toly where [PROVIDER|ACCOUNT] [ACCOUNT] [--account <ID>] [--chain <NAME>]
[--model <BUCKET>] [--policy <NAME>]`

The same explanation as `run --dry-run`.

## use

`toly use [ACCOUNT] [--chain <NAME>] [--policy <POLICY>] [--global]`

Writes [per-project settings](advanced.md#per-project-settings). At least one of
account, `--chain` or `--policy` is required. `--global` writes the policy to
`config.toml` and accepts only `--policy`.

## auto

- `toly auto run [--chain <CHAIN>] [--dry-run] [-- ARGS...]`: start an agent on
  a target with measured quota. `--dry-run` uses the last
  recorded quota. See [automatic routing](advanced.md#automatic-routing).
- `toly auto probe`: probe all accounts and enable and start the probe timer.
  If no units exist, they are created with a 15-minute interval.

## setup

`toly setup [--interval-minutes <N>] [--no-systemd]`

Writes the probe service and timer; it does not enable the timer. The interval
is at least 1 and defaults to `15` **every time the flag is omitted**.

- `toly setup shell`: add provider wrappers and completion to shell startup
  files.
- `toly setup completion`: add or repair completion only.

See [background probing](advanced.md#background-probing) and
[shell integration](advanced.md#shell-integration).

## activate

`toly activate <bash|zsh|fish> [--provider <PROVIDER>]...`

Prints wrapper functions and completion code to standard output.

## config

| Command | Effect |
| --- | --- |
| `toly config ls` | List settings grouped by section. |
| `toly config get <KEY>` | Print one. |
| `toly config set <KEY> <VALUE>` | Change one. |
| `toly config sync [--apply] [--account <ID>]` | Bring profiles' settings in line with your home (see below). |

A profile starts from your home's settings: MCP servers, hooks, permissions,
plugins and the like, the keys each CLI's adapter shares. `toly config sync`
carries later changes in your home to existing profiles, **removals
included**, without losing what a profile changed itself:

- each profile remembers what your home had at its last sync
  (`.toly-sync-base.json` in the profile, mode `600`);
- a value the profile still has as it was then takes your home's new value,
  or goes if your home removed it;
- a value only the profile changed (a permission approved inside a session, a
  model picked with `/model`) stays, shown as `keep`;
- where both changed, objects and lists are merged entry by entry (a hook your
  home removed goes, a permission the profile added stays); anything else
  keeps the profile's value, shown as `keep … your home changed it too`.

The first sync of a profile only records what your home has, except for MCP
servers: a server your home defines differently replaces the profile's, and
one the profile lacks is added. A server only the profile has is kept. The
CLI's own state, such as `projects` in `~/.claude.json`, is never synced.

With `config-sync` on (the default), `toly run` does the same before
launching, unless another session of that account is running, and prints each
setting it changes. Without `--apply`, `toly config sync` only prints the
changes. With it, each rewritten file is first copied next to itself as
`*.toly-sync-backup`, and accounts with a running `toly run` session are
skipped, since the running CLI may write the same file.

Boolean switches accept `on`/`off`, `true`/`false`, `yes`/`no`, or `1`/`0`.
Metric toggles accept `inherit` (also `default`/`auto`) or a boolean switch.
Metric styles accept `inherit` (follows `statusline-telemetry-style`, then
`statusline-style`), `percent`, `ascii`, `blocks`, or `compact`.

| Group / Key | Values | Default | Effect |
| --- | --- | --- | --- |
| **General** | | | |
| `default-policy` | `priority`, `most-quota`, `soonest-reset` | `most-quota` | Default account selection policy. |
| `autocompact` | `native`, `observe`, `adaptive` | `native` | Autocompact and telemetry policy (see below). |
| `config-sync` (was `mcp-sync`) | `on` / `off` | `on` | Before `toly run`, bring the profile's settings in line with your home (see `toly config sync`). |
| `update-check` | `on` / `off` | `on` | Background release check and terminal update notice. |
| `update-channel` | `stable`, `preview` (`dev`) | `stable` | Release channel checked and installed by `toly update` (`stable` from `main`, `preview` rolling builds from `develop`). |
| `telemetry-share` | `on` / `off` | `off` | Opt-in sharing of anonymized numeric quota samples to the telemetry server. |
| **Statusline** | | | |
| `statusline-enabled` | `on` / `off` | `off` | Show account and quota in launched sessions. |
| `statusline-direction` | `remaining`, `used` | `remaining` | Label quota as `left` or `used`. |
| `statusline-style` | `percent`, `ascii`, `blocks`, `compact` | `percent` | Visual format for quota windows. |
| `statusline-color` | `mascot`, `theme`, `fixed`, `none` | `mascot` | Status bar color mode. |
| `statusline-reset` | `on` / `off` | `off` | Append `(resets in ...)` countdowns. |
| `statusline-telemetry` | `on` / `off` | `off` | Append live `cache` and `context` session telemetry. |
| `statusline-telemetry-detail` | `compact`, `standard`, `full` | `compact` | Telemetry verbosity (`standard` adds window size; `full` adds `turns` and `cost`). |
| `statusline-telemetry-style` | `inherit`, `percent`, `ascii`, `blocks`, `compact` | `inherit` | Default style for telemetry metrics (`inherit` follows `statusline-style`). |
| `statusline-compact-diagnostics` | `on` / `off` | `off` | Opt-in: show cache state (`cache warm`/`cache cold`) and compaction suppression reasons. |
| `statusline-compact-savings` | `on` / `off` | `off` | Opt-in: append qualified estimated compaction savings (`est. ~...`). |
| `statusline-compact-break-even` | `on` / `off` | `off` | Opt-in: append estimated compaction break-even turns (`break-even ~N.N turns`). |
| **Statusline providers** | | | |
| `statusline-agy`, `statusline-claude`, `statusline-codex`, `statusline-copilot`, `statusline-opencode` | `on` / `off` | `on` | Per-provider status bar bridge toggles when `statusline-enabled` is `on`. |
| **Statusline metrics** | | | |
| `statusline-metric-hit` (alias `statusline-metric-cache`) | `inherit` / `on` / `off` | `inherit` | Toggle cache hit ratio. |
| `statusline-metric-ctx` (alias `statusline-metric-context`) | `inherit` / `on` / `off` | `inherit` | Toggle context occupancy. |
| `statusline-metric-tokens` | `inherit` / `on` / `off` | `inherit` (`off`) | Opt-in token breakdown (`read`/`write`/`new`/`out`). |
| `statusline-metric-cost` | `inherit` / `on` / `off` | `inherit` | Toggle reported session cost (on in `full` detail). |
| `statusline-metric-ttft` | `inherit` / `on` / `off` | `inherit` (`off`) | Opt-in TTFT latency diagnostic. |
| `statusline-metric-turns` | `inherit` / `on` / `off` | `inherit` | Toggle turn and compaction counts (on in `full` detail). |
| `statusline-metric-compact-warning` (alias `statusline-metric-compact-advice`) | `inherit` / `on` / `off` | `inherit` | Toggle plain compaction advice (auto-enabled when `autocompact` is `observe` or `adaptive`). |
| **Statusline metric styles** | | | |
| `statusline-metric-hit-style` (alias `statusline-metric-cache-style`) | style | `inherit` | `percent`/`compact`: `cache 85%`; `ascii`: `[####-]`; `blocks`: `████░`. |
| `statusline-metric-ctx-style` (alias `statusline-metric-context-style`) | style | `inherit` | `percent`/`compact`: `context 80k (40%)`; `ascii`: `[##---]`; `blocks`: `██░░░` (bars when window size is known). |
| `statusline-metric-tokens-style` | style | `inherit` | `compact`: `r:/w:/n:/o:` labels; `percent`/`ascii`/`blocks`: `read`/`write`/`new`/`out` labels. |
| `statusline-metric-compact-warning-style` (alias `statusline-metric-compact-advice-style`) | style | `inherit` | `percent`/`ascii`: `consider compacting`; `compact`: `compact advised`; `blocks`: `compact advised` when actionable, or `compact ███░░ 60%` warm-trigger progress while suppressed (with diagnostics off). |
| `statusline-metric-cost-style`, `statusline-metric-ttft-style`, `statusline-metric-turns-style` | style | `inherit` | Accepted for consistency; currently rendered as plain text (`cost $...`, `ttft ...ms`, `N turns`) in all styles. |

See [status bar across providers](everyday-use.md#status-bar-across-providers)
and [`[statusline]`](configuration.md#statusline) for details.

`adaptive` lets Codex and Claude Code compact natively. Toly can pass a
calibrated threshold when a launch has enough confirmed post-compaction
readings for the same model, CLI version, and context window. User thresholds
and already-loaded Codex sessions take precedence. Antigravity, Copilot CLI,
and OpenCode use their native thresholds. `observe` records advice and leaves
the provider configuration to the user.

## mcp

One MCP server for every CLI and account, written in each CLI's own format:
`~/.claude.json`, `~/.codex/config.toml`, `~/.gemini/config/mcp_config.json`
(agy, linked into its profiles), `~/.copilot/mcp-config.json` and
`~/.config/opencode/opencode.json` (`mcp.servers`).

| Command | Effect |
| --- | --- |
| `toly mcp add <NAME> [-e KEY=VALUE]... [--secret KEY=FILE]... -- <COMMAND> [ARGS]...` | Add or replace a local server. |
| `toly mcp add <NAME> --url <URL> [--header 'NAME: VALUE']...` | Add or replace a remote server. |
| `toly mcp rm <NAME>` | Remove it. |
| `toly mcp ls` | Table of server × account. |
| `toly mcp sync [--apply] [--account <ID>]` | Same as [`toly config sync`](#config). |

`add` and `rm` write your home's file of every CLI that has an account, and
each profile's own copy, so the change does not wait for the next run. A
profile not prepared yet takes it when it first runs. Narrow it with
`--provider <PROVIDER>` (only those CLIs' files and accounts) or
`--account <ID>` (only those profiles, leaving your home's files alone; an agy
profile links your home's file, so it is skipped). Each rewritten file keeps
its mode and is first copied next to itself as `*.toly-sync-backup`. Values
given with `-e` and `--header` are stored in plain text in every file. Running
sessions load the change when restarted.

`--secret KEY=FILE` keeps a token out of every config: toly writes a small
wrapper, `~/.local/share/toly/mcp/<NAME>` (mode 700), that reads the file into
`KEY` each time the server starts and then runs the server's command. The
configs store only the wrapper and the original command as its arguments. The
file must be a regular file only you can read (`chmod 600`), and it is read
fresh at each start, so rotating the token needs no new `add`. It works for
local servers only; a remote server's headers stay in plain text. `toly mcp rm
<NAME>` without `--provider` or `--account` also deletes the wrapper, and
`toly uninstall --purge` removes such servers from your home's files, since
their wrapper goes with toly's data.

`toly mcp ls` marks each account `ok` (as in your home), `differs` or
`missing` (`toly mcp sync --apply` fixes it), `profile` (only in that profile)
or `-` (not installed).

```bash
toly mcp add dokploy -e DOKPLOY_TOOL_PRESET=deploy -- ~/.local/bin/dokploy-mcp
toly mcp add mem --secret API_TOKEN=$HOME/.config/mem/token -- npx -y mem-server
toly mcp add docs --url https://example.com/mcp --header 'Authorization: Bearer …'
toly mcp ls
toly mcp rm docs
```

## skill

One store of skills for every CLI and account. A skill is a folder with a
`SKILL.md`; toly keeps its copy in `~/.local/share/toly/skills/<name>/` and
links it into each CLI's skills folder: `~/.claude/skills`, `~/.codex/skills`,
`~/.gemini/config/skills` (agy), `~/.copilot/skills` and
`~/.config/opencode/skills`. Profiles link those folders, so every account of
the CLI sees it.

| Command | Effect |
| --- | --- |
| `toly skill add <FOLDER-OR-GIT-URL> [--path <SUBDIR>]` | Copy a skill into the store and link it. |
| `toly skill rm <NAME>` | Unlink it everywhere and delete toly's copy. |
| `toly skill ls` | Table of skill × CLI. |

`add` links into every CLI that has an account; `--provider <PROVIDER>`
narrows it. A git URL is cloned (`--depth 1`); when its top has no
`SKILL.md`, `--path` picks a skill below it, and the error lists the ones
found. The name is the `name:` of `SKILL.md`'s front matter, or else the
folder's name. Adding it again updates toly's copy in place. A skill a CLI's
folder already has under that name is not toly's: it is left alone and the
CLI is skipped. `rm --provider <PROVIDER>` only unlinks it from those CLIs and
keeps the copy.

`toly skill ls` marks each CLI `toly` (linked from the store), `own` (the
CLI's own copy, left alone) or `-` (absent).

```bash
toly skill add ~/code/my-skill
toly skill add https://github.com/example/skills --path skills/pdf
toly skill ls
toly skill rm pdf
```

## telemetry

`toly telemetry [sessions|history|report|overhead|calibrate] [--account <ID>] [--session <PREFIX>] [--group-by <DIM>] [--limit <N>] [--json]`

Reads local token, cache-hit, context-occupancy, and compaction telemetry
across accounts. With no view it prints account totals.

- `sessions` lists per-session totals.
- `history` shows the recorded per-provider and per-model history, with
  compaction events, from `telemetry.db`.
- `report` compares theoretical vs. observed windows, session turn medians,
  and BRT compaction triggers per model.
- `overhead` shows fixed profile overhead (rules, MCP schemas, skills) and
  what tools, MCP servers and skills added.
- `calibrate [--preset <economic|balanced|focus>] [--apply]` recommends
  compaction thresholds from local session logs; `--apply` saves them into
  `config.toml`.
- `--session <PREFIX>` prints turn-by-turn history and BRT compaction advice
  when `autocompact` is `observe` or `adaptive`.
- `--group-by <provider|account|model|day|month|mode>` aggregates captured
  tokens, cost, and cache/BRT savings by dimension.

The older flags (`--sessions`, `--history`, `--report`, `--overhead`,
`--calibrate`) still work.

## cooldown

Hidden from `toly --help`.

- `toly cooldown ls`
- `toly cooldown set <ID> [--minutes <N>] [--model <BUCKET>] [--reason <TEXT>]`
  (defaults: `300`, `default`, `manual`)
- `toly cooldown clear <ID> [--model <BUCKET>]`

## doctor

`toly doctor [--strict]`

Checks that each account's executable exists, that configured shared links are
safe and not broken, and that known credential files are not accessible to other
users. It also reports entries moved aside by home mirroring and orphaned
profiles, and warns about MCP servers that drifted:

- a profile's server that differs from the one in your home, or that your home
  does not have. [`toly config sync`](#config) brings your home's changes to
  the profile; a server the profile added or changed itself stays;
- a server name that the CLIs' own configs (`~/.claude.json`,
  `~/.codex/config.toml`, `~/.copilot/mcp-config.json`, the agy and opencode
  files) start differently, by command and arguments or URL. Only file names are
  shown, since arguments can hold tokens.

It warns about each
[older account](safety.md#older-accounts), so `--strict` fails while one
exists. It exits non-zero on errors; with `--strict`, on warnings too. It does
not probe providers.

## update

`toly update [--check] [--version <VERSION>] [--channel <stable|preview>] [--preview] [--pre] [--dry-run]`

| Option | Effect |
| --- | --- |
| `--check` | Report whether a newer release exists. |
| `--version <VERSION>` | Install that release tag, including an older one. |
| `--channel <stable\|preview>` | Release channel to pull from (`preview` also accepts `dev`); defaults to `update_channel` in `config.toml` (`stable`). |
| `--preview` (alias `--dev`) | Shorthand for `--channel preview` (rolling builds from `develop`). |
| `--pre` | Consider `SemVer` pre-releases on the `stable` channel. |
| `--dry-run` | Show what would be updated without replacing the binary. |

The download is verified against its SHA-256 checksum before the binary is
replaced. Binaries installed by Cargo are not replaced. Installed shell wrappers
and probe units are refreshed afterwards; see
[updates and the probe timer](advanced.md#updates-and-the-probe-timer).

Set `TOLY_MIRROR_URL` to a release mirror base URL to try its archive first in
`install.sh` and `toly update`. Both use GitHub release metadata and checksums.
If the mirror request fails or its archive differs from the selected GitHub
release, they download the archive from GitHub.

## providers update

`toly providers update [PROVIDER] [--dry-run]`

Runs each installed CLI's own updater with your real home directory: `agy
update`, `claude update`, `copilot update` and `opencode upgrade`, including the
executables set as `binary_override`. toly has no updater command for Codex or
custom CLIs; update them the way you installed them.

## migrate

Hidden from `toly --help`: toly names it when data of the former name is found.

`toly migrate [--dry-run] [-y|--yes]`

Moves the data of tayassu, the former name, and replaces its
probe timer and shell hooks. See
[coming from tayassu](getting-started.md#coming-from-tayassu).

## uninstall

`toly uninstall [--dry-run] [-y|--yes] [--purge]`

Removes shell hooks, completion, probe units and the binary. `--purge` also
deletes all configuration, state and profiles. It asks for confirmation unless
`--yes` is given.

`--purge` is refused while any account has a live `toly run`
session, even with `--yes`. In tayassu 0.6.1 it does not check. See
[uninstall](everyday-use.md#uninstall) for what is not tracked.
