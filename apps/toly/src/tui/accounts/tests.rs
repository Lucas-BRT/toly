use super::detail::sharing_lines;
use super::*;
use crate::ops::account::NewAccount;
use crate::ops::import::{ImportCandidate, ImportSource};
use crate::tui::quota::{quota_view_lines, summarize_buckets};
use crate::tui::theme::Theme;
use chrono::TimeDelta;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::collections::HashSet;
use toly_core::{
    CooldownEntry, Priority, ProbeFailure, QuotaWindow, RelativeLink, RemainingPercent,
    ShareBetweenAccounts, Sharing,
};

/// Models in the catalog fixture, three pages of them.
const MODELS: usize = QUOTA_PAGE_SIZE * 3;

/// Accounts with their statuses at one instant.
struct World {
    accounts: Vec<AccountConfig>,
    statuses: Vec<AccountStatus>,
    now: DateTime<Utc>,
}

impl World {
    fn new() -> Self {
        Self {
            accounts: Vec::new(),
            statuses: Vec::new(),
            now: Utc::now(),
        }
    }

    fn account(mut self, id: &str, provider: ProviderKind) -> Self {
        let account = AccountConfig::new(
            id.parse().expect("id"),
            provider,
            id.parse().expect("label"),
        );
        let mut status = AccountStatus::empty(account.id.clone());
        status.last_probed_at = Some(self.now);
        self.accounts.push(account);
        self.statuses.push(status);
        self
    }

    fn status(&mut self) -> &mut AccountStatus {
        self.statuses.last_mut().expect("an account")
    }

    fn window(mut self, name: &str, bucket: &str, left: Option<u8>) -> Self {
        self.status().windows.push(QuotaWindow {
            window_name: name.to_owned(),
            bucket: bucket.parse().expect("bucket"),
            remaining: left.map(|left| RemainingPercent::try_from(left).expect("percent")),
            resets_at: None,
            remaining_hundredths: None,
        });
        self
    }

    fn data(&self) -> AccountsData<'_> {
        AccountsData {
            accounts: &self.accounts,
            statuses: &self.statuses,
            now: self.now,
        }
    }

    fn press(&self, state: &mut AccountsState, code: KeyCode) -> AccountsEffect {
        state.handle_key(code, KeyModifiers::NONE, self.data())
    }

    fn order(&self, state: &AccountsState) -> Vec<&str> {
        state
            .visible(self.data())
            .into_iter()
            .map(|account| account.id.as_str())
            .collect()
    }

    fn screen(&self, state: &AccountsState, probed: Option<&HashSet<AccountId>>) -> String {
        let theme = Theme::default();
        let profile = |account: &AccountConfig| format!("~/profiles/{}", account.id);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
        terminal
            .draw(|frame| {
                AccountsFrame {
                    state,
                    data: self.data(),
                    theme: &theme,
                    probed,
                    profile: &profile,
                    status: None,
                    telemetry: None,
                }
                .render(frame, frame.area());
            })
            .expect("draw");
        terminal
            .backend()
            .buffer()
            .content()
            .chunks(80)
            .map(|row| {
                row.iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The line of the screen that holds `text`.
    fn line_with(screen: &str, text: &str) -> String {
        screen
            .lines()
            .find(|line| line.contains(text))
            .unwrap_or_else(|| panic!("no `{text}` in:\n{screen}"))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A ready account and, with a higher selection priority, one that needs a login.
fn ready_and_logged_out() -> World {
    let mut world = World::new()
        .account("zeta", ProviderKind::Codex)
        .window("300m", "default", Some(47))
        .account("alpha", ProviderKind::Claude);
    world.accounts[0].priority = Priority::new(30);
    world.accounts[1].priority = Priority::new(10);
    world
        .status()
        .set_probe_failure(ProbeFailure::authentication("alpha is not logged in"));
    world
}

#[test]
fn problems_come_first_and_the_view_can_be_sorted_and_filtered() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    assert_eq!(world.order(&state), ["alpha", "zeta"]);
    world.press(&mut state, KeyCode::Char('s'));
    assert_eq!(world.order(&state), ["zeta", "alpha"]);
    world.press(&mut state, KeyCode::Char('s'));
    assert_eq!(world.order(&state), ["alpha", "zeta"]);

    // Open Filters sheet and pick "Problems only".
    world.press(&mut state, KeyCode::Char('f'));
    for _ in 0..5 {
        world.press(&mut state, KeyCode::Down);
    }
    world.press(&mut state, KeyCode::Enter);
    assert_eq!(world.order(&state), ["alpha"]);
    let screen = world.screen(&state, None);
    assert!(
        screen.contains("Sign-in needed for alpha. Press l to log in."),
        "{screen}"
    );
    assert!(
        !screen.contains("Add account") && !screen.contains("Import installed CLIs"),
        "accounts list must not duplicate Add/Import rows when accounts exist:\n{screen}"
    );
    assert!(!screen.contains("zeta"), "{screen}");

    // Reset filter to All states via Filters sheet, then cycle provider filter with 'p'.
    world.press(&mut state, KeyCode::Char('f'));
    for _ in 0..4 {
        world.press(&mut state, KeyCode::Down);
    }
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Char('p'));
    assert_eq!(world.order(&state), ["alpha"]);
    world.press(&mut state, KeyCode::Char('p'));
    assert_eq!(world.order(&state), ["zeta"]);
    world.press(&mut state, KeyCode::Char('p'));
    assert_eq!(world.order(&state).len(), 2);
}

#[test]
fn the_selection_follows_its_account_when_the_order_changes() {
    let mut world = ready_and_logged_out();
    let mut state = AccountsState::default();
    assert_eq!(world.order(&state), ["alpha", "zeta"]);
    world.press(&mut state, KeyCode::Char('j'));
    // A new login for one and a cooldown for the other swap the rows.
    world.statuses[1].clear_probe_failure();
    let resets_at = world.now + TimeDelta::hours(1);
    world.statuses[0] = AccountStatus::empty(world.accounts[0].id.clone());
    world.statuses[0].set_cooldown(CooldownEntry {
        bucket: ModelBucket::default_bucket(),
        resets_at,
        reason: "probe".to_owned(),
        ran_model: None,
    });
    assert_eq!(world.order(&state), ["zeta", "alpha"]);
    assert_eq!(
        world.press(&mut state, KeyCode::Char('l')),
        AccountsEffect::Login("zeta".parse().expect("id"))
    );
}

#[test]
fn the_columns_hold_the_five_hour_and_weekly_quota_of_each_provider() {
    let world = World::new()
        .account("codex-a", ProviderKind::Codex)
        .window("300m", "default", Some(72))
        .window("10080m", "default", Some(58))
        .account("claude-a", ProviderKind::Claude)
        .window("current session", "default", Some(41))
        .window("current week (all models)", "default", Some(80))
        // A model's own weekly window does not stand for the account's.
        .window("current week (opus only)", "opus", Some(2))
        .account("agy-a", ProviderKind::Agy)
        .window("5h", "gemini", Some(60))
        .window("5h", "claude", Some(10))
        .account("copilot-a", ProviderKind::Copilot)
        .window("premium-interactions-unlimited", "default", None);
    let screen = world.screen(&AccountsState::default(), None);
    for (account, primary) in [
        ("codex-a", "5h"),
        ("claude-a", "5h"),
        // Without a default window, the one that limits most is shown.
        ("agy-a", "Gemini 5h"),
        ("copilot-a", "Unlimited"),
    ] {
        let line = World::line_with(&screen, account);
        assert!(line.contains(primary), "{line}");
    }
    assert!(screen.contains("72%"), "{screen}");
    assert!(screen.contains("41%"), "{screen}");
    assert!(screen.contains("10%"), "{screen}");
    assert!(
        screen.contains("Week") && screen.contains("58%"),
        "{screen}"
    );
    assert!(screen.contains("80%"), "{screen}");
}

#[test]
fn a_reading_from_a_failed_probe_is_marked_as_old() {
    let mut world =
        World::new()
            .account("codex-a", ProviderKind::Codex)
            .window("5h", "default", Some(72));
    world
        .status()
        .set_probe_failure(ProbeFailure::other("timed out"));
    let screen = world.screen(&AccountsState::default(), None);
    assert!(
        World::line_with(&screen, "▸ codex-a").contains("Probe error")
            && World::line_with(&screen, "▸ codex-a").contains("~72%"),
        "{screen}"
    );
    assert!(screen.contains("timed out"), "{screen}");
}

#[test]
fn account_quota_shows_exact_openrouter_requests_and_marks_expired_counts() {
    use std::num::NonZeroU64;
    use toly_core::{Metric, MetricReading, MetricRole, MetricScope, RequestCount, RequestQuota};

    let mut world = World::new().account("open", ProviderKind::Opencode).window(
        "free-requests-daily",
        "openrouter-free",
        Some(1),
    );
    let reset = world.now + TimeDelta::hours(1);
    world.status().metrics.push(Metric {
        scope: MetricScope::Account,
        period: None,
        reading: MetricReading::Requests {
            meter: RequestQuota::OpenRouterFree,
            limit: NonZeroU64::new(1000).expect("nonzero limit"),
            count: Some(RequestCount::Remaining(1)),
            resets_at: Some(reset),
        },
        role: MetricRole::Informational,
    });
    let theme = Theme::default();
    let lines = |at| {
        quota_view_lines(
            Some(ProviderKind::Opencode),
            world.statuses.first(),
            at,
            false,
            0,
            &theme,
        )
    };
    let summary = "OpenRouter free daily requests: 1 of 1000 remaining";
    assert!(
        lines(world.now)
            .iter()
            .any(|line| line.to_string() == summary)
    );
    assert!(
        lines(reset)
            .iter()
            .any(|line| line.to_string() == format!("{summary} (stale)"))
    );
}

#[test]
fn the_strip_keeps_every_bucket_cooldown_and_budget() {
    let mut world =
        World::new()
            .account("agy-a", ProviderKind::Agy)
            .window("5h", "gemini", Some(47));
    let now = world.now;
    world.status().set_cooldown(CooldownEntry {
        bucket: "claude".parse().expect("bucket"),
        resets_at: now + TimeDelta::minutes(90),
        reason: "probe".to_owned(),
        ran_model: None,
    });
    world.status().key_budget = Some(toly_core::KeyBudget {
        remaining_usd: "12.50".to_owned(),
        reset_interval: None,
    });
    world.status().metrics.push(toly_core::Metric {
        scope: toly_core::MetricScope::Account,
        period: None,
        reading: toly_core::MetricReading::Allowance {
            used: "18.50".to_owned(),
            limit: "25.00".to_owned(),
            resets_at: None,
        },
        role: toly_core::MetricRole::Cap { reached: false },
    });
    let screen = world.screen(&AccountsState::default(), None);
    for text in ["47%", "Claude+GPT", "$12.50", "cap:18.50"] {
        assert!(screen.contains(text), "{text}: {screen}");
    }
    assert_eq!(
        summarize_buckets(world.statuses.first(), now).len(),
        4,
        "nothing is hidden behind a count"
    );

    let mut state = AccountsState::default();
    state.open(Some("agy-a".parse().expect("id")));
    let detail = world.screen(&state, None);
    assert!(detail.contains("Cooldown"), "{detail}");
    assert!(detail.contains("Gemini 5h"), "{detail}");
    assert!(detail.contains("18.50 / 25.00"), "{detail}");
}

#[test]
fn quota_bars_show_threshold_colors() {
    let world = World::new()
        .account("a", ProviderKind::Codex)
        .window("weekly", "critical", Some(9))
        .window("weekly", "low", Some(24))
        .window("weekly", "healthy", Some(25));
    let theme = Theme::default();
    let lines = quota_view_lines(None, world.statuses.first(), world.now, false, 0, &theme);
    assert_eq!(lines[0].spans[1].style.fg, theme.danger().fg);
    assert_eq!(lines[1].spans[1].style.fg, theme.warn().fg);
    assert_eq!(lines[2].spans[1].style.fg, theme.leaf().fg);
}

#[test]
fn windows_without_a_reading_say_why() {
    let line = |world: &World| {
        quota_view_lines(
            Some(world.accounts[0].provider),
            world.statuses.first(),
            world.now,
            false,
            0,
            &Theme::default(),
        )[0]
        .to_string()
    };
    let auth_only = World::new()
        .account("codex-auth", ProviderKind::Codex)
        .window("auth", "default", None);
    assert_eq!(line(&auth_only), "Authenticated, quota unmeasured");
    let shared_pool =
        World::new()
            .account("agy-pool", ProviderKind::Agy)
            .window("weekly", "claude", Some(50));
    assert!(line(&shared_pool).starts_with("week claude+gpt"));
    let unlimited = World::new()
        .account("copilot-a", ProviderKind::Copilot)
        .window("premium-interactions-unlimited", "default", None);
    assert!(line(&unlimited).ends_with("unlimited"));
}

#[test]
fn the_detail_pages_quota_and_the_model_catalog() {
    let mut world = World::new()
        .account("open-a", ProviderKind::Opencode)
        .window("auth", "gemini", None);
    for index in 0..MODELS {
        world.status().model_buckets.insert(
            format!("model-{index}").parse().expect("model"),
            "gemini".parse().expect("scope"),
        );
    }
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    // Tab to Models (Quota -> Sessions -> Profile -> Stats -> Models).
    for _ in 0..4 {
        world.press(&mut state, KeyCode::Tab);
    }
    let first = world.screen(&state, None);
    assert!(first.contains("Connected models"), "{first}");
    assert!(first.contains("model-0"), "{first}");
    world.press(&mut state, KeyCode::PageDown);
    let second = world.screen(&state, None);
    assert!(second.contains("model-14"), "{second}");
}

#[test]
fn keys_enable_disable_log_in_and_probe() {
    let mut world = ready_and_logged_out();
    let alpha: AccountId = "alpha".parse().expect("id");
    let mut state = AccountsState::default();
    assert_eq!(
        world.press(&mut state, KeyCode::Char(' ')),
        AccountsEffect::SetEnabled(alpha.clone(), false)
    );
    assert_eq!(
        world.press(&mut state, KeyCode::Char('r')),
        AccountsEffect::Probe
    );
    world.accounts[1].enabled = false;
    state.open(Some(alpha.clone()));
    assert!(world.screen(&state, None).contains("Enable account"));
    // Move right to "Account actions" row 0 ("Run on alpha").
    world.press(&mut state, KeyCode::Right);
    // A disabled account cannot be run on.
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert_eq!(
        state.notice.as_deref(),
        Some("Enable the account before running on it.")
    );
    assert_eq!(
        world.press(&mut state, KeyCode::Char('d')),
        AccountsEffect::SetEnabled(alpha.clone(), true)
    );
    assert_eq!(
        world.press(&mut state, KeyCode::Char('l')),
        AccountsEffect::Login(alpha.clone())
    );
    world.accounts[1].enabled = true;
    state.open(Some(alpha.clone()));
    world.press(&mut state, KeyCode::Right);
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::Run(alpha)
    );
}

#[test]
fn manual_cooldown_clearing_is_gone_and_later_actions_name_their_command() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    assert_eq!(
        world.press(&mut state, KeyCode::Char('c')),
        AccountsEffect::None
    );
}

#[test]
fn escape_goes_back_one_screen_at_a_time() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    state.show_progress();
    assert_eq!(world.press(&mut state, KeyCode::Esc), AccountsEffect::None);
    assert!(state.detail.is_some() && !state.progress);
    assert_eq!(world.press(&mut state, KeyCode::Esc), AccountsEffect::None);
    assert!(state.detail.is_none());
    assert_eq!(world.press(&mut state, KeyCode::Esc), AccountsEffect::Back);
}

#[test]
fn a_long_list_scrolls_to_keep_the_selection_in_view() {
    let world = (0..12).fold(World::new(), |world, index| {
        world.account(&format!("account-{index:02}"), ProviderKind::Codex)
    });
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::End);
    let screen = world.screen(&state, None);
    assert!(screen.contains("▸ account-11"), "{screen}");
    assert!(!screen.contains("account-00 "), "{screen}");
}

#[test]
fn the_detail_says_what_an_account_shares() {
    let account = |provider| {
        AccountConfig::new(
            "a".parse().expect("id"),
            provider,
            "A".parse().expect("label"),
        )
    };
    let mut shared = account(ProviderKind::Claude);
    shared.sharing = Sharing::Allowlist;
    assert_eq!(
        sharing_lines(&shared),
        ["Sharing  isolated login: provider login is separate; other tools shared"]
    );
    shared.isolate_tools = true;
    assert!(sharing_lines(&shared)[0].contains("provider login and gh are separate"));
    let mut older = account(ProviderKind::Codex);
    older.sharing = Sharing::Legacy;
    assert!(sharing_lines(&older)[0].contains("legacy profile"));
}

#[test]
fn paging_a_crowded_detail_skips_no_line() {
    const WINDOWS: usize = 16;
    let mut world = World::new().account("agy-a", ProviderKind::Agy);
    for index in 0..WINDOWS {
        world = world.window("weekly", &format!("bucket-{index:02}"), Some(50));
    }
    // Cooldowns and a failure leave fewer rows for the quota.
    let resets_at = world.now + TimeDelta::hours(1);
    for bucket in ["one", "two", "three"] {
        world.status().set_cooldown(CooldownEntry {
            bucket: bucket.parse().expect("bucket"),
            resets_at,
            reason: "probe".to_owned(),
            ran_model: None,
        });
    }
    world
        .status()
        .set_probe_failure(ProbeFailure::other("timed out"));
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Enter);

    let mut seen = HashSet::new();
    let mut pages = Vec::new();
    for _ in 0..WINDOWS {
        let screen = world.screen(&state, None);
        seen.extend((0..WINDOWS).filter(|i| screen.contains(&format!("Bucket-{i:02} week"))));
        pages.push(screen);
        world.press(&mut state, KeyCode::PageDown);
    }
    assert_eq!(seen.len(), WINDOWS, "{}", pages[0]);
    let last = pages.last().expect("a page").clone();
    world.press(&mut state, KeyCode::PageUp);
    assert_ne!(world.screen(&state, None), last);
}

fn typed(world: &World, state: &mut AccountsState, text: &str) {
    for letter in text.chars() {
        assert_eq!(
            world.press(state, KeyCode::Char(letter)),
            AccountsEffect::None
        );
    }
}

#[test]
fn editing_in_the_detail_saves_only_what_changed() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Char('e'));
    world.press(&mut state, KeyCode::Tab);

    // Keys that act on the detail are text while the form is open.
    typed(&world, &mut state, " qejk?");
    let screen = world.screen(&state, None);
    assert_eq!(World::line_with(&screen, "Label"), "▸ Label [alpha qejk?_]");
    assert!(screen.contains("Enter Save"), "{screen}");

    let saved = world.press(&mut state, KeyCode::Enter);
    assert_eq!(
        saved,
        AccountsEffect::Edit(AccountChange {
            account: "alpha".parse().expect("id"),
            new_id: None,
            label: Some("alpha qejk?".to_owned().parse().expect("label")),
            priority: None,
        })
    );
    // Edit form stays open until the host confirms persistence succeeded.
    assert!(state.edit.is_some());
    state.edited(&"alpha".parse().expect("id"), None);
    assert!(state.edit.is_none() && state.detail.is_some());
}

#[test]
fn renaming_in_the_detail_validates_and_normalizes_the_new_id() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Char('e'));

    // Clearing the name or typing disallowed characters keeps the form open with a notice.
    for _ in 0..5 {
        world.press(&mut state, KeyCode::Backspace);
    }
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.edit.is_some());
    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("The name cannot be used")
    );

    typed(&world, &mut state, "bad/id");
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.edit.is_some());

    // Changing only case normalizes to the same id, so saving cancels as a no-op.
    for _ in 0..6 {
        world.press(&mut state, KeyCode::Backspace);
    }
    typed(&world, &mut state, "ALPHA");
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.edit.is_none());

    // Typing a valid new id emits AccountChange with new_id set.
    world.press(&mut state, KeyCode::Char('e'));
    typed(&world, &mut state, "-work");
    let saved = world.press(&mut state, KeyCode::Enter);
    assert_eq!(
        saved,
        AccountsEffect::Edit(AccountChange {
            account: "alpha".parse().expect("id"),
            new_id: Some("alpha-work".parse().expect("new id")),
            label: None,
            priority: None,
        })
    );
    state.renamed(
        &"alpha".parse().expect("old"),
        &"alpha-work".parse().expect("new"),
    );
    assert_eq!(state.selected, Some("alpha-work".parse().expect("id")));
    assert_eq!(state.detail, Some("alpha-work".parse().expect("id")));
}

#[test]
fn an_invalid_priority_keeps_the_form_open_and_escape_discards_it() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Char('e'));
    world.press(&mut state, KeyCode::Tab);
    world.press(&mut state, KeyCode::Tab);
    // The priority opens as 10; letters and a fourth digit are not typed.
    typed(&world, &mut state, "x99");
    assert_eq!(state.edit.as_ref().expect("form").priority, "109");
    world.press(&mut state, KeyCode::Backspace);
    typed(&world, &mut state, "0");
    world.press(&mut state, KeyCode::Backspace);
    typed(&world, &mut state, "0");
    assert_eq!(state.edit.as_ref().expect("form").priority, "100");
    world.press(&mut state, KeyCode::Backspace);
    world.press(&mut state, KeyCode::Backspace);
    world.press(&mut state, KeyCode::Backspace);

    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.edit.is_some());
    assert!(state.notice.as_deref().expect("why").contains("0 to 255"));
    typed(&world, &mut state, "999");
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.edit.is_some());

    assert_eq!(world.press(&mut state, KeyCode::Esc), AccountsEffect::None);
    assert!(state.edit.is_none() && state.detail.is_some());
    assert_eq!(state.notice, None);
}

#[test]
fn saving_without_a_change_does_nothing_and_a_long_label_keeps_its_end_in_view() {
    let mut world = ready_and_logged_out();
    world.accounts[1].label = format!("{}end", "long ".repeat(30)).parse().expect("label");
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Char('e'));
    world.press(&mut state, KeyCode::Tab);

    assert!(world.screen(&state, None).contains("long end_]"));
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.edit.is_none());
}

/// Opens the removal question of the first account.
fn removing(world: &World) -> AccountsState {
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    assert_eq!(
        world.press(&mut state, KeyCode::Char('x')),
        AccountsEffect::MeasureProfile("alpha".parse().expect("id"))
    );
    state
}

fn removal(purge: bool) -> AccountsEffect {
    AccountsEffect::Remove(Removal {
        account: "alpha".parse().expect("id"),
        purge,
    })
}

#[test]
fn removal_starts_on_cancel_and_the_profile_can_be_kept() {
    let world = ready_and_logged_out();
    let mut state = removing(&world);
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.removal.is_none() && state.detail.is_some());

    let mut state = removing(&world);
    world.press(&mut state, KeyCode::Down);
    assert_eq!(world.press(&mut state, KeyCode::Enter), removal(false));
}

#[test]
fn deleting_the_profile_takes_typing_the_account_name() {
    let world = ready_and_logged_out();
    let mut state = removing(&world);
    state.set_profile_size(
        &"alpha".parse().expect("id"),
        FolderSize {
            bytes: 1_572_864,
            partial: true,
        },
    );
    let screen = world.screen(&state, None);
    assert!(screen.contains("at least 1.5 MiB"), "{screen}");
    assert!(screen.contains("~/profiles/alpha"), "{screen}");
    world.press(&mut state, KeyCode::Up);
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(world.screen(&state, None).contains("cannot be undone"));

    // Keys that move or leave elsewhere are part of the name here.
    typed(&world, &mut state, "alphq");
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("Nothing was removed")
    );
    world.press(&mut state, KeyCode::Backspace);
    typed(&world, &mut state, "a");
    assert_eq!(world.press(&mut state, KeyCode::Enter), removal(true));
    assert!(state.removal.is_some());
    state.removed();
    assert!(state.removal.is_none());
}

#[test]
fn escape_leaves_the_name_for_the_choices_and_then_the_question() {
    let world = ready_and_logged_out();
    let mut state = removing(&world);
    world.press(&mut state, KeyCode::Up);
    world.press(&mut state, KeyCode::Enter);
    world.press(&mut state, KeyCode::Esc);
    assert!(
        state
            .removal
            .as_ref()
            .is_some_and(|form| form.typed.is_none())
    );
    world.press(&mut state, KeyCode::Esc);
    assert!(state.removal.is_none() && state.detail.is_some());
}

fn press_all(world: &World, state: &mut AccountsState, codes: &[KeyCode]) {
    for code in codes {
        world.press(state, *code);
    }
}

fn added(effect: AccountsEffect) -> Addition {
    match effect {
        AccountsEffect::Add(addition) => addition,
        other => panic!("nothing added: {other:?}"),
    }
}

#[test]
fn choosing_a_provider_and_enter_is_enough_to_add_an_account() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    assert_eq!(
        world.press(&mut state, KeyCode::Char('a')),
        AccountsEffect::PreviewAdd(ProviderKind::Claude, None)
    );
    world.press(&mut state, KeyCode::Down);
    assert_eq!(
        world.press(&mut state, KeyCode::Right),
        AccountsEffect::PreviewAdd(ProviderKind::Codex, None)
    );

    let addition = added(world.press(&mut state, KeyCode::Enter));

    assert_eq!(
        addition,
        Addition {
            account: NewAccount {
                provider: ProviderKind::Codex,
                id: None,
                label: String::new().parse().expect("label"),
                priority: toly_core::DEFAULT_ACCOUNT_PRIORITY,
                binary: None,
                share: Vec::new(),
                isolate_tools: false,
                isolate_keyring: false,
                share_between_accounts: ShareBetweenAccounts::all(),
                replace_login: false,
            },
            log_in: true,
        }
    );
    // A refused addition leaves the form as it was filled in.
    assert!(state.add.is_some());
    state.added("zeta".parse().expect("id"));
    assert!(state.add.is_none() && state.detail.is_some());
}

#[test]
fn the_form_shows_the_default_name_the_limit_and_a_leftover_profile() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Char('a'));
    // Move to Agent, then from Claude back to OpenCode.
    world.press(&mut state, KeyCode::Down);
    world.press(&mut state, KeyCode::Left);
    state.set_add_preview(AddPreview {
        default_id: "opencode-2".parse().expect("id"),
        saved_login: true,
    });

    let screen = world.screen(&state, None);

    assert!(screen.contains("‹ OpenCode ›"), "{screen}");
    assert!(screen.contains("opencode-2"), "{screen}");
    assert!(screen.contains("Limit: system keyring"), "{screen}");
    assert!(screen.contains("‹ Keep existing ›"), "{screen}");

    // Enter alone does not delete the login; only the choice about it does.
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("login is saved")
    );
    // Agent -> Account ID -> Saved login.
    press_all(&world, &mut state, &[KeyCode::Down, KeyCode::Down]);
    world.press(&mut state, KeyCode::Char(' '));
    assert!(
        added(world.press(&mut state, KeyCode::Enter))
            .account
            .replace_login
    );

    // Another name starts over.
    press_all(&world, &mut state, &[KeyCode::Up, KeyCode::Char('x')]);
    assert_eq!(
        state.add.as_ref().expect("form").old_login,
        super::add::OldLogin::Keep
    );
}

#[test]
fn advanced_values_are_typed_in_add_form() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Char('a'));
    // Create -> Agent (switch to OpenCode) -> Account ID.
    world.press(&mut state, KeyCode::Down);
    world.press(&mut state, KeyCode::Left);
    world.press(&mut state, KeyCode::Down);
    assert_eq!(
        world.press(&mut state, KeyCode::Char('m')),
        AccountsEffect::PreviewAdd(ProviderKind::Opencode, Some("m".parse().expect("id")))
    );
    // Log in -> Advanced (expand) -> Label.
    press_all(
        &world,
        &mut state,
        &[
            KeyCode::Down,
            KeyCode::Char(' '),
            KeyCode::Down,
            KeyCode::Char(' '),
            KeyCode::Down,
        ],
    );
    typed(&world, &mut state, "Mine");
    press_all(
        &world,
        &mut state,
        &[KeyCode::Down, KeyCode::Backspace, KeyCode::Backspace],
    );
    typed(&world, &mut state, "7");
    world.press(&mut state, KeyCode::Down);
    typed(&world, &mut state, "mycli");
    // Binary -> Isolate tools (toggle) -> Extra shared paths.
    press_all(
        &world,
        &mut state,
        &[KeyCode::Down, KeyCode::Char(' '), KeyCode::Down],
    );
    typed(&world, &mut state, "notes");

    let addition = added(world.press(&mut state, KeyCode::Enter));

    assert!(!addition.log_in);
    assert_eq!(addition.account.binary.as_deref(), Some("mycli"));
    assert_eq!(addition.account.label, "Mine".parse().expect("label"));
    assert_eq!(addition.account.priority, Priority::new(7));
    assert_eq!(
        addition.account.share,
        ["notes"].map(RelativeLink::declared)
    );
    assert!(addition.account.isolate_tools);
}

#[test]
fn a_name_that_cannot_be_used_is_refused_and_escape_closes_the_form() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Char('a'));
    // Create -> Agent -> Account ID.
    press_all(&world, &mut state, &[KeyCode::Down, KeyCode::Down]);
    typed_into_form(&world, &mut state, "no way/");

    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );

    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("name cannot be used")
    );
    assert_eq!(world.press(&mut state, KeyCode::Esc), AccountsEffect::None);
    assert!(state.add.is_none() && state.detail.is_none());
}

/// Types where every letter may change the preview.
fn typed_into_form(world: &World, state: &mut AccountsState, text: &str) {
    for letter in text.chars() {
        world.press(state, KeyCode::Char(letter));
    }
}

fn candidate(
    provider: ProviderKind,
    source: ImportSource,
    replaces_login: bool,
) -> ImportCandidate {
    ImportCandidate {
        provider,
        id: format!("{provider}-host").parse().expect("id"),
        source,
        replaces_login,
    }
}

fn importing(world: &World) -> AccountsState {
    let mut state = AccountsState::default();
    assert_eq!(
        world.press(&mut state, KeyCode::Char('i')),
        AccountsEffect::ReadImport
    );
    state.set_import_candidates(vec![
        candidate(ProviderKind::Claude, ImportSource::Files(2), false),
        candidate(ProviderKind::Codex, ImportSource::Files(1), true),
        candidate(ProviderKind::Copilot, ImportSource::Registered, false),
        candidate(ProviderKind::Agy, ImportSource::Nothing, false),
        candidate(ProviderKind::Opencode, ImportSource::Export, false),
    ]);
    state
}

#[test]
fn the_import_list_marks_only_what_brings_a_login_and_replaces_none() {
    let world = ready_and_logged_out();
    let mut state = importing(&world);

    let screen = world.screen(&state, None);

    let line = |text| World::line_with(&screen, text);
    assert!(
        line("Claude Code").contains("● Claude Code found 2 auth files"),
        "{screen}"
    );
    assert!(
        line("Codex").contains("○ Codex replaces saved toly login"),
        "{screen}"
    );
    assert!(
        line("Copilot").contains("Copilot already imported in toly"),
        "{screen}"
    );
    assert!(
        !line("Copilot").contains('●') && !line("Copilot").contains('○'),
        "{screen}"
    );
    assert!(
        line("Antigravity").contains("○ Antigravity no local login"),
        "{screen}"
    );
    assert!(
        line("OpenCode").contains("● OpenCode CLI exports credentials"),
        "{screen}"
    );
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::Import(vec![ProviderKind::Claude, ProviderKind::Opencode])
    );
    assert!(state.import.is_none());
}

#[test]
fn an_empty_choice_imports_nothing_and_a_registered_one_cannot_be_marked() {
    let world = ready_and_logged_out();
    let mut state = importing(&world);
    // Focus starts on Import selected (2); move to Claude Code and unmark, then OpenCode and unmark.
    press_all(&world, &mut state, &[KeyCode::Down, KeyCode::Char(' ')]);
    press_all(
        &world,
        &mut state,
        &[
            KeyCode::Down,
            KeyCode::Down,
            KeyCode::Down,
            KeyCode::Down,
            KeyCode::Char(' '),
        ],
    );
    // Two up from OpenCode is Copilot (already imported).
    press_all(
        &world,
        &mut state,
        &[KeyCode::Up, KeyCode::Up, KeyCode::Char(' ')],
    );

    assert_eq!(
        state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL, world.data()),
        AccountsEffect::None
    );

    assert!(
        state
            .notice
            .as_deref()
            .expect("why")
            .contains("Mark at least one")
    );
    assert_eq!(world.press(&mut state, KeyCode::Esc), AccountsEffect::None);
    assert!(state.import.is_none());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]

    #[test]
    fn accounts_screen_invariants_hold_for_arbitrary_keys_and_sizes(
        keys in proptest::collection::vec(0usize..10, 0..32),
        viewport_idx in 0usize..2,
    ) {
        use crate::tui::testing::{ColorCapability, RenderedFrame, Viewport};

        let world = ready_and_logged_out();
        let mut state = AccountsState::default();
        let palette = [
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::Enter,
            KeyCode::Char('t'),
            KeyCode::Char('f'),
            KeyCode::Char('a'),
            KeyCode::Char('i'),
            KeyCode::Char('?'),
            KeyCode::Esc,
            KeyCode::Tab,
        ];
        for idx in keys {
            let _ = world.press(&mut state, palette[idx]);
        }

        let theme = ColorCapability::Monochrome.native_theme();
        let profile = |account: &AccountConfig| format!("~/profiles/{}", account.id);
        let viewport = Viewport::ALL[viewport_idx];
        let captured = RenderedFrame::draw(viewport, |frame| {
            AccountsFrame {
                state: &state,
                data: world.data(),
                theme: &theme,
                probed: None,
                profile: &profile,
                status: None,
                telemetry: None,
            }
            .render(frame, frame.area());
        });
        captured.assert_bounds();
        captured.assert_monochrome();
        let footer_y = if state.has_open_form() {
            viewport.footer_row()
        } else {
            last_non_blank_row(&captured)
        };
        captured.assert_footer_at(footer_y, &["Esc"]);
        let text = captured.single_spaced_text();
        proptest::prop_assert!(!text.contains('·'), "no middot allowed:\n{text}");
        proptest::prop_assert!(!text.contains('╭'), "no legacy panel border:\n{text}");
    }

    #[test]
    fn accounts_selection_survives_sort_and_refresh_reordering(
        account_count in 2usize..=10,
        moves in 1usize..15,
        sort_presses in 0usize..8,
        flip_health_idx in 0usize..10,
    ) {
        let mut world = World::new();
        for idx in 0..account_count {
            let provider = ProviderKind::ALL[idx % ProviderKind::ALL.len()];
            world = world
                .account(&format!("acc-{idx:02}"), provider)
                .window("5h", "default", Some(u8::try_from((idx * 17) % 100).unwrap_or(50)));
            world.accounts[idx].priority = Priority::new(u8::try_from(100 - idx * 5).unwrap_or(10));
        }
        let mut state = AccountsState::default();
        for _ in 0..(moves % account_count) {
            let _ = world.press(&mut state, KeyCode::Down);
        }
        let chosen = state
            .current(world.data())
            .map(|account| account.id.clone())
            .expect("selected account");

        for _ in 0..sort_presses {
            let _ = world.press(&mut state, KeyCode::Char('s'));
        }
        let target = flip_health_idx % account_count;
        world.statuses[target]
            .set_probe_failure(ProbeFailure::authentication("expired during refresh"));

        let after = state
            .current(world.data())
            .map(|account| account.id.clone())
            .expect("account after refresh");
        proptest::prop_assert_eq!(after, chosen);
    }
}

fn last_non_blank_row(frame: &crate::tui::testing::RenderedFrame) -> u16 {
    let rows = frame.rows();
    let idx = rows
        .iter()
        .rposition(|row| !row.trim().is_empty())
        .unwrap_or(0);
    u16::try_from(idx).unwrap_or(0)
}

#[track_caller]
fn assert_responsive_invariants(
    frame: &crate::tui::testing::RenderedFrame,
    capability: crate::tui::testing::ColorCapability,
    footer_hints: &[&str],
    marker: &str,
    required: &[&str],
) -> String {
    frame.assert_bounds();
    frame.assert_color_capability(capability);
    let footer_y = if frame.viewport() == crate::tui::testing::Viewport::COMPACT {
        frame.viewport().footer_row()
    } else {
        last_non_blank_row(frame)
    };
    frame.assert_footer_at(footer_y, footer_hints);
    frame.assert_unique_marker(marker);
    let text = frame.single_spaced_text();
    for needle in required {
        assert!(
            text.contains(needle),
            "missing `{needle}` at {} in:\n{text}",
            frame.viewport()
        );
    }
    text
}

fn render_accounts_frame(
    state: &AccountsState,
    accounts: &[AccountConfig],
    statuses: &[AccountStatus],
    now: DateTime<Utc>,
    probed: Option<&HashSet<AccountId>>,
    viewport: crate::tui::testing::Viewport,
) -> crate::tui::testing::RenderedFrame {
    let theme = crate::tui::testing::ColorCapability::Monochrome.native_theme();
    let profile = |account: &AccountConfig| format!("~/profiles/{}", account.id);
    let data = AccountsData {
        accounts,
        statuses,
        now,
    };
    crate::tui::testing::RenderedFrame::draw(viewport, |frame| {
        AccountsFrame {
            state,
            data,
            theme: &theme,
            probed,
            profile: &profile,
            status: None,
            telemetry: None,
        }
        .render(frame, frame.area());
    })
}

#[test]
fn cooldown_puts_reset_beside_state() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let fixture =
        FakeAccounts::default().add_cooling("codex-home", ProviderKind::Codex, "Home", 90);
    let state = AccountsState::default();

    for viewport in Viewport::TARGETS {
        let frame = render_accounts_frame(
            &state,
            fixture.accounts(),
            fixture.statuses(),
            fixture.now(),
            None,
            viewport,
        );
        let text = assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &["Enter Details", "Esc Back", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &["Account", "codex-home", "Cooldown"],
        );
        let rows = frame.rows();
        let idx = rows
            .iter()
            .position(|row| row.trim_start().starts_with("▸ codex-home"))
            .expect("codex-home row");
        if viewport == Viewport::FULL_SCREEN {
            assert!(
                rows[idx].contains("Cooldown") && rows[idx].contains("12m"),
                "FullScreen cooldown row must show Cooldown and age:\n{}",
                rows[idx]
            );
        } else {
            assert!(
                rows[idx].contains("Cooldown"),
                "cooldown row at {viewport} must show Cooldown:\n{}",
                rows[idx]
            );
        }
        if viewport == Viewport::COMPACT {
            assert!(
                rows[idx + 1].contains("Checked 12m ago") && rows[idx + 1].contains("Next reset"),
                "second line must show freshness age and next reset at {viewport}:\n{}",
                rows[idx + 1]
            );
        } else {
            let _ = text;
        }
    }
}

#[test]
fn refresh_keeps_selected_id() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{SELECTION_MARKER, Viewport};
    use toly_core::Priority;

    let mut fixture = FakeAccounts::default()
        .add_ready("claude-work", ProviderKind::Claude, "Work", 72)
        .add_ready("codex-home", ProviderKind::Codex, "Home", 60)
        .add_ready("agy-lab", ProviderKind::Agy, "Lab", 80);
    let mut accounts = fixture.accounts().to_vec();
    accounts[0].priority = Priority::new(20);
    accounts[1].priority = Priority::new(10);
    accounts[2].priority = Priority::new(30);
    let mut statuses = fixture.statuses().to_vec();

    let mut state = AccountsState::default();
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now: fixture.now(),
    };
    assert_eq!(
        state.handle_key(KeyCode::Down, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let picked = state.current(data).expect("selected").id.clone();
    assert_eq!(picked.as_str(), "claude-work");

    // Refresh flips claude-work to AuthRequired, moving it to row 0 under Problems first,
    // and codex-home moves down; selection must follow claude-work's ID.
    statuses[0].set_probe_failure(ProbeFailure::authentication("expired"));
    let refreshed = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now: fixture.now(),
    };
    assert_eq!(state.current(refreshed).expect("after").id, picked);
    let frame = render_accounts_frame(
        &state,
        &accounts,
        &statuses,
        fixture.now(),
        None,
        Viewport::MINIMUM,
    );
    let selected_row = frame
        .rows()
        .into_iter()
        .find(|row| row.contains(SELECTION_MARKER))
        .expect("selected row");
    assert!(selected_row.contains("claude-work"), "{selected_row}");

    // Removing the middle account selects its next surviving neighbor, not row 0.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE, refreshed);
    let middle = state.current(refreshed).expect("middle").id.clone();
    assert_eq!(middle.as_str(), "codex-home");
    state.open(Some(middle));
    let _ = render_accounts_frame(
        &state,
        &accounts,
        &statuses,
        fixture.now(),
        None,
        Viewport::MINIMUM,
    );
    accounts.remove(1);
    statuses.remove(1);
    state.removed();
    let after_remove = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now: fixture.now(),
    };
    assert_eq!(
        state
            .current(after_remove)
            .expect("surviving neighbor")
            .id
            .as_str(),
        "agy-lab"
    );
    let _ = &mut fixture;
}

#[test]
fn filters_clear_when_empty() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let fixture =
        FakeAccounts::default().add_ready("claude-work", ProviderKind::Claude, "Work", 72);
    let data = AccountsData {
        accounts: fixture.accounts(),
        statuses: fixture.statuses(),
        now: fixture.now(),
    };
    let mut state = AccountsState::default();

    // Open Filters sheet with 'f'.
    assert_eq!(
        state.handle_key(KeyCode::Char('f'), KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let filters_frame = render_accounts_frame(
        &state,
        fixture.accounts(),
        fixture.statuses(),
        fixture.now(),
        None,
        Viewport::MINIMUM,
    );
    let filters_text = filters_frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &["Enter Apply", "Esc Cancel"],
        SELECTION_MARKER,
        &["Sort", "Problems first", "Problems only"],
    );
    assert!(
        filters_text.contains("All states (current)"),
        "{filters_text}"
    );

    // Navigate to "Problems only" and commit with Enter.
    for _ in 0..5 {
        state.handle_key(KeyCode::Down, KeyModifiers::NONE, data);
    }
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data);

    // Filtered empty state focuses "Clear filters" and Enter clears it.
    let empty_frame = render_accounts_frame(
        &state,
        fixture.accounts(),
        fixture.statuses(),
        fixture.now(),
        None,
        Viewport::MINIMUM,
    );
    empty_frame.assert_layout_invariants(
        ColorCapability::Monochrome,
        &["Enter Clear", "Esc Back"],
        SELECTION_MARKER,
        &["Clear filters"],
    );
    assert!(
        empty_frame
            .rows()
            .iter()
            .any(|row| row.contains("▸ Clear filters")),
        "filtered empty must focus Clear filters:\n{}",
        empty_frame.text()
    );
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data);
    assert_eq!(state.visible(data).len(), 1);
    assert_eq!(
        state.current(data).expect("restored").id.as_str(),
        "claude-work"
    );
}

fn opencode_and_standard_accounts() -> (
    Vec<AccountConfig>,
    Vec<AccountStatus>,
    DateTime<Utc>,
    AccountId,
) {
    use crate::tui::testing::fixtures::FakeAccounts;

    let fixture = FakeAccounts::standard_mix();
    let mut accounts = fixture.accounts().to_vec();
    let mut statuses = fixture.statuses().to_vec();
    let open_id: AccountId = "open-work".parse().expect("id");
    accounts.push(AccountConfig::new(
        open_id.clone(),
        ProviderKind::Opencode,
        "OpenCode".parse().expect("label"),
    ));
    let mut open_status = AccountStatus::empty(open_id.clone());
    open_status.last_probed_at = Some(fixture.now());
    open_status.windows.push(QuotaWindow {
        window_name: "auth".to_owned(),
        bucket: "gemini".parse().expect("bucket"),
        remaining: None,
        resets_at: None,
        remaining_hundredths: None,
    });
    open_status.model_buckets.insert(
        "gemini/pro".parse().expect("model"),
        "gemini".parse().expect("scope"),
    );
    statuses.push(open_status);
    (accounts, statuses, fixture.now(), open_id)
}

#[test]
fn account_actions_preserve_scope() {
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let (accounts, statuses, now, open_id) = opencode_and_standard_accounts();
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };
    let mut state = AccountsState::default();
    state.open(Some("claude-work".parse().expect("id")));

    for viewport in Viewport::TARGETS {
        let frame = render_accounts_frame(&state, &accounts, &statuses, now, None, viewport);
        let mut expected = vec![
            "claude-work Claude Code",
            "Quota",
            "Sessions",
            "Profile",
            "Stats",
            "Quota windows",
            "Account actions",
            "Run on claude-work",
            "Run with options",
            "Probe quota",
            "Log in",
            "Edit account",
            "Pause account",
        ];
        if viewport != Viewport::MINIMUM {
            expected.push("Remove account");
        }
        assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &["Enter Open", "Esc Back", "Tab Section", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &expected,
        );
    }

    // Tab cycles through Quota -> Sessions -> Profile -> Stats -> Quota.
    assert_eq!(
        state.handle_key(KeyCode::Tab, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let sessions_frame =
        render_accounts_frame(&state, &accounts, &statuses, now, None, Viewport::LAPTOP);
    assert!(
        sessions_frame
            .text()
            .contains("Open sessions for claude-work"),
        "{}",
        sessions_frame.text()
    );
    assert_eq!(
        state.handle_key(KeyCode::Tab, KeyModifiers::NONE, data),
        AccountsEffect::MeasureProfile("claude-work".parse().expect("id"))
    );
    let profile_frame =
        render_accounts_frame(&state, &accounts, &statuses, now, None, Viewport::LAPTOP);
    assert!(
        profile_frame.text().contains("~/profiles/claude-work"),
        "{}",
        profile_frame.text()
    );
    assert_eq!(
        state.handle_key(KeyCode::Tab, KeyModifiers::NONE, data),
        AccountsEffect::LoadTelemetry("claude-work".parse().expect("id"))
    );
    assert_eq!(
        state.handle_key(KeyCode::Tab, KeyModifiers::NONE, data),
        AccountsEffect::None
    );

    let claude: AccountId = "claude-work".parse().expect("id");
    assert_eq!(
        state.handle_key(KeyCode::Char('o'), KeyModifiers::NONE, data),
        AccountsEffect::Options(claude.clone())
    );
    assert_eq!(
        state.handle_key(KeyCode::Char('l'), KeyModifiers::NONE, data),
        AccountsEffect::Login(claude.clone())
    );
    assert_eq!(
        state.handle_key(KeyCode::Char('T'), KeyModifiers::SHIFT, data),
        AccountsEffect::OpenTelemetry(claude)
    );

    state.open(Some(open_id));
    let open_frame =
        render_accounts_frame(&state, &accounts, &statuses, now, None, Viewport::MINIMUM);
    assert!(
        open_frame.text().contains("Models"),
        "{}",
        open_frame.text()
    );
}

#[test]
fn dismissed_probe_keeps_running() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let fixture = FakeAccounts::default()
        .add_ready("claude-work", ProviderKind::Claude, "Work", 72)
        .add_cooling("codex-home", ProviderKind::Codex, "Home", 90);
    let data = AccountsData {
        accounts: fixture.accounts(),
        statuses: fixture.statuses(),
        now: fixture.now(),
    };
    let mut state = AccountsState::default();
    assert_eq!(
        state.handle_key(KeyCode::Char('r'), KeyModifiers::NONE, data),
        AccountsEffect::Probe
    );
    state.show_progress();

    let done = HashSet::from([fixture.accounts()[0].id.clone()]);
    for viewport in Viewport::TARGETS {
        let frame = render_accounts_frame(
            &state,
            fixture.accounts(),
            fixture.statuses(),
            fixture.now(),
            Some(&done),
            viewport,
        );
        let text = assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &["Enter Back", "Esc Back", "? Help"],
            SELECTION_MARKER,
            &[
                "claude-work",
                "Done",
                "codex-home",
                "Checking",
                "Back to Accounts",
            ],
        );
        if viewport == Viewport::COMPACT {
            assert!(text.contains("Last reading 12m ago"), "{text}");
        } else {
            assert!(text.contains("12m ago"), "{text}");
        }
    }

    // Esc dismisses progress while probe continues in background without blanking the list.
    assert_eq!(
        state.handle_key(KeyCode::Esc, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    assert!(!state.progress);
    let list_frame = render_accounts_frame(
        &state,
        fixture.accounts(),
        fixture.statuses(),
        fixture.now(),
        Some(&done),
        Viewport::MINIMUM,
    );
    let list_text = list_frame.single_spaced_text();
    assert!(list_text.contains("claude-work"), "{list_text}");
    assert!(list_text.contains("codex-home"), "{list_text}");
    assert!(list_text.contains("Checking"), "{list_text}");
}

#[test]
fn unknown_and_stale_differ_in_monochrome() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let now = crate::tui::testing::fixtures::fixed_now();
    let mut fixture = FakeAccounts::new(now)
        .add_unmeasured("codex-new", ProviderKind::Codex, "New")
        .add_ready("claude-stale", ProviderKind::Claude, "Stale", 62);
    let mut statuses = fixture.statuses().to_vec();
    statuses[1].last_probed_at = Some(now - TimeDelta::minutes(18));
    let state = AccountsState::default();

    for viewport in Viewport::TARGETS {
        let frame =
            render_accounts_frame(&state, fixture.accounts(), &statuses, now, None, viewport);
        let text = assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &["Enter Details", "Esc Back", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &["codex-new", "claude-stale"],
        );
        let rows = frame.rows();
        let unknown_idx = rows
            .iter()
            .position(|row| row.trim_start().starts_with("▸ codex-new"))
            .expect("unknown row");
        assert!(
            rows[unknown_idx].contains("Unknown")
                && !rows[unknown_idx].contains('━')
                && !rows[unknown_idx].contains('╸'),
            "unknown row must not show a meter at {viewport}:\n{}",
            rows[unknown_idx]
        );
        if viewport == Viewport::COMPACT {
            assert!(
                rows[unknown_idx + 1].contains("Checked never"),
                "unknown Compact row must say Checked never:\n{}",
                rows[unknown_idx + 1]
            );
        } else if viewport == Viewport::FULL_SCREEN {
            assert!(rows[unknown_idx].contains("Never"), "{text}");
        }

        let stale_idx = rows
            .iter()
            .position(|row| {
                let trimmed = row.trim_start();
                trimmed.starts_with("claude-stale") || trimmed.starts_with("▸ claude-stale")
            })
            .expect("stale row");
        assert!(
            rows[stale_idx].contains("~62%"),
            "stale row must show ~62% at {viewport}:\n{}",
            rows[stale_idx]
        );
        if viewport == Viewport::COMPACT {
            assert!(
                rows[stale_idx + 1].contains("Checked 18m ago"),
                "stale second line must say Checked 18m ago:\n{}",
                rows[stale_idx + 1]
            );
        } else if viewport == Viewport::FULL_SCREEN {
            assert!(
                rows[stale_idx].contains("18m"),
                "stale row at {viewport} must surface age:\n{}",
                rows[stale_idx]
            );
        }
    }
    let _ = &mut fixture;
}

#[test]
fn wide_passive_preview_has_no_focus_and_missing_detail_returns_to_list() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let fixture = FakeAccounts::standard_mix();
    let mut state = AccountsState::default();
    state.set_show_telemetry(true);
    let mut telemetry = std::collections::BTreeMap::new();
    // claude-backup (index 2) sorts first under Problems first.
    let mut summary = toly_core::AccountTelemetrySummary::empty(
        fixture.accounts()[2].id.clone(),
        fixture.accounts()[2].provider,
    );
    summary.turns = 14;
    telemetry.insert(fixture.accounts()[2].id.clone(), summary);

    let theme = ColorCapability::Monochrome.native_theme();
    let profile = |account: &AccountConfig| format!("~/profiles/{}", account.id);
    let data = AccountsData {
        accounts: fixture.accounts(),
        statuses: fixture.statuses(),
        now: fixture.now(),
    };
    let wide = crate::tui::testing::RenderedFrame::draw(Viewport::WIDE, |frame| {
        AccountsFrame {
            state: &state,
            data,
            theme: &theme,
            probed: None,
            profile: &profile,
            status: None,
            telemetry: Some(&telemetry),
        }
        .render(frame, frame.area());
    });
    wide.assert_bounds();
    wide.assert_monochrome();
    wide.assert_unique_marker(SELECTION_MARKER);
    let wide_text = wide.single_spaced_text();
    assert!(wide_text.contains("Quota left"), "{wide_text}");

    // Account detail's Stats tab renders telemetry (turns 14) for claude-backup.
    state.open(Some(fixture.accounts()[2].id.clone()));
    for _ in 0..3 {
        state.handle_key(KeyCode::Tab, KeyModifiers::NONE, data);
    }
    let stats_detail = crate::tui::testing::RenderedFrame::draw(Viewport::WIDE, |frame| {
        AccountsFrame {
            state: &state,
            data,
            theme: &theme,
            probed: None,
            profile: &profile,
            status: None,
            telemetry: Some(&telemetry),
        }
        .render(frame, frame.area());
    });
    assert!(
        stats_detail.single_spaced_text().contains("turns 14"),
        "{}",
        stats_detail.text()
    );

    // Missing account in Detail explains and returns to the list on Esc/Enter.
    state.open(Some("missing-id".parse().expect("id")));
    let missing = render_accounts_frame(
        &state,
        fixture.accounts(),
        fixture.statuses(),
        fixture.now(),
        None,
        Viewport::MINIMUM,
    );
    assert!(
        missing
            .single_spaced_text()
            .contains("Account 'missing-id' is no longer configured."),
        "{}",
        missing.text()
    );
    state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data);
    assert!(state.detail.is_none());
    assert!(
        state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("missing-id"))
    );
}

fn mixed_multi_window_fixture(
    count: usize,
) -> (Vec<AccountConfig>, Vec<AccountStatus>, DateTime<Utc>) {
    use crate::tui::testing::fixtures::FakeAccounts;

    let now = crate::tui::testing::fixtures::fixed_now();
    let mut fixture = FakeAccounts::new(now)
        .add_ready("claude-work", ProviderKind::Claude, "Work", 72)
        .add_cooling("codex-home", ProviderKind::Codex, "Home", 90)
        .add_auth_error(
            "claude-backup",
            ProviderKind::Claude,
            "Backup",
            "login expired",
        )
        .add_disabled("codex-lab", ProviderKind::Codex, "Lab");

    for idx in 4..count {
        let id = format!("acct-{idx:02}-prod");
        let label = format!("Workspace {idx}");
        let provider = match idx % 4 {
            0 => ProviderKind::Claude,
            1 => ProviderKind::Codex,
            2 => ProviderKind::Agy,
            _ => ProviderKind::Copilot,
        };
        fixture = match idx % 5 {
            0 => fixture.add_cooling(&id, provider, &label, 45 + i64::try_from(idx).unwrap_or(0)),
            1 => fixture.add_auth_error(&id, provider, &label, "login expired"),
            2 => fixture.add_unmeasured(&id, provider, &label),
            3 => fixture.add_disabled(&id, provider, &label),
            _ => fixture.add_ready(
                &id,
                provider,
                &label,
                u8::try_from(20 + (idx * 7) % 75).unwrap_or(50),
            ),
        };
    }

    let accounts = fixture.accounts().to_vec();
    let mut statuses = fixture.statuses().to_vec();
    // Give claude-work (0) and codex-home (1) explicit 5h + Week windows with distinct reset times.
    statuses[0].last_probed_at = Some(now - TimeDelta::minutes(2));
    statuses[0].windows[0].resets_at = Some(now + TimeDelta::hours(4) + TimeDelta::minutes(40));
    statuses[0].windows.push(QuotaWindow {
        window_name: "10080m".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: Some(RemainingPercent::try_from(38).expect("percent")),
        resets_at: Some(now + TimeDelta::days(3) + TimeDelta::hours(5)),
        remaining_hundredths: None,
    });
    statuses[1].last_probed_at = Some(now - TimeDelta::minutes(12));
    statuses[1].windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: Some(RemainingPercent::try_from(0).expect("percent")),
        resets_at: Some(now + TimeDelta::minutes(90)),
        remaining_hundredths: None,
    });
    statuses[1].windows.push(QuotaWindow {
        window_name: "10080m".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: Some(RemainingPercent::try_from(22).expect("percent")),
        resets_at: Some(now + TimeDelta::days(4) + TimeDelta::hours(2)),
        remaining_hundredths: None,
    });
    (accounts, statuses, now)
}

#[test]
fn second_window_and_reset_visible_full_screen() {
    use crate::tui::testing::Viewport;

    let (accounts, statuses, now) = mixed_multi_window_fixture(30);
    let state = AccountsState::default();
    let full = render_accounts_frame(
        &state,
        &accounts,
        &statuses,
        now,
        None,
        Viewport::FULL_SCREEN,
    );
    full.assert_bounds();
    full.assert_monochrome();
    let text = full.single_spaced_text();

    let claude_week_hhmm = statuses[0].windows[1]
        .resets_at
        .expect("reset")
        .with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string();
    let codex_week_hhmm = statuses[1].windows[1]
        .resets_at
        .expect("reset")
        .with_timezone(&chrono::Local)
        .format("%H:%M")
        .to_string();
    for needle in [
        "Window",
        "Quota left",
        "Reset",
        "Age",
        "Week",
        "38%",
        "22%",
        &claude_week_hhmm,
        &codex_week_hhmm,
    ] {
        assert!(
            text.contains(needle),
            "FullScreen missing `{needle}`:\n{text}"
        );
    }

    // One-account finite fixture also renders second window, reset, and attached footer.
    let one_acc = &accounts[0..1];
    let one_st = &statuses[0..1];
    let one_full = render_accounts_frame(&state, one_acc, one_st, now, None, Viewport::FULL_SCREEN);
    let one_text = one_full.single_spaced_text();
    assert!(
        one_text.contains("Week")
            && one_text.contains("38%")
            && one_text.contains(&claude_week_hhmm),
        "one-account FullScreen missing second window/reset:\n{one_text}"
    );
    let laptop = render_accounts_frame(&state, one_acc, one_st, now, None, Viewport::LAPTOP);
    let laptop_text = laptop.single_spaced_text();
    assert!(
        laptop_text.contains("Week") && laptop_text.contains("38%"),
        "one-account Laptop missing second window:\n{laptop_text}"
    );
}

#[test]
fn refresh_resize_keeps_account_id() {
    use crate::tui::testing::{SELECTION_MARKER, Viewport};

    let (accounts, mut statuses, now) = mixed_multi_window_fixture(32);
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };
    let mut state = AccountsState::default();
    let target_pos = state
        .visible(data)
        .iter()
        .position(|a| a.id.as_str() == "acct-22-prod")
        .expect("acct-22-prod exists");
    for _ in 0..target_pos {
        assert_eq!(
            state.handle_key(KeyCode::Down, KeyModifiers::NONE, data),
            AccountsEffect::None
        );
    }
    assert_eq!(
        state.current(data).expect("selected").id.as_str(),
        "acct-22-prod"
    );

    // Background refresh flips another ready account into AuthRequired, reordering the list.
    let ready_idx = accounts
        .iter()
        .position(|a| a.id.as_str() == "acct-09-prod")
        .expect("acct-09-prod");
    statuses[ready_idx].set_probe_failure(ProbeFailure::authentication("token expired"));
    let refreshed = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };

    let viewports = [
        Viewport::COMPACT,
        Viewport::LAPTOP,
        Viewport::FULL_SCREEN,
        Viewport::new(160, 49),
        Viewport::new(200, 24),
        Viewport::FULL_SCREEN,
    ];
    for viewport in viewports {
        assert_eq!(
            state.current(refreshed).expect("preserved").id.as_str(),
            "acct-22-prod"
        );
        let frame = render_accounts_frame(&state, &accounts, &statuses, now, None, viewport);
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_unique_marker(SELECTION_MARKER);
        let text = frame.single_spaced_text();
        assert!(
            text.contains("▸ acct-22-prod"),
            "lost selected account ID at {viewport}:\n{text}"
        );
    }
}

#[test]
fn progress_retains_last_reading() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let now = crate::tui::testing::fixtures::fixed_now();
    let mut fixture = FakeAccounts::new(now)
        .add_ready("claude-work", ProviderKind::Claude, "Work", 72)
        .add_ready("codex-home", ProviderKind::Codex, "Home", 41);
    let mut statuses = fixture.statuses().to_vec();
    statuses[0].last_probed_at = Some(now - TimeDelta::minutes(12));
    statuses[1].last_probed_at = Some(now - TimeDelta::minutes(18));
    statuses[1].set_probe_failure(ProbeFailure::other("timed out"));

    let mut state = AccountsState::default();
    state.show_progress();
    let done = HashSet::from([fixture.accounts()[1].id.clone()]);

    for viewport in Viewport::TARGETS {
        let frame = render_accounts_frame(
            &state,
            fixture.accounts(),
            &statuses,
            now,
            Some(&done),
            viewport,
        );
        let text = frame.single_spaced_text();
        frame.assert_bounds();
        frame.assert_color_capability(ColorCapability::Monochrome);
        frame.assert_unique_marker(SELECTION_MARKER);
        let claude_line = frame
            .rows()
            .into_iter()
            .find(|r| r.contains("claude-work"))
            .expect("claude-work row");
        assert!(
            claude_line.contains("Checking")
                && claude_line.contains("72% left")
                && claude_line.contains("12m ago"),
            "Checking row must retain last reading and age at {viewport}:\n{claude_line}"
        );
        let codex_line = frame
            .rows()
            .into_iter()
            .find(|r| r.contains("codex-home"))
            .expect("codex-home row");
        assert!(
            codex_line.contains("Error")
                && codex_line.contains("41% left")
                && codex_line.contains("timed out"),
            "Error row must retain last reading alongside cause at {viewport}:\n{codex_line}"
        );
        let _ = text;
    }
    let _ = &mut fixture;
}

fn check_responsive_list_density(
    frame: &crate::tui::testing::RenderedFrame,
    viewport: crate::tui::testing::Viewport,
    account_count: usize,
) {
    use crate::tui::view::{BodyTracks, FooterBehavior, ShellLayout, SpanningBands};

    let regions = ShellLayout::compute_responsive(
        viewport.area(),
        BodyTracks::SingleColumn,
        SpanningBands::default(),
        FooterBehavior::Responsive {
            content_rows: u16::try_from(account_count * 2).unwrap_or(100),
        },
        false,
    )
    .expect("tier fits");
    // Prototype multi-window comparison table uses blank separator rows between accounts
    // per docs/design/prototype/screens.txt, so verify both full vertical span and >= 2/3 width.
    let density = frame.measure_density(regions.body, regions.tracks.map(|t| t.gutter), None);
    let used_bottom = (regions.body.top()..regions.body.bottom())
        .rev()
        .find(|&y| {
            frame
                .rows()
                .get(usize::from(y))
                .is_some_and(|row| !row.trim().is_empty())
        })
        .map_or(0usize, |y| usize::from(y - regions.body.top() + 1));
    assert!(
        used_bottom * 3 >= density.available_rows * 2,
        "vertical span too short: {used_bottom}/{} rows at {viewport}",
        density.available_rows
    );
    assert_eq!(
        density.max_used_width, density.usable_width,
        "table must span to inner right edge at {viewport}: {}/{}",
        density.max_used_width, density.usable_width
    );
}

#[test]
fn accounts_responsive_snapshots_and_density() {
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport, assert_local_snapshot};

    let _tz = super::view::TestUtcOffsetGuard::new(0);
    let (accounts, statuses, now) = mixed_multi_window_fixture(58);
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };
    let mut state = AccountsState::default();
    // Move to claude-work (which has both 5h and Week windows with resets) so comparison
    // and supporting panel show multi-window values, local resets, and profile facts.
    let claude_pos = state
        .visible(data)
        .iter()
        .position(|a| a.id.as_str() == "claude-work")
        .expect("claude-work visible");
    for _ in 0..claude_pos {
        state.handle_key(KeyCode::Down, KeyModifiers::NONE, data);
    }

    for (viewport, golden) in [
        (Viewport::COMPACT, "accounts-responsive-80x24"),
        (Viewport::LAPTOP, "accounts-responsive-120x40"),
        (Viewport::FULL_SCREEN, "accounts-responsive-200x55"),
    ] {
        let frame = render_accounts_frame(&state, &accounts, &statuses, now, None, viewport);
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_unique_marker(SELECTION_MARKER);
        frame.assert_reserved_footer(&["Enter Details", "Esc Back", "/ Menu", "? Help"]);
        check_responsive_list_density(&frame, viewport, accounts.len());
        assert_local_snapshot(golden, &frame.text());
    }

    // One-account finite fixture at 120x40 attaches footer cleanly and shows all relevant facts.
    let one_state = AccountsState::default();
    let one_frame = render_accounts_frame(
        &one_state,
        &accounts[0..1],
        &statuses[0..1],
        now,
        None,
        Viewport::LAPTOP,
    );
    assert_responsive_invariants(
        &one_frame,
        ColorCapability::Monochrome,
        &["Enter Details", "Esc Back", "/ Menu", "? Help"],
        SELECTION_MARKER,
        &["claude-work", "5h", "Week", "38%"],
    );
    one_frame.assert_reserved_footer(&["Enter Details", "Esc Back", "/ Menu", "? Help"]);
    assert_local_snapshot("accounts-responsive-one-120x40", &one_frame.text());

    // Account Detail at 120x40 and 200x55 attaches footer and displays full window comparison + actions.
    let mut detail_state = AccountsState::default();
    detail_state.open(Some("claude-work".parse().expect("id")));
    for (viewport, golden) in [
        (Viewport::LAPTOP, "accounts-responsive-detail-120x40"),
        (Viewport::FULL_SCREEN, "accounts-responsive-detail-200x55"),
    ] {
        let detail_frame =
            render_accounts_frame(&detail_state, &accounts, &statuses, now, None, viewport);
        assert_responsive_invariants(
            &detail_frame,
            ColorCapability::Monochrome,
            &["Enter Open", "Esc Back", "Tab Section", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &[
                "claude-work Claude Code",
                "Quota windows",
                "Account actions",
                "5h",
                "Week",
                "38%",
                "Run on claude-work",
            ],
        );
        assert_local_snapshot(golden, &detail_frame.text());
    }
}

#[test]
fn accounts_truecolor_and_no_color_across_tiers() {
    use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport};
    use crate::tui::theme::ThemeRole;

    let (accounts, statuses, now) = mixed_multi_window_fixture(30);
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };
    let state = AccountsState::default();
    let profile = |account: &AccountConfig| format!("~/profiles/{}", account.id);

    for cap in [ColorCapability::Monochrome, ColorCapability::TrueColor] {
        let theme = cap.native_theme();
        for viewport in Viewport::TARGETS {
            let frame = RenderedFrame::draw(viewport, |frame| {
                AccountsFrame {
                    state: &state,
                    data,
                    theme: &theme,
                    probed: None,
                    profile: &profile,
                    status: None,
                    telemetry: None,
                }
                .render(frame, frame.area());
            });
            frame.assert_bounds();
            frame.assert_color_capability(cap);
            frame.assert_unique_marker(SELECTION_MARKER);
            if cap == ColorCapability::TrueColor {
                frame.assert_text_role("Account", &theme, ThemeRole::Supporting);
                frame.assert_text_role("Details", &theme, ThemeRole::Action);
            }
        }
    }
}

#[test]
fn accounts_cache_first_detail_resize_and_consent() {
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let (accounts, statuses, now) = mixed_multi_window_fixture(30);
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };
    let mut state = AccountsState::default();

    // Cache-first input while a probe is in flight: navigation, Detail open, Esc, and Quit
    // work immediately without blocking or clearing cached accounts.
    let partial_done = HashSet::from([accounts[0].id.clone()]);
    assert_eq!(
        state.handle_key(KeyCode::Down, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let open_id = state.current(data).expect("open detail").id.clone();

    for viewport in [
        Viewport::COMPACT,
        Viewport::LAPTOP,
        Viewport::FULL_SCREEN,
        Viewport::new(79, 23),
        Viewport::FULL_SCREEN,
    ] {
        let frame = render_accounts_frame(
            &state,
            &accounts,
            &statuses,
            now,
            Some(&partial_done),
            viewport,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        if viewport.columns >= 80 && viewport.rows >= 24 {
            frame.assert_unique_marker(SELECTION_MARKER);
            assert!(
                frame.single_spaced_text().contains(&open_id.to_string()),
                "Detail lost identity `{open_id}` on resize to {viewport}"
            );
        }
    }

    // Esc returns to list without cancelling or firing an unintended run; disabled account refuses run.
    assert_eq!(
        state.handle_key(KeyCode::Esc, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    assert!(state.detail.is_none());

    // Open disabled account codex-lab and verify Run refusal + Remove defaults to Cancel + typed purge consent.
    let disabled_id: AccountId = "codex-lab".parse().expect("id");
    state.open(Some(disabled_id.clone()));
    state.handle_key(KeyCode::Right, KeyModifiers::NONE, data);
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    assert!(
        state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("Enable the account")),
        "expected disabled-account run refusal notice"
    );

    // 'x' opens removal defaulting to Cancel.
    assert_eq!(
        state.handle_key(KeyCode::Char('x'), KeyModifiers::NONE, data),
        AccountsEffect::MeasureProfile(disabled_id.clone())
    );
    let cancel_frame =
        render_accounts_frame(&state, &accounts, &statuses, now, None, Viewport::COMPACT);
    assert!(
        cancel_frame.rows().iter().any(|r| r.contains("▸ Cancel")),
        "Remove sheet must default to Cancel:\n{}",
        cancel_frame.text()
    );
    // Navigate to Purge (Down twice) and enter wrong ID -> prompt stays open, no Remove effect.
    state.handle_key(KeyCode::Down, KeyModifiers::NONE, data);
    state.handle_key(KeyCode::Down, KeyModifiers::NONE, data);
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    for ch in "wrong-id".chars() {
        state.handle_key(KeyCode::Char(ch), KeyModifiers::NONE, data);
    }
    assert_eq!(
        state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    assert!(state.has_open_form());
    assert_eq!(
        state.handle_key(KeyCode::Esc, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let _ = ColorCapability::Monochrome;
}

#[test]
fn prototype_accounts_list_matches_screens_txt_across_tiers() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let _tz = super::view::TestUtcOffsetGuard::new(0);
    let now = crate::tui::testing::fixtures::fixed_now();
    let mut fixture = FakeAccounts::new(now)
        .add_cooling("codex-lab", ProviderKind::Codex, "Lab", 90)
        .add_ready("viviane", ProviderKind::Agy, "Viviane", 100);
    let accounts = fixture.accounts().to_vec();
    let mut statuses = fixture.statuses().to_vec();
    statuses[0].last_probed_at = Some(now - TimeDelta::minutes(8));
    statuses[0].windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: Some(RemainingPercent::try_from(0).expect("pct")),
        resets_at: Some(now + TimeDelta::minutes(90)),
        remaining_hundredths: None,
    });
    statuses[0].windows.push(QuotaWindow {
        window_name: "10080m".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: Some(RemainingPercent::try_from(69).expect("pct")),
        resets_at: Some(now + TimeDelta::days(2)),
        remaining_hundredths: None,
    });
    statuses[1].last_probed_at = Some(now - TimeDelta::minutes(5));
    statuses[1].windows.clear();
    statuses[1].windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: "gemini".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(100).expect("pct")),
        resets_at: Some(now + TimeDelta::hours(2)),
        remaining_hundredths: None,
    });
    statuses[1].windows.push(QuotaWindow {
        window_name: "10080m".to_owned(),
        bucket: "claude".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(0).expect("pct")),
        resets_at: Some(now + TimeDelta::days(3)),
        remaining_hundredths: None,
    });

    let state = AccountsState::default();
    for viewport in Viewport::TARGETS {
        let frame = render_accounts_frame(&state, &accounts, &statuses, now, None, viewport);
        let text = assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &[
                "Enter Details",
                "Esc Back",
                "f Filters",
                "a Add",
                "/ Menu",
                "? Help",
            ],
            SELECTION_MARKER,
            &["Account", "Agent", "State", "Window", "Quota left"],
        );
        let rows = frame.rows();
        assert!(
            rows[1].contains("Account")
                && rows[1].contains("Agent")
                && rows[1].contains("Quota left"),
            "table header must start on first body row at {viewport}:\n{}",
            frame.text()
        );
        assert!(
            !text.contains('·'),
            "prototype accounts list must contain no middot at {viewport}:\n{text}"
        );
        assert!(
            !text.contains("Add account")
                && !text.contains("Import installed CLIs")
                && !text.contains("Filters and sort"),
            "prototype accounts list must not duplicate Add/Import/Filters rows at {viewport}:\n{text}"
        );
        if viewport == Viewport::COMPACT {
            assert!(
                text.contains("Checked 8m ago") && text.contains("Next reset"),
                "compact list must show Checked and Next reset metadata:\n{text}"
            );
        } else {
            assert!(
                text.contains("Reset"),
                "roomy list must show Reset column:\n{text}"
            );
        }
        if viewport == Viewport::FULL_SCREEN {
            assert!(
                text.contains("Age"),
                "200x55 list must show Age column:\n{text}"
            );
        }
    }
    let _ = &mut fixture;
}

#[test]
fn prototype_account_detail_header_tabs_and_horizontal_columns() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, SELECTION_MARKER, Viewport};

    let _tz = super::view::TestUtcOffsetGuard::new(0);
    let now = crate::tui::testing::fixtures::fixed_now();
    let fixture = FakeAccounts::new(now).add_ready("viviane", ProviderKind::Agy, "Viviane", 100);
    let accounts = fixture.accounts().to_vec();
    let mut statuses = fixture.statuses().to_vec();
    statuses[0].last_probed_at = Some(now - TimeDelta::minutes(5));
    statuses[0].windows.clear();
    statuses[0].windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: "gemini".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(100).expect("pct")),
        resets_at: Some(now + TimeDelta::minutes(3)),
        remaining_hundredths: None,
    });
    statuses[0].windows.push(QuotaWindow {
        window_name: "10080m".to_owned(),
        bucket: "gemini".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(100).expect("pct")),
        resets_at: Some(now + TimeDelta::days(1)),
        remaining_hundredths: None,
    });
    statuses[0].windows.push(QuotaWindow {
        window_name: "10080m".to_owned(),
        bucket: "claude".parse().expect("bucket"),
        remaining: Some(RemainingPercent::try_from(0).expect("pct")),
        resets_at: Some(now + TimeDelta::days(3)),
        remaining_hundredths: None,
    });
    statuses[0].set_cooldown(CooldownEntry {
        bucket: "claude".parse().expect("bucket"),
        resets_at: now + TimeDelta::days(3),
        reason: "rate limit".to_owned(),
        ran_model: None,
    });
    let data = AccountsData {
        accounts: &accounts,
        statuses: &statuses,
        now,
    };

    let mut state = AccountsState::default();
    state.open(Some("viviane".parse().expect("id")));

    for viewport in Viewport::TARGETS {
        let frame = render_accounts_frame(&state, &accounts, &statuses, now, None, viewport);
        let text = assert_responsive_invariants(
            &frame,
            ColorCapability::Monochrome,
            &["Enter Open", "Esc Back", "Tab Section", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &[
                "viviane Antigravity",
                "Partial",
                "Quota Sessions Profile Stats",
                "Quota windows",
                "Gemini 5h",
                "Gemini week",
                "Claude+GPT week",
                "Checked 5m ago",
                "Account actions",
                "Run on viviane",
            ],
        );
        assert!(
            !text.contains('·'),
            "Account detail must contain no middot at {viewport}:\n{text}"
        );
    }

    // Left/Right moves between left column (tabs/quota) and right column (Account actions).
    assert_eq!(
        state.handle_key(KeyCode::Right, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let actions_frame =
        render_accounts_frame(&state, &accounts, &statuses, now, None, Viewport::COMPACT);
    assert!(
        actions_frame
            .rows()
            .iter()
            .any(|r| r.contains("▸ Run on viviane")),
        "Right from left column must focus Run on viviane even at 80x24:\n{}",
        actions_frame.text()
    );
    assert_eq!(
        state.handle_key(KeyCode::Left, KeyModifiers::NONE, data),
        AccountsEffect::None
    );
    let back_left =
        render_accounts_frame(&state, &accounts, &statuses, now, None, Viewport::COMPACT);
    assert!(
        back_left.rows().iter().any(|r| r.contains("▸ Quota")),
        "Left from Account actions must return to left column:\n{}",
        back_left.text()
    );
}

fn assert_accounts_list_edges_and_density(
    list_state: &AccountsState,
    list_rows: &[String],
    w: u16,
    h: u16,
) {
    if w >= 120 {
        let hdr_row = list_rows
            .iter()
            .find(|r| r.contains("Account") && r.contains("Quota left"))
            .expect("table header");
        let hdr_right = hdr_row.trim_end().chars().count();
        assert!(
            hdr_right + 2 >= usize::from(w - 2),
            "Accounts header right edge {hdr_right} short of {} at {w}x{h}:\n{hdr_row}",
            w - 2
        );
        let data_row = list_rows
            .iter()
            .find(|r| r.contains("claude-work"))
            .expect("claude-work row");
        let data_right = data_row.trim_end().chars().count();
        assert!(
            data_right + 2 >= usize::from(w - 2),
            "Accounts row right edge {data_right} short of {} at {w}x{h}:\n{data_row}",
            w - 2
        );
    }
    if (w, h) == (200, 55) || (w, h) == (235, 55) {
        let (many_accts, many_statuses, many_now) = mixed_multi_window_fixture(20);
        let many_frame = render_accounts_frame(
            list_state,
            &many_accts,
            &many_statuses,
            many_now,
            None,
            crate::tui::testing::Viewport::new(w, h),
        );
        many_frame.assert_bounds();
        many_frame.assert_footer_at(h - 1, &["Enter Details", "Esc Back", "/ Menu", "? Help"]);
        let many_rows = many_frame.rows();
        let hdr = many_rows
            .iter()
            .find(|r| r.contains("Account") && r.contains("Quota left"))
            .expect("many accounts header");
        assert!(
            hdr.trim_end().chars().count() + 2 >= usize::from(w - 2),
            "many-accounts header short of right edge at {w}x{h}:\n{hdr}"
        );
        let many_text = many_frame.text();
        for acct in &many_accts[..8] {
            assert!(
                many_text.contains(acct.id.as_str()),
                "expected `{}` visible without premature clipping at {w}x{h}:\n{many_text}",
                acct.id
            );
        }
    }
}

#[test]
fn accounts_table_of_sizes_invariants() {
    use crate::tui::testing::{SELECTION_MARKER, Viewport};

    let _tz = super::view::TestUtcOffsetGuard::new(0);
    let (accounts, statuses, now) = mixed_multi_window_fixture(8);
    let list_state = AccountsState::default();
    let mut detail_state = AccountsState::default();
    detail_state.open(Some("claude-work".parse().expect("id")));

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let viewport = Viewport::new(w, h);
        let list_frame =
            render_accounts_frame(&list_state, &accounts, &statuses, now, None, viewport);
        list_frame.assert_bounds();
        list_frame.assert_monochrome();
        list_frame.assert_unique_marker(SELECTION_MARKER);
        list_frame.assert_footer_at(h - 1, &["Enter Details", "Esc Back", "/ Menu", "? Help"]);

        assert_accounts_list_edges_and_density(&list_state, &list_frame.rows(), w, h);

        let one_frame = render_accounts_frame(
            &list_state,
            &accounts[0..1],
            &statuses[0..1],
            now,
            None,
            viewport,
        );
        one_frame.assert_bounds();
        one_frame.assert_footer_at(h - 1, &["Enter Details", "Esc Back", "/ Menu", "? Help"]);

        let detail_frame =
            render_accounts_frame(&detail_state, &accounts, &statuses, now, None, viewport);
        detail_frame.assert_bounds();
        detail_frame.assert_monochrome();
        detail_frame.assert_footer_at(h - 1, &["Enter Open", "Esc Back", "/ Menu", "? Help"]);
        assert!(
            !detail_frame.text().contains('\u{00b7}'),
            "middot forbidden at {w}x{h}"
        );
        let detail_text = detail_frame.single_spaced_text();
        assert!(
            detail_text.contains("Quota windows") && detail_text.contains("Account actions"),
            "missing sections at {w}x{h}"
        );
        if w >= 100 {
            let quota_hdr = detail_frame
                .rows()
                .into_iter()
                .find(|r| r.contains("Quota windows"))
                .expect("Quota windows");
            assert!(
                quota_hdr.contains("Account actions"),
                "Account detail should split side-by-side at {w}x{h}:\n{quota_hdr}"
            );
        }
    }
}

#[test]
fn default_create_names_id_then_logs_in() {
    use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport};

    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    assert_eq!(
        world.press(&mut state, KeyCode::Char('a')),
        AccountsEffect::PreviewAdd(ProviderKind::Claude, None)
    );
    state.set_add_preview(AddPreview {
        default_id: "claude-2".parse().expect("id"),
        saved_login: false,
    });

    let theme = ColorCapability::TrueColor.native_theme();
    let profile = |account: &AccountConfig| format!("~/.local/share/toly/profiles/{}", account.id);
    let frame = RenderedFrame::draw(Viewport::COMPACT, |frame| {
        AccountsFrame {
            state: &state,
            data: world.data(),
            theme: &theme,
            probed: None,
            profile: &profile,
            status: None,
            telemetry: None,
        }
        .render(frame, frame.area());
    });
    let text = frame.single_spaced_text();
    assert!(
        text.contains("▸ Create claude-2 and log in"),
        "expected focused Create with suggested ID:\n{text}"
    );
    assert!(
        text.contains("Agent")
            && text.contains("Account ID")
            && text.contains("Log in after creating")
            && text.contains("●")
            && text.contains("Advanced"),
        "missing required Add fields:\n{text}"
    );
    frame.assert_unique_marker(SELECTION_MARKER);

    // Pressing Enter right away (2 keys from Launch/Accounts) creates and logs in.
    let addition = added(world.press(&mut state, KeyCode::Enter));
    assert_eq!(addition.account.provider, ProviderKind::Claude);
    assert_eq!(addition.account.id, None);
    assert!(addition.log_in);
}

#[test]
fn unchecking_login_keeps_profile_only() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Char('a'));
    state.set_add_preview(AddPreview {
        default_id: "claude-2".parse().expect("id"),
        saved_login: false,
    });
    // Move Create -> Agent -> Account ID -> Log in after creating.
    press_all(
        &world,
        &mut state,
        &[KeyCode::Down, KeyCode::Down, KeyCode::Down],
    );
    world.press(&mut state, KeyCode::Char(' '));
    let screen = world.screen(&state, None);
    assert!(
        screen.contains("Create claude-2") && !screen.contains("Create claude-2 and log in"),
        "expected Create label without login when unchecked:\n{screen}"
    );
    assert!(screen.contains("○"), "expected unchecked glyph:\n{screen}");

    let addition = added(state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL, world.data()));
    assert!(!addition.log_in);
    assert_eq!(addition.account.provider, ProviderKind::Claude);
}

#[test]
fn changed_id_invalidates_consent() {
    let world = ready_and_logged_out();
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Char('a'));
    state.set_add_preview(AddPreview {
        default_id: "claude-2".parse().expect("id"),
        saved_login: true,
    });
    // Move Create -> Agent -> Account ID -> Saved login, then consent to replace.
    press_all(
        &world,
        &mut state,
        &[KeyCode::Down, KeyCode::Down, KeyCode::Down],
    );
    world.press(&mut state, KeyCode::Char(' '));
    assert_eq!(
        state.add.as_ref().expect("form").old_login,
        super::add::OldLogin::Delete
    );

    // Changing Account ID clears preview and invalidates replacement consent.
    world.press(&mut state, KeyCode::Up);
    assert_eq!(
        world.press(&mut state, KeyCode::Char('x')),
        AccountsEffect::PreviewAdd(ProviderKind::Claude, Some("x".parse().expect("id")))
    );
    let form = state.add.as_ref().expect("form");
    assert!(form.preview.is_none());
    assert_eq!(form.old_login, super::add::OldLogin::Keep);

    // If the new target also has a saved login, Ctrl-G is refused until re-consented.
    state.set_add_preview(AddPreview {
        default_id: "claude-2".parse().expect("id"),
        saved_login: true,
    });
    assert_eq!(
        state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL, world.data()),
        AccountsEffect::None
    );
    assert!(state.add.is_some());
    assert!(state.notice.as_deref().is_some_and(|n| n.contains("login")));
}

#[test]
fn unsafe_import_is_unchecked() {
    let world = ready_and_logged_out();
    let mut state = importing(&world);
    let screen = world.screen(&state, None);
    assert!(
        screen.contains("▸ Import selected (2)"),
        "expected focused Import selected (2):\n{screen}"
    );
    let line = |needle: &str| World::line_with(&screen, needle);
    assert!(line("Claude Code").contains("●"), "{screen}");
    assert!(
        line("Codex").contains("○") && screen.contains("eplaces saved"),
        "{screen}"
    );
    assert!(line("OpenCode").contains("●"), "{screen}");
    assert!(line("Copilot").contains("already imported"), "{screen}");

    // Ctrl-G from anywhere submits only safe checked candidates (not Codex).
    world.press(&mut state, KeyCode::Down);
    assert_eq!(
        state.handle_key(KeyCode::Char('g'), KeyModifiers::CONTROL, world.data()),
        AccountsEffect::Import(vec![ProviderKind::Claude, ProviderKind::Opencode])
    );
}

#[test]
fn remove_defaults_cancel_and_purge_is_exact() {
    let world = ready_and_logged_out();
    let mut state = removing(&world);
    let screen = world.screen(&state, None);
    assert!(
        screen.contains("▸ Cancel"),
        "Remove must default to Cancel:\n{screen}"
    );
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.removal.is_none());

    let mut state = removing(&world);
    world.press(&mut state, KeyCode::Down);
    world.press(&mut state, KeyCode::Down);
    world.press(&mut state, KeyCode::Enter);
    let purge_screen = world.screen(&state, None);
    assert!(purge_screen.contains("alpha"), "{purge_screen}");

    // Case mismatch or partial ID keeps prompt open.
    typed(&world, &mut state, "ALPHA");
    assert_eq!(
        world.press(&mut state, KeyCode::Enter),
        AccountsEffect::None
    );
    assert!(state.removal.is_some());
    assert!(
        state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("Nothing was removed"))
    );

    for _ in 0..5 {
        world.press(&mut state, KeyCode::Backspace);
    }
    typed(&world, &mut state, "alpha");
    assert_eq!(world.press(&mut state, KeyCode::Enter), removal(true));
}

#[test]
fn account_forms_responsive_and_goldens() {
    use crate::tui::testing::fixtures::FakeAccounts;
    use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport};

    let fixture = FakeAccounts::standard_mix();
    let theme = ColorCapability::TrueColor.native_theme();
    let mono = ColorCapability::Monochrome.native_theme();
    let profile = |account: &AccountConfig| {
        format!(
            "~/.local/share/toly/profiles/{}/{}",
            account.provider, account.id
        )
    };
    let data = AccountsData {
        accounts: fixture.accounts(),
        statuses: fixture.statuses(),
        now: fixture.now(),
    };
    let draw = |state: &AccountsState, viewport: Viewport, t: &Theme| {
        RenderedFrame::draw(viewport, |frame| {
            AccountsFrame {
                state,
                data,
                theme: t,
                probed: None,
                profile: &profile,
                status: None,
                telemetry: None,
            }
            .render(frame, frame.area());
        })
    };

    let mut add_state = AccountsState::default();
    add_state.start_add();
    add_state.set_add_preview(AddPreview {
        default_id: "claude-2".parse().expect("id"),
        saved_login: false,
    });

    let mut edit_state = AccountsState::default();
    edit_state.open(Some(fixture.accounts()[0].id.clone()));
    edit_state.start_edit(&fixture.accounts()[0]);

    let mut import_state = AccountsState::default();
    import_state.start_import();
    import_state.set_import_candidates(vec![
        candidate(ProviderKind::Claude, ImportSource::Files(2), false),
        candidate(ProviderKind::Codex, ImportSource::Files(1), true),
        candidate(ProviderKind::Copilot, ImportSource::Registered, false),
        candidate(ProviderKind::Agy, ImportSource::Nothing, false),
    ]);

    let mut remove_state = AccountsState::default();
    remove_state.open(Some(fixture.accounts()[0].id.clone()));
    remove_state.handle_key(KeyCode::Char('x'), KeyModifiers::NONE, data);
    remove_state.set_profile_size(
        &fixture.accounts()[0].id,
        FolderSize {
            bytes: 1_572_864,
            partial: false,
        },
    );

    let mut purge_state = remove_state.clone();
    purge_state.handle_key(KeyCode::Down, KeyModifiers::NONE, data);
    purge_state.handle_key(KeyCode::Down, KeyModifiers::NONE, data);
    purge_state.handle_key(KeyCode::Enter, KeyModifiers::NONE, data);

    for (golden, state, marker) in [
        ("account-add", &add_state, Some(SELECTION_MARKER)),
        ("account-edit", &edit_state, Some(SELECTION_MARKER)),
        ("account-import", &import_state, Some(SELECTION_MARKER)),
        ("account-remove", &remove_state, Some(SELECTION_MARKER)),
        ("account-purge", &purge_state, None),
    ] {
        for (w, h) in [
            (80u16, 24u16),
            (100, 30),
            (120, 40),
            (140, 45),
            (200, 55),
            (235, 55),
            (300, 60),
        ] {
            let vp = Viewport::new(w, h);
            let tc = draw(state, vp, &theme);
            tc.assert_bounds();
            tc.assert_footer_at(h - 1, &["Esc"]);
            assert!(
                !tc.text().contains('\u{00b7}'),
                "middot in {golden} at {w}x{h}"
            );
            assert!(
                !tc.text().contains('╭'),
                "legacy panel border in {golden} at {w}x{h}"
            );
            if let Some(m) = marker {
                tc.assert_unique_marker(m);
            }
            let nc = draw(state, vp, &mono);
            nc.assert_bounds();
            nc.assert_monochrome();
            nc.assert_footer_at(h - 1, &["Esc"]);
        }
        draw(state, Viewport::LAPTOP, &theme).assert_snapshot(golden);
    }
}

#[test]
fn accounts_table_hides_auth_markers_and_labels_non_percentage_metrics() {
    let mut world = World::new().account("claude-host", ProviderKind::Claude);
    let now = world.now;
    world.status().windows.push(toly_core::QuotaWindow {
        window_name: "auth:pro".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: None,
        resets_at: Some(now + TimeDelta::days(30)),
        remaining_hundredths: None,
    });
    world.status().metrics.push(toly_core::Metric {
        scope: toly_core::MetricScope::Account,
        period: Some(toly_core::MetricPeriod::Month),
        reading: toly_core::MetricReading::Spend {
            used: toly_core::Money {
                minor: 0,
                currency: "BRL".to_owned(),
                exponent: 2,
            },
            limit: None,
        },
        role: toly_core::MetricRole::Reserve { usable: false },
    });
    world.status().metrics.push(toly_core::Metric {
        scope: toly_core::MetricScope::Account,
        period: None,
        reading: toly_core::MetricReading::Credits {
            balance: None,
            unlimited: false,
        },
        role: toly_core::MetricRole::Reserve { usable: false },
    });
    world.status().metrics.push(toly_core::Metric {
        scope: toly_core::MetricScope::Account,
        period: Some(toly_core::MetricPeriod::Month),
        reading: toly_core::MetricReading::Requests {
            meter: toly_core::RequestQuota::CopilotChat,
            limit: std::num::NonZeroU64::new(200).expect("non-zero"),
            count: Some(toly_core::RequestCount::Used(184)),
            resets_at: None,
        },
        role: toly_core::MetricRole::Informational,
    });
    let screen = world.screen(&AccountsState::default(), None);
    assert!(
        !screen.contains("auth:pro"),
        "auth marker leaked into Window column:\n{screen}"
    );
    for expected in ["Spend", "Credits", "Chat"] {
        assert!(screen.contains(expected), "missing `{expected}`:\n{screen}");
    }
    assert!(
        !screen.contains("Requests"),
        "non-request metrics should not be labeled Requests:\n{screen}"
    );
}

#[test]
fn sessions_tab_uses_singular_for_one_active_session() {
    let mut world = World::new().account("agy-host", ProviderKind::Agy);
    world.status().sessions.add(999_999, None);
    let mut state = AccountsState::default();
    world.press(&mut state, KeyCode::Enter);
    // Tab from Quota -> Sessions.
    world.press(&mut state, KeyCode::Tab);
    let screen = world.screen(&state, None);
    assert!(
        screen.contains("1 active session on agy-host"),
        "expected singular session count:\n{screen}"
    );
    assert!(
        !screen.contains("1 active sessions"),
        "unexpected plural session count:\n{screen}"
    );
}
