# Roadmap

Features that are planned or parked. Nothing here is promised for a given
release, and the order can change.

## Next: staged tasks (`toly task`)

**Status:** implemented but hidden from the docs, lightly tested. Not supported
yet: the file format and commands may change.

`toly task` lets an agent work through a goal on its own, in stages, without
anyone at the terminal. `toly run` opens an agent for you to talk to; a task
hands toly a goal and lets it drive.

You describe the task in a TOML file:

- the objective, and when it counts as done (for example "the tests pass");
- the project folder (worktree);
- which accounts may run it;
- permissions, plus time and attempt limits;
- checks to run, such as `cargo test`.

The commands:

| Command | What it does |
| --- | --- |
| `toly task start <FILE> [--dry-run]` | Validate the file and create the task. |
| `toly task step <ID>` | Run one stage: pick an eligible account, run its CLI without the interface (such as `claude -p`), read the agent's structured answer. |
| `toly task run <ID>` | Repeat stages until the task is done, paused, waiting for approval or failed. |
| `toly task status [ID]` | Show one task, or list them all. |
| `toly task resume <ID>` | Continue a paused task, or grant an approval it asked for. |
| `toly task cancel <ID>` | Stop a task. |
| `toly task rm <ID>` | Delete a task and its files. |

When the agent says it is done, toly runs the checks; if they fail, the task
gets another attempt. Its state (ready, running, verifying, awaiting approval,
recovering, paused, completed, cancelled) is kept on disk, so a task survives
toly exiting.

Before it is supported:

- document the task file and the commands;
- test more than the 5 cases covered today (stage failures, check failures,
  approvals, timeouts, resuming after a crash);
- remove the stale "upcoming #55" notes in the code, which mark code that is
  already in use.

## Later

- **Failover, done right.** Removed because it only reacted to an agent that
  exited with a rate-limit message, which interactive Claude Code and Codex
  never do. It needs toly to notice a limit while a session is running (session
  logs, the status line, quota readings), then end the session and offer what
  to do next: continue the same conversation on another account of the same
  provider, hand over to another provider, wait for the reset, or use paid
  usage. Limit detection during a session is done; the hand-off is the next
  item.
- **Continue a session on another account.** Copy a conversation from one
  account's profile to another of the same provider and resume it there: on
  request (`toly resume <session> --account <id>`, Sessions screen), then
  offered when a limit is hit, and optionally one shared history per provider.
  Works by hand for `agy`; Claude, Codex and Copilot need a test first. See
  [the proposal](design/session-handoff.md).
- **Copilot status line,** for live quota from inside Copilot sessions as the
  other providers have.
- **Cleaner shared quota data:** count an account used from two computers once,
  notice use outside toly (web, IDE), and stop sending one interval as both
  `5h` and `weekly`.
- **Telemetry upload v2,** the more private format. Shelved for now; see
  [the design](design/telemetry-v2.md).
