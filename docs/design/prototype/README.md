# Toly dashboard prototype

Open [index.html](index.html) directly in a browser. The controls above the terminal select the grid, fixture, starting screen and scenario. The initial view is Launch at 120×40 with eight accounts. All actions use in-memory fixtures, including runs, login, probes, payments, profile removal and settings writes. Changing the account count or scenario starts a fresh fixture.

## Try it

- Press **Enter** on Launch to run the displayed agent and reach its Summary. At the two larger sizes, **Tab**, **↓**, **Enter** runs the second account explicitly. The hero stays with the automatic recommendation while you browse.
- Press **c** to resume the last conversation for the displayed account in this folder. **3** opens the folder-grouped Sessions browser. Each conversation resumes on its owner.
- Press **a**, then **Enter** to create the suggested account. Change its ID or expand the advanced fields before submitting if desired.
- Press **5**, **Enter**, **Enter** to open the theme choices. Arrows select, Enter saves and Esc cancels. **/** searches destinations, accounts and actions. **?** lists local keys. **F6** moves between the terminal and the review controls.
- Try **Rate-limited run**, then press Enter and inspect the cooldown and next candidate. **Confirm remove** opens on Cancel. Purging requires the full account ID. **Welcome** previews an empty installation with locally discoverable logins.

## Layout

| Grid | Launch decision | Account comparison |
| --- | --- | --- |
| 80×24 | Agent, account, reason and Run beside a 34×8 sprite. One quota reading fits beneath the actions. | Accounts opens the full scrolling list. The footer stays visible. |
| 120×40 | A 51×12 hero shares the upper band with the launch actions. Four-cell page insets. | A 76-column table beside recent sessions. With eight accounts, one named window per account fits above the footer. |
| 200×55 | A 68×16 hero and a single launch decision. Six-cell insets. | The table adds local reset time and reading age. Account rows have two blank lines between them. Recent sessions show title, owner and time. |

With two to four accounts, the table unfolds their windows under the same account heading. For a larger collection, Launch shows the first provider-reported window and names it. A partial account can have an exhausted model bucket alongside a healthy one. **2 All accounts** shows all windows. Opening a profile gives its resets, freshness, sessions, profile and statistics.

The terminal has one font size and one fixed cell width per rendering. The browser fits that grid to the available space and permits scrolling on small viewports. Each row coalesces adjacent cells of the same style into a span. Click targets use the same cell coordinates. The armadillo uses the main drawing and pigments from the mascot crate, including the tidied rim, resting-ball sampling and trot stride. A blocked route curls or peeks. An active probe trots, with a held stride for reduced motion.

Bold ink identifies the decision and section titles. Gold marks the active primary action and keys. Leaf marks available quota, orange marks attention, red marks a failed check, and muted text carries labels and timestamps. The dark and light colours come directly from Mata. State words, focus markers and numeric values remain legible with **NO_COLOR**.

Quota meters round to the nearest eighth of a cell and share a “Quota left” column heading. Counts retain their reported direction. Unknown readings have a text label. A probe failure occupies one account state cell on Launch. Focusing that row offers **Retry probe**. Detailed causes belong to the account view.

## Proposed edits to the redesign plan

1. In §§5–6 and H2, place the comparison below the decision. Replace repeated quota summaries and the full window log on Launch with the size-dependent table above. Reserve a neighboring track for resumable sessions.
2. Replace the density threshold with checks that the decision fits, the comparison aligns, rows stay reachable and labels retain their units. Use a stable bottom footer across tiers.
3. Update H-art to scale the approved subpixel poses onto half-block cells. Use the local true-colour Mata palette and Unicode meters in the reference mocks.
4. Keep §4’s destination stack, six digit jumps, one-Enter launch, draft and confirmation rules, and the existing Launch Tab shortcut. Account detail also lets Left/Right select a section directly. CLI-only inventory items, including manual cooldown changes, automation, migration and uninstall, retain their CLI paths.

**Owner decision:** At eight accounts, is the named first window enough to choose an account from Launch, or should that table reserve a second quota column for the weekly window?
