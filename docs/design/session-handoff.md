# Continue a session on another account (design proposal)

Status: proposal (2026-12-06), for discussion. Nothing here is implemented.

## Why

Each toly account has its own profile, and each profile keeps its own
conversation history. When one account runs out of quota in the middle of a
task, the work is stuck there: the next account starts from nothing, and you
have to explain the task again.

On 2026-12-06 two `agy` conversations were copied by hand from the `agy-host`
profile to `agy-marilia` (`conversations/<id>.db` plus `brain/<id>/`), and
`agy --conversation <id>` resumed both on the new account. If the other
providers allow the same, toly can do it for you:

- on request: "continue this session on account X";
- when a limit is hit: the missing half of
  [failover](../roadmap.md#later), which was removed because it never fired in
  interactive sessions.

## Where each provider keeps sessions

toly already lists these sessions for **Browse sessions** and `toly resume`
(`crates/toly-providers/src/adapter/*/session.rs`). Paths are relative to the
profile's state root.

| Provider | Session files | Resume command | Notes |
| --- | --- | --- | --- |
| `agy` | `conversations/<id>.db` (SQLite, with `-wal`/`-shm` while open) and `brain/<id>/` | `agy --conversation <id>` | Copying works (tested by hand). `conversation_summaries.db` and `history.jsonl` are shared indexes, not needed to resume. |
| `claude` | `projects/<encoded cwd>/<session>.jsonl` | `claude --resume <session>` | The folder name encodes the working directory, so the copy must keep the same encoded path. Thinking blocks carry signatures: **to test** whether another account accepts them. |
| `codex` | `sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl` | `codex resume <id>` | Reasoning items may be stored as `encrypted_content` tied to the account or organization: **to test**. |
| `copilot` | `session-state/<id>/` | `copilot --resume <id>` | **To test.** |
| `opencode` | SQLite database under `~/.local/share/opencode` | `opencode --session <id>` | Sessions are rows in one shared database, not files, so copying one means copying rows. Last and hardest. |

## Questions to answer first (phase 0)

1. **Does the other account accept the history?** For each provider, resume on
   account B a session made on account A. Check that the next turn works,
   including after a long thinking/reasoning turn. Watch for "invalid
   signature", "encrypted content" or similar errors. Do it once with accounts
   of the same organization or plan and once across plans.
2. **Does anything else tie a session to its account?** Session ids, cached
   tool state (Claude `todos/`, `file-history/`), project trust, MCP OAuth
   tokens.
3. **Rules of use.** Two accounts of one person versus accounts of two people.
   Continuing someone else's conversation on their account sends that
   conversation to the provider under their name.
4. **Is moving better than copying?** A copy leaves two diverging histories.
   A move avoids that, but a failed launch must not lose the session.

Output: a short table in this file, one row per provider: works / does not
work / works with a caveat. Providers that fail stay out of phases 1 to 3.

## Phase 1: copy on request

```text
toly resume <session> --account <id>
```

and, in the Sessions screen, **Continue on another account…**, which lists
only accounts of the same provider.

What toly does:

1. Finds the session in the source profile (existing session listing).
2. Refuses if the session is open: a live process, or a `-wal` file still
   being written. Says which process holds it.
3. Copies the session files into the target profile, under the same relative
   path and the same id. Nothing in the source is changed.
4. If the target already has that id: identical → reuse; different → stop and
   ask (keep target / replace with source / cancel). Never overwrite silently.
5. Writes one line to a hand-off log (`~/.local/state/toly/handoffs.jsonl`):
   time, provider, session id, from, to, files copied. Used by `toly doctor`
   and to undo.
6. Launches the target account with the provider's resume command, like
   `toly resume` does today.

Copies are made with a temporary name and renamed into place, so a crash never
leaves half a session. Permissions match the source (`0600` files, `0700`
folders).

## Phase 2: offer it when a limit is hit

This builds on the live limit detection already merged (status line → cooldown
→ `limit reached · resets HH:MM · next run: <account>`).

- When the session ends after a limit was seen, the dashboard opens with a
  choice instead of the usual home screen:
  - **Continue on `<next account>`** (same provider, quota left): runs phase 1.
  - **Wait**: shows when the window resets.
  - **Use paid usage**: the existing paid-usage offer.
  - **Another provider**: starts fresh with a summary of the task (no history
    copy across providers).
- The next account is chosen with the usual routing policy, restricted to the
  same provider.
- Nothing is copied without that confirmation.

## Phase 3 (optional): one shared history per provider

For people whose accounts are all their own: a per-account setting

```toml
[[accounts]]
id = "agy-marilia"
share_sessions = true   # default false
```

Accounts of one provider with `share_sessions = true` link their session folder
to one shared folder (`~/.local/share/toly/sessions/<provider>/`), the way the
profile already links skills and MCP settings. Every such account then sees
every session, with no copying.

- Only for providers that passed phase 0 and keep sessions as files (`agy`,
  `claude`, `codex`, maybe `copilot`). Not `opencode`.
- Turning it on moves the account's existing sessions into the shared folder
  (keeping both copies if the same id clashes). Turning it off copies the
  shared sessions back into the profile, then removes the link.
- `docs/safety.md` must say plainly that every sharing account sees all those
  conversations.

## Out of scope

- Moving a conversation between providers: the formats differ. Phase 2 starts
  fresh instead.
- Syncing between computers.
- Any upload: everything stays on this machine. Telemetry does not change.

## Tests

- Unit tests per provider: which files make up a session, copy into an empty
  target, id collision (same and different content), refuse an open session,
  temporary-file rename.
- An integration test with fake profiles: copy, then `toly resume --dry-run`
  shows the target account and the right resume arguments.
- Phase 2: a TUI snapshot of the limit screen, with and without another account
  of the same provider.
- Phase 3: link and unlink round trip, with no session lost.

## Rough size

| Phase | Work | Size |
| --- | --- | --- |
| 0 | Manual tests per provider, results table | small (an afternoon with two accounts per provider) |
| 1 | Session file sets, copy with collision handling, hand-off log, CLI flag, Sessions screen action | medium |
| 2 | Choice screen after a limit, same-provider routing | medium |
| 3 | `share_sessions`, link/unlink migration, safety docs | medium |

## Decisions needed

1. Copy (default) or move?
2. Phase 3 at all, or only on request (phases 1 and 2)?
3. Should accounts be marked as "mine" or "someone else's", so toly warns
   before continuing a conversation on another person's account?
