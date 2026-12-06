# Telemetry upload schema v2 (design)

Status: shelved (2026-12-06). Not implemented; kept as a reference for a later, more private upload format. The current client sends the simpler v1 rows described in [configuration](../configuration.md).

## Why

The server should answer one question: **how many tokens does a quota window
really deliver**, per provider, model, effort and plan tier, week by week. If a
provider quietly starts delivering less, the numbers should show it. The CLI's
autocompact feature uses the same data to decide, with statistical confidence,
when compacting saves quota.

Tokens are not all equal: cache reads, cache writes, cold and hot cache,
reasoning and output each cost a different share of quota. So v2 uploads the
raw parts and leaves the modelling to the server, where fits can be recomputed.
It does not upload pre-aggregated intervals.

v1 uploads one row per _quota interval_: tokens summed between two quota
readings. That hides which tokens did the spending and needs two readings per
window. v2 uploads the turns and the readings separately, and the server joins
them.

## Rules that do not change

- Local telemetry is always on. Only uploading is opt-in (`telemetry_share`,
  default `false`).
- The project is open source, so the client holds no secret the server trusts.
- The server must never learn who you are, which accounts you use, or when you
  work.

## What is uploaded

Two row kinds, both taken from the local ledger
(now the `ledger` table of `~/.local/state/toly/telemetry.db`).

### `turn`: one model call

| Field                                                                                                                   | Source                                             | Notes                                                                                                                                    |
| ----------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `schema`                                                                                                                | constant `2`                                       |                                                                                                                                          |
| `turn_key`                                                                                                              | HMAC(secret, account, session, turn)               | Dedupe key. The server cannot link two turns of one session.                                                                             |
| `window_id`                                                                                                             | see [Grouping](#grouping-windows-without-identity) | One id per quota window this turn counts against: `5h` and `weekly` (more for named Claude scopes). Missing when the window isn't known. |
| `position_min`                                                                                                          | minutes since the window started, rounded to 5     | Missing with the window.                                                                                                                 |
| `week`                                                                                                                  | ISO week of the turn, e.g. `2026-W49`              | The only calendar information sent.                                                                                                      |
| `provider`, `model`, `effort` | ledger `TurnDetail` | The model name exactly as the provider logged it. |
| `plan_kind`, `plan_tier` | account / provider | `plan_tier` (`pro`, `max5`, `plus`, ...) is new: sent when the provider reveals it (Codex `plan_type`; Claude from the usage endpoint or `.claude.json`), missing otherwise. |
| `harness_version`                                                                                                       | parser                                             | CLI version (e.g. Claude Code 2.x).                                                                                                      |
| `speed`, `service_tier`, `cache_ttl`, `initiator`                                                                       | `TurnDetail`                                       | As logged.                                                                                                                               |
| `uncached_input`, `cache_read`, `cache_write_5m`, `cache_write_1h`, `cache_write_unknown`, `output`, `reasoning_output` | ledger `usage`                                     | Exact counts.                                                                                                                            |
| `not_reported`                                                                                                          | ledger                                             | Token kinds this provider never logs (Codex cache writes, agy reasoning), so a zero isn't read as "none".                                |
| `gap_bucket`                                                                                                            | ledger `gap_secs`                                  | `<30s`, `30s-5m`, `5m-1h`, `>1h`, chosen to fall on the cache lifetimes. Exact gaps are not sent.                                        |
| `context_tokens`, `context_window`                                                                                      | ledger                                             |                                                                                                                                          |
| `compacted`, `summary_turn`                                                                                             | ledger                                             |                                                                                                                                          |
| `cost_nano_aiu`                                                                                                         | Copilot                                            | Copilot's quota currency, so sent exact.                                                                                                 |
| `cost_micro_usd` | OpenCode | Exact. |

Never sent: account id, session id, request id, machine id, timestamps, exact
gaps, prompts, paths, tool names, skill and MCP attribution.

### `reading`: one quota meter value

| Field                                               | Notes                                                                                                                                                  |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `schema`, `window_id`, `position_min`, `week`       | As for turns.                                                                                                                                          |
| `provider`, `plan_kind`, `plan_tier`, `window_name` | Canonical window names (`5h`, `weekly`, `weekly-<scope>`).                                                                                             |
| `used_hundredths`                                   | Share of the window used, in hundredths of a percent. Exact where the provider gives it (Claude `utilization_precise`), otherwise whole percent × 100. |
| `precision`                                         | `hundredths` or `whole`.                                                                                                                               |

Sources: Codex logs one with every turn (`TurnDetail.quota`). Claude, Copilot
and agy give them through toly's quota checkpoints. Readings are deduplicated
per window and value, so an idle meter read 50 times gives one row.

The server computes "tokens per percent" by summing the turns between two
readings of the same `window_id`. A window is useful as soon as it has two
readings, and turns carry enough detail to fit per-token-kind weights.

## Grouping windows without identity

A quota window belongs to an account, and an account can be used from several
machines. If each machine invented its own id, one real window would look like
two half-used windows. Each would show quota spent that its own turns can't
explain, which looks exactly like a provider delivering less.

So the id comes from a **sync secret**: 32 random bytes in a private file
`telemetry-sync-secret` beside `config.toml` (mode `0600`). It is created at
the first upload and copied to your other machines (`toly telemetry
sync-secret --export` / `--import`).

```text
k_w        = HMAC-SHA256(secret, provider ‖ account ‖ window_name ‖ window_start)
window_id  = SHA256(k_w)
```

- `window_start` is `resets_at − window length`, rounded to 10 minutes so two
  machines reading a slightly different reset still agree.
- The server sees only `window_id`. It can't link two windows of one account,
  or one week to the next.
- Knowing `k_w` proves a window is yours, which allows deletion without an
  account (below).

Without a synced secret the data stays valid but can be contaminated. The
server treats a window as **possibly partial** when its quota rose more than
its turns explain by a margin, and fits on the upper part of the distribution
rather than the mean. Contamination can only make a window look worse, never
better.

### Moving the secret between machines

A dedicated TUI screen, **Telemetry → Sync secret**, is the only place the
secret is shown or entered. The CLI commands `toly telemetry sync-secret
--export/--import` do the same thing for scripts and SSH sessions.

**The code.** The secret is 20 random bytes (160 bits, enough for an HMAC
key), written as Crockford base32 in groups of four, plus a 4-character
checksum:

```text
TOLY-7K2M-QX9D-R4TB-8WNE-H3PZ-6CJA-V5FG-1SYU-K8D2
```

Crockford base32 has no `I`, `L`, `O` or `U` to confuse, ignores case and
dashes, and the checksum catches typos before anything is replaced.

**Show (this machine's secret)**

```text
┌ Sync secret ───────────────────────────────────────────┐
│  Use this on your other machines so their uploads      │
│  count your shared accounts once.                      │
│                                                        │
│                    █▀▀▀▀▀█ ▄▀▄ █▀▀▀▀▀█                 │
│                    █ ███ █ ▀█▄ █ ███ █                 │
│                    █ ▀▀▀ █ █▀▄ █ ▀▀▀ █                 │
│                    ▀▀▀▀▀▀▀ ▀ ▀ ▀▀▀▀▀▀▀                 │
│                                                        │
│   TOLY-7K2M-QX9D-R4TB-8WNE-H3PZ-6CJA-V5FG-1SYU-K8D2    │
│                                                        │
│  c copy   e enter a code   r new secret   esc back     │
└────────────────────────────────────────────────────────┘
```

- The code sits alone on one line below the QR code, with nothing else on that
  line, so selecting it with the mouse (or a triple-click) copies exactly the
  code. On a terminal narrower than the code it wraps at a dash. Entering a
  code ignores dashes, spaces, line breaks and box-drawing characters, so a
  triple-click that also grabs the frame's `│` still pastes correctly.
- Hidden until you press `space`, so a screen share doesn't leak it by
  accident. Hidden again when you leave the screen.
- The QR code holds the same text, drawn with half-block characters (two QR
  rows per terminal line), so it fits in about 30 columns. Scan it with a phone
  and paste on the other machine, or use a phone-to-PC clipboard tool.
- `c` copies with OSC 52, the terminal clipboard escape. It works over SSH and
  in most modern terminals. Where the terminal ignores it, toly falls back to
  `wl-copy` / `xclip` / `pbcopy` when present, and otherwise says to select the
  text by hand.

**Enter (a code from another machine)**

- A text field that accepts bracketed paste or typing. Case, spaces and
  dashes don't matter; the checksum is checked as you type (✓ / ✗).
- Before replacing, it asks: "Replace this machine's secret? Windows this
  machine already uploaded will be deleted from the server and sent again
  under the new secret." Re-keying keeps one real window from being counted
  under two ids.
- Before you opt in to sharing, the screen still works: the secret is created
  locally and nothing is sent.

**New secret (`r`).** It deletes everything uploaded under the old secret
(using its `k_w` proofs), then re-sends under the new one. Use it if the code
leaked. Other machines must then enter the new code.

**What a leaked code allows.** Someone with your code can link your uploaded
windows to each other and delete them. It doesn't reveal accounts, identity or
times, and it can't be used to upload as you in any way the server trusts.

### Seeing what was shared

The telemetry screen shows one status line, so the feature is visible:

```text
Sharing: on · this week 312 answers in 4 windows · last upload 03:17 · secret: imported
```

`secret: imported` or `secret: created here` tells you which side of a sync
this machine is. toly can't count the other machines, because the server never
links them and the source machine never hears about an import.

## Time privacy

Absolute time is the hardest thing to hide, so v2 removes every source of it:

- Rows carry the ISO week and a position inside a window, never a timestamp.
  Window starts (which reveal when a 5h window was opened) are only inputs to
  a hash.
- The server stores the week a batch arrived, not `received_at`. v1's
  `received_at` column is truncated to the week by a migration.
- Uploads go out once a day at a random minute, in one batch, so arrival time
  says nothing about when the turns happened.
- The client IP is used only for the in-memory rate limit and is never stored.

## Server

- New tables `turns_v2` and `readings_v2`. Each stores the raw row as JSON plus
  indexed columns (`provider`, `model`, `effort`, `plan_tier`, `week`,
  `window_id`). Rows are kept as received, so fits can be recomputed when the
  model changes.
- `POST /v2/telemetry` accepts up to 2,000 rows per batch. It has its own daily
  budget per IP (default 20,000 turns), separate from v1's 1,000 samples.
  Duplicate `turn_key`s are ignored.
- `DELETE /v2/windows` takes a list of `k_w` and deletes the rows whose
  `window_id = SHA256(k_w)`. `toly telemetry forget` derives them from the
  local ledger.
- v1 keeps working until the new clients have spread. Its interval rows stay
  in the existing report.

## Client

- The upload reads ledger turns and readings after a cursor kept in
  `telemetry.json`. It only reads the ledger; it never re-parses agent logs.
- v2 sends much more than v1, so consent has a version: `telemetry_share = true`
  from v1 doesn't cover v2. The next dashboard start asks once, and saying no
  keeps v1 uploads.
- History: by default only turns captured after consent are sent;
  `toly telemetry upload --backfill` sends the ledger's past turns.

## Decisions

1. **Turns before Claude's first reading.** A Claude 5h window starts at the
   first message, but toly only learns when it started from a quota reading,
   which may come minutes later. Those turns are held back and sent on the next
   upload, once the window is known.
2. **Minimum group size in the public report.** The report hides any provider
   × model × effort × tier × week group seen in fewer than 5 distinct windows,
   so a rare combination can't point to one person. The rows are still stored.
3. **Plan tier** is sent when the provider reveals it, and left out otherwise.
4. **Model names** are sent exactly as logged, with no catalog filter.
5. **Costs** are sent exact.
