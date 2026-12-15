# Toly UX redesign plan

Open Toly in a terminal. The first screen names the agent, the account and the reason Toly picked it. If that run is available, Enter starts it. Someone with three accounts can make this decision without learning how to navigate the dashboard.

## 1. Diagnosis

Baseline is local `develop` at `d0e6d7c`. I built that revision in a temporary directory and captured the real dashboard with a Linux pseudo-terminal at 80×24 and 128×38. The fixture had a Claude account with no reading and a disabled Codex account, automatic refresh off, temporary HOME and XDG directories, and update checks off. I also captured first-run Welcome in an empty home and read the fixture’s `ls`, `where claude` and help output. Launch, login, paid prompts and destructive flows below are traced through source and tests. No agent was started. File references here are relative to `apps/toly/src/` on that revision unless marked otherwise.

| Rank | Friction and evidence | Cost to the user |
|---|---|---|
| 1 | The launch control looks selected on startup. The live footer actually says “enter screen”. `tui/run.rs:121` starts on the tab bar and `tui/run/keys.rs:436` consumes Enter. | UC1 needs two Enters and gives the user two different predictions for the first one. |
| 2 | In the live fixture the title said “0 of 2 ready”, the mascot said “Ready to roll.” and Run said “quota unmeasured”. The dry run still selected the enabled account. `tui/home/model.rs:125`, `tui/home/model/suggestions.rs:37`. | UC1/2/7 cannot tell eligibility, measured quota and login evidence apart. |
| 3 | On Home the herd, selected underline, starred run, three buttons and four account actions all precede the project policy. The selected ID and percentage appear twice. See `tui/snapshots/home-ready.txt`, especially rows 4–18. | UC1/2 must scan past decoration to associate a reason with a launch. |
| 4 | Left/right switches tabs, moves between animals, changes a locked value or moves a text cursor. Tab starts search on Home and changes the detail tab in Accounts. `tui/home.rs:312`, `tui/accounts.rs:282`, `tui/options.rs:432`. | UC3/7/9 depend on remembering the current focus level. |
| 5 | Options opens on Agent. Launch is field seven. At 80 columns the checkbox label wraps at “first”, and the candidate, reason, skips and command share a narrow preview column. See `tui/options.rs:95`, `tui/snapshots/run-options.txt`. | UC2/3 pay navigation and reading costs even for one override. |
| 6 | Import, sharing, mascot and summary are four separate first-run steps. Even the live “No supported agent CLI was found” screen offers Next. Discovery itself runs in interface initialization at `tui/run.rs:322`. | UC5 waits before getting input and makes unrelated decisions before acquiring an account. |
| 7 | Accounts devotes seven columns and a second summary to a two-account list. In the snapshot a cooling account has dashes in the reset columns while its time is buried below as “default:unknown(1h30m)”. See `tui/snapshots/accounts-list.txt`. | UC7/8/12 must reconcile two surfaces to know when to return. |
| 8 | A login action is tied to the selected account, while on Home the letter `l` moves right. `tui/accounts.rs:265`, `tui/home.rs:288`. The palette and universal search also have different entry keys and scopes (`tui/home.rs:314`, `tui/run/keys.rs`, `on_key`). | UC4/6/8 have short routes only if the user already knows where to start. |
| 9 | Settings has category focus, item focus, compound-row sub-cursors and locked selectors. The footer changes from “items” to “categories” to “cycle”. `tui/settings.rs` (`SettingsPane`, `sub_cursor`), `tui/settings/view.rs:110`. | UC13–20 must learn another navigation system to change a single preference. |
| 10 | The live `ls` header alone exceeds 120 columns. In `where`, the selected ID, policy, generic reason and provider target are separate records interrupted by skips. `render.rs:98`, `run/decision.rs:132`. | UC2/7/21 get a less legible answer in the shell than the question requires. |

**Rail experiment.** Compared `git diff develop...feat/tui-rail-layout --stat` and the rail revision `e6c6db8`. Keep the shared header/body/footer geometry, width-budgeted hints with space reserved for Help, a meter with an explicit width, and a single marker (`tui/shell.rs:58,184,219,231` on the rail branch). Drop the persistent 14-column rail, its second cursor, focus-specific footer overlay and arrow-based destination switching. The rail consumes nearly a fifth of the minimum width before displaying an account name. Reuse the ideas on fresh branches off develop. The rail’s snapshots are evidence, not implementation baselines.

## 2. Design principles

1. With a runnable recommendation, startup focus is on Run. One Enter issues the request shown on screen.
2. Put the actual provider, account ID and selection reason above the first action. Display an unmeasured quota as “unknown” even when routing allows the run.
3. One visible selection, one active surface, one meaning for Enter: activate the selected row. Every shortcut also has a named row or Help entry.
4. Preserve the current row by stable identity across refresh. If a launch target changes between display and activation, show the new choice before accepting another Enter.
5. Spend the first screenful on the current decision. Detailed settings, skipped candidates and raw commands open on demand. Wide mode may add a read-only explanation.
6. Render from local state on entry. A deliberately stalled worker must still allow typing, navigating back and quitting. Manual refresh shows progress. Automatic refresh never steals focus.
7. Reading monochrome text must suffice to choose, repair or cancel. An unknown value is never a zero-length “empty” meter. A low percentage always says whether it is left or used.
8. No default action spends money, replaces a saved login, or purges a profile without the existing explicit decision. The agent receives the entire terminal and its interrupts.
9. Use the same nouns as the CLI. “Account” is the profile ID, “agent” is the CLI being run, “model” is the quota bucket, “policy” chooses among eligible accounts. Show the actual flag beside an ambiguous control.

## 3. Information architecture

**Launch** is Home. **Accounts** and **Sessions** are the other frequent destinations. **Usage**, **Settings**, **Routing** and **Doctor** remain directly searchable. Settings also links to Routing and Doctor so someone who does not know the names can find them. No permanent destination strip. Every browse footer exposes `/ Menu`. Its empty query shows Launch, Accounts, Sessions, Usage and Settings first, followed by Routing, Doctor and actions. A query searches destinations, accounts, providers, existing actions and aliases. Local lists retain their own filters. Breadcrumbs are read-only.

| Current surface or capability | Destination and path in the redesign | Inventory coverage |
|---|---|---|
| Bare invocation, recommended run, herd, account actions, alert | Launch shows one recommendation, why, quota age and at most one issue. Other accounts including disabled ones → Accounts. Choose another agent/account/chain → Options or Menu search. Continue last on the displayed account/in this folder stays one keystroke. With redirected output bare invocation still lists accounts. | UC1/2/4/7/8/21; §§3.1–4 |
| Welcome, first import, opt-in, mascot, summary | One-time Welcome uses the import checklist. Result goes to Launch, with named login action when needed. Sharing remains off by default under Settings → Privacy; Mascot under Interface. Skip persists completion, quitting without a decision preserves pending setup. | UC5/8; §§3.1, 3.5, 4 |
| Accounts list, chips, sorts, selected preview, progress | Accounts rows show state, quota and next reset. Filters handle provider/state and sort. Open a row for details. Probe progress can be dismissed while the job continues. | UC7/8/12/13; §§3.1–2, 4 |
| Detail tabs, optional stats panel, OpenCode catalog | Account → Quota (all windows/buckets, exact counts and entitlement when available), Sessions (account scope), Profile (location, sharing and login), Stats (telemetry and link to Usage), Models where supported. Keep account-scoped run, resume, options and login. Retain optional stats preview in space at wide sizes and via the Stats row at minimum size. | UC1–4/7–9/14; §§3.1–2, 3.4–5 |
| Add, edit, rename, enable/disable, remove | Accounts → Add/Edit. Preserve suggested ID, optional login, label, priority, advanced binary/tool isolation/extra links, saved-login decision. Disable/enable keeps profile. Remove defaults to Cancel; separate unregister/keep profile and typed purge; live-session refusals survive rename/remove. Keep provider isolation and link restrictions in domain operations. | UC6/8/9; §3.1 |
| Import existing credentials | Accounts → Import or Welcome. Same eligible checklist, replacement warning and exclusions for unsupported/unavailable entries. CLI retains provider/exclude selection, dry-run, refresh, move-auth and explicit replacement flags. | UC5; §3.1, §5 |
| Quota sources, login, cooldown, freshness | Accounts → Quota. Preserve agy/Claude/Codex readings, Copilot metrics and entitlements, OpenCode sources/model catalogs, free-tier counts and custom/no source. Preserve default/model windows, resets, errors, live status-line updates and cooldown reconciliation. Manual set/clear stays in CLI. Background intervals, exponential backoff, timer and notifications keep their current behavior. | UC7/8/12/13/22/25; §§3.1–2, 3.6 |
| Options, dry run, policy and explanation | Launch → Options. Agent, Target (automatic/account/chain), Model, Policy, Arguments, Require measured quota; Why/command shows skips and execution preview. Use existing choice order: explicit account, chain, resumed conversation, project preference, policy. Preserve provider argument handling, native OpenCode path and configured custom accounts where supported. Per-run CLI overrides stay available. | UC1–4/10/12/25; §§3.2–4 |
| Handoff, consent, full-terminal agent, Summary | Launch → transient handoff → shell-owned question/agent → Result. Show status, elapsed time, account(s), cooldown, quota; offer Home, run again or inspect account. Existing pre-launch argument-loss questions and paid consent remain explicit. Rate limit ends the run. | UC1/3/12/25; §§3.2, 3.4 |
| Routing, queue, chain editor | Settings → Routing (also Menu → Routing). Project policy, default chain, preferred accounts per provider; global policy separately labeled. Provider queue with reasons; built-in all-priority/all-quota and saved chains, editor for user chains. CLI `use` stays intact. | UC2/3/10–12; §3.3 |
| Sessions browser, Home Continue last, CLI picker | Sessions. Current/all folders, collapsible groups, local search, provider/account scope and clear, load more/reload. Open on cached selection. Enter resumes on owner. Preserve picker forwarded arguments. CLI retains list/last/all/limit/JSON. | UC4/21; §3.4 |
| Usage periods, groups, cards, trend, breakdown and detail | Usage. Totals (tokens/cache/context/cost as available), changes, daily trend and grouped rows; open for full metrics. Period offers Today/7d/30d/All; grouping offers provider/account/model/day/month/mode from TelemetryGroupBy::ALL. CLI retains telemetry sessions/history/report/overhead, JSON and calibration. | UC14/15/21; §3.5 |
| Settings → Interface, Privacy | Same names. Theme, motion, mouse, mascot/text; anonymous numeric sharing, explanatory privacy information. | UC5/13/14; §§3.2, 3.5, 4 |
| Status line, Autocompact, Advanced | Settings → same category. Global/per-provider bridge, direction/style/colour/reset, metric visibility/styles, tokens/cache/context/cost/TTFT/turns and compact diagnostics/savings/break-even. Native/observe/adaptive, curve/model/threshold settings, preset calibration preview and apply, advanced model overrides. Preserve defaults and dependencies. | UC14–16; §§3.5–6 |
| Profiles and Tools | Settings → Profiles for config sync and sharing preferences; Tools for existing MCP/skill definitions, providers, toggles/add and Sync profiles. Keep current sync/merge and pre-run behavior. CLI MCP add/rm/ls/sync, skill add/rm/ls, secret file arguments, remote headers and format conversion stay on their existing paths as applicable. | UC9/17; §3.7 |
| Quota checks, Routing, Background, Updates | Settings → same categories. Existing intervals/backoff controls, project/global routing, systemd timer, completion and opt-in wrappers, update notice/check/channel/apply and provider updaters. Uninstall guidance stays read-only. | UC10/13/19/20/23; §§3.2–3, 3.8 |
| Doctor | Settings → Doctor or direct Menu entry. Cached, read-only binary/link/permission/orphan/legacy/corruption/telemetry/MCP drift findings, error first, advice and recheck. Strict exit semantics remain available via CLI. | UC8/18; §§3.7–8 |
| Palette, universal search, help, maintenance and overlays | One Menu accepts all former slash verbs: run, resume, accounts, telemetry, add, import, login, probe, routing, doctor, settings, setup, update, help, quit. Keep their search aliases; setup/update deep-link to existing flows. Help and confirmations cover only the active surface. | UC1–20/25; §4 |
| Automation and one-off commands | Shell/scripts retain wrappers, `activate`, `auto probe/run`, `probe --notify`, measured-quota routing, `ls --json`, `migrate`, `uninstall` with its safeguards and `task`. External server/mirror/quota site remain outside this design. | UC13/19–24; §§3.2–4, 3.8–9 |

## 4. Navigation and key model

A stack holds the origin and selected row of each visit. Opening another destination from Menu returns there on Esc. A digit jumps directly to its destination with Launch as its parent; repeated jumps replace the previous jump. Back on Launch does nothing. Local edits are drafts; leaving an editor cancels the draft. Existing operations that save immediately (for example, enabling an account) still say what they changed. Do not add a persistent navigation cursor.

| Context | Key | Result |
|---|---|---|
| Browse, list or form rows | Up/Down, Tab/Shift-Tab | Previous/next actionable row in one order. Clamp at ends. Never change a value or execute a row by moving. Wide previews have no focus stop. |
| Browse or list | Home/End, PgUp/PgDn | First/last row or one visible page. Optional mouse wheel scrolls the current list; no click needed to finish a task. |
| Browse | Enter | Do the verb on the focused row. Launch opens with Run focused when eligible. A folder expands, a setting opens choices, a checkbox toggles, Cancel cancels. |
| Browse | `/`, `?`, Esc, `q`, Ctrl-C | Menu/search, context help, back one level, quit, quit. Esc never quits. Digits 1–6 retain Home/Accounts/Sessions/Usage/Settings/Doctor as browse-only accelerators. |
| Menu/search | Text, Up/Down, Enter, Esc | Edit query, move through matches, activate, dismiss to exact origin. Accept old slash-prefixed queries too. Empty query lists destinations and actions. `/login` with ambiguous targets lists named accounts for selection. |
| Form | Enter on value, Space on checkbox, Ctrl-G | Enter a field editor or toggle the checkbox; Space only toggles a focused checkbox. Ctrl-G invokes the displayed Run/Create/Save/Import action where offered. Same validation as its named row. Shortcut suspended during inline edits and confirmations. |
| Choices | Up/Down, Enter, Esc | One list, current value marked “current”. Enter commits highlighted choice; Esc restores the pre-edit value. No left/right cycling. |
| Text edit | Printable characters, Left/Right, Home/End, Backspace/Delete, Ctrl-A/E/U/W, Enter, Esc | Edit text using existing input semantics; Enter accepts the field, Esc restores it. Digits, `/`, `?`, `q` and spaces are literal. Tab is never search. |
| Help or long read-only detail | Up/Down, PgUp/PgDn, Esc | Scroll and return. Help lists current actions, disabled reasons and global keys. `?` also closes Help. |
| Confirmation | Up/Down, Enter, Esc | Cancel initially selected. Enter acts on the visible choice. For purge, a separate text prompt requires the exact full ID. For shell-owned paid use retain typed `y` + Enter. |
| Agent or provider login owns terminal | All keys | Sent to child, including Ctrl-C. Dashboard never intercepts, polls its keyboard or draws here. |

In a draft, modal, busy mutation or below-minimum notice, disable global jumps. Ctrl-C quits the dashboard outside child ownership, with existing cancellation/terminal restoration. Search is a text field with a results list, so Up/Down picks a result; Enter on a session search **field** accepts the filter and returns to the list. During an in-flight mutation prevent duplicate submission and let Back dismiss progress without claiming the operation was undone.

| Surface | Browse shortcuts in addition to the table above |
|---|---|
| Launch | `o` Options, `c` Continue last for displayed account/folder, `l` Log in to the account named on the issue line, `a` Add, `i` Import, `r` Probe. When the context is absent omit or explain the shortcut. |
| Accounts | `a` Add, `i` Import, `l` Login selected, `r` Probe, `f` Filters (includes sort). Detail also offers `o` Options, `e` Edit, `x` Remove. Pause/Enable is a named action. |
| Welcome/Import, Add/Edit | Space toggles checkboxes; Ctrl-G submits from browse rows. A named Skip setup action and Esc finish Welcome. |
| Options | Ctrl-G Run, `l` Login where a target needs it, named “Why and command” row. |
| Result | Enter on Back to Launch, Run again or View account/cooldown. Esc returns to Launch. |
| Sessions | `f` Find in list, `a` current/all folders, `c` clear scope, `m` more, `r` reload. Enter on folder collapses/expands. |
| Usage / Doctor | Usage `f` periods/grouping, Enter on a group for details; Doctor `r` recheck, Enter opens a finding. |
| Routing | `n` new chain, `x` delete selected user chain. Editor rows expose Add/remove member, Move up/down, Save. `K/J` reorder the selected member in the draft. |
| Settings | Enter opens category/item. Compound controls become named rows (e.g. “Codex / Enabled”, “Tokens / Style”). Enter opens privacy, calibration, update and setup flows. |
| Probe/maintenance progress | Esc returns to origin; only offer Retry after a failure for which that operation is repeatable. |

Keep the selected verb, Esc Back on secondary screens, Menu and Help when budgeting width. Display the selected verb, one or two contextual shortcuts, `/ Menu`, `? Help`; secondary screens include Esc Back. Drop whole optional hints if necessary. In confirmation sheets show only choose/confirm/cancel; q never bypasses a decision. In Help, q or ? closes the sheet, and text input always treats q as literal. When editing, replace the whole footer with the actual editor keys. No stale “Enter Run” on a changed row. The same action descriptors feed routing, Menu or local named rows, footer and Help.

## 5. Visual system

> **Superseded in part (2026-12-15).** Where this section talks about 16/256-colour tiers, ASCII fallbacks, the `[###..]` track, fixed tiers or an attached footer, Section 12 wins. The Mata palette roles stay; only the truecolor and NO_COLOR columns apply.

**Responsive grid.** Design at 120×40 and 200×55 first, then verify the minimum. Use the whole terminal surface with two cells of inset on each side. Row 1 names the page, row 2 its scope and row 3 separates the body. Use the largest tier for which *both* dimensions qualify. A wide, short terminal uses the lower tier's content order and visible row budget. Below 80 columns or 24 rows keep the existing resize/quit notice.

| Tier | Breakpoint (columns × rows) | Body grid, in display cells |
|---|---|---|
| Compact | From 80×24 | One scrolling sequence. At 80 the inner width is 76. Stack comparison fields on continuation lines. Open full details with Enter. |
| Laptop | From 120×30, designed at 120×40 | Two tracks and a 4-cell gutter. Of the width after insets and gutter, give the narrower track floor(40%) and the wider track the rest. At 120 the tracks are 44 and 68. |
| Full screen | From 160×50, including 160–220 × 50–60 | Keep the proportional grid and expose full comparison fields, additional records, command evidence or selected detail. At 200 the tracks are 76 and 116. Continue to grow tables and show more rows above these sizes. |

Put the wider track first for lists, the narrower first for Launch, forms, categories and Summary. Headings, context, a table or a report band may span both tracks. Use whitespace, bold headings, aligned numeric columns, dim timestamps and one focus marker. Tables can use the whole allocated region, up to the inner viewport width (76/116/196 at the reference sizes). Right-align like units and align continuation lines under their window. Wrap prose at the smaller of its region width and 72 cells. Wrap full commands, paths, IDs and causes in detail. Fit summary labels at grapheme boundaries and preserve a path's last component.

**Vertical rhythm.** Start at row 4. Group related records tightly, with at most one blank row between groups. An issue and its specific recovery sit immediately below the last occupied region, then the action hints. With no issue, leave a single gap before the hints. On an overflowing list, pin hints on the last physical row and reserve the preceding row only for a present status. Let the active region scroll to the selection. At the compact minimum retain the existing 4–21 scroll window and 22–24 status/footer band. A short result, form or empty state ends at its hints on the wider tiers. The next record, available quota window, finding or selected detail takes precedence over whitespace.

**Density check.** Seed more real-shaped cached rows and detail than fit. In the body between header and available footer, check the union of useful row/column spans actually rendered by tables, fields, wrapped detail and the visible sprite. Exclude unused gutters, trailing unfilled rows and unused tracks from the occupied count. Count aligned table fields as a row span, never an allocation for an empty paragraph. Fail when more than about one third of the available body is empty while applicable data is clipped, hidden on another page or available to compare. Check both axes so a narrow column of long records also fails. With finite data, assert that all relevant facts are visible and the footer follows them. No filler, repeated records or oversized art to pass the check.

**Shell contract (F1 follow-up).** Replace the centered `MAX_SURFACE_WIDTH`, fixed 64-cell list and `SingleColumn`/`PassivePreview` decision in `view/shell.rs` with tier, ordered track roles, optional spanning bands and content-height/overflow inputs. Compute non-overlapping rectangles before drawing and budget the existing footer against the actual width. Preserve compatible entry points for screens awaiting migration. Screens supply cached content and one selected identity. Supporting regions follow that identity. Only Launch adds another selectable region, reached by Tab and returned from by Tab or Esc. Enter acts on the focused row. Resizing preserves the ID, draft and scroll anchor without firing an action. If a region disappears, return focus to a visible row and retain its ID for the next expansion.

**Type and colour.** Use the terminal font. Bold the title, launch target and selected verb. Use normal weight for live facts; muted foreground or dim for timestamps and breadcrumbs only. Keep disabled controls legible and say why. Native theme follows terminal ink/paper. Explicit dark/light use the existing Mata palette; one warm accent belongs to the current action. Map roles explicitly as follows (dark / light).

| Role | Truecolour | xterm-256 index | ANSI 16 | NO_COLOR text |
|---|---|---|---|---|
| Paper / ink | #171c16 / #f4f1e4 paper; #e8e2cc / #232a1f ink | 234/230; 254/235 | black/white paper, white/black ink; native defaults in auto | terminal defaults |
| Supporting text | #9aa388 / #555e47 | 145/240 | default fg, normal or dim | prefix “Checked” or “Updated” |
| Action | #e0ac4a / #7a4f00 | 179/94 | bright yellow / brown (ANSI yellow) | `> Run` + optional bold |
| Healthy | #8fb573 / #356022 | 108/22 | green / green | Ready |
| Attention | #ef8f5f / #963a12 | 215/130 | yellow / red | Login required, Low or Cooldown |
| Failure | #f0716a / #9c1f1f | 210/88 | bright red / red | Error, followed by cause |
| Boundaries / selection | whitespace and the action marker | same | same | same |

`NO_COLOR` wins over terminal detection and explicit palette. Emit no fg/bg colours, including in the mascot; bold and the ASCII cursor remain sufficient. In basic terminals use only ANSI base/bright colours; no RGB or indexed escapes. Do not assume the user’s ANSI palette has a particular contrast. State words and position carry the meaning.

**Quota and feedback.** When a bar helps compare accounts, use a 5-cell track such as `[###..] 62% left`, floor the filled cells and show the precise numeric reading. Use a uniform width per list. No bar for unknown, failed-without-sample or presumed reset. Use “~62% left · checked 18m ago” for an old sample, “62% left (stale) · probe failed” for a failed refresh, “reset expected · unverified” after an elapsed reset. Label every window (5h, week, model or provider label). Keep request counts as counts. Ready, Partial, Unknown, Cooldown, Exhausted, Login required, Error and Disabled follow the underlying classification; login ok/required/unverified and source freshness remain independent. Use one actionable issue with existing severity order. Loading shows cached values with their age or “Checking…” with Back available. An empty list says what is empty and offers a relevant action. A failure keeps last successful data and provides cause and recovery.

**Mascot.** The owner has approved new larger art for this revision. One three-banded armadillo anchors the Launch decision. Compose a new full-screen side-profile sprite in `crates/toly-mascot` with a domed shell, three legible bands, tapered tail, snout and grounded feet. Aim for a 60×14-cell art slot tucked under the target and above its actions. At laptop size use a smaller silhouette in a 28×7 slot. At minimum use the state word or a compact icon with that word. The displayed recommendation owns the coat and pose even while browsing other accounts. While that account is being probed show a trot, otherwise show a ball for cooldown/exhaustion, a peek for required login and a standing ready pose for a runnable account. Show the exact state as text for unknown/partial/error and name a blocked account only when the decision identifies one. With no account show the import/add decision. Reserve a stable slot across frames. Reduced/off motion, SSH auto and input use a still pose, including a mid-stride still. Text-only reclaims the slot. NO_COLOR uses terminal-default ink and a readable state. Preserve all existing small-art fingerprints and add independent fingerprints for the approved new art. Handoff never waits for animation.

## 6. Screens and flows

The compact coordinate mocks show the 80×24 fallback. Row numbers are outside the screen and content begins at column 3. The laptop and full-screen mocks show complete 120×40 and 200×55 canvases in ASCII. Read between the two edge guides on each line. The guides and row labels are outside the viewport. A range repeats that exact row through its last numbered row. The ASCII art specifies silhouette and placement for the terminal sprite. Sample records are fictional. Each example exhausts its shown scope unless it indicates more rows. Longer fixtures scroll inside the same layout.

**Launch · decide what will run.** Run uses the displayed route, including chain or project preference. Never reconstruct the pick by sorting a second list of accounts. If a different account is chosen when revalidated, redraw the identity and reason and await explicit activation. Keep paid and argument-loss prompts in the existing handoff. If nothing can run, first select Log in, Probe, View cooldown or Import/Add according to the actual cause. A release notice never displaces a runnable primary action. Keys: Enter, o, c, l, a, i, r, Menu.

```text
01 Toly / Launch
02 demo
04 Claude Code on claude-work    Ready
05 Project preference for Claude in demo.
07 5h 72% left     Week 38% left     Checked 2m ago
09 > Run Claude Code
10   Continue last on claude-work in demo
11   Run with options
14   Accounts (3)
15   Sessions in demo
22 codex-home needs login.  l Log in
24 Enter Run   o Options   c Continue   / Menu   ? Help
```

At laptop and full-screen sizes show **every configured account**, including disabled, cooling, unmeasured and login-blocked accounts, in one scrollable comparison beside the automatic decision. Repeat window labels, meter/value, reset and check age per window when they differ. Show counts as counts and missing times as unknown. Initial focus stays on the recommended action. Tab moves to the list, Up/Down chooses by stable ID, and the footer names its action. Enter on an eligible row calls the existing explicit-account run path with that ID. On a blocked row show the existing scoped repair or explain why Run is unavailable. Moving focus never launches or rewrites the recommendation. On resize to compact keep the recommendation actionable and the same IDs available through Accounts.

**Launch at 120×40**

```text
01    |  Toly / Launch                                                                                                         |
02    |  ~/Projects/demo    main    policy most-quota (project)                                                                |
03    |                                                                                                                        |
04    |  Recommended                                     Accounts (8)    Tab Choose account                                    |
05    |  Claude Code on claude-work                                                                                            |
06    |  Project preference for Claude in demo.            claude-work    Claude       Ready           2m ago                  |
07    |                                                      5h           [###..]  72% left     Resets 16:40                   |
08    |  Ready   5h 72% left   Week 38% left                 Week         [#....]  38% left     Resets Fri 09:00               |
09    |               ___.---.                             codex-main     Codex        Ready           4m ago                  |
10    |          _.-'  / / /  '-.                            5h           [####.]  84% left     Resets 17:10                   |
11    |       /\/    / / /       \                           Week         [###..]  60% left     Resets Sat 12:00               |
12    |     _/ o\___/_/_/___     _)                        agy-host       Antigravity  Ready           1m ago                  |
13    |   <____/  /_/       \_\__  \                         5h Gemini    [#####] 100% left     Resets 18:00                   |
14    |                           \_>                        Week Gemini  [####.]  83% left     Resets Mon 08:00               |
15    |                                                    codex-home     Codex        Cooldown        12m ago                 |
16    |  > Run Claude Code                                   5h           [.....]   0% left     Resets 15:30                   |
17    |    Continue last on claude-work in demo              Week         [#....]  22% left     Resets Fri 12:00               |
18    |    Run with options                                claude-lab     Claude       Login required  Never checked           |
19    |                                                      Quota unavailable    Reset unknown                                |
20    |    Accounts (8)                                    copilot-dev    Copilot      Unknown         Never checked           |
21    |    Sessions in demo                                  Quota unavailable    Reset unknown                                |
22    |                                                    codex-build    Codex        Exhausted       3m ago                  |
23    |                                                      Week         [.....]   0% left     Resets Tue 11:00               |
24    |                                                    opencode-dev   OpenCode     Disabled        Never checked           |
25    |                                                      Quota unavailable    Reset unknown                                |
26    |                                                                                                                        |
27    |  Enter Run   Tab Accounts   o Options   c Continue   r Probe   / Menu   ? Help                                         |
28-40 |                                                                                                                        |
```

**Launch at 200×55**

```text
01    |  Toly / Launch                                                                                                                                                                                         |
02    |  ~/Projects/demo    main    policy most-quota (project)                                                                                                                                                |
03    |                                                                                                                                                                                                        |
04    |  Recommended                                                                     Accounts (8)    Choose an account for this run                                                                        |
05    |  Claude Code on claude-work                                                                                                                                                                            |
06    |  Project preference for Claude in demo.                                            Account          Provider       State           Window        Quota left       Resets (local)    Checked            |
07    |  Ready                                                                             claude-work      Claude         Ready           5h            [###..]  72%     16:40             2m ago             |
08    |                                                                                                                                    Week          [#....]  38%     Fri 09:00                            |
09    |                         ____..-------..___                                         Login ok    Project preference for Claude in demo.                                                                  |
10    |                    _.-''     /   /   /    '-._                                                                                                                                                         |
11    |                 .-'         /   /   /         '-.                                > codex-main       Codex          Ready           5h            [####.]  84%     17:10             4m ago             |
12    |               .'           /   /   /             \                                                                                 Week          [###..]  60%     Sat 12:00                            |
13    |            /\ /           /   /   /               \                                Login ok    Explicit run available in demo.                                                                         |
14    |           /  V           /   /   /                 )                                                                                                                                                   |
15    |         _/  .'\         /   /   /                 / \                              agy-host         Antigravity    Ready           5h Gemini     [#####] 100%     18:00             1m ago             |
16    |      .-'   o   \_______/___/___/________        .'   \                                                                             Week Gemini   [####.]  83%     Mon 08:00                            |
17    |    <____      _/   |   |             /  '-.__.-' \    \                            Login ok    Quota source reports Gemini windows.                                                                    |
18    |         '----'    /   /             /   /         '-.  \                                                                                                                                               |
19    |                 _/  _/            _/  _/             '-.>                          codex-home       Codex          Cooldown        5h            [.....]   0%     15:30             12m ago            |
20    |                (___/             (___/                                                                                             Week          [#....]  22%     Fri 12:00                            |
21    |                                                                                    Cooldown ends today at 15:30.                                                                                       |
22    |    Run Claude Code                                                                                                                                                                                     |
23    |    Continue last on claude-work in demo                                            claude-lab       Claude         Login required  --            Unavailable      --                Never checked      |
24    |    Run with options                                                                Log in to claude-lab to enable quota checks.                                                                        |
25    |                                                                                                                                                                                                        |
26    |    Accounts (8)                                                                    copilot-dev      Copilot        Unknown         --            Unavailable      --                Never checked      |
27    |    Sessions in demo                                                                No saved reading. Probe to check available quota.                                                                   |
28    |                                                                                                                                                                                                        |
29    |  Recommended account quota                                                         codex-build      Codex          Exhausted       Week          [.....]   0%     Tue 11:00         3m ago             |
30    |  Window           Quota left        Resets (local)      Checked                    Automatic selection skips this account until it resets.                                                             |
31    |  5h               [###..] 72%       Today 16:40         2m ago                                                                                                                                         |
32    |  Week             [#....] 38%       Fri 09:00           2m ago                     opencode-dev     OpenCode       Disabled        --            Unavailable      --                Never checked      |
33    |                                                                                    Excluded from selection while disabled.                                                                             |
34    |                                                                                                                                                                                                        |
35    |                                                                                  Selected for this run                                                                                                 |
36    |                                                                                  Codex on codex-main    Ready                                                                                          |
37    |                                                                                  Enter runs codex-main in demo with the existing account-specific request.                                             |
38    |                                                                                                                                                                                                        |
39    |  Enter Run on codex-main   Up/Down Account   Tab Decision   Esc Decision   / Menu   ? Help                                                                                                             |
40-55 |                                                                                                                                                                                                        |
```

**Welcome / Import · acquire an account.** Share the checklist renderer. Welcome has Skip and Add when none found; standalone Import returns to Accounts. Import selected is focused when there are safely preselected candidates; Space marks eligible providers, Ctrl-G submits. “Replaces saved login” is always initially unchecked and requires deliberate selection. Empty scan, discovering, partial success and scan failure each have distinct copy. Show imported IDs, any remaining failed provider and the next action on return. No onboarding gate for sharing or mascot.

```text
01 Toly / Welcome
02 Bring an existing CLI login into an isolated account.
04 Your original login stays in place.
06 > Import selected (1)
08   [x] Claude Code    Login found
09   [ ] Codex          Replaces saved login
12   Add an account
13   Skip setup
24 Enter Import   Space Mark   Ctrl-G Import   Esc Skip   ? Help
```

At 120 pair the checklist with a destination and replacement status for each provider. At 200 distinguish the host login, existing profile login and effect on that profile in separate columns. Import and standalone Import share the safe defaults, cached scan and exact outcome.

**Welcome at 120×40**

```text
01    |  Toly / Welcome                                                                                                        |
02    |  Bring an existing CLI login into an isolated account.                                                                 |
03    |                                                                                                                        |
04    |  > Import selected (1)                           Discovered logins                                                     |
05    |                                                  Provider       Destination    Result                                  |
06    |    [x] Claude Code                               Claude Code    claude-work    Login found                             |
07    |    [ ] Codex                                     Codex          codex-home     Replaces saved login                    |
08    |                                                                                                                        |
09    |    Add an account                                Import copies the selected login into its isolated profile.           |
10    |    Skip setup                                    Your original login stays in place.                                   |
11    |                                                                                                                        |
12    |  Enter Import   Space Mark   Ctrl-G Import   Esc Skip   ? Help                                                         |
13-40 |                                                                                                                        |
```

**Welcome at 200×55**

```text
01    |  Toly / Welcome                                                                                                                                                                                        |
02    |  Bring an existing CLI login into an isolated account.                                                                                                                                                 |
03    |                                                                                                                                                                                                        |
04    |  > Import selected (1)                                                           Discovery results                                                                                                     |
05    |                                                                                  Provider        Destination account     Host login       Saved profile login      Import effect                       |
06    |    [x] Claude Code                                                               Claude Code     claude-work             Found            None                     Copy into profile                   |
07    |    [ ] Codex                                                                     Codex           codex-home              Found            Present                  Replace saved login                 |
08    |                                                                                                                                                                                                        |
09    |    Add an account                                                                Selected for import                                                                                                   |
10    |    Skip setup                                                                    Claude Code credentials will be copied into claude-work.                                                              |
11    |                                                                                  The original CLI login stays in place. Mark Codex explicitly to replace                                               |
12    |                                                                                  the saved login in codex-home.                                                                                        |
13    |                                                                                                                                                                                                        |
14    |  Enter Import   Space Mark   Ctrl-G Import   Esc Skip   ? Help                                                                                                                                         |
15-55 |                                                                                                                                                                                                        |
```

**Menu and Help · find a destination, account or command.** A replacement body uses the entire narrow screen; preserve the screen underneath. Enter only executes a concrete row. Focus the first match and show its verb; a query yielding no match can be edited or cleared. With no query show the destinations first. Help uses the same scrollable body with groups “Here” and “Everywhere”. In Help, Esc, q or ? closes. In search, punctuation is literal.

```text
01 Toly / Menu
02 From Accounts
04 Find  log_
06 > Log in to codex-home        Login required
07   Log in to claude-work       Login unverified
24 Type Find   Up/Down Choose   Enter Log in   Esc Back
```

**Accounts · compare 2–4 accounts and repair one.** Keep problems-first ordering and expose sort/state/provider filters in one list sheet. Every row shows provider, ID, state and the next relevant quota/reset; at minimum width use a second line per account for the other window, resets and age. Long lists scroll. Preserve row by ID on refresh; after removal select the next surviving neighbor. Keys: Enter detail, f filters, a/i/l/r. Empty → Add/Import; filtered empty → Clear filters; progress does not blank the list.

```text
01 Toly / Accounts
02 3 accounts    Problems first
04 > codex-home    Codex     Cooldown     Resets in 1h 30m
05   Last reading 12m ago
07   claude-work   Claude    Ready        5h [###..] 72% left
08   Week 38% left   Resets Fri   Checked 2m ago
10   codex-lab     Codex     Disabled     Quota unknown
13   Filters and sort
14   Add account
15   Import installed CLIs
24 Enter Details   f Filters   a Add   Esc Back   / Menu   ? Help
```

At 120 compare the next window across accounts and read the selected account’s windows beside it. At 200 put every window, reset and age directly in the comparison. The supporting track supplies the selected account’s profile and reason. Scroll records as a unit. Enter still opens the full detail.

**Accounts at 120×40**

```text
01    |  Toly / Accounts                                                                                                       |
02    |  3 accounts    Problems first    All providers                                                                         |
03    |                                                                                                                        |
04    |    Account        Provider  State           Next window                  codex-home                                    |
05    |  > codex-home     Codex     Cooldown        5h [.....] 0% left           Login ok    Checked 12m ago                   |
06    |    claude-work    Claude    Ready           5h [###..] 72% left                                                        |
07    |    codex-main     Codex     Ready           5h [####.] 84% left          Quota left           Resets (local)           |
08    |                                                                          5h   [.....]   0%    Today 15:30              |
09    |    Filters and sort                                                      Week [#....]  22%    Fri 12:00                |
10    |    Add account                                                                                                         |
11    |    Import installed CLIs                                                 Cooldown ends today at 15:30.                 |
12    |                                                                          Enter opens quota, profile and actions.       |
13    |                                                                                                                        |
14    |  Enter Details   f Filters   a Add   i Import   Esc Back   / Menu   ? Help                                             |
15-40 |                                                                                                                        |
```

**Accounts at 200×55**

```text
01    |  Toly / Accounts                                                                                                                                                                                       |
02    |  3 accounts    Problems first    All providers                                                                                                                                                         |
03    |                                                                                                                                                                                                        |
04    |    Account         Provider       State       Window   Quota left       Resets (local)        Last checked               codex-home                                                                    |
05    |  > codex-home      Codex          Cooldown    5h       [.....]   0%     Today 15:30           12m ago                    Codex    Personal    Login ok                                                 |
06    |                                               Week     [#....]  22%     Fri 12:00                                                                                                                      |
07    |    claude-work     Claude         Ready       5h       [###..]  72%     Today 16:40           2m ago                     Cooldown                                                                      |
08    |                                               Week     [#....]  38%     Fri 09:00                                        The 5h window is exhausted. Selection skips this account until 15:30.         |
09    |    codex-main      Codex          Ready       5h       [####.]  84%     Today 17:10           4m ago                                                                                                   |
10    |                                               Week     [###..]  60%     Sat 12:00                                        Profile                        Current folder                                 |
11    |                                                                                                                          Priority 40                    demo                                           |
12    |    Filters and sort                                                                                                                                                                                    |
13    |    Add account                                                                                                           Enter opens account details and scoped actions.                               |
14    |    Import installed CLIs                                                                                                                                                                               |
15    |                                                                                                                                                                                                        |
16    |  Enter Details   f Filters   a Add   i Import   Esc Back   / Menu   ? Help                                                                                                                             |
17-55 |                                                                                                                                                                                                        |
```

**Account · inspect or act on one identity.** Keep the full ID in header and in risky prompts. Quota opens all windows, resets, counts, entitlement and stale/error detail; Sessions opens a scoped browser; Profile shows path/links/login and size on request; Stats opens local metrics and Usage. Models opens the existing OpenCode catalog. Put supported run/continue/options, login, edit, enable/disable, remove below those rows and in contextual Help. Preserve account-specific argument and scope. Keys: Enter, o/e/l/r/x. Missing account → explain and return to list. Failed probe → last good value next to cause; no source → “Quota unavailable for this provider”.

```text
01 Toly / Accounts / claude-work
02 Claude Code    Work    Login ok
04 > Quota        5h 72% left    Week 38% left
05   Sessions     Current folder
06   Profile      Priority 50
07   Stats        Local session metrics
09   Run on claude-work
10   Continue last in this folder
11   Run with options
13   Log in
14   Edit account
15   Disable account
16   Remove account
24 Enter Quota   o Options   e Edit   Esc Back   / Menu   ? Help
```

**Add / Edit · create a profile or update its metadata.** Focus Create with the actual suggested ID and provider; keep the existing default provider. On Edit, focus the first editable row and provide Save. Edit changes name, label and priority. Per-account sharing flags on CLI edit remain available in the shell. Advanced Add discloses the supported binary, tool isolation, optional label/priority and applicable shared paths. “Log in after creating” defaults on. Retain field input on validation errors, ignore obsolete ID previews, block submit pending the correct saved-login check. Saved credentials require an explicit decision. Show the affected identity and outcome on return, including “Created …; login still needed” if login failed. Keys: Enter, Space, Ctrl-G, Esc.

```text
01 Toly / Accounts / Add
02 Create an isolated profile
04 > Create claude-2 and log in
06   Agent                   Claude Code
07   Account ID              claude-2 (suggested)
08   [x] Log in after creating
10   Advanced options
24 Enter Create   Ctrl-G Create   Esc Back   ? Help
```

**Confirm / remove · distinguish loss of registration from loss of credentials.** Use for removal, applicable tool/chain/maintenance confirmations and calibration diff/apply. Show consequences and affected scope; scroll the diff separately within the same vertical sequence. Remove-with-purge advances to a text editor with the full ID displayed. Wrong input keeps the prompt open. Live-session refusal remains authoritative at commit time. The paid prompt is shell owned and defaults to no, including when the dashboard initiated the run.

```text
01 Toly / Accounts / Remove
02 codex-home
04 Removing registration keeps this account's profile on disk.
05 Purging also deletes the profile and its saved login.
08 > Cancel
09   Remove registration
10   Remove and purge profile...
24 Up/Down Choose   Enter Cancel   Esc Back
```

**Probe / job progress · see what is still being checked.** Manual probe from any entry including Menu leads here; automatic refresh is silent. Per-account rows show queued/checking/done/error, elapsed age and last readable result. No total percentage if the total is unknown. Esc dismisses the view, keeping work and cached data. For maintenance show the real scope and operation, outcome and next action, including restart if required. Existing terminal-owning maintenance steps get the terminal.

```text
01 Toly / Accounts / Probe
02 1 of 2 checked
04   claude-work    Done        5h 72% left
05   codex-home     Checking    Last reading 12m ago
08 > Back to Accounts
24 Enter Back   Esc Back   ? Help
```

**Run options · change one run, then launch.** On entry focus Agent. The top two lines of the body always show the actual candidate and a short reason from the preview. Choose Agent or Target, including supported chains, Model, Policy, Arguments or Require measured quota. Preserve overrides while editing, explain incompatible controls in place. Ctrl-G runs from any settled field; an ordinary Run row is always reachable. “Why and command” opens a wrapping, read-only view of skips, policy source and command, also available wide as a passive preview. If blocked, show the reason and existing fixes; never make a speculative launch. Keys: Enter, l, Ctrl-G, Esc.

```text
01 Toly / Launch / Run options
02 This run only
04 Claude Code on claude-work
05 Project preference for Claude in demo.
07 > Agent                   Claude Code
08   Target                  Automatic
09   Model                   Default
10   Policy                  Project default
11   Arguments               None
12   [ ] Require measured quota (--require-quota)
14   Why and command
16   Run Claude Code
24 Enter Choose   Ctrl-G Run   Esc Back   ? Help
```

Keep one editable field sequence. At 120 its neighbour explains the live candidate, skips and command. At 200 it fits window evidence, source, skipped accounts and command/folder in aligned rows. Refresh this preview from the same request as Run.

**Options at 120×40**

```text
01    |  Toly / Launch / Run options                                                                                           |
02    |  This run only    ~/Projects/demo                                                                                      |
03    |                                                                                                                        |
04    |  Claude Code on claude-work                      Why and command                                                       |
05    |  Project preference for Claude in demo.          Selected   claude-work                                                |
06    |                                                  Source     demo/.toly.toml                                            |
07    |  > Agent                    Claude Code          Policy     most-quota                                                 |
08    |    Target                   Automatic            Quota      5h 72% left    Week 38% left                               |
09    |    Model                    Default                                                                                    |
10    |    Policy                   Project default      Skipped                                                               |
11    |    Arguments                None                 codex-home    Outside the requested provider                          |
12    |    [ ] Require measured quota                                                                                          |
13    |                                                  Command                                                               |
14    |    Why and command                               claude                                                                |
15    |    Run Claude Code                                                                                                     |
16    |                                                                                                                        |
17    |  Enter Choose   Ctrl-G Run   Esc Back   / Menu   ? Help                                                                |
18-40 |                                                                                                                        |
```

**Options at 200×55**

```text
01    |  Toly / Launch / Run options                                                                                                                                                                           |
02    |  This run only    ~/Projects/demo                                                                                                                                                                      |
03    |                                                                                                                                                                                                        |
04    |  Claude Code on claude-work                                                      Selection evidence                                                                                                    |
05    |  Project preference for Claude in demo.                                          Account          Provider        Policy             Source                                                            |
06    |                                                                                  claude-work      Claude Code     most-quota         demo/.toly.toml                                                   |
07    |  > Agent                    Claude Code                                                                                                                                                                |
08    |    Target                   Automatic                                            Window           Quota left         Resets (local)        Checked                                                     |
09    |    Model                    Default                                              5h               [###..] 72%        Today 16:40           2m ago                                                      |
10    |    Policy                   Project default                                      Week             [#....] 38%        Fri 09:00             2m ago                                                      |
11    |    Arguments                None                                                                                                                                                                       |
12    |    [ ] Require measured quota                                                    Skipped          Reason                                                                                               |
13    |                                                                                  codex-home       Outside the requested provider                                                                       |
14    |    Why and command                                                                                                                                                                                     |
15    |    Run Claude Code                                                               Command          Folder                                                                                               |
16    |                                                                                  claude           ~/Projects/demo                                                                                      |
17    |                                                                                                                                                                                                        |
18    |  Enter Choose   Ctrl-G Run   Esc Back   / Menu   ? Help                                                                                                                                                |
19-55 |                                                                                                                                                                                                        |
```

**Handoff / Result · return the terminal and explain the outcome.** Handoff can show one transient frame; never wait for an animation. Release terminal before provider I/O; reclaim on success, interrupt, nonzero exit, spawn failure and declined consent. Use recorded actual agent/account(s), exit status, duration, refreshed quota and cooldown. Result defaults to Back; Run again repeats the request subject to a fresh selection and all confirmations. Label that row with the next candidate if known; distinguish it from the account in the result. If unresolved, open the preview before handoff. “View cooldown” opens that account. No automatic subsequent run.

```text
01 Toly / Run result
02 demo
04 Claude Code stopped at a usage limit
05 claude-work    Duration 42m 10s    Exit 1
07 Cooldown saved    Resets in 4h 59m
08 5h quota          Checking...
10 The next automatic selection skips claude-work during its cooldown.
13 > Back to Launch
14   Run Claude Code again on claude-home
15   View cooldown
24 Enter Back to Launch   Esc Back   / Menu   ? Help
```

The result is for the account that actually ran. At 120 place outcome, refresh and next-pick explanation beside the actions. At 200 align the recorded exit, duration, cooldown and reset, followed by a separately labelled future selection. Back is initially selected.

**Summary at 120×40**

```text
01    |  Toly / Run result                                                                                                     |
02    |  demo    Returned from Claude Code                                                                                     |
03    |                                                                                                                        |
04    |  Claude Code stopped at a usage limit            Recorded outcome                                                      |
05    |  claude-work    Exit 1    Duration 42m 10s       Cooldown saved for claude-work    Resets in 4h 59m                    |
06    |                                                  5h quota refresh                  Checking...                         |
07    |  > Back to Launch                                                                                                      |
08    |    Run Claude Code again on claude-home          Next automatic selection                                              |
09    |    View cooldown                                 claude-home is the next eligible account.                             |
10    |                                                  Run again rechecks this request.                                      |
11    |                                                                                                                        |
12    |  Enter Back to Launch   Esc Back   / Menu   ? Help                                                                     |
13-40 |                                                                                                                        |
```

**Summary at 200×55**

```text
01    |  Toly / Run result                                                                                                                                                                                     |
02    |  demo    Returned from Claude Code                                                                                                                                                                     |
03    |                                                                                                                                                                                                        |
04    |  Claude Code stopped at a usage limit                                            Recorded outcome                                                                                                      |
05    |  claude-work    Exit 1    Duration 42m 10s                                       Account                Exit       Duration        State          Reset                                                |
06    |                                                                                  claude-work               1       42m 10s         Cooldown       In 4h 59m                                            |
07    |  > Back to Launch                                                                                                                                                                                      |
08    |    Run Claude Code again on claude-home                                          Quota after return                                                                                                    |
09    |    View cooldown                                                                 5h                     Checking...                                                                                    |
10    |                                                                                                                                                                                                        |
11    |                                                                                  Next automatic selection                                                                                              |
12    |                                                                                  Provider               Account           Reason                                                                       |
13    |                                                                                  Claude Code            claude-home       claude-work is cooling down                                                  |
14    |                                                                                                                                                                                                        |
15    |                                                                                  Run again rechecks the request. View cooldown opens claude-work.                                                      |
16    |                                                                                                                                                                                                        |
17    |  Enter Back to Launch   Esc Back   / Menu   ? Help                                                                                                                                                     |
18-55 |                                                                                                                                                                                                        |
```

**Sessions · continue the right conversation.** Label the folder and owning account next to the session before Enter. Keep cached rows while scanning, retain selection on reload, collapse per folder, scope by account/provider, current/all folders, search, load more, reload and forward CLI picker arguments. Empty current folder → All folders; stale owner/unresumable session → explain. Keys: f/a/c/m/r, Enter, Esc.

```text
01 Toly / Sessions
02 Current folder    Updated 12s ago
04   [-] demo
05 >   Fix reset display       claude-work     Yesterday 16:40
06     Review defaults         codex-home      Mon 09:10
09   Find in list
10   Show all folders
11   Load more
24 Enter Resume   f Find   a Folders   Esc Back   / Menu   ? Help
```

Use the wide track for the folder tree. At 120 show owner and time beside the title. At 200 expose provider and fuller names there too. Use the other track for the selected conversation’s full folder, identity and resume target. Collapsing a folder changes the detail to its path and cached session count.

**Sessions at 120×40**

```text
01    |  Toly / Sessions                                                                                                       |
02    |  All folders    All accounts    Updated 12s ago                                                                        |
03    |                                                                                                                        |
04    |    Folder / session                     Owner          Updated           Resume selection                              |
05    |    [-] /repo/demo (current)                                              Fix reset display                             |
06    |  >     Fix reset display                claude-work    16:40                                                           |
07    |        Review defaults                  codex-home     Mon 09:10         Provider    Claude Code                       |
08    |    [-] /repo/docs                                                        Account     claude-work                       |
09    |        Draft release notes              codex-main     Sun 11:20         Folder      /repo/demo                        |
10    |                                                                          Session ID  demo-reset-01                     |
11    |    Find in list                                                          Updated     Yesterday 16:40                   |
12    |    Show current folder                                                                                                 |
13    |    Clear scope                                                                                                         |
14    |    Load more                                                                                                           |
15    |    Reload                                                                                                              |
16    |                                                                                                                        |
17    |  Enter Resume   f Find   a Folders   c Clear   m More   r Reload   Esc Back   / Menu   ? Help                          |
18-40 |                                                                                                                        |
```

**Sessions at 200×55**

```text
01    |  Toly / Sessions                                                                                                                                                                                       |
02    |  All folders    All accounts    Updated 12s ago                                                                                                                                                        |
03    |                                                                                                                                                                                                        |
04    |    Folder / session                               Owning account        Provider            Updated                      Resume selection                                                              |
05    |    [-] /repo/demo (current)                                                                                              Fix reset display                                                             |
06    |  >     Fix reset display                          claude-work           Claude Code         Yesterday 16:40                                                                                            |
07    |        Review defaults                            codex-home            Codex               Mon 09:10                    Folder                         Owning account                                 |
08    |    [-] /repo/docs                                                                                                        /repo/demo                     claude-work                                    |
09    |        Draft release notes                        codex-main            Codex               Sun 11:20                                                                                                  |
10    |    [-] /work/cli                                                                                                         Provider                       Session ID                                     |
11    |        Keep exit codes stable                     claude-work          Claude Code         Sat 17:40                     Claude Code                    demo-reset-01                                  |
12    |        Name the selected provider                 codex-main           Codex               Sat 13:15                                                                                                   |
13    |        Quote arguments in preview                 claude-work          Claude Code         Fri 15:20                     Enter resumes this conversation in /repo/demo.                                |
14    |        Check non-TTY resume                       codex-main           Codex               Thu 17:00                                                                                                   |
15    |        Review model defaults                      claude-work          Claude Code         Wed 10:20                                                                                                   |
16    |        Handle an empty target                     codex-main           Codex               Tue 11:20                                                                                                   |
17    |    [-] /work/core                                                                                                                                                                                      |
18    |        Preserve account priority                  claude-work          Claude Code         Sat 17:40                                                                                                   |
19    |        Skip a cooling account                     codex-main           Codex               Sat 13:15                                                                                                   |
20    |        Test the reset boundary                    claude-work          Claude Code         Fri 15:20                                                                                                   |
21    |        Keep the project pin                       codex-main           Codex               Thu 17:00                                                                                                   |
22    |        Reject disabled members                    claude-work          Claude Code         Wed 10:20                                                                                                   |
23    |        Review chain ordering                      codex-main           Codex               Tue 11:20                                                                                                   |
24    |    [-] /work/docs                                                                                                                                                                                      |
25    |        Document the quota windows                 claude-work          Claude Code         Sat 17:40                                                                                                   |
26    |        Explain a partial reading                  codex-main           Codex               Sat 13:15                                                                                                   |
27    |        Check the login example                    claude-work          Claude Code         Fri 15:20                                                                                                   |
28    |        Write the release notes                    codex-main           Codex               Thu 17:00                                                                                                   |
29    |        Clarify the folder scope                   claude-work          Claude Code         Wed 10:20                                                                                                   |
30    |        Update the install steps                   codex-main           Codex               Tue 11:20                                                                                                   |
31    |    [-] /work/store                                                                                                                                                                                     |
32    |        Read the old state format                  claude-work          Claude Code         Sat 17:40                                                                                                   |
33    |        Keep the saved label                       codex-main           Codex               Sat 13:15                                                                                                   |
34    |        Restore partial sessions                   claude-work          Claude Code         Fri 15:20                                                                                                   |
35    |        Preserve profile paths                     codex-main           Codex               Thu 17:00                                                                                                   |
36    |        Verify atomic writes                       claude-work          Claude Code         Wed 10:20                                                                                                   |
37    |        Retain an unknown window                   codex-main           Codex               Tue 11:20                                                                                                   |
38    |    [-] /work/usage                                                                                                                                                                                     |
39    |        Display estimated spend                    claude-work          Claude Code         Sat 17:40                                                                                                   |
40    |        Read the daily series                      codex-main           Codex               Sat 13:15                                                                                                   |
41    |        Label missing context                      claude-work          Claude Code         Fri 15:20                                                                                                   |
42    |        Check the token totals                     codex-main           Codex               Thu 17:00                                                                                                   |
43    |        Keep the latest reading                    claude-work          Claude Code         Wed 10:20                                                                                                   |
44    |        Name failed refreshes                      codex-main           Codex               Tue 11:20                                                                                                   |
45    |    [-] /work/ui                                                                                                                                                                                        |
46    |        Keep focus after resize                    claude-work          Claude Code         Sat 17:40                                                                                                   |
47    |        Trim long path labels                      codex-main           Codex               Sat 13:15                                                                                                   |
48    |        Review monochrome hints                    claude-work          Claude Code         Fri 15:20                                                                                                   |
49    |        Align reset timestamps                     codex-main           Codex               Thu 17:00                                                                                                   |
50    |        Fit the selected verb                      claude-work          Claude Code         Wed 10:20                                                                                                   |
51    |        Show the owning account                    codex-main           Codex               Tue 11:20                                                                                                   |
52    |        Summarize the last session                 codex-main           Codex               Mon 09:30                                                                                                   |
53    |        Check CLI resume arguments                 claude-work          Claude Code         Sun 10:15                                                                                                   |
54    |    More sessions below    Scroll to continue                                                                                                                                                           |
55    |  Enter Resume   f Find   a Folders   c Clear   m More   r Reload   Esc Back   / Menu   ? Help                                                                                                          |
```

**Usage · explain spend and context.** Put period, group and scoped account above totals. Keep four existing metrics with deltas, daily trend with textual values, grouping options and per-row drilldown including available token/cache/context/turn/compaction data. Mark API-price estimates. No samples, unavailable cost, partially scanned and failed refresh have distinct labels. Use f for controls, Enter for breakdown, Esc to return. Full local telemetry commands remain available in the CLI.

```text
01 Toly / Usage
02 Last 7 days    By account    Updated 2m ago
04 Tokens 240k (+8%)     Cache hit 71% (+2 pp)
05 Spend (estimate) $3.10 (+4%)    Sessions 12 (+2)
07 Daily spend (USD)    0.30  0.40  0.60  0.20  0.50  0.60  0.50
09 > claude-work    160k tokens
10   codex-home      80k tokens
13   Period and grouping
24 Enter Details   f Period/group   Esc Back   / Menu   ? Help
```

At 120 align totals, trend and groups beside the selected group’s token/context breakdown. At 200 show the complete comparison columns and recent sessions for that group. Enter opens the scrollable detail, Esc restores the overview and selected group, then browse digits operate normally.

**Usage at 120×40**

```text
01    |  Toly / Usage                                                                                                          |
02    |  Last 7 days    By account    All accounts    Updated 2m ago                                                           |
03    |                                                                                                                        |
04    |  Tokens 212.0k (+657%)           Cache hit 80% (+3 pp)                   claude-work                                   |
05    |  Spend (estimate) $0.28 (+304%)  Sessions 4 (+3)                         Token breakdown                               |
06    |                                                                          Read     100.0k    New     16.0k              |
07    |  Daily spend (USD, est.)                                                 Write      8.0k    Out      8.0k              |
08    |  Jan 12   Jan 13   Jan 14   Jan 15                                                                                     |
09    |    0.05     0.05     0.09     0.09                                       Sessions      2    Turns      14              |
10    |                                                                          Compactions   0    Peak    60.0k              |
11    |    Account            Tokens     Est. spend     Cache hit                Latest context  60.0k/200.0k (30%)            |
12    |  > claude-work        132.0k          $0.14           81%                Average TTFT    920ms                         |
13    |    codex-home          80.0k          $0.14           79%                                                              |
14    |                                                                                                                        |
15    |    Period and grouping                                                                                                 |
16    |                                                                                                                        |
17    |  Enter Details   f Period/group   r Refresh   Esc Back   / Menu   ? Help                                               |
18-40 |                                                                                                                        |
```

**Usage at 200×55**

```text
01    |  Toly / Usage                                                                                                                                                                                          |
02    |  Last 7 days    By account    All accounts    Updated 2m ago                                                                                                                                           |
03    |                                                                                                                                                                                                        |
04    |  Tokens                     Cache hit                   Spend (API-price estimate)        Sessions                       claude-work                                                                   |
05    |  212.0k (+657%)              80% (+3 pp)                 $0.28 (+304%)                     4 (+3)                        Token breakdown                   Context                                     |
06    |                                                                                                                          Read     100.0k   New    16.0k    Peak     60.0k                              |
07    |  Daily spend (USD, est.)                                                                                                 Write      8.0k   Out     8.0k    Latest   60.0k/200.0k (30%)                 |
08    |  Jan 12       Jan 13       Jan 14       Jan 15                                                                                                                                                         |
09    |    0.05         0.05         0.09         0.09                                                                           Turns 14    Compactions 0    Average TTFT 920ms                               |
10    |                                                                                                                          Cache saved (estimate) $0.19                                                  |
11    |    Account                 Tokens      Est. spend       Cache hit       Sessions       Quota left                                                                                                      |
12    |  > claude-work             132.0k           $0.14             81%              2              45%                        Recent sessions                                                               |
13    |    codex-home               80.0k           $0.14             79%              2          Unknown                        Model                     Turns    Cache hit    Latest context                |
14    |                                                                                                                          claude-sonnet-5-5             8          80%    60.0k/200.0k                  |
15    |    Period and grouping                                                                                                   claude-sonnet-5-5             6          82%    Unknown                       |
16    |                                                                                                                                                                                                        |
17    |  Enter Details   f Period/group   r Refresh   Esc Back   / Menu   ? Help                                                                                                                               |
18-55 |                                                                                                                                                                                                        |
```

**Settings · find a preference before editing it.** Index is a single list, then one page of items, then one choice/editor if needed. No cross-pane focus. Retain the 11 named categories, add the existing Doctor destination as a link at the end. Routing goes directly to its editor. Full categories, tools matrix cells, privacy info, status line options, model overrides, curve, calibration diff and update/setup operations use these same list/detail primitives. Every disabled item has a reason. Failed writes retain the last saved value and editable draft.

```text
01 Toly / Settings
02 Global unless marked project
04 > Interface
05   Status line
06   Quota checks
07   Autocompact
08   Routing
09   Profiles
10   Tools
11   Privacy
12   Updates
13   Background
14   Advanced
15   Doctor
24 Enter Open   Esc Back   / Menu   ? Help
```

Keep focus in the category list. At 120 show the selected category’s saved values alongside. At 200 show their scope and meaning too. On entry, replace the list with editable items and use the supporting track for the selected item’s saved value and dependencies.

**Settings at 120×40**

```text
01    |  Toly / Settings                                                                                                       |
02    |  Global unless marked project                                                                                          |
03    |                                                                                                                        |
04    |  > Interface                                     Interface                                                             |
05    |    Status line                                   Preference               Saved value                                  |
06    |    Quota checks                                  Theme                    Native                                       |
07    |    Autocompact                                   Mascot motion            Auto                                         |
08    |    Routing                                       Mascot colour            Auto                                         |
09    |    Profiles                                                                                                            |
10    |    Tools                                         Enter Interface to edit a preference.                                 |
11    |    Privacy                                                                                                             |
12    |    Updates                                                                                                             |
13    |    Background                                                                                                          |
14    |    Advanced                                                                                                            |
15    |    Doctor                                                                                                              |
16    |                                                                                                                        |
17    |  Enter Open   Esc Back   / Menu   ? Help                                                                               |
18-40 |                                                                                                                        |
```

**Settings at 200×55**

```text
01    |  Toly / Settings                                                                                                                                                                                       |
02    |  Global unless marked project                                                                                                                                                                          |
03    |                                                                                                                                                                                                        |
04    |  > Interface                                                                     Interface                                               Scope: global                                                 |
05    |    Status line                                                                   Preference               Saved value                    Meaning                                                       |
06    |    Quota checks                                                                  Theme                    Native                         Follow terminal colours                                       |
07    |    Autocompact                                                                   Mascot motion            Auto                           Use terminal motion detection                                 |
08    |    Routing                                                                       Mascot colour            Auto                           Use terminal colour detection                                 |
09    |    Profiles                                                                                                                                                                                            |
10    |    Tools                                                                         Saved preferences                                                                                                     |
11    |    Privacy                                                                       config.toml                                                                                                           |
12    |    Updates                                                                                                                                                                                             |
13    |    Background                                                                    Enter opens the Interface page with its saved values.                                                                 |
14    |    Advanced                                                                                                                                                                                            |
15    |    Doctor                                                                                                                                                                                              |
16    |                                                                                                                                                                                                        |
17    |  Enter Open   Esc Back   / Menu   ? Help                                                                                                                                                               |
18-55 |                                                                                                                                                                                                        |
```

**Routing · inspect and change the next pick.** Separate project, global and computed queue by headings. Per-provider preference and default chain/policy show the file written. Queue rows expand to candidate reasons. Built-ins are read-only. User chain opens its ordered member list and draft editor; save after reorder, validate name/members, Cancel first on deletion. Disclose existing comment loss before the first project rewrite in that editing visit. Keys: Enter, n, x, K/J in editor, Ctrl-G Save, Esc.

```text
01 Toly / Settings / Routing
02 demo/.toly.toml
04 Project
05 > Policy                   most-quota
06   Default chain            None
07   Preferred Claude account claude-work
10 Global (config.toml)
11   Policy                   priority
14   Selection queue by provider
15   Fallback chains
24 Enter Choose   n New chain   Esc Back   / Menu   ? Help
```

Keep scope and edit target together on the left. At 120 show the active provider’s queue and selected chain members beside it. At 200 compare provider queues, skip reasons and ordered chain members directly. The same edit visit owns the draft at every width.

**Routing at 120×40**

```text
01    |  Toly / Settings / Routing                                                                                             |
02    |  demo    Project overrides global                                                                                      |
03    |                                                                                                                        |
04    |  Project    demo/.toly.toml                      Computed queue for Claude                                             |
05    |  > Policy                   most-quota             Order   Account        Reason                                       |
06    |    Default chain            None                       1   claude-work    Project preference                           |
07    |    Preferred Claude account claude-work                2   claude-home    Available                                    |
08    |                                                                                                                        |
09    |  Global     config.toml                          Chain members in order                                                |
10    |    Policy                   priority             work      claude-work, claude-home                                    |
11    |                                                                                                                        |
12    |    Selection queue by provider                   Editing Project writes demo/.toly.toml.                               |
13    |    Fallback chains                                                                                                     |
14    |                                                                                                                        |
15    |  Enter Choose   n New chain   Esc Back   / Menu   ? Help                                                               |
16-40 |                                                                                                                        |
```

**Routing at 200×55**

```text
01    |  Toly / Settings / Routing                                                                                                                                                                             |
02    |  demo    Project overrides global                                                                                                                                                                      |
03    |                                                                                                                                                                                                        |
04    |  Project    demo/.toly.toml                                                      Computed selection queue                                                                                              |
05    |  > Policy                   most-quota                                           Provider         Order      Account          State         Reason                                                     |
06    |    Default chain            None                                                 Claude Code          1      claude-work      Ready         Project preference                                         |
07    |    Preferred Claude account claude-work                                          Claude Code          2      claude-home      Ready         Eligible by policy                                         |
08    |                                                                                  Codex                -      codex-home       Cooldown      Skipped until 15:30                                        |
09    |  Global     config.toml                                                                                                                                                                                |
10    |    Policy                   priority                                             Fallback chain         Source          Ordered members                                                                |
11    |                                                                                  work                   User            claude-work, claude-home                                                       |
12    |    Selection queue by provider                                                                                                                                                                         |
13    |    Fallback chains                                                               Edit target            File                                                                                           |
14    |                                                                                  Project policy         demo/.toly.toml                                                                                |
15    |                                                                                                                                                                                                        |
16    |  Enter Choose   n New chain   Esc Back   / Menu   ? Help                                                                                                                                               |
17-55 |                                                                                                                                                                                                        |
```

**Doctor · understand a finding and where to fix it.** Errors, warnings, then passing checks, with counts. Enter opens wrapped cause and existing advice. A recheck keeps the last results plus age. Empty healthy result is “All checks passed” only after a completed check; no cached result yet is “Checking installation…”. Failures remain visible and retryable. Keys: r, Enter, Esc.

```text
01 Toly / Settings / Doctor
02 1 warning    Updated 15s ago
04 > Warning    MCP settings differ for codex-home
05   Passed     Profile permissions
06   Passed     Provider executable
09   Recheck installation
24 Enter Read finding   r Recheck   Esc Back   / Menu   ? Help
```

At 120 show the findings and selected cause/advice together. At 200 add scope and result columns and wrap the full advice in the other track. A recheck retains both tracks and the selection.

**Doctor at 120×40**

```text
01    |  Toly / Settings / Doctor                                                                                              |
02    |  1 warning    2 passed    Updated 15s ago                                                                              |
03    |                                                                                                                        |
04    |    Severity    Finding                                                   MCP settings differ                           |
05    |  > Warning     MCP settings differ for codex-home                        Account    codex-home                         |
06    |    Passed      Profile permissions                                                                                     |
07    |    Passed      Provider executable                                       The profile copy differs from the configured  |
08    |                                                                          MCP settings.                                 |
09    |    Recheck installation                                                                                                |
10    |                                                                          Existing advice                               |
11    |                                                                          Review the Codex configuration in Tools.      |
12    |                                                                                                                        |
13    |  Enter Read finding   r Recheck   Esc Back   / Menu   ? Help                                                           |
14-40 |                                                                                                                        |
```

**Doctor at 200×55**

```text
01    |  Toly / Settings / Doctor                                                                                                                                                                              |
02    |  1 warning    2 passed    Updated 15s ago                                                                                                                                                              |
03    |                                                                                                                                                                                                        |
04    |    Severity     Check                          Scope             Result                                                  MCP settings differ for codex-home                                            |
05    |  > Warning      MCP settings                   codex-home        Profile differs from configured settings                                                                                              |
06    |    Passed       Profile permissions            codex-home        Profile is accessible                                   Cause                                                                         |
07    |    Passed       Provider executable            Codex             Binary found                                            The profile copy differs from the configured MCP settings.                    |
08    |                                                                                                                                                                                                        |
09    |                                                                                                                          Existing advice                                                               |
10    |                                                                                                                          Review the Codex configuration in Tools.                                      |
11    |                                                                                                                                                                                                        |
12    |                                                                                                                          Last completed check     15s ago                                              |
13    |                                                                                                                                                                                                        |
14    |  Enter Read finding   r Recheck   Esc Back   / Menu   ? Help                                                                                                                                           |
15-55 |                                                                                                                                                                                                        |
```

**Repeated subviews at 80×24.** These are the alternative bodies for the same grid; row 1 names the subview, row 2 names its scope, row 24 shows its current keys. Scroll long values inside rows 4–21. They do not introduce new navigation modes.

| Subview | ASCII body (row coordinates) | Action, exit and exceptional state |
|---|---|---|
| Help | `04 Here` / `05 Enter  Open details` / `09 Everywhere` / `10 /  Menu` | Scroll, Esc or ? return |
| Filters/choice | `04 > Problems first (current)` / `05   Account ID` | Enter commits; Esc restores. Empty filter result offers Clear. |
| Quota/Profile/Stats/Models/group detail | `04 5h    72% left` / `05 Resets 16:40` / `08 Last checked 2m ago` | Scroll text, Enter linked action, Esc; missing metric is unknown. |
| Why and command | `04 Selected  claude-work` / `05 Why  project preference` / `08 Skipped  codex-home: outside target` / `12 Command  toly run claude` | Esc returns with fields intact; unresolved preview describes blocker. |
| Setting item/compound control | `04 > Enabled  [x]` / `05   Direction  Left` / `06   Providers` | Enter or Space on checkbox; Enter on value/sublist. Explain disabled values. |
| Tool, update, setup or calibration review | `04 Scope  Codex` / `06 Current ...` / `07 Proposed ...` / `12 > Cancel` / `13   Apply` | Scroll details, Enter on explicit choice; failures keep detail. Existing Add tool input uses a text editor. |
| Queue/chain editor | `04 > claude-work` / `05   codex-home` / `08   Add member` / `09   Save chain` | Enter member actions; K/J reorder; invalid draft stays open. |
| Typed purge | `04 Purge profile for codex-home` / `06 Type codex-home` / `07 _` | Enter validates exact ID, Esc cancels; full ID wraps. |
| Handoff | `04 Starting Claude Code on claude-work` | Zero required keys or delay. Approved paid exception uses existing shell question. |

**Other screens and subviews across tiers.** All use the compact sequences above and the same Back/commit rules after resize. Choose regions from this table for each wider tier. Put a present status below the content or above the pinned hints on overflow.

| Screen family | 120×40 | 200×55 |
|---|---|---|
| Menu / Help | Matches or local keys beside selected action, scope or global keys | Full destination/account/verb columns or grouped bindings beside their scopes and effects |
| Account detail, quota, profile, stats, models | Action list beside selected values | Full windows, counts, resets and freshness or model/stat rows beside profile, scope and available actions |
| Filters / choices | Choices beside current filters or saved value | Aligned choices and counts when known beside effective scope and selected value |
| Add / Edit, confirm, typed purge | Fields or Cancel-first choices beside affected identity and consequences | Keep editor in reading measure beside full profile/path, saved-login result or before/after changes |
| Probe / job progress | Account/status list beside selected last reading or cause | Account, operation, elapsed and outcome table beside per-window results or wrapped failure and recovery |
| Why and command / usage detail | Evidence or metrics beside command or daily values | Full skips and command context, or aligned token/context data beside recent sessions and daily series |
| Settings item, tool, setup, calibration or update review | Editable rows beside saved values, reasons or diff | Provider/value matrix or scrollable current/proposed diff beside scope and explicit choices |
| Queue / chain editor | Ordered members beside selected reason and draft state | Full provider/account order and reasons beside write target, draft members and validation |
| Handoff | Resolved identity and folder together in a single transient frame | Same transient content adjacent to command context if already known. Immediately release the terminal. |

### Flow budget

Count deliberate dashboard key presses on the named fixture, starting at the stated screen. Opening the process, asynchronous completions and provider-owned interactions count as zero. An explicit confirmation counts. These are reproducible paths, not timings or claims about every account configuration.

| Job and fixture | Develop path | Proposed path |
|---|---|---|
| First run, one safely pre-marked import, no additional login required, end at Home | Enter import → Enter sharing default → Enter mascot default → Enter finish **(4)** | Enter Import selected → receipt on Launch **(1)**. If login is needed the receipt names the ID and offers `l`. No credentials found → Add or Skip. |
| Default launch, cold start with runnable route | Enter Home → Enter Run **(2)** | Enter Run **(1)** |
| Options, choose next agent with two enabled providers, Agent initially selected | o → Enter edit Agent → Right → Enter accept → Up twice (wrap past Cancel) → Enter Launch **(7)** | o → Enter list → Down → Enter accept → Ctrl-G Run **(5)** |
| Login to the first problems-first account from cold Home | 2 Accounts → Enter enter screen → l login **(3)** | l on named Home login issue **(1)**; for any other ID use 2, select account, l. |
| Add a second Claude account, suggested name, login on | a → Enter submit defaults **(2)** | a → Enter Create named ID and log in **(2)**. Keep the existing fast path; show the name before submission. |
| Continue last on displayed owner in this folder, cold Home | Enter Home → Down to Continue → Enter **(3)** | c **(1)**. For another conversation use 3, select its named owner/session, Enter. |
| Successful return, get back to Launch | Agent exits → Result → Enter Back **(1)** | Same **(1)**. Result arrives without a key, with real exit and duration. |
| Rate limit at exit, inspect affected account | Result → Down twice to View cooldown → Enter **(3)** | Same **(3)**. To start a fresh automatic pick use Esc → read new target → Enter **(2)**. If none qualifies, Launch explains why. Never restart the interrupted conversation on a different account. |

Paid usage is outside these happy-path counts. Preserve the explicit typed yes response on the shell for supported providers and never offer it with `--require-quota`. A declined prompt returns control without a charge or child launch. No key should punch through the handoff and answer a confirmation.

## 7. CLI improvements

Keep all commands, flags, hidden status, aliases, exit codes and stdout/stderr contracts. No rename. Display “Usage” in the dashboard and “Usage (toly telemetry)” in its Help; “Log in” is the action and `login` its command. Use “Probe quota” and “Require measured quota” consistently. Use CLI spellings for policy values, provider IDs and options. Default terminal invocation opens Launch; pipes still get `ls`. Route decisions continue to come from the shared domain layer.

**Help.** Today `toly --help` opens with “Multi-account session and cooldown manager for subscription-authenticated AI CLIs”, then a flat command list. Lead with the job and examples beneath the actual Clap-generated usage. Keep the complete generated command/option list and aliases; clarify command summaries by task and use the same language in `run --help`. Illustrative excerpt:

```text
Choose an available account and start your coding agent.

Usage: toly [COMMAND]

  toly                  Open the launcher (list accounts when piped)
  toly where claude     See which account Claude would use and why
  toly run claude       Start Claude Code
  toly resume --last    Continue the last session in this folder

Commands:
  run        Start an agent on the selected account [aliases: r, x]
  ls         List account state, remaining quota and cooldowns
  probe      Refresh account quota readings
```

**Errors and hints.** Today an unknown target produces “unknown provider or account 'cluade'”. Proposed stderr reads “Unknown provider or account 'cluade'.” followed by “Next: run toly ls to see your account IDs, or toly run --help for providers.” For an omitted resume ID outside a terminal, retain the interactive-terminal explanation and append “Next: run toly resume --list, then pass the session ID to --resume.” For a login-required error with a known ID use “Next: toly login claude-work”. For an empty unfiltered list give “No accounts configured. Next: toly import --dry-run” and “Or create one: toly add claude”. A filtered-empty list names its provider. Show only actionable hints at the relevant point; do not print suggestions after JSON. Keep existing error causes, redaction and failure status. Review generated hints for quoting of arguments and control characters.

**ls.** Live fixture before (spacing compressed):

```text
ACCOUNT PROVIDER PRI STATE LOGIN QUOTA LAST PROBE (UTC) SESSIONS LABEL
claude-work claude 50 READY unverified unknown never 0 Work
codex-home codex 50 DISABLED unverified unknown never 0 Home
```

Proposed terminal output at 80 columns:

```text
ACCOUNT       AGENT   STATE      QUOTA LEFT       LAST CHECK
claude-work   claude  Ready      unknown          never
  Work | Priority 50 | Login unverified | 0 sessions
codex-home    codex   Disabled   unknown          never
  Home | Priority 50 | Login unverified | 0 sessions
```

In 24-bit, 256-colour, basic and NO_COLOR terminals the same textual layout suffices. Use a continuation line for extra windows, reset times, metrics and actionable errors. Keep exact timestamps with UTC where present and do not silently cut long IDs or labels. Wide output may collapse the continuation into extra columns. Keep existing redirected text format, model/filter behavior and byte-compatible machine JSON (including nulls, numbers and schema). Use ASCII, no styling in pipes or NO_COLOR.

**where / run --dry-run.** Live fixture before (profile path abbreviated here):

```text
account: claude-work
policy: most-quota
selection: highest-ranked available account
skipped codex-home: outside routing targets
target: claude:default
executable: claude
env: CLAUDE_CONFIG_DIR=<profile>
```

Proposed human TTY output for the same decision:

```text
Claude Code on claude-work
Why     Highest-ranked available account under most-quota.
Quota   Unknown for default.

Skipped
  codex-home    Outside routing targets

Launch
  Target        claude:default
  Executable    claude
  Environment   CLAUDE_CONFIG_DIR=<profile>
```

Print the real profile path. If present, include chain, project preference, bucket details, effective argv, argument losses and paid warning. For native unprofiled OpenCode, describe the native configuration and executable. Use the same formatter for both previews. Preserve current line-oriented output for pipes and existing decision logging during a real run. Do not fetch quota to make this output prettier.

## 8. Needs the owner's approval

The settled packages only re-expose existing dashboard operations. The following decisions bound scope; none authorizes implementing the proposed addition.

| Candidate | Disposition and reason |
|---|---|
| Manual cooldown set or clear | Defer both; an operator could override actual provider availability. UC22 keeps its CLI path. |
| Add with isolated keyring | Defer. The current Add form explicitly sets `isolate_keyring: false`; exposing it changes credential setup. |
| Add without login | Inventory §5 flags this, but develop’s `accounts/add.rs` already has `Row::LogIn`, default true, passed as `Addition.log_in`. Retain the checkbox. No approval needed for parity; approve separately before changing its default. |
| Import dry-run/change preview, refresh existing profiles, move original auth | Defer each. They add preview semantics, mutation of an existing account, and deletion from home respectively. Current checklist, deliberate replacement and provider marking survive; do not add new flags or a move path. |
| Usage history, model-window/trigger report, fixed overhead breakdown, JSON export | Defer each TUI entry. These need time-series, report, overhead and output-destination decisions respectively. Existing telemetry CLI covers them. |
| Config sync dry preview | Defer. A per-change preview is new in the dashboard; keep existing sync/apply behavior. |
| CLI-only workflows | Keep `ls --json`, unattended `auto run`, task orchestration, `activate` script output, migration and uninstall/purge in the shell. A dashboard entry for any would need a separate decision. Background setup still handles existing completion/wrapper controls. |
| Other parity proposals | A per-run autocompact selector, custom-provider creation beyond the current Add choices, new telemetry groupings, additional MCP/skill operations, per-account sharing flags in Edit, a strict Doctor switch or cross-account “continue last” beyond existing scopes each needs approval. Preserve their existing CLI paths where supported. |
| Project comments | Disclose the current rewrite behavior. Comment-preserving TOML editing affects both interfaces and merits its own storage decision. |
| Mascot redraw or new art | Keep the approved frames. Changing the fingerprint or species depiction requires explicit art approval. |
| Roadmap | No live failover, wait-for-reset controller, session hand-off, task screens or attribution of external spend. A future approved flow can enter Menu or the post-run stack without an idle focus level or a dashboard overlay on the agent. |

## 9. Work packages

**Checkpoint.** On `feat/ux-redesign`, F1/F2/F3 and H/A/S/U are merged through `bcf3abd`. Their briefs below record what shipped, including the original 80×24 and 128×38 verification. Their updated acceptance gates apply to the integrated product through wave 2b and V. They are not new dispatches. On the owner's approximately 220×55 Launch screen the tiny mascot, centered list and distant footer leave available account data off screen. Section 5 replaces the original width cap and passive-only split.

**Status (2026-12-15).** Done and merged on `feat/ux-redesign`: F1, F2, F3, H, A, S, U, K, F1b, H2, A2, S2, U2, the prototype wave X1 to X5 (the visual part of O, D, T, R and P), the responsive layout pass and the legacy clean-up (Section 12). H-art is replaced by the enlarged pixel armadillo. Still open: the behaviour tests of O, D, T and R (the screens match the prototype, check each TDD name), then B, C, M, P, G, J, L, Q0, W, Q, N, V. Section 12 lists the stages.

**Dispatch order on the redesign branch**

| Wave | Packages and merge order |
|---|---|
| 1 and first half of 2 | F1, F2, F3 → H, A, S, U (merged). |
| 2b | Start K (Usage navigation), F1b (shell and test helpers) and H-art (mascot) independently. After F1b, A2 and S2 can start. H2 also needs H-art. U2 also needs K. Merge all seven before dispatching the remaining packages. |
| 2c (remaining wave 2 scope) | O, D, T, R, B, C in parallel on the new baseline. |
| 3 | M, P, G, J, L, Q0 after their named prerequisites. |
| 4 | W, Q, N after their named prerequisites. |
| 5 | V verifies integrated journeys and documentation. |

Use `feat/ux-redesign` as the integration base for pending PRs. Keep the rail branch separate. Follow AGENTS.md, the CLI/TUI/ops boundary and the existing pre-push installation recipe with temporary HOME and CARGO_INSTALL_ROOT. Each subsection is a paste-ready package. A wildcard covers descendants. Snapshot names refer to `apps/toly/src/tui/snapshots/<name>.txt` unless crate-local. Keep test registrations in the owning package. Review each golden at its actual viewport on the build machine, including the dense fixture and a short/empty state. Scope updates to owned tests and rerun normally.

**Interfaces at the checkpoint**

| Owner | Interface |
|---|---|
| F1 → F1b | Current shell centers a 120-cell surface with 2-cell insets and a 64-cell list plus passive preview at 120×30. F1b supplies section 5 regions, content-height feedback and responsive test helpers. Preserve cell fitting, quota tracks, semantic roles and reserved hints. |
| F2 | One visit stack, capture classification, local bindings and per-screen adapters under `tui/run/keys/`. K owns the Usage return-path regression. H2 handles the account-list selection within the Home visit. |
| F3 → F1b | Existing TestBackend cell/style checks and fixtures cover 80×24 and 128×38. F1b adds 120×40 and 200×55 as required targets and retains the older helpers. |

### F1 · Define the terminal layout and colour roles

**Wave 1** (merged record) · Dependencies none · **judgement** · UC1, UC2, UC7, UC14, UC18

Give every screen a common geometry, state vocabulary and focused action. Ship this as an additive presentation API that existing renderers can adopt independently.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{view.rs,view/*,theme.rs,quota.rs}` and golden `foundation-shell`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Build the shell under view, with 2-cell side insets, title/context rows 1–2, blank 3, scrolling body 4 through height−3, one status row at height−2, blank then footer. Center at 120 cells maximum; passive split only at ≥120×30 (64 list, 4 gutter, rest preview). Use one ASCII `> `, whitespace groups, cell-width truncation and exact “[###..] 62% left” meter. Reserve Enter/current verb, Esc when applicable, / Menu and ? Help before secondary hints. Preserve the existing truecolour dark/light Mata roles and native paper; map ink/action/healthy/attention/failure to terminal default/yellow/green/yellow/red in ANSI16 and corresponding high-contrast 256 indices. NO_COLOR takes priority over all preferences, including mascot fallback. Keep legacy rendering call paths and snapshots valid until migrated. Declare helpers in owned parent modules and use existing types; no new UI flags or crate-wide mascot changes.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `shell_reserves_footer_at_minimum`, `wide_preview_has_no_focus`, `unknown_has_no_meter`, `long_ids_fit_display_cells`, `no_color_beats_explicit_theme_and_ansi16_never_emits_indexed_rgb`. Add `foundation-shell` using a module-local buffer test. Regenerate only that golden with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Define the terminal layout and colour roles**; do not touch other files.

### F2 · Route input through one dashboard focus stack

**Wave 1** (merged record) · Dependencies none · **judgement** · UC1, UC3, UC4, UC8, UC25

Make the first Enter on a runnable startup screen request a launch. Give screen authors independently editable routing adapters and one documented order for input ownership.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{run.rs,run/draw.rs,run/screen.rs,run/keys.rs,run/keys/*,run/tests.rs}` and golden `navigation-origin`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Start directly in the screen and retire tab focus from input. Keep the legacy draw adapter callable during migration so this PR and F1 can compile in either merge order; no top-level cursor appears on startup. Split existing dispatch/effect handling by destination into home, accounts, options, sessions, telemetry, settings, routing, doctor, welcome and launch child modules under run/keys; register all in keys.rs now. Keep each child buildable against existing screens, preserve test access and isolate legacy bindings in the respective adapter. Route terminal owner first, then modal/text (literal q, digits, /, ?), then browse globals, then local actions. Introduce narrow interfaces for capture mode, ordered contextual action hints, visit/back with stable identity and a transient Menu origin. Preserve old palette behavior until N replaces it. Global browse q/Ctrl-C quit; Esc pops one, does nothing on root; 1–6 jump without a second focus; dirty drafts block jumps. No operation auto-activates a newly selected row. Own runtime tests for changed initial key behavior; F1 layouts may land in either order.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `one_enter_emits_launch_on_startup`, `back_returns_to_invoking_row`, `global_keys_never_escape_an_editor`, `digit_jump_enters_destination`, `escape_at_root_stays`, `one_key_has_one_effect`. Add `navigation-origin` for the navigation breadcrumb/selection state with a local fixture and `UPDATE_SNAPSHOTS=1`; preserve legacy screen goldens.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Route input through one dashboard focus stack**; do not touch other files.

### F3 · Add viewport and monochrome test helpers

**Wave 1** (merged record) · Dependencies none · **mechanical** · UC1–20, UC25

Let screen owners test the minimum and wide layouts without relying on a particular border style. Make colour and display-cell failures observable even when plain-text snapshots look identical.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{testing.rs,testing/*}`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Extend the existing TestBackend harness with cell/style assertions, fake fixed clock/data, 80×24 and 128×38 viewports, monochrome and basic-16 capability fixtures, and deterministic buffer-to-text output. Test a wide glyph, combining character, long path, native colour and no-colour styles. Keep current helpers including assert_frame_invariants for unmigrated screens; add explicit assertions for reserved footer, unique marker and bounds. Implement solely in test modules; later packages own their own golden registrations.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules. Exercise the helper itself at all three sizes, including a deliberate out-of-bounds/colour failure. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `helper_counts_display_cells`, `helper_catches_colour_in_monochrome`, `helper_catches_overwritten_footer`, `both_viewports_preserve_selection_marker`. No product snapshot change or regeneration in this package.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Add viewport and monochrome test helpers**; do not touch other files.

### H · Put the launch decision first on Home

**Wave 2** (merged record) · Dependencies F1, F2, F3 · **judgement** · UC1, UC2, UC4, UC6–8, UC12

Make Home answer which agent, which account and why before presenting any management action. Preserve the scoped continue-last path and let one named issue lead to login.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{home.rs,home/*,run/keys/home.rs}`, goldens `home-{ready,empty,alert,pages,selected,search,palette}` and `home-unknown`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Render breadcrumb Launch, folder, provider+ID, actual selection reason, labelled windows and age, then > Run, Continue last on ID in folder, Options, Accounts and Sessions. Use actual AgentRoute/Selection; unknown measurement may still be eligible, and paid is never advertised as free quota. No eligible route means first appropriate repair; no accounts means Import/Add. Add o Options, c scoped continue, l named login, a/i/r. Move sideways browsing to Menu/Accounts. Preserve search actions, routes and aliases as reusable typed entries for N. Use a single existing still/right-side mascot when space permits, existing posture/coat, idle only on full motion at rest; text and NO_COLOR modes keep the decision readable. Replace old herd paging/selection tests with coverage for finding every account and clearly label legacy golden names if repurposed. Surface stable displayed account/target identity to the router for Q.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `home_primary_uses_actual_route`, `eligible_unknown_never_claims_measured_quota`, `one_key_continues_only_displayed_owner`, `login_names_problem_account`, `text_only_keeps_target_and_reason`, `every_account_remains_searchable`. Update the owned Home snapshots and add `home-unknown` via `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Put the launch decision first on Home**; do not touch other files.

### A · Make accounts readable at terminal width

**Wave 2** (merged record) · Dependencies F1, F2, F3 · **judgement** · UC1–4, UC7–9, UC12–14

Give every account one comparison row with a second line for quota freshness and resets. Put all inspection and management actions under its stable ID.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{accounts.rs,accounts/list.rs,accounts/detail.rs,accounts/modes.rs,accounts/view.rs,accounts/progress.rs,accounts/tests.rs,run/keys/accounts.rs,snapshots.rs}` and goldens `accounts-{detail,list,progress}`, `help`, `account-filters`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Preserve problems-first, sort/state/provider filters, enabled/disabled, exact counts and all freshness states. Enter opens Quota/Sessions/Profile/Stats/Models and existing scoped actions including login, options, continue, edit, disable and remove. Use vertical rows, passive optional wide stats, full ID on risky actions, f filters, a/i/l/r and e/x/o in detail. Manual Probe always shows account progress (any caller); Esc dismisses progress while refresh continues. Keep old form state/entry methods intact for M; isolate dispatch for add/import/edit/remove in an owned child of accounts.rs or in existing form modules so M can migrate those modes. Keep existing snapshot helpers callable by other PRs; change only account-specific tests in snapshots.rs.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `cooldown_puts_reset_beside_state`, `refresh_keeps_selected_id`, `filters_clear_when_empty`, `account_actions_preserve_scope`, `dismissed_probe_keeps_running`, `unknown_and_stale_differ_in_monochrome`. Update `accounts-list`, `accounts-detail`, `accounts-progress`, `help`; add `account-filters` with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Make accounts readable at terminal width**; do not touch other files.

### S · Resume sessions from a single list

**Wave 2** (merged record) · Dependencies F1, F2, F3 · **mechanical** · UC4, UC21

Make the owner and folder visible before resuming. Keep cached conversations navigable during refresh.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{sessions/*,run/keys/sessions.rs,run/sessions.rs}` and goldens `sessions-list`, `sessions-empty`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use one scrolling list of collapsible folders and session rows showing title, owner and time. Enter on folder expands; Enter on session uses existing owning account and forwarded CLI picker args. Bind f Find, a current/all, c clear scope, m more, r reload, / Menu. Preserve stable selection across cached/updated results and reject stale filter responses. Empty current folder offers All folders; failed scan retains prior results/age and partial errors. Do not change CLI picker entry or borrow Home scope for another session.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `resume_keeps_owner_and_forwarded_arguments`, `cached_session_selection_survives_refresh`, `late_filter_result_cannot_replace_scope`, `search_accepts_slash_and_digits`. Add `sessions-list`, `sessions-empty` with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Resume sessions from a single list**; do not touch other files.

### U · Simplify the usage breakdown

**Wave 2** (merged record) · Dependencies F1, F2, F3 · **mechanical** · UC14, UC15

Let a developer read the four existing totals, trend and largest groups on one screen. Keep period, grouping and row detail one decision away.

**Prompt and ownership.** Implement this Toly PR on a new branch off develop with the dependencies above merged. Own only `apps/toly/src/tui/{telemetry/*,run/keys/telemetry.rs}` and goldens `usage-summary`, `usage-detail`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use period/group/account context, compact spend/tokens/cache-hit/sessions with deltas, daily spend trend with values, then grouped rows. Mark estimates, unknown vs zero and stale/partial data. Memoize derived reports by inputs; run scan/aggregation on the background telemetry path and render already prepared values, including period deltas and daily series. f opens period/group controls; Enter drills into full metric details, wide preview stays passive. Keep every currently offered grouping and metric and links from account Stats. No history/report/overhead/export UI.

**Accept** (integrated regression gate for wave 2b and V). Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `period_change_updates_trend_and_delta`, `missing_cache_rate_is_unknown`, `cost_estimate_is_labelled`, `account_detail_survives_refresh`, `group_choices_match_existing_report`. Add `usage-summary` and `usage-detail` with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `develop` titled **Simplify the usage breakdown**; do not touch other files.

### K · Restore the Launch digit after leaving Usage detail

**Wave 2b** · Dependencies U, F2 · **mechanical** · UC14, UC25

Repair the data-dependent return from a Usage detail before changing Usage presentation.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/tests/cli_integration/telemetry.rs` and input/visit dispatch in `apps/toly/src/tui/{run/keys.rs,run/keys/telemetry.rs}`. Start with `pty_vt100_dash_navigates_captured_analytics_resizes_and_opens_settings_in_ram`. Seed captured telemetry in the isolated PTY, select a real group, Enter, assert its detail title, Esc, assert the overview title and group selection, press `1` once and assert the current VT screen is Toly / Launch with its action. Include the empty-data control. Wait for visible states with a deadline. Diagnose the first incorrect visit/capture transition, then fix that transition. Preserve literal digits in editors and continued Settings navigation.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `usage_detail_escape_releases_digit_to_browse` and the named populated PTY sequence. Fail on the incorrect visible screen before changing dispatch. Re-run with and without data, including resize.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Restore the Launch digit after leaving Usage detail**.

### F1b · Give the shell responsive content regions

**Wave 2b** · Dependencies F1, F2, F3 · **judgement** · UC1–20, UC25

Uncap the surface and expose the section 5 geometry to screens.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{view.rs,view/*,testing.rs,testing/*}` and `responsive-shell-*` goldens. Implement the three tiers, ordered unequal tracks, spanning bands, display-cell clipping and attached/pinned footer. Preserve the compact status/footer and legacy entry points during migration. Keep shell geometry independent of key dispatch. Extend existing test helpers for three target viewports, recorded content extents and semantic colour assertions. Offer local snapshot assertions so screen PRs can register tests in owned modules.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `full_screen_uses_both_outer_tracks`, `short_content_attaches_hints`, `overflow_pins_hints_and_keeps_last_row_reachable` and `mixed_dimensions_choose_largest_fitting_tier`. Exercise just below both thresholds, 160×50, 220×60, and wide/short resize.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Give the shell responsive content regions**.

### H-art · Draw and test the Launch hero poses

**Wave 2b** · Dependencies H · **judgement** · UC1, UC7, UC8

Create the approved large three-banded armadillo family and a smaller laptop rendition.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `crates/toly-mascot/src/**` and crate-local render tests/fingerprints for new art. Expose an additive widget interface for a tier-sized slot, visual pose, existing coat, motion and colour capability. Home maps recommendation and in-flight probe state to the pose. The crate owns the frames and rendering. Draw distinct ready, curled ball, peeking and trotting silhouettes. Match the placement and proportions in sections 5–6. Use a consistent baseline and footprint across frames. Supply a recognizable static stride for reduced/off, preserve text fallback, existing small art and existing callers. Keep scheduling outside the drawing path and preserve the approved legacy fingerprints.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `hero_pose_tracks_probe_and_login`, `hero_frames_stay_in_slot`, `static_trot_reads_without_colour`. Pin new frames cell-for-cell, verify every coat in ANSI-16, NO_COLOR and text-only. Inspect a still of each pose at native size. Exercise the widget in a host buffer of each target size. H2 verifies body occupancy and input in the integrated Launch screen.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Draw and test the Launch hero poses**.

### H2 · Put the hero and selectable accounts beside the Launch decision

**Wave 2b** · Dependencies F1b, H-art, H, A · **judgement** · UC1–4, UC7, UC8, UC12

Build both wider Launch compositions and the compact state-word fallback.

**Owner addition (binding).** The Launch must also fill the height at 120×40 and 200×55: use the space below the actions for the recommended account's quota table (all windows, meters, resets, age) and, when room remains, the recent sessions in this folder from the existing session cache (resumable with the existing resume path). No more than about a third of the body may stay empty at those sizes with eight accounts or with two.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{home.rs,home/*,run/keys/home.rs}` and `launch-responsive-*` goldens. Follow the two Launch mocks, including eight-account and overflow fixtures. Draw H-art for the recommendation and reuse cached quota windows and existing displayed route. Expose every configured ID, provider, state, every window with meter when measured, reset and age. Tab cycles decision/list, Esc returns to decision, Up/Down in the list preserves stable ID across refresh. Enter on a runnable row uses the existing explicit-account launch path. Show the named repair or unavailable reason for blocked rows. Keep policy, consent, argument-loss and checked-launch guards. Highlighting a row changes neither automatic selection nor persistent settings. Compact retains Accounts access and initial one-Enter Run.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `panel_lists_blocked_and_all_windows`, `panel_enter_uses_focused_id_once`, `hero_stays_with_recommendation`, `resize_keeps_id_without_launching`. Verify disappearance/reordering, blocked rows, stale/reset/unknown and text-only through Home input.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Put the hero and selectable accounts beside the Launch decision**.

### A2 · Expand account comparisons and scoped detail

**Wave 2b** · Dependencies F1b, A · **judgement** · UC1–4, UC7–9, UC12–14

Give account inspection room for the differences between windows.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/accounts/{list.rs,detail.rs,view.rs,progress.rs,tests.rs}` and `accounts-responsive-*` goldens. Render the section 6 Accounts table and related detail/progress layouts at all three tiers. Compare window values, resets and freshness by ID. Place saved profile facts and cause beside the table. Preserve problems-first order, filters, scoped actions, progress dismissal and missing-state words. Register tests locally.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `second_window_and_reset_visible_full_screen`, `refresh_resize_keeps_account_id`, `progress_retains_last_reading`. Use more than a page of mixed-state accounts and a one-account fixture.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Expand account comparisons and scoped detail**.

### S2 · Expand session browsing and resume context

**Wave 2b** · Dependencies F1b, S · **mechanical** · UC4, UC21

Keep long titles, owners, folders and resume identity readable together.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/sessions/*` and `sessions-responsive-*` goldens. Implement section 6 Sessions with a scrolling folder tree, timed rows and selected-session facts from cached data. Use available height for real sessions before Load more. Keep filters, reload, collapsed folders, CLI arguments and the scoped resume action. Use local tests.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `owner_and_folder_visible_at_each_tier`, `resize_keeps_collapsed_folders_and_selected_session`, `overflow_reaches_last_cached_session`. Cover empty and pending reload.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Expand session browsing and resume context**.

### U2 · Expand Usage comparisons and selected metrics

**Wave 2b** · Dependencies F1b, U, K · **judgement** · UC14, UC15

Compare groups and read their cached token and context breakdown on one screen.

**Prompt and ownership.** Branch from `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/telemetry/*` and `usage-responsive-*` goldens. Render the section 6 Usage overview, detail and controls from prepared reports. Use the wider track for four totals with deltas, labelled daily values and aligned groups, the other for selected metrics and recent sessions. Preserve missing versus zero, reported versus estimated, periods, grouping, scoped accounts and stable selection. Use additional height for real rows. Register tests locally.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules.

**TDD.** Start red with `selected_group_drives_context_and_recent_sessions`, `resize_preserves_period_and_group`, `missing_series_is_not_zero`. Include a populated scrollable report and empty, stale and partial states. Run K's populated PTY case unchanged.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Expand Usage comparisons and selected metrics**.

### O · Shorten one-off run options

**Wave 2c** · Dependencies F1b, F2, F3 · **judgement** · UC2, UC3, UC8, UC25

Put a live candidate and reason above a single-column form. Allow a settled change to launch immediately with Ctrl-G.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{options.rs,options/*,run/keys/options.rs}` and goldens `run-options`, `run-options-account`, `options-why`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Start on Agent; order Target (automatic/account/chain), Model, Policy, Arguments, Require measured quota, Why and command, Run. Use up/down lists with Enter commit and Esc restore, literal args editor, Space only on checkbox. Ctrl-G on browse rows and Run use the same validation; disable while editing. Show named login on l if blocked for auth. At 80 columns the candidate/reason and focus stay visible; long skips and command wrap on a subpage, use passive preview wide. Preserve forced-account incompatibilities, current option request and measured-quota preflight intent even if a cached preview is inconclusive. Do not add per-run settings. Implement the 120×40 and 200×55 Options layouts in section 6, with a single editable sequence beside live selection evidence.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `one_edit_then_ctrl_g_launches`, `escape_restores_choice`, `args_capture_global_characters`, `require_quota_unmeasured_requests_preflight`, `forced_account_explains_disabled_checkbox`, `read_why_preserves_draft`. Regenerate the two existing option goldens and add `options-why` with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Shorten one-off run options**; do not touch other files.

### D · Present Doctor findings in reading order

**Wave 2c** · Dependencies F1b, F2, F3 · **mechanical** · UC8, UC18

Make the most consequential finding the first readable item. Keep the check read-only and the list responsive while it refreshes.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{doctor.rs,doctor/*,run/keys/doctor.rs}` and goldens `doctor-findings`, `doctor-checking`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Render Settings / Doctor, severity counts and cache age; one row per error, warning, then passed check. Enter reads wrapped full finding and advice, r rechecks. Show all existing check types including permission and MCP drift. A cold check says Checking, and a failed check shows last good result plus failure; healthy requires a completed scan. No remediation buttons. Implement the 120×40 and 200×55 Doctor layouts with selected cause and wrapped advice beside severity-sorted findings.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `errors_sort_before_warnings`, `cold_check_never_claims_healthy`, `recheck_preserves_finding_and_age`, `long_advice_wraps_at_minimum`. Add both owned goldens with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Present Doctor findings in reading order**; do not touch other files.

### T · Replace Settings pane focus with category pages

**Wave 2c** · Dependencies F1b, F2, F3 · **judgement** · UC10, UC13–20

Turn Settings into an index and a vertical page per category. Preserve the existing setting keys, saved values and maintenance entry points.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{settings.rs,settings/view.rs,settings/tests.rs,run/keys/settings.rs}` and goldens `settings-index`, `settings-interface`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Retain Interface, Status line, Quota checks, Autocompact, Routing, Profiles, Tools, Privacy, Updates, Background, Advanced. Add an internal link to existing Doctor. Routing links directly to its existing editor. Enter opens category/item; Esc restores originating row; simple choices use vertical list/Enter commit/Esc restore. Checkboxes toggle only on Space/Enter. Fold sub-cursor interactions into named vertical rows; provide a compatibility seam for the complex value renderers G will migrate. Keep all compound operations reachable while G is pending, including model and tool controls. Keep current settings, side effects and disabled reasons. Implement the 120×40 and 200×55 Settings layouts, including saved values and scope for the selected category.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `settings_back_restores_category_row`, `all_eleven_categories_remain_reachable`, `doctor_and_routing_open_from_settings`, `selector_escape_restores_value`, `movement_never_toggles_checkbox`. Add `settings-index` and `settings-interface` using `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Replace Settings pane focus with category pages**; do not touch other files.

### R · Separate routing scope and chain editing

**Wave 2c** · Dependencies F1b, F2, F3 · **judgement** · UC2, UC3, UC10–12

Show which file a routing edit will change. Give project/global rules, computed queues and ordered chains separate sections of the same vertical navigation.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{routing.rs,routing/*,run/keys/routing.rs}` and goldens `routing-scope`, `routing-chain`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Show project policy/default chain/per-provider preference, global policy, queues, saved and built-in chains. Enter edits via list or reads queue reasons. n creates, x asks to delete user chains, Cancel first; named add/remove/move/save rows and K/J edit member order in draft. Ctrl-G Save and explicit Save both validate. Preserve existing write behavior, warn in context that rewriting .toly.toml loses comments, surface failed writes without discarding draft. No storage-format work. Implement the 120×40 and 200×55 Routing layouts, keeping both the edit target and computed queue visible.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `project_and_global_targets_are_distinct`, `queue_explains_skipped_account`, `discard_restores_chain_order`, `builtins_cannot_be_deleted`, `chain_delete_starts_on_cancel`. Add `routing-scope` and `routing-chain` with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Separate routing scope and chain editing**; do not touch other files.

### B · Move account discovery off the input loop

**Wave 2c** · Dependencies F2, F3 · **judgement** · UC5–9, UC13

Remove the synchronous first-run import scan, profile-size walk and saved-login discovery from the input thread. Give read results explicit identities so a late answer cannot authorize a different account.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{run.rs,run/accounts.rs,run/host.rs,run/tests.rs,run/account_reads.rs,run/maintenance.rs}`, `apps/toly/src/commands/dash/{host.rs,account_reads.rs}` and `apps/toly/src/ops/{import.rs,account.rs}` (existing discovery seams only). Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use owned read-only job factories like doctor_job; dispatch and poll results on the existing event loop. Include initial Welcome, manual Import and retry after partial import, Add preview by provider/ID, profile size by ID. Present last known/unknown immediately, key by generation, drop stale results and cancel pending work on exit. Do not run scans inside a supposedly cheap job constructor; preserve existing synchronous Host methods only as adapters if necessary. Export helper types through the owning module or existing Host signature. Existing probe jobs/backoff remain authoritative. Changes to form rendering are reserved to M/W; block unsafe submit until current preview if necessary in dispatch. Exercise the 120×40 and 200×55 discovery consumers with a stalled scan. Assert cached checklist/profile state and responsive input in the existing layouts. W and M own their final presentation.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules. Hold each scan open at all three viewport sizes with NO_COLOR and assert that Back, further input and quit are processed before the result is released. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `stalled_welcome_scan_accepts_escape`, `stalled_profile_size_preserves_input`, `stale_preview_cannot_authorize_replacement`, `partial_import_rescan_is_async`. No visual golden updates; verify input against stalled fake workers at all three viewports and NO_COLOR.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Move account discovery off the input loop**; do not touch other files.

### C · Make CLI help and recovery actionable

**Wave 2c** · Dependencies wave 2b complete · **mechanical** · UC1, UC2, UC4–8, UC21

Lead CLI help with launching and explain how to preview the pick. Give common input errors a single valid next command.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/{cli.rs,commands/mod.rs,commands/run.rs}` and `apps/toly/tests/cli_integration/main.rs`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Lead --help with “Choose an available account and start your coding agent.” Add examples for bare toly (TTY vs pipe), where claude, run claude, resume --last. Keep complete Clap-generated list, aliases, completions, hidden status and flags. Use Account/Agent/Model/Policy and “Probe quota” consistently. Unknown target: name it safely and suggest toly ls or run --help. Missing --resume ID without terminal: suggest resume --list and then pass ID. Keep stderr, exit codes, cause chain and parsers compatible. Distinguish prose changes from the hidden parser contract in tests. Check human help and recovery at 120×40 and 200×55 as well as minimum width. Bound prose by section 5 and keep every command and flag accessible. Redirected output keeps its existing contract.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). For finite CLI output, check populated output lines, field visibility and wrapping. The process returns the remaining terminal to the shell. Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules. Check human help/errors at 80-column and wide terminal widths with NO_COLOR, plus piped stderr/stdout independently. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `top_help_leads_with_launch_and_preview`, `aliases_and_hidden_flags_still_parse`, `unknown_target_gives_next_step`, `noninteractive_resume_names_list_command`. Use fixed-width CLI output assertions; no ratatui golden updates.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Make CLI help and recovery actionable**; do not touch other files.

### M · Shorten account forms and protect saved logins

**Wave 3** · Dependencies A, B, F1, F2, F3 · **judgement** · UC5, UC6, UC8, UC9

Keep default Add to two keys from Launch and name the account before it is created. Use the same field and confirmation grammar for importing, editing and removing.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{accounts.rs,accounts/{add.rs,add_view.rs,edit.rs,import.rs,remove.rs,tests.rs,view.rs},run/keys/accounts.rs,run/accounts.rs}` and goldens `account-{add,edit,import,remove,purge}`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Focus Create suggested-ID and log in, show Agent, Account ID, checked Log in after creating, Advanced. Preserve the current default provider, Add’s binary/label/priority/tool isolation/share choices and Edit’s name/label/priority fields. Changing ID/provider invalidates preview and any replacement consent. Honor live-session rename/remove refusal and the actual saved-login checks. Keep a Cancel-first removal sheet, distinguish removal vs purge, require exact typed full ID. Import uses one checklist: safe eligible candidates prechecked per current rules; replacing-login entries unchecked, unavailable rows explained. Provide focused Import selected plus Ctrl-G in new form mode; keep existing Welcome caller behavior via compatibility until W migrates. Return outcome and named login target, including partial failure. Never implement keyring/move-auth/dry-preview options. Implement the 120×40 and 200×55 form, Welcome/Import and confirmation layouts in section 6. Keep affected identity and replacement or purge consequences visible beside the draft.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `default_create_names_id_then_logs_in`, `unchecking_login_keeps_profile_only`, `changed_id_invalidates_consent`, `unsafe_import_is_unchecked`, `remove_defaults_cancel_and_purge_is_exact`, `live_session_refusal_preserves_form`. Add all five owned form/confirmation goldens with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Shorten account forms and protect saved logins**; do not touch other files.

### P · Show the run result without a launch delay

**Wave 3** · Dependencies H, O, A, F1, F2, F3 · **judgement** · UC1, UC3, UC12, UC25

Give the terminal to the agent immediately and return to a quiet, accurate result. Distinguish a saved cooldown from any future run the user may request.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{launch.rs,launch/*,terminal.rs,run/keys/launch.rs}` and goldens `run-handoff`, `run-summary-completed`, `run-summary-limit`, `run-summary-error`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Remove the timed handoff sleep/animation loop. A single pre-release frame may show the actual resolved account if known. Preserve guard release/reclaim, discard typed-ahead input, Ctrl-C to child, no dashboard drawing/logging while released, current paid y+Enter and argument-loss confirmation. Render actual exit/duration/account(s), quota checking/value/error, cooldown reset. Default Back to Launch; Run again names the next candidate for the existing request (preview first if unresolved), View account/cooldown identifies the account just used. Handle spawn failure, decline, signal and nonzero exit. A tested fake child may simulate ownership. No roadmap failover or handoff. Implement the section 6 Summary layouts at 120×40 and 200×55. Keep the actual run and next candidate distinct through resize.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `handoff_has_no_timed_delay`, `no_dashboard_draw_while_child_owns_terminal`, `error_and_interrupt_restore_terminal`, `declined_paid_use_spawns_nothing`, `limit_records_cooldown_without_relaunch`, `summary_back_is_default`. Regenerate the owned handoff and two result goldens; add `run-summary-error` with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Show the run result without a launch delay**; do not touch other files.

### G · Make advanced settings editable in one column

**Wave 3** · Dependencies T, F1, F2, F3 · **judgement** · UC9, UC13–17, UC19, UC20

Finish the Settings migration for compound controls and maintenance confirmations. Preserve the current values, dependency rules and scope of every setting.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{settings.rs,settings/*,run/keys/settings.rs}` and goldens `settings-{statusline,calibration,tools,update}`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use the index/vertical-list contract. Status line has provider toggles, direction/style/colour/reset, per-metric enabled/style and compaction diagnostics. Autocompact keeps chart with text values, modes, model overrides in Advanced and existing calibration diff/preset/apply. Profiles keeps config sync. Tools exposes the existing add MCP/skill text input, sync and per-provider cells as named rows with state; no new operations. Preserve privacy info, quota intervals, timer/completion/wrapper choices, update channel/check/toly/provider actions and uninstall guidance. Replace horizontal sub-cursors and locked cycling with lists and draft editors; Cancel initially selected wherever destructive, calibration/update review scrolls. Use current PreferenceChange/ToolChange and setup effects; runtime jobs belong to J. Implement the 120×40 and 200×55 Settings subviews in section 6, with matrix values or current/proposed diffs beside a single editable sequence.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `compound_controls_reachable_by_vertical_keys`, `disabled_metric_gives_reason`, `calibration_cancel_keeps_current_model`, `tool_toggle_names_provider`, `provider_update_shows_scope`, `all_setting_variants_have_a_path`. Add the four named monochrome goldens via `UPDATE_SNAPSHOTS=1`; maintain `settings-index`/`settings-interface` behavior established by T.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Make advanced settings editable in one column**; do not touch other files.

### J · Keep settings and maintenance scans responsive

**Wave 3** · Dependencies B, T, F2, F3 · **judgement** · UC13–20

Remove remaining scan and update waits from dashboard-owned input paths. Keep terminal-based provider tools exclusive while they run.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{run.rs,run/host.rs,run/preferences.rs,run/maintenance.rs,run/tests.rs,run/settings_jobs.rs}`, `apps/toly/src/commands/dash/{host.rs,settings_jobs.rs}`, `apps/toly/src/ops/{setup.rs,tools.rs,providers.rs,autocompact.rs,release.rs}` for owned job inputs/results. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Trace Settings read_preferences/read_tools, provider update discovery, setup status, calibration scans, release checks/apply, rescan after mutations, and any eager telemetry or routing scans on navigation. Return cached data first; create owned, nonblocking job factories, collect results in event loop, scope responses by generation and invalidate after writes. Serialize mutations, reject duplicate applies, merge results via existing persistence operations, never write stale whole App state. Hold expensive discovery inside the job closure. Explicit native updater/login terminal ownership is permitted; never draw while released. Preserve timers, release throttling and silent auto checks. Reuse existing worker channels and cancellation. Exercise 120×40 and 200×55 Settings layouts under held jobs. Keep cached data visible and use the owning screen's status region for completion.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules. Hold each read or update worker open at all three viewport sizes with NO_COLOR; navigate away, return to cached state and observe the final result once. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `settings_accepts_back_during_tools_scan`, `slow_timer_discovery_does_not_block_keys`, `late_metadata_cannot_replace_new_settings`, `apply_is_not_submitted_twice`, `update_finishes_after_leaving_view`. No new golden files. Drive the existing screen with held fake workers at all three sizes and NO_COLOR.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Keep settings and maintenance scans responsive**; do not touch other files.

### L · Format account and routing output for a terminal

**Wave 3** · Dependencies C · **mechanical** · UC2, UC7, UC8, UC21

Show account state and quota first in human terminal output. Put the selected agent, account and actual reason at the top of both routing previews.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/{render.rs,commands/ls.rs,commands/run.rs,run/decision.rs,run/routing/{launch.rs,request.rs}}` and `apps/toly/tests/cli_integration/{accounts.rs,dry_run.rs,quota.rs}`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Select presentation at the output boundary; inject mode/width into testable formatters. Preserve redirected output, current JSON including nulls, model filtering, missing timestamps, status codes, native OpenCode, real-run logging and error causes. At 80 columns use ACCOUNT/AGENT/STATE/QUOTA LEFT/LAST CHECK, then full label/priority/login/session count, additional windows/metrics/UTC reset on continuation lines. Unknown never looks like zero. Empty TTY suggests import --dry-run or add; known auth failure gives toly login ID. Format where and run --dry-run using the same shared plan, first agent on ID, then Why, quota, skipped reasons and Launch target/binary/environment/argv and actual warnings; preserve native-mode distinction. Human formatting must never print a secret or probe on its own. Plain ASCII works with NO_COLOR. At 120×40 and 200×55 give human TTY tables room for labelled windows, resets and age. Wrap explanatory prose at 72 cells. Compare piped text and JSON against existing fixtures.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). For finite CLI output, check populated output lines, field visibility and wrapping. The process returns the remaining terminal to the shell. Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and the existing consent and terminal-ownership rules. Check full-width and narrow CLI text in NO_COLOR, preservation of long values, and redirected output against baseline fixtures. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `tty_ls_fits_80_without_losing_fields`, `where_and_dry_run_share_human_preview`, `native_preview_has_no_fictitious_account`, `redirected_text_and_json_stay_compatible`, `filtered_empty_and_auth_have_specific_hints`. Use literal before/after terminal output fixtures in the owned test modules; no TUI golden updates.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Format account and routing output for a terminal**; do not touch other files.

### Q0 · Isolate fresh measurements for checked launches

**Wave 3** · Dependencies B, O · **judgement** · UC2, UC3, UC12, UC25

Factor the measured-quota selection step so it can run before terminal handoff. Preserve the CLI’s rule that only readings obtained for this request qualify.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/run/{routing.rs,routing/selection.rs,routing/plan.rs,routing/tests.rs,routing/measured.rs}`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Work entirely in the existing backend. Separate fetching candidate readings for require-quota from applying the router to that request’s results; consume that split in the current synchronous CLI path. Provide owned inputs/results for a dashboard job to use later, including target/model/project/current account identities and interruption; validate removed/renamed accounts against current config. Keep provider/chain/resume order, no paid fallback with require-quota, and cancellation propagation. Use current probe machinery and storage update rules; never satisfy a request from stale cached data or a previous job. Do not change commands, public flags or ordinary CLI launch behavior. Test selection invariance with terminal fixtures at 120×40 and 200×55. Supply Q with scoped results for these layouts.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). For Q0, assert the same accepted/rejected selections at each PTY size and colour capability. Q exercises body occupancy, progress and exit in the dashboard. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `only_this_requests_measurements_qualify`, `interrupt_even_after_success_prevents_selection`, `model_and_chain_restrict_candidate_set`, `removed_account_never_probed_or_recreated`. Backend-only; no snapshot regeneration. Verify through existing fake CLI routing tests; Q verifies the visible layout and body occupancy at all three sizes.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Isolate fresh measurements for checked launches**; do not touch other files.

### W · Finish first run at the first useful action

**Wave 4** · Dependencies M, H2, B, J, F1, F2, F3 · **judgement** · UC5, UC6, UC8

Replace four onboarding steps with the existing import decision and a named outcome on Launch. Keep setup skippable and preserve privacy and appearance choices in Settings.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{welcome.rs,welcome/*,run/keys/welcome.rs,run/maintenance.rs}` and goldens `welcome-import`, `welcome-empty`, `welcome-partial`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use the account import checklist’s safe preselection and workflow: Import selected first when eligible, Space marks, Ctrl-G submits. Display copy semantics, existing-login risk and skip; when scan is empty choose Add/Skip, failed scan offers retry or manual Add. From completed import finish setup and return to Launch with IDs and named login next step, retaining partial results and allowing retry of remaining candidates. Esc explicitly skips and persists completion; quit/Ctrl-C before deciding preserves pending. Accounts present bypass Welcome. Sharing stays off by default, existing preferences never overwritten; do not add mandatory privacy/mascot steps. Use the async discovery from B. Implement the section 6 Welcome layouts at 120×40 and 200×55, including per-provider import consequences and a compact completion receipt on Launch.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `first_safe_import_reaches_launch_in_one_enter`, `empty_setup_can_add`, `skip_marks_done_but_quit_does_not`, `partial_import_names_ids_and_next_login`, `welcome_does_not_write_privacy_or_mascot`. Add the three owned Welcome snapshots with `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Finish first run at the first useful action**; do not touch other files.

### Q · Revalidate the displayed launch before handoff

**Wave 4** · Dependencies H2, O, P, Q0, J · **judgement** · UC1–3, UC12, UC25

Ensure Enter launches the displayed decision and a quota check never freezes the dashboard. Route changed or canceled selections back to an actionable screen before any child starts.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{run.rs,run/host.rs,run/keys/launch.rs,run/screen.rs,run/tests.rs,run/preflight.rs,launch/flow.rs}`, `apps/toly/src/commands/dash/host.rs` and `apps/toly/src/run/{routing.rs,routing/{launch.rs,selection.rs,tests.rs},observer.rs}` and golden `launch-recheck`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use last-rendered route/owner ID plus request as the comparison, including on Run again. With require-quota run Q0’s measurement asynchronously while dashboard owns input; show per-account progress, Back cancels launch intent, late completion cannot spawn. Resolve against only the job’s fresh results; handle a cached “unknown” as provisional. If owner changes or a different paid/argument condition appears, redraw the new decision or use the existing explicit consent step as appropriate. Compare the actual resolved selection at the launch boundary and consume a valid measured decision once; avoid forcing --account or clearing require-quota to bypass the router and avoid a second synchronous probe. Preserve current domain selection/guards, Ctrl-C, explicit y+Enter, and no paid use under require-quota. The fast unmodified request takes one Enter. At 120×40 and 200×55 exercise both the recommendation and an explicitly selected account in H2's Launch layout. Display checked progress and changed identity/reason in the existing regions.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `changed_displayed_owner_requires_new_activation`, `same_request_enters_child_once`, `stalled_measured_probe_accepts_back`, `late_and_duplicate_preflight_never_spawn`, `measured_launch_probes_once_and_never_pays`, `decline_keeps_terminal_usable`. Add `launch-recheck` with `UPDATE_SNAPSHOTS=1` and test the actual routing boundary with a fake host.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Revalidate the displayed launch before handoff**; do not touch other files.

### N · Unify destination search and contextual help

**Wave 4** · Dependencies A, D, G, H, O, P, R, S, U, F2 · **judgement** · UC1–20, UC25

Make every existing destination and action discoverable from one Menu. Let a user dismiss a search or help page without losing their place.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{run/keys.rs,run/keys/menu.rs,run/draw.rs,run/keys/tests.rs,home/model/search.rs,home/model/entry.rs,home.rs,home/view.rs,home/tests.rs}`, goldens `home-palette`, `home-search`, `menu-origin`, `help-keys`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Use F2’s transient menu origin and existing home search/action data. / opens one list in browse contexts; type names, IDs, aliases or old /verbs. Empty order Launch/Accounts/Sessions/Usage/Settings then Routing/Doctor/actions. Resolve all 15 old verbs (run/resume/accounts/telemetry/add/import/login/probe/routing/doctor/settings/setup/update/help/quit), plus universal account/action search. Ask for named row if ambiguous, honor scope for login, setup/update open existing flows. ? opens help for current surface, generated from registered local/global action descriptors. Forms with active text, confirmations and child ownership keep input. Make footer hints agree with dispatch, drop low-priority hints cleanly; Esc restores exact origin selection. Use F2’s adapter capture contract. Ship Menu/Help as an interface-owned layer above the active screen; never dispatch a global palette key by navigating through Launch. Keep Q and W on their own adapter paths. Implement Menu and Help at 120×40 and 200×55 as specified in section 6. Restore the exact visit including H2's focused region and ID.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `all_old_palette_verbs_resolve`, `menu_cancel_restores_original_account`, `slash_in_text_and_session_filter_is_literal`, `help_and_footer_only_advertise_active_keys`, `menu_login_names_the_target`. Update `home-palette` and `home-search`, add `menu-origin` and `help-keys` via `UPDATE_SNAPSHOTS=1`.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Unify destination search and contextual help**; do not touch other files.

### V · Verify launcher journeys and update user guidance

**Wave 5** · Dependencies W, Q, N, L and all preceding screen packages · **judgement** · UC1–25

Verify the assembled product through its normal launch and CLI entry points. Update the dashboard/key documentation with the flows that actually ship.

**Prompt and ownership.** Implement this Toly PR on a new branch off `feat/ux-redesign` with the dependencies above merged. Own only `apps/toly/src/tui/{tests.rs,run/tests.rs,run/keys/tests.rs,snapshots.rs,view.rs,testing.rs,run/draw.rs}`, goldens `journey-launch`, `journey-return`, `too-small`, and `README.md`, `docs/{everyday-use.md,commands.md,getting-started.md}`. Goldens land in `apps/toly/src/tui/snapshots/`. All other files are outside your package. Test cold start, empty install, one eligible-but-unmeasured account, 2–4 mixed accounts, long names, disabled provider, all blocked, and >10 accounts. At all three sizes use mock workers held mid-scan, slow/failed refresh, commit/return flows, paid decline, limit and restore through fake child. Verify one Enter to launch, one owner/folder for resume, q in text and Esc at root, manual vs silent probe, menu and digits, wide resize, no leakage while child owns terminal. Run real PTY smoke tests with temp HOME/XDG, no update checks, no real provider credentials or agent. Check every inventory use case against the table including intentional CLI-only actions. Refresh docs/hints, retire obsolete tab-focus rendering and border-only test helpers once their consumers are gone, preserve CLI examples and report observed key counts. If smoke tests expose a product defect, assign the fix to its owning package before accepting this gate; do not paper over failures with snapshot changes. Verify the 120×40 and 200×55 section 6 layouts at actual size, the 80×24 fallback and live transitions in both directions. Include eight accounts, a full-screen hero and a direct row launch, plus the populated Usage detail → Esc → 1 PTY path.

**Accept.** Add snapshot or invariant tests at **80×24, 120×40 and 200×55**. With content available to show, no tier may leave more than about one third of the body empty (section 5). Verify truecolor and a readable NO_COLOR, cache-first input, stable identity on resize, and existing consent, destructive-action and terminal-ownership checks. Verify the named action, legible state and usable exit at minimum width. Use an isolated HOME, XDG directories and fake host/commands for interaction tests.

**TDD.** First make these tests fail for the intended behavior: `cold_launch_journey_uses_one_enter`, `first_run_to_login_journey`, `options_and_resume_owner_round_trip`, `limit_return_keeps_cooldown`, `tiny_resize_restores_focus`, `stalled_worker_does_not_capture_quit`, `non_tty_bare_toly_still_lists`. Add the two journey snapshots and verify/update `too-small` only if its notice changed. Use `UPDATE_SNAPSHOTS=1` scoped to owned cases and rerun normally.

**Verify** with `cargo fmt`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo nextest run --locked --workspace`. Open a PR to `feat/ux-redesign` titled **Verify launcher journeys and update user guidance**; do not touch other files.

## 10. Risks and open questions

| Risk | Review decision or test |
|---|---|
| A recommendation can change between paint, Enter and process start. | Q compares the displayed identity with the actual selection at the last safe boundary. Test account deletion, config changes, expired cooldown, measured-quota refresh and a second Enter while a launch is pending. Preserve current routing precedence and payment safeguards. |
| Displayed quota may come from different windows or sources. | Use the domain’s classification and its actual window label, direction and timestamp. Test partial/unknown, Copilot counts/entitlement, OpenCode model data, stale failed readings and presumed reset. Never infer currency, time period or login success from an empty sample. |
| Moving one slow call to a thread still allows setup, job construction, aggregation or a later rescan to block input. | Delay each fake backend at both the cold-entry and completion paths; press Back and navigate while held. Profile/telemetry/report reads made during drawing must consume prepared data. Verify dropped generations, interrupted measurement, concurrent writes and terminal exclusivity. |
| A PR can accidentally remove a shortcut that another package silently depends on. | Preserve aliases in search, keep generated hints with their action, and test entry from Home, Menu, digit and CLI picker. F1–F3 keep compatibility adapters until their last consumer migrates. Remove obsolete tab/rail affordances and dead adapters after checking all call sites. |
| The terminal determines colours, widths and key delivery. | Test native/light/dark truecolor and a readable NO_COLOR with a real PTY. Include long IDs/paths, a double-width character, combining accents, resize below/above minimum, SSH/reduced motion and text-only. Always expose a named Run/Create row if the terminal consumes Ctrl-G. |
| A CLI text improvement can break a script that parses stdout. | Keep redirected legacy text and JSON stable, including bare invocation. Compare old/new output on a pinned clock and fixture, and exercise broken-pipe and failure paths. Only intentional human help/error copy changes across contexts. |
| The repository advances between waves. | Rebase each package on develop after its prerequisites merge. Recheck owned paths, snapshot registrations and any newly added setting/command before dispatch. Slice again if a new prerequisite crosses two same-wave boundaries. |

**Three design decisions to validate first**

1. **Menu discoverability.** Without the permanent rail, can a developer find Routing and Doctor using only visible hints? Start on Launch at 80×24 and ask them to explain a skipped account, then find an installation warning. If they stall, strengthen the Menu label or its empty list.
2. **One mascot.** Does a single armadillo still feel like Toly to someone accustomed to recognizing accounts by coat? Show three accounts including two from one provider. Ask which account will launch, then ask them to find the other. Keep identity in text regardless of the art outcome.
3. **Options submission.** Is Ctrl-G discoverable enough to shorten a second run with options? Ask for one model override, then observe whether the user reads the footer or searches for Run. Bring the named Run row nearer to the edited field if needed.

**Dispatch summary.** 23 packages in five waves (3 / 10 / 6 / 3 / 1). A dependency-critical path is **F2 → B → Q0 → Q → V**: input ownership, nonblocking reads, request-specific measurement, checked handoff, whole-product verification. **F1 → A → M → W → V** is an equally long onboarding path. Calendar duration depends on review and agent availability. The proposed flow counts and the three usability decisions above still need validation on the implemented interface.

## 11. Prototype wave (binding, supersedes earlier screen mocks)

The owner approved the HTML prototype in `docs/design/prototype/`. Where it differs from sections 5 and 6 or from earlier packages, the prototype wins. Every screen is exported as exact character grids at 80x24, 120x40 and 200x55 (8 accounts) and 120x40 (2 accounts) in `docs/design/prototype/screens.txt`; regenerate snapshots to match those grids as closely as ratatui allows. Behaviour (keys, what Enter does, which shortcuts exist) is in `docs/design/prototype/pages.js`, `settings.js` and `interaction.js`; read only the functions for your screens.

Rules every X package applies to its own screens:

1. No title row and no heading that only repeats the screen name. Content starts on the first body row.
2. No in-body action row that duplicates a footer shortcut (Add, Import, Filters, Recheck, New chain, Cancel, Period and grouping). The shortcut stays.
3. The footer's right side shows only the project and branch, `~/Projects/toly (main)`, and is dropped when the hints need the width.
4. No `·` (U+00B7) anywhere in TUI text. Use spacing between columns, `Label: value`, `a, b` lists, or parentheses (`Reset (local)`, `Project (.toly.toml)`, `(built-in)`, `(current)`). Quota window labels read `Gemini 5h`, `Claude+GPT week`.
5. ↑↓ move within a column; ←→ move to the nearest focusable item in the column to the left or right (every tier, 80x24 included); Tab cycles a screen's sections where it has any (Account detail tabs), otherwise moves linearly.
6. Remove explanatory subtexts that restate the obvious (`Most quota among…`, `Selected by…`, `Agent returned control to Toly.`).

### X1 · Apply the prototype shell rules

- Wave: X-a (alone). Depends on: all merged waves. Difficulty: judgement.
- Goal: shared shell and navigation behaviour from rules 1, 3, 4 and 5, so screen packages only change their own screens.
- Owns: `apps/toly/src/tui/view.rs`, `view/*`, `theme.rs`, `run.rs`, `run/*.rs` except `run/keys/<screen>.rs`, `run/keys.rs`, `testing.rs`, `testing/*`, `quota.rs`, `snapshots.rs`, all `snapshots/*.txt` (regenerate every snapshot the shell change touches).
- Do: remove the shell title row; footer right shows `<project dir> (<branch>)` only, dropped when it does not fit; give the key router a generic spatial ←→ between columns and a per-screen optional Tab-cycles-sections hook, default linear Tab; replace `·` in shared helpers (`quota.rs`, `view.rs`, meters, footer) per rule 4.
- Tests first: footer shows `(main)` context and drops it at 80x24 when hints overflow; no row of any snapshot contains `·` from shared helpers; ←→ picks the nearest item in the other column on a two-column fixture.
- Prompt: implement the shell part of section 11 exactly; do not redesign individual screens.

### X2 · Match the Launch screen and run results to the prototype

- Wave: X-b. Depends on: X1. Difficulty: judgement.
- Owns: `launch.rs`, `launch/*`, `home.rs`, `home/*`, `run/keys/launch.rs`, `run/keys/home.rs`, their snapshots.
- Do: match `=== Launch` grids in `screens.txt` (prototype `launch()`/`recent()`): no RECOMMENDED RUN label, no subtexts, `Sessions` not `Sessions in toly`, accounts list shows every account (no `Accounts N ── All accounts ›` link), Recent sessions header keeps a keyboard-reachable `All ›`; ←→ move between accounts and sessions columns at every size; rules 4 and 6.
- Tests first: Launch snapshots at 80x24, 120x40, 200x55 match the prototype layout; ← / → between columns; `All ›` reachable by ↑ from the first recent session.

### X3 · Match Accounts, Account detail and Sessions to the prototype

- Wave: X-b. Depends on: X1. Difficulty: judgement.
- Owns: `accounts.rs`, `accounts/*`, `sessions/*`, `run/keys/accounts.rs`, `run/keys/sessions.rs`, their snapshots.
- Do: Accounts: table starts on the first row, no heading, no Add/Import/Filters row (keep `a`, `i`, `f`). Account detail: one header line `viviane   Antigravity   ◐ Partial`, tab row under it, Tab cycles tabs, ←→ move between the quota table and the actions column, Enter on a tab says `Open`. Sessions: no `Conversations` heading; the list grows with the height; other folders shown collapsed below as `▸ ~/Projects/<name>   <count>` (Enter expands to all folders); a muted `<n> more` row instead of Load more; filters become shortcuts `f` Find, `a` All folders, `p` Provider, `u` Account (keep `c`, `m`, `r` hidden). Rules 4 and 6.
- Tests first: snapshots per `screens.txt`; Tab cycles detail tabs; `p` and `u` open the filters.

### X4 · Match Usage, Run options and Doctor to the prototype

- Wave: X-b. Depends on: X1. Difficulty: mechanical.
- Owns: `telemetry/*`, `options.rs`, `options/*`, `doctor.rs`, `doctor/*`, `run/keys/telemetry.rs`, `run/keys/options.rs`, `run/keys/doctor.rs`, their snapshots.
- Do: Usage: daily tokens as a 4-row bar chart spanning the full width (eighth blocks, empty days a dim `▁`), no `Peak … ending` line, hide deltas when the previous period has no data, no Period and grouping row (keep `f`). Options: title line `<Agent> on <account>`, no `Selected by…` line, no `Why and command` row (keep it on `w`, hidden from the footer), a single accent `Run <Agent>` item after the fields, no Cancel row (Esc). Doctor: no heading, problems first, then one expandable `▸ ✓ N checks passed` row (Enter toggles to list them), no Recheck row (keep `r`); the right pane shows the selected finding. Rules 4 and 6.
- Tests first: snapshots per `screens.txt`; Doctor collapse/expand; Usage chart width equals the content width.

### X5 · Match Settings and Routing to the prototype

- Wave: X-b. Depends on: X1. Difficulty: mechanical.
- Owns: `settings.rs`, `settings/*`, `routing.rs`, `routing/*`, `welcome.rs`, `welcome/*`, `maintenance.rs`, `run/keys/settings.rs`, `run/keys/routing.rs`, `run/keys/welcome.rs`, their snapshots.
- Do: Settings index: no `Preferences` heading, categories in a 20-column list from the first row, the selected category's settings and values beside it (no repeated title or description); → opens a category, ← in a category returns. Category pages: no title heading, fields from the first row. Routing: keep the scope headings as `Project (.toly.toml)` and `Global (config.toml)`; list only providers that have a preference plus a muted `+ Add preference` row; chains list with `(built-in)` marks and no `New chain` row (keep `n`); Selection queue shows state mark, account, a 10-cell quota meter and percentage like Launch (state word when there is no reading). Welcome/Import: rule 4. Rules 4 and 6.
- Tests first: snapshots per `screens.txt`; → / ← between index and category.

## 12. Decisions and status (binding, 2026-12-15)

**Rendering.** Toly is a local developer tool. It assumes 24-bit colour and full Unicode. There is no support for old terminals: no 16 or 256-colour tiers, no ASCII glyph fallbacks, no ASCII statusline style, no SSH motion reduction. `NO_COLOR` and `TERM=dumb` remain as a colourless mode that must stay readable, still with Unicode glyphs. A config that says `style = "ascii"` still loads and behaves as `blocks`.

**Glyphs.** Focus marker and checkboxes use Unicode (`▸`, `●` and `○`). Quota meters are thin lines: `━` filled, `╸` for a half cell, `─` track, through one shared helper (`tui/view/text.rs`). Bars on consecutive rows must never touch. The Usage bar chart keeps its eighth blocks.

**Mascot.** One pixel armadillo, half and quadrant blocks. The Launch hero is the same art enlarged per sub-pixel (1x1 cells at laptop, 2x2 at full screen), never an ASCII drawing. The ASCII hero art and `HeroWidget` are removed.

**Responsive layout (replaces the discrete tiers).** Layout comes from ratatui constraints (`Layout` with Length, Min, Max, Fill), not content-derived heights or hardcoded column offsets. The footer and status line are always pinned to the last rows. Table columns are computed from the available width, meters grow with width, vertical spacing adapts to the height, the Launch top band is a proportion of the height, and two tracks start at 100 columns. Test every screen at 80x24, 100x30, 120x40, 140x45, 200x55, 235x55 and 300x60. Do not assert a fixed share of non-blank rows; assert that the footer is on the last row, nothing overflows, tables reach the right edge and nothing that would fit is clipped.

**Prototype rules** of Section 11 still apply. Doctor loses its bordered frame and tab bar and follows them.

**Stages for the single Hydrogen agent.**

| Stage | Scope |
|---|---|
| 1 | Clean-up of the leftovers, small pending items, behaviour gaps of O, D, T, R, then B and C. |
| 2 | M, P, G, J, L, Q0. |
| 3 | W, Q, N, then V. |

One agent runs one stage at a time, commits per package and writes a report. No parallel subagents.
