use super::model::{Action, LaunchDecision, provider_short_name};
use super::*;
use crate::run::agents::{AgentRoute, AgentTarget};
use crate::run::decision::{Selection, SelectionReason};
use crate::tui::snapshots::assert_snapshot;
use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport, rows_drawn};
use crate::tui::theme::Theme;
use crate::tui::view::render_backdrop;
use chrono::{DateTime, TimeDelta, Utc};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::collections::HashSet;
use toly_core::{
    AccountConfig, AccountStatus, CooldownEntry, Metric, MetricPeriod, MetricReading, MetricRole,
    MetricScope, ModelBucket, Money, ProbeFailure, ProviderKind, QuotaWindow, RemainingPercent,
};
use toly_mascot::{Appearance, ColorMode, Mascot, Motion};

/// Fixed instant, so that ages and countdowns do not change between runs.
const NOW: &str = "2026-01-15T12:00:00Z";
/// Remaining quota of a comfortable account.
const PLENTY: u8 = 72;
/// Remaining quota that is running out.
const LOW: u8 = 8;
/// Minutes since the fixture accounts were last probed.
const PROBE_AGE_MINUTES: i64 = 12;
/// The project line of the fixtures.
const PROJECT: &str = "~/Projects/demo, main, policy most-quota (project)";

fn now() -> DateTime<Utc> {
    NOW.parse().expect("instant")
}

/// Accounts and what is known about them, from which Launch/Menu models are built.
#[derive(Default)]
struct World {
    accounts: Vec<AccountConfig>,
    statuses: Vec<AccountStatus>,
    routes: Vec<AgentRoute>,
    probed: Option<HashSet<AccountId>>,
    update: Option<&'static str>,
}

impl World {
    /// Adds an account connected a day ago, after those already added.
    fn account(mut self, id: &str, provider: ProviderKind) -> Self {
        let mut account = AccountConfig::new(
            id.parse().expect("id"),
            provider,
            id.parse().expect("label"),
        );
        let order = i64::try_from(self.accounts.len()).expect("count");
        account.connected_at = Some(now() - TimeDelta::days(1) + TimeDelta::seconds(order));
        self.statuses.push(AccountStatus::empty(account.id.clone()));
        self.accounts.push(account);
        self
    }

    fn status(&mut self) -> &mut AccountStatus {
        self.statuses.last_mut().expect("an account")
    }

    fn quota(mut self, left: u8) -> Self {
        let status = self.status();
        status.last_probed_at = Some(now() - TimeDelta::minutes(PROBE_AGE_MINUTES));
        for window in ["5h", "weekly"] {
            status.windows.push(QuotaWindow {
                window_name: window.to_owned(),
                bucket: ModelBucket::default_bucket(),
                remaining: Some(RemainingPercent::try_from(left).expect("percent")),
                resets_at: None,
                remaining_hundredths: None,
            });
        }
        self
    }

    fn logged_out(mut self) -> Self {
        self.status().last_probe_error = Some(ProbeFailure::authentication("login expired"));
        self
    }

    fn cooling(mut self) -> Self {
        self.status().set_cooldown(CooldownEntry {
            bucket: ModelBucket::default_bucket(),
            resets_at: now() + TimeDelta::hours(1),
            reason: "probe".to_owned(),
            ran_model: None,
        });
        self
    }

    fn exhausted(mut self) -> Self {
        let status = self.status();
        status.last_probed_at = Some(now() - TimeDelta::minutes(PROBE_AGE_MINUTES));
        status.windows.push(QuotaWindow {
            window_name: "5h".to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: Some(RemainingPercent::try_from(0).expect("percent")),
            resets_at: Some(now() + TimeDelta::hours(2)),
            remaining_hundredths: None,
        });
        self
    }

    /// Routes `provider` to `account`, or to nothing.
    fn route(self, provider: ProviderKind, account: Option<&str>) -> Self {
        self.route_with_reason(provider, account, SelectionReason::Policy)
    }

    fn route_with_reason(
        mut self,
        provider: ProviderKind,
        account: Option<&str>,
        reason: SelectionReason,
    ) -> Self {
        let selection = account.map_or_else(
            || Err("no available account".to_owned()),
            |id| {
                let account = self
                    .accounts
                    .iter()
                    .find(|account| account.id.as_str() == id)
                    .expect("routed account")
                    .clone();
                Ok(Selection {
                    account,
                    bucket: ModelBucket::default_bucket(),
                    reason,
                })
            },
        );
        self.routes.push(AgentRoute {
            target: AgentTarget::Provider(provider),
            selection,
        });
        self
    }

    fn model(&self) -> HomeModel {
        HomeModel::new(HomeData {
            accounts: &self.accounts,
            statuses: &self.statuses,
            routes: &self.routes,
            probed: self.probed.as_ref(),
            update: self.update,
            now: now(),
        })
    }
}

fn two_accounts() -> World {
    World::default()
        .account("claude-work", ProviderKind::Claude)
        .quota(PLENTY)
        .account("codex-main", ProviderKind::Codex)
        .quota(PLENTY)
        .route_with_reason(
            ProviderKind::Claude,
            Some("claude-work"),
            SelectionReason::ProjectPreference,
        )
        .route(ProviderKind::Codex, Some("codex-main"))
}

fn many_accounts(count: usize) -> World {
    (0..count)
        .fold(World::default(), |world, index| {
            world
                .account(&format!("claude-{index}"), ProviderKind::Claude)
                .quota(PLENTY)
        })
        .route(ProviderKind::Claude, Some("claude-0"))
}

fn labels(model: &HomeModel) -> Vec<&str> {
    model
        .launch_rows
        .iter()
        .map(|entry| entry.label.as_str())
        .collect()
}

fn press(home: &mut HomeState, model: &HomeModel, code: KeyCode) -> HomeEffect {
    home.handle_key(code, KeyModifiers::NONE, model, Duration::ZERO, true)
}

fn type_text(home: &mut HomeState, model: &HomeModel, text: &str) {
    for letter in text.chars() {
        press(home, model, KeyCode::Char(letter));
    }
}

fn screen(home: &HomeState, model: &HomeModel) -> String {
    let theme = Theme::default();
    let lines: Vec<String> = rows_drawn(|frame| {
        assert!(render_backdrop(frame, &theme));
        HomeFrame {
            state: home,
            model,
            theme: &theme,
            mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
            project: PROJECT,
            status: None,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    })
    .into_iter()
    .map(|row| row.trim_end().to_owned())
    .collect();
    format!("{}\n", lines.join("\n"))
}

fn screen_at(
    home: &HomeState,
    model: &HomeModel,
    viewport: Viewport,
    capability: ColorCapability,
) -> RenderedFrame {
    let theme = capability.native_theme();
    let mascot = Mascot::new(Motion::Off, theme.color_mode());
    RenderedFrame::draw(viewport, |frame| {
        HomeFrame {
            state: home,
            model,
            theme: &theme,
            mascot,
            project: PROJECT,
            status: None,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    })
}

#[test]
fn panel_lists_blocked_and_all_windows() {
    let mut world = many_accounts(8);
    world.accounts[7].enabled = false;
    world.statuses[7].windows.clear();
    let model = world.model();
    let theme = Theme::default();
    let frame = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        HomeFrame {
            state: &HomeState::default(),
            model: &model,
            theme: &theme,
            mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
            project: PROJECT,
            status: None,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    });
    let text = frame.single_spaced_text();
    for id in [
        "claude-0", "claude-1", "claude-2", "claude-3", "claude-4", "claude-5", "claude-6",
        "claude-7",
    ] {
        assert!(text.contains(id), "missing account {id}:\n{text}");
    }
    assert!(text.contains("5h"), "missing primary window:\n{text}");
    assert!(text.contains("Disabled"), "missing blocked state:\n{text}");

    // With <= 4 accounts, all quota windows are expanded in the Launch Accounts table.
    let four = many_accounts(4).model();
    let four_text = screen_at(
        &HomeState::default(),
        &four,
        Viewport::LAPTOP,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    assert!(
        four_text.contains("5h") && four_text.contains("wk"),
        "expected expanded windows for <= 4 accounts:\n{four_text}"
    );
}

#[test]
fn launch_responsive_targets_keep_content_visible() {
    let world = many_accounts(8);
    let model = world.model();
    let home = HomeState::default();
    for viewport in Viewport::TARGETS {
        let captured = screen_at(&home, &model, viewport, ColorCapability::Monochrome);
        captured.assert_monochrome();
        let text = captured.single_spaced_text();
        assert!(
            text.contains("▸ Run Claude Code"),
            "Run lost initial focus at {viewport}:\n{text}"
        );
        assert!(
            !text.contains('\u{00b7}'),
            "middle dot forbidden at {viewport}:\n{text}"
        );
        if viewport == Viewport::COMPACT {
            assert!(
                text.contains("Accounts (8)") && text.contains("Sessions"),
                "compact lost Accounts/Sessions access:\n{text}"
            );
        } else {
            for id in 0..8 {
                assert!(
                    text.contains(&format!("claude-{id}")),
                    "missing account at {viewport}:\n{text}"
                );
            }
            assert!(
                text.contains("Recent sessions") && text.contains("All ›"),
                "Recent sessions header missing at {viewport}:\n{text}"
            );
        }
        if viewport == Viewport::FULL_SCREEN {
            assert!(
                text.contains("Unknown"),
                "unknown reset not labelled at {viewport}:\n{text}"
            );
        }
        assert_snapshot(
            &format!("launch-responsive-{}x{}", viewport.columns, viewport.rows),
            &captured.text(),
        );
    }
}

#[test]
fn launch_responsive_two_accounts_and_overflow_keep_stable_identity() {
    let two = many_accounts(2);
    let model = two.model();
    let mut home = HomeState::default();
    press(&mut home, &model, KeyCode::Tab);
    assert_eq!(press(&mut home, &model, KeyCode::Down), HomeEffect::None);
    let small = screen_at(&home, &model, Viewport::LAPTOP, ColorCapability::TrueColor);
    small.assert_color_capability(ColorCapability::TrueColor);
    assert!(small.single_spaced_text().contains("▸ claude-1"));

    let many = many_accounts(12);
    let overflow = many.model();
    let mut home = HomeState::default();
    press(&mut home, &overflow, KeyCode::Tab);
    for _ in 0..11 {
        assert_eq!(press(&mut home, &overflow, KeyCode::Down), HomeEffect::None);
    }
    let text = screen_at(
        &home,
        &overflow,
        Viewport::FULL_SCREEN,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    assert!(
        text.contains("▸ claude-11"),
        "overflow selection not visible:\n{text}"
    );
}

#[test]
fn blocked_panel_row_repairs_and_does_not_launch() {
    let mut world = many_accounts(2);
    world.accounts[1].enabled = false;
    let model = world.model();
    let mut home = HomeState::default();
    press(&mut home, &model, KeyCode::Tab);
    press(&mut home, &model, KeyCode::Down);
    let text = screen_at(&home, &model, Viewport::LAPTOP, ColorCapability::Monochrome)
        .single_spaced_text();
    assert!(
        text.contains("– Disabled"),
        "disabled state absent:\n{text}"
    );
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Accounts(Some("claude-1".parse().expect("id")))
    );
}

#[test]
fn panel_enter_uses_focused_id_once() {
    let world = many_accounts(3);
    let model = world.model();
    let mut home = HomeState::default();

    press(&mut home, &model, KeyCode::Tab);
    press(&mut home, &model, KeyCode::Down);
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::RunOn("claude-1".parse().expect("id"))
    );
}

#[test]
fn hero_stays_with_recommendation() {
    let world = many_accounts(3);
    let model = world.model();
    let mut home = HomeState::default();
    press(&mut home, &model, KeyCode::Tab);
    press(&mut home, &model, KeyCode::Down);

    let theme = Theme::default();
    let frame = RenderedFrame::draw(Viewport::FULL_SCREEN, |frame| {
        HomeFrame {
            state: &home,
            model: &model,
            theme: &theme,
            mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
            project: PROJECT,
            status: None,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    });
    let text = frame.single_spaced_text();
    assert!(
        text.contains("Claude Code on claude-0"),
        "recommendation moved with focus:\n{text}"
    );
    assert!(
        text.contains("claude-1"),
        "focused account missing:\n{text}"
    );
    assert_eq!(press(&mut home, &model, KeyCode::Tab), HomeEffect::None);
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Run(AgentTarget::Provider(ProviderKind::Claude))
    );
}

#[test]
fn resize_keeps_id_without_launching() {
    let world = many_accounts(4);
    let model = world.model();
    let mut home = HomeState::default();
    press(&mut home, &model, KeyCode::Tab);
    press(&mut home, &model, KeyCode::Down);
    let _ = screen_at(&home, &model, Viewport::LAPTOP, ColorCapability::TrueColor);
    let _ = screen_at(
        &home,
        &model,
        Viewport::COMPACT,
        ColorCapability::Monochrome,
    );
    assert_eq!(press(&mut home, &model, KeyCode::Down), HomeEffect::None);
    home.clamp(&model, Duration::ZERO);
    let _ = screen_at(
        &home,
        &model,
        Viewport::FULL_SCREEN,
        ColorCapability::TrueColor,
    );
    press(&mut home, &model, KeyCode::Tab);
    assert!(home.account_list_focused());
    let frame = screen_at(
        &home,
        &model,
        Viewport::FULL_SCREEN,
        ColorCapability::TrueColor,
    );
    assert!(
        frame.single_spaced_text().contains("▸ claude-1"),
        "resize or refresh lost the focused account:\n{}",
        frame.single_spaced_text()
    );
}

#[test]
fn panel_selection_survives_reordering_and_removed_rows() {
    let world = many_accounts(4);
    let model = world.model();
    let mut home = HomeState::default();
    press(&mut home, &model, KeyCode::Tab);
    press(&mut home, &model, KeyCode::Down);

    let mut reordered = world;
    reordered.accounts.reverse();
    reordered.statuses.reverse();
    let refreshed = reordered.model();
    home.clamp(&refreshed, Duration::ZERO);
    let text = screen_at(
        &home,
        &refreshed,
        Viewport::LAPTOP,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    assert!(
        text.contains("▸ claude-1"),
        "reordering changed focused identity:\n{text}"
    );

    reordered
        .accounts
        .retain(|account| account.id.as_str() != "claude-1");
    reordered
        .statuses
        .retain(|status| status.account_id.as_str() != "claude-1");
    let missing = reordered.model();
    home.clamp(&missing, Duration::ZERO);
    let text = screen_at(
        &home,
        &missing,
        Viewport::LAPTOP,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    assert!(
        !text.contains("▸ claude-1"),
        "removed identity remains focused:\n{text}"
    );
    assert!(home.account_list_focused());
}

#[test]
fn panel_renders_stale_reset_and_unknown_window_states_in_text() {
    let mut world = many_accounts(3);
    world.statuses[0].last_probe_error = Some(ProbeFailure::authentication("expired"));
    world.statuses[0].windows[0].resets_at = Some(now() - TimeDelta::minutes(1));
    world.statuses[1].windows[0].resets_at = Some(now() + TimeDelta::hours(2));
    world.statuses[2].windows.clear();
    let model = world.model();
    let text = screen_at(
        &HomeState::default(),
        &model,
        Viewport::FULL_SCREEN,
        ColorCapability::Monochrome,
    )
    .single_spaced_text();
    assert!(!text.contains('\u{00b7}'), "middle dot forbidden:\n{text}");
    assert!(text.contains("12m (stale)"), "stale age missing:\n{text}");
    assert!(
        text.contains("Reset expected"),
        "elapsed reset missing:\n{text}"
    );
    assert!(text.contains("Unknown"), "unknown quota missing:\n{text}");
}

#[test]
fn home_primary_uses_actual_route() {
    let mut world = World::default()
        .account("claude-a", ProviderKind::Claude)
        .quota(90)
        .account("codex-b", ProviderKind::Codex)
        .quota(50);
    let chain: toly_core::ChainName = "work".parse().expect("chain");
    world.routes.push(AgentRoute {
        target: AgentTarget::Chain(chain.clone()),
        selection: Ok(Selection {
            account: world.accounts[1].clone(),
            bucket: ModelBucket::default_bucket(),
            reason: SelectionReason::ProjectPreference,
        }),
    });
    world = world.route(ProviderKind::Claude, Some("claude-a"));
    let model = world.model();
    let mut home = HomeState::default();

    assert_eq!(
        model.displayed_account().map(AccountId::as_str),
        Some("codex-b")
    );
    assert_eq!(
        model.displayed_target(),
        Some(&AgentTarget::Chain(chain.clone()))
    );

    let rendered = screen(&home, &model);
    assert!(
        rendered.contains("Codex on codex-b (chain work)"),
        "expected routed provider+id:\n{rendered}"
    );
    assert!(
        !rendered.contains("Project preference"),
        "runnable subtext must be removed:\n{rendered}"
    );
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Run(AgentTarget::Chain(chain))
    );
}

#[test]
fn eligible_unknown_never_claims_measured_quota() {
    let world = World::default()
        .account("claude-new", ProviderKind::Claude)
        .route(ProviderKind::Claude, Some("claude-new"));
    let model = world.model();
    let mut home = HomeState::default();
    let theme = ColorCapability::Monochrome.native_theme();
    let mascot = Mascot::new(Motion::Off, theme.color_mode());

    for viewport in Viewport::ALL {
        let captured = RenderedFrame::draw(viewport, |frame| {
            HomeFrame {
                state: &home,
                model: &model,
                theme: &theme,
                mascot,
                project: PROJECT,
                status: None,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
        captured.assert_monochrome();
        let text = captured.single_spaced_text();
        assert!(!text.contains("Toly / Launch"));
        assert!(text.contains("Claude Code on claude-new"));
        if viewport == Viewport::COMPACT {
            assert!(text.contains("Quota unknown"));
            captured.assert_layout_invariants(
                ColorCapability::Monochrome,
                &["Enter Run", "/ Menu", "? Help"],
                SELECTION_MARKER,
                &["Claude Code on claude-new", "Quota unknown"],
            );
        } else {
            assert!(text.contains("Unknown"));
        }
        assert!(
            !text.contains('%') && !text.contains('━') && !text.contains('╸'),
            "unknown quota must not claim measured percentage or bar at {viewport}:\n{text}"
        );
        assert!(
            text.contains("▸ Run Claude Code"),
            "unknown eligible account must keep Run focused at {viewport}:\n{text}"
        );
    }

    assert!(screen(&home, &model).contains("Quota unknown"));
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Run(AgentTarget::Provider(ProviderKind::Claude))
    );
}

#[test]
fn paid_usage_is_never_advertised_as_free_quota() {
    let mut world = World::default()
        .account("copilot-paid", ProviderKind::Copilot)
        .exhausted();
    world.status().metrics.push(Metric {
        scope: MetricScope::Account,
        period: Some(MetricPeriod::Month),
        role: MetricRole::Reserve { usable: true },
        reading: MetricReading::Spend {
            used: Money {
                minor: 420,
                currency: "USD".to_owned(),
                exponent: 2,
            },
            limit: None,
        },
    });
    world = world.route_with_reason(
        ProviderKind::Copilot,
        Some("copilot-paid"),
        SelectionReason::PaidUsage,
    );
    let model = world.model();
    let rendered = screen(&HomeState::default(), &model);
    assert!(
        rendered.contains("Paid usage"),
        "expected paid usage warning:\n{rendered}"
    );
    assert!(
        rendered.contains("asks before launch"),
        "expected consent reminder:\n{rendered}"
    );
    assert!(
        !rendered.contains("% left"),
        "paid usage must never claim free % left:\n{rendered}"
    );
}

#[test]
fn one_key_continues_only_displayed_owner() {
    let world = World::default()
        .account("claude-work", ProviderKind::Claude)
        .quota(PLENTY)
        .account("codex-main", ProviderKind::Codex)
        .quota(PLENTY)
        .route(ProviderKind::Codex, Some("codex-main"))
        .route(ProviderKind::Claude, Some("claude-work"));
    let model = world.model();
    let mut home = HomeState::default();

    let rendered = screen(&home, &model);
    assert!(
        rendered.contains("Continue last on codex-main"),
        "expected scoped continue row:\n{rendered}"
    );
    assert_eq!(
        press(&mut home, &model, KeyCode::Char('c')),
        HomeEffect::ResumeLast("codex-main".parse().expect("id"))
    );

    let no_route = World::default()
        .account("claude-work", ProviderKind::Claude)
        .cooling()
        .route(ProviderKind::Claude, None)
        .model();
    assert_eq!(
        press(&mut HomeState::default(), &no_route, KeyCode::Char('c')),
        HomeEffect::None
    );
}

#[test]
fn login_names_problem_account() {
    let mixed = World::default()
        .account("claude-work", ProviderKind::Claude)
        .quota(PLENTY)
        .account("codex-home", ProviderKind::Codex)
        .logged_out()
        .route(ProviderKind::Claude, Some("claude-work"))
        .route(ProviderKind::Codex, None)
        .model();
    let mut home = HomeState::default();
    let rendered = screen(&home, &mixed);
    assert!(
        rendered.contains("codex-home needs login"),
        "expected named login issue:\n{rendered}"
    );
    assert!(
        rendered.contains("l Log in"),
        "expected l shortcut:\n{rendered}"
    );
    assert_eq!(
        press(&mut home, &mixed, KeyCode::Char('l')),
        HomeEffect::Login("codex-home".parse().expect("id"))
    );

    let blocked = World::default()
        .account("codex-home", ProviderKind::Codex)
        .logged_out()
        .route(ProviderKind::Codex, None)
        .model();
    let mut blocked_home = HomeState::default();
    let blocked_rendered = screen(&blocked_home, &blocked);
    assert!(
        blocked_rendered.contains("▸ Log in to codex-home"),
        "expected named login primary action:\n{blocked_rendered}"
    );
    assert_eq!(
        press(&mut blocked_home, &blocked, KeyCode::Enter),
        HomeEffect::Login("codex-home".parse().expect("id"))
    );
}

#[test]
fn text_only_keeps_target_and_reason() {
    let model = two_accounts().model();
    let home = HomeState::default();
    let theme = ColorCapability::Monochrome.native_theme();

    let mut mascot = Mascot::new(Motion::Off, theme.color_mode());
    mascot.appearance = Appearance::TextOnly;

    for viewport in Viewport::ALL {
        let captured = RenderedFrame::draw(viewport, |frame| {
            HomeFrame {
                state: &home,
                model: &model,
                theme: &theme,
                mascot,
                project: PROJECT,
                status: None,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
        captured.assert_monochrome();
        let text = captured.single_spaced_text();
        assert!(
            text.contains("Claude Code on claude-work"),
            "missing target in text-only at {viewport}:\n{text}"
        );
        assert!(
            !text
                .chars()
                .any(|ch| matches!(ch, '▀' | '▄') || ('\u{2596}'..='\u{259f}').contains(&ch)),
            "text-only must not draw mascot block quadrants at {viewport}:\n{text}"
        );
    }
}

#[test]
fn every_account_remains_searchable() {
    let mut world = many_accounts(11)
        .account("codex-disabled", ProviderKind::Codex)
        .account("agy-auth", ProviderKind::Agy)
        .logged_out();
    world.accounts[11].enabled = false;
    let model = world.model();

    let rendered = screen(&HomeState::default(), &model);
    assert!(
        !rendered.contains("[1/"),
        "Launch must not show herd pagination:\n{rendered}"
    );

    for id in ["claude-0", "claude-10", "codex-disabled", "agy-auth"] {
        let mut home = HomeState::default();
        home.open_palette();
        type_text(&mut home, &model, id);
        let found = model.search(home.query.as_str());
        assert!(
            found.iter().any(|entry| entry.label == id),
            "expected `{id}` in Menu search results, got: {:?}",
            found.iter().map(|e| &e.label).collect::<Vec<_>>()
        );
        assert_eq!(
            press(&mut home, &model, KeyCode::Enter),
            HomeEffect::Accounts(Some(id.parse().expect("id")))
        );
    }
}

#[test]
fn launch_ready_snapshot_and_window_labels() {
    let model = two_accounts().model();
    assert_eq!(
        labels(&model),
        [
            "Run Claude Code",
            "Continue last on claude-work",
            "Run with options",
            "Accounts (2)",
            "Sessions",
        ]
    );
    assert_eq!(
        press(&mut HomeState::default(), &model, KeyCode::Enter),
        HomeEffect::Run(AgentTarget::Provider(ProviderKind::Claude))
    );
    assert!(screen(&HomeState::default(), &model).contains("▸ Run Claude Code"));

    for names in [
        ["5h", "weekly"],
        ["300m", "10080m"],
        ["current session", "current week (all models)"],
    ] {
        let mut world = two_accounts();
        for (window, name) in world.statuses[0].windows.iter_mut().zip(names) {
            name.clone_into(&mut window.window_name);
        }
        let rendered = screen_at(
            &HomeState::default(),
            &world.model(),
            Viewport::LAPTOP,
            ColorCapability::Monochrome,
        )
        .single_spaced_text();
        assert!(
            rendered.contains("5h") && rendered.contains("wk"),
            "normalized window labels missing for {names:?}:\n{rendered}"
        );
    }
}

#[test]
fn launch_alert_snapshot_keeps_runnable_primary_and_issue_line() {
    let world = World::default()
        .account("claude-work", ProviderKind::Claude)
        .quota(PLENTY)
        .account("codex-home", ProviderKind::Codex)
        .logged_out()
        .route_with_reason(
            ProviderKind::Claude,
            Some("claude-work"),
            SelectionReason::ProjectPreference,
        )
        .route(ProviderKind::Codex, None);
    let model = world.model();
    assert_eq!(model.summary, "1 of 2 ready, 1 needs login");
    assert_eq!(
        model.issue.as_ref().map(|i| i.text.as_str()),
        Some("codex-home needs login.  l Log in")
    );
    assert!(screen(&HomeState::default(), &model).contains("needs login"));
}

#[test]
fn without_accounts_import_and_add_are_offered() {
    let model = World::default().model();
    assert_eq!(model.summary, "no accounts");
    assert_eq!(labels(&model), ["Import installed CLIs", "Add account"]);
    let mut home = HomeState::default();
    assert_snapshot("home-empty", &screen(&home, &model));
    assert_eq!(press(&mut home, &model, KeyCode::Enter), HomeEffect::Import);
    press(&mut home, &model, KeyCode::Down);
    assert_eq!(press(&mut home, &model, KeyCode::Enter), HomeEffect::Add);
}

#[test]
fn no_eligible_route_picks_first_appropriate_repair() {
    let cooling = World::default()
        .account("claude-work", ProviderKind::Claude)
        .cooling()
        .route(ProviderKind::Claude, None)
        .model();
    assert_eq!(labels(&cooling)[0], "View cooldown on claude-work");
    assert_eq!(
        press(&mut HomeState::default(), &cooling, KeyCode::Enter),
        HomeEffect::Accounts(Some("claude-work".parse().expect("id")))
    );

    let mut probe_err = World::default()
        .account("codex-err", ProviderKind::Codex)
        .route(ProviderKind::Codex, None);
    probe_err.status().last_probe_error = Some(ProbeFailure::other("timed out"));
    let err_model = probe_err.model();
    assert_eq!(labels(&err_model)[0], "Probe quotas");
    assert_eq!(
        press(&mut HomeState::default(), &err_model, KeyCode::Enter),
        HomeEffect::Probe
    );

    let mut disabled = World::default().account("claude-off", ProviderKind::Claude);
    disabled.accounts[0].enabled = false;
    let disabled_model = disabled.model();
    assert_eq!(labels(&disabled_model)[0], "Open accounts");
    assert_eq!(
        press(&mut HomeState::default(), &disabled_model, KeyCode::Enter),
        HomeEffect::Accounts(None)
    );
}

#[test]
fn release_notice_never_displaces_runnable_primary_action() {
    let mut world = two_accounts();
    world.update = Some("9.9.9");
    let model = world.model();
    assert!(matches!(model.decision, LaunchDecision::Primary(_)));
    assert_eq!(
        press(&mut HomeState::default(), &model, KeyCode::Enter),
        HomeEffect::Run(AgentTarget::Provider(ProviderKind::Claude))
    );
    let rendered = screen(&HomeState::default(), &model);
    assert!(rendered.contains("toly 9.9.9 is out"), "{rendered}");
    assert!(rendered.contains("▸ Run Claude Code"), "{rendered}");
}

/// Legacy golden name `home-pages` repurposed: verifies Launch remains a single
/// recommendation without herd pagination even when 12 accounts exist.
#[test]
fn launch_stays_compact_with_twelve_accounts_legacy_pages_golden() {
    let model = many_accounts(12).model();
    let home = HomeState::default();
    let rendered = screen(&home, &model);
    assert!(rendered.contains("Accounts (12)"), "{rendered}");
    assert!(!rendered.contains("[1/"), "{rendered}");
    assert!(rendered.contains("Accounts (12)"));
}

/// Legacy golden name `home-selected` repurposed: verifies Menu search finds and selects
/// `claude-11` across a 12-account configuration without herd paging.
#[test]
fn menu_search_selects_twelfth_account_legacy_selected_golden() {
    let model = many_accounts(12).model();
    let mut home = HomeState::default();
    home.open_palette();
    type_text(&mut home, &model, "claude-11");
    assert_snapshot("home-selected", &screen(&home, &model));
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Accounts(Some("claude-11".parse().expect("id")))
    );
}

#[test]
fn menu_search_and_empty_palette_snapshots() {
    let model = two_accounts().model();

    let mut palette = HomeState::default();
    palette.open_palette();
    assert_snapshot("home-palette", &screen(&palette, &model));

    // First entries in empty Menu must be destinations (Launch, Accounts, Sessions, ...).
    let empty_results = model.search("");
    assert_eq!(empty_results[0].label, "Launch");
    assert_eq!(empty_results[1].label, "Accounts");
    assert_eq!(empty_results[2].label, "Sessions");

    let mut search = HomeState::default();
    search.open_palette();
    type_text(&mut search, &model, "cod");
    assert_snapshot("home-search", &screen(&search, &model));
    assert_eq!(
        press(&mut search, &model, KeyCode::Enter),
        HomeEffect::Accounts(Some("codex-main".parse().expect("id")))
    );
}

#[test]
fn all_old_palette_verbs_resolve() {
    let model = two_accounts().model();
    for verb in [
        "run", "resume", "accounts", "usage", "add", "import", "login", "probe", "routing",
        "doctor", "settings", "setup", "update", "help", "quit",
    ] {
        let query = format!("/{verb}");
        assert!(
            model
                .search(&query)
                .iter()
                .any(|entry| entry.label.eq_ignore_ascii_case(&query)),
            "missing {query}"
        );
        assert!(
            model
                .search(verb)
                .iter()
                .any(|entry| entry.label.eq_ignore_ascii_case(&query)),
            "missing {verb} without slash"
        );
    }
}

#[test]
fn menu_login_names_the_target() {
    let model = two_accounts().model();
    let results = model.search("/login codex-main");
    assert!(
        results
            .iter()
            .any(|entry| matches!(&entry.action, Action::Login(id) if id.as_str() == "codex-main")),
        "named login missing: {results:?}"
    );
}

#[test]
fn navigation_clamps_and_tab_is_never_search() {
    let model = two_accounts().model();
    let mut home = HomeState::default();
    assert_eq!(home.selected, 0);

    // Up/Shift-Tab at row 0 clamps at 0.
    press(&mut home, &model, KeyCode::Up);
    assert_eq!(home.selected, 0);
    press(&mut home, &model, KeyCode::BackTab);
    assert_eq!(home.selected, 0);

    // Tab opens the account comparison, and another Tab returns to the decision.
    press(&mut home, &model, KeyCode::Tab);
    assert!(!home.is_typing());
    assert!(home.account_list_focused());
    press(&mut home, &model, KeyCode::Tab);
    assert!(!home.account_list_focused());
    press(&mut home, &model, KeyCode::Down);
    assert_eq!(home.selected, 1);

    // Down moves through Decision rows, then enters Accounts.
    for _ in 0..3 {
        press(&mut home, &model, KeyCode::Down);
    }
    assert!(home.account_list_focused());
    // Further Down clamps at last account.
    for _ in 0..10 {
        press(&mut home, &model, KeyCode::Down);
    }
    assert!(home.account_list_focused());
    assert_eq!(
        home.focused_account.as_ref().map(AccountId::as_str),
        Some("codex-main")
    );

    // Slash opens Menu; literal shortcut letters type into the query.
    press(&mut home, &model, KeyCode::Char('/'));
    assert!(home.is_typing());
    type_text(&mut home, &model, "oairhjkl?c");
    assert_eq!(home.query.as_str(), "oairhjkl?c");
}

#[test]
fn commands_and_aliases_are_searchable_with_and_without_slash() {
    let model = two_accounts().model();
    for (query, expected) in [
        ("/theme", "/settings"),
        ("/prefs", "/settings"),
        ("/exit", "/quit"),
        ("/refresh", "/probe"),
        ("/auth", "/login"),
        ("/copy", "/import"),
        ("theme", "Settings"),
        ("exit", "Quit"),
        ("diagnose", "Doctor"),
        ("uninstall", "Updates & uninstall"),
    ] {
        let found = model.search(query);
        assert!(
            found.iter().any(|entry| entry.label == expected),
            "query `{query}` should match `{expected}`, got: {:?}",
            found.iter().map(|e| &e.label).collect::<Vec<_>>()
        );
    }
}

#[test]
fn slash_palette_completes_and_executes_commands() {
    let model = two_accounts().model();
    let mut home = HomeState::default();
    home.open_palette();
    type_text(&mut home, &model, "/");
    assert_eq!(model.search("/").len(), 15);

    type_text(&mut home, &model, "setu");
    press(&mut home, &model, KeyCode::Tab);
    assert_eq!(home.query.as_str(), "/setup");
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Maintenance(crate::tui::maintenance::MaintenanceStart::Setup)
    );

    home.open_palette();
    type_text(&mut home, &model, "/login");
    assert_eq!(press(&mut home, &model, KeyCode::Enter), HomeEffect::None);
    assert_eq!(home.query.as_str(), "log in ");
    press(&mut home, &model, KeyCode::Esc);
    assert!(!home.is_typing());
}

#[test]
fn home_preserves_selected_action_across_refresh() {
    let mut world = two_accounts();
    let model = world.model();
    let mut home = HomeState::default();
    let _ = screen(&home, &model);

    // Highlight `Accounts (2)` (index 3) in Compact mode.
    for _ in 0..3 {
        press(&mut home, &model, KeyCode::Down);
    }
    assert_eq!(
        home.lines(&model)[home.selected].action,
        Action::Accounts(None)
    );

    // Background refresh flips recommendation to codex-main.
    world.routes.reverse();
    let refreshed = world.model();
    home.clamp(&refreshed, Duration::ZERO);
    assert_eq!(
        home.lines(&refreshed)[home.selected].action,
        Action::Accounts(None)
    );
}

#[test]
fn mascot_suppresses_before_truncating_long_identity_and_idles_only_on_full_motion() {
    let long_id = "claude-very-long-workspace-identity-exceeding-narrow-budget";
    let world = World::default()
        .account(long_id, ProviderKind::Claude)
        .quota(PLENTY)
        .route(ProviderKind::Claude, Some(long_id));
    let model = world.model();
    let theme = ColorCapability::Monochrome.native_theme();
    let frame_narrow = RenderedFrame::draw(Viewport::MINIMUM, |frame| {
        HomeFrame {
            state: &HomeState::default(),
            model: &model,
            theme: &theme,
            mascot: Mascot::new(Motion::Off, ColorMode::Monochrome),
            project: PROJECT,
            status: None,
            elapsed: Duration::ZERO,
        }
        .render(frame, frame.area());
    });
    let text = frame_narrow.single_spaced_text();
    assert!(
        text.contains(long_id),
        "long account ID should not be truncated to fit mascot:\n{text}"
    );
    assert!(
        !text
            .chars()
            .any(|ch| ('\u{2580}'..='\u{2587}').contains(&ch)
                || ('\u{2590}'..='\u{259f}').contains(&ch)),
        "mascot should be suppressed when identity exceeds text column:\n{text}"
    );

    let ready_model = two_accounts().model();
    let home = HomeState::default();
    let still_frame = HomeFrame {
        state: &home,
        model: &ready_model,
        theme: &theme,
        mascot: Mascot::new(Motion::Reduced, ColorMode::Monochrome),
        project: PROJECT,
        status: None,
        elapsed: Duration::ZERO,
    };
    assert_eq!(still_frame.next_change(), None);

    let full_frame = HomeFrame {
        state: &home,
        model: &ready_model,
        theme: &theme,
        mascot: Mascot::new(Motion::Full, ColorMode::Monochrome),
        project: PROJECT,
        status: None,
        elapsed: Duration::ZERO,
    };
    assert!(full_frame.next_change().is_some());

    let mut typing_home = HomeState::default();
    typing_home.open_palette();
    let typing_frame = HomeFrame {
        state: &typing_home,
        model: &ready_model,
        theme: &theme,
        mascot: Mascot::new(Motion::Full, ColorMode::Monochrome),
        project: PROJECT,
        status: None,
        elapsed: Duration::ZERO,
    };
    assert_eq!(typing_frame.next_change(), None);
}

#[test]
fn help_lists_here_and_everywhere_and_closes_on_esc_q_or_question() {
    let model = two_accounts().model();
    let mut home = HomeState::default();
    press(&mut home, &model, KeyCode::Char('?'));
    assert!(home.is_help());
    let rendered = screen(&home, &model);
    assert!(rendered.contains("Here"), "{rendered}");
    assert!(rendered.contains("Everywhere"), "{rendered}");

    assert_eq!(
        press(&mut home, &model, KeyCode::Char('q')),
        HomeEffect::None
    );
    assert!(!home.is_help());

    press(&mut home, &model, KeyCode::Char('?'));
    assert_eq!(
        press(&mut home, &model, KeyCode::Char('?')),
        HomeEffect::None
    );
    assert!(!home.is_help());
}

#[test]
fn viewports_80x24_and_128x38_no_color_hold_layout_invariants() {
    let model = two_accounts().model();
    let home = HomeState::default();
    let theme = ColorCapability::Monochrome.native_theme();
    let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);

    for viewport in Viewport::ALL {
        let captured = RenderedFrame::draw(viewport, |frame| {
            HomeFrame {
                state: &home,
                model: &model,
                theme: &theme,
                mascot,
                project: PROJECT,
                status: None,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
        captured.assert_monochrome();
        let text = captured.single_spaced_text();
        assert!(!text.contains('\u{00b7}'), "middle dot forbidden:\n{text}");
        for expected in [
            "Claude Code on claude-work",
            "Run Claude Code",
            "Continue last on claude-work",
        ] {
            assert!(
                text.contains(expected),
                "missing `{expected}` at {viewport}:\n{text}"
            );
        }
        if viewport == Viewport::COMPACT {
            assert!(
                text.contains("Accounts (2)") && text.contains("Sessions"),
                "missing compact links at {viewport}:\n{text}"
            );
            captured.assert_layout_invariants(
                ColorCapability::Monochrome,
                &["Enter Run", "o Options", "c Continue", "/ Menu", "? Help"],
                SELECTION_MARKER,
                &["Claude Code on claude-work", "Run Claude Code"],
            );
        } else {
            assert!(text.contains("Recent sessions") && text.contains("All ›"));
            assert!(text.contains("Enter Run") && text.contains("/ Menu"));
        }
    }
}

#[test]
fn low_quota_surfaces_issue_on_row_22() {
    let world = World::default()
        .account("claude-low", ProviderKind::Claude)
        .quota(LOW)
        .route(ProviderKind::Claude, Some("claude-low"));
    let model = world.model();
    let rendered = screen(&HomeState::default(), &model);
    assert!(
        rendered.contains("claude-low low quota: 8% left."),
        "expected low quota issue on row 22:\n{rendered}"
    );
}

#[test]
fn prototype_launch_layout_and_column_navigation() {
    let world = many_accounts(8);
    let model = world.model();
    let mut home = HomeState::default();

    // Compact (80x24): no title row, no subtext, no middle dot, Accounts (8) & Sessions on same row.
    let compact = screen_at(&home, &model, Viewport::COMPACT, ColorCapability::TrueColor);
    let compact_text = compact.text();
    assert!(
        !compact_text.contains("Toly /"),
        "title row must be absent:\n{compact_text}"
    );
    assert!(
        !compact_text.contains('\u{00b7}'),
        "middle dot forbidden:\n{compact_text}"
    );
    assert!(
        !compact_text.contains("Highest-ranked"),
        "runnable subtext forbidden:\n{compact_text}"
    );
    assert!(
        !compact_text.contains("Sessions in"),
        "Sessions label must not include folder:\n{compact_text}"
    );
    let compact_row = compact_text
        .lines()
        .find(|line| line.contains("Accounts (8)"))
        .expect("Accounts (8) row in compact");
    assert!(
        compact_row.contains("Sessions"),
        "Compact must place Sessions beside Accounts (8) on same row:\n{compact_text}"
    );

    // Compact ← / → between Accounts (8) and Sessions.
    for _ in 0..3 {
        press(&mut home, &model, KeyCode::Down);
    }
    assert_eq!(press(&mut home, &model, KeyCode::Right), HomeEffect::None);
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Sessions(None)
    );
    assert_eq!(press(&mut home, &model, KeyCode::Left), HomeEffect::None);
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Accounts(None)
    );

    // Laptop (120x40) and FullScreen (200x55): Accounts table + Recent sessions with All ›.
    let mut home = HomeState::default();
    for viewport in [Viewport::LAPTOP, Viewport::FULL_SCREEN] {
        let rendered = screen_at(&home, &model, viewport, ColorCapability::TrueColor).text();
        assert!(
            !rendered.contains("Toly /")
                && !rendered.contains('\u{00b7}')
                && !rendered.contains("Highest-ranked")
                && !rendered.contains("Recommended account quota")
                && !rendered.contains("All accounts"),
            "unexpected legacy chrome/subtext at {viewport}:\n{rendered}"
        );
        assert!(
            rendered.contains("Recent sessions") && rendered.contains("All ›"),
            "missing Recent sessions header with All › at {viewport}:\n{rendered}"
        );
    }

    // ← / → between Accounts and Recent sessions columns at Laptop/FullScreen.
    press(&mut home, &model, KeyCode::Tab);
    assert!(home.account_list_focused());
    press(&mut home, &model, KeyCode::Right);
    assert!(!home.account_list_focused());
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Sessions(None)
    );
    press(&mut home, &model, KeyCode::Left);
    assert!(home.account_list_focused());
}

#[test]
fn recent_sessions_and_up_reaches_all_link() {
    use crate::ops::sessions::ListedSession;
    use toly_providers::{ProviderSession, SessionState};

    let world = many_accounts(4);
    let model = world.model();
    let mut home = HomeState::default();
    let sessions: Vec<ListedSession> = [
        ("Review the routing queue", "claude-0", 1),
        ("Fix the probe timer", "claude-1", 25),
        ("Quota window parsing", "claude-2", 72),
        ("Trim stale snapshots", "claude-3", 120),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, owner, hours))| ListedSession {
        account_id: owner.parse().expect("id"),
        provider: ProviderKind::Claude,
        session: ProviderSession {
            id: format!("sess-{i}").parse().expect("session id"),
            title: Some(title.to_owned()),
            directory: None,
            updated_at: now() - TimeDelta::hours(hours),
            state: SessionState::Saved,
        },
        account_active_pids: 0,
    })
    .collect();
    home.set_recent_sessions(sessions.clone());

    let short_v = Viewport::new(120, 24);
    let short_text = screen_at(&home, &model, short_v, ColorCapability::TrueColor).text();
    assert!(short_text.contains("Review the routing queue"));
    assert!(short_text.contains("Fix the probe timer"));
    assert!(!short_text.contains("Trim stale snapshots"));

    let laptop = screen_at(&home, &model, Viewport::LAPTOP, ColorCapability::TrueColor).text();
    assert!(laptop.contains("Review the routing queue"));
    assert!(laptop.contains("Fix the probe timer"));
    assert!(laptop.contains("Quota window parsing"));
    assert!(laptop.contains("Trim stale snapshots"));

    let full = screen_at(
        &home,
        &model,
        Viewport::FULL_SCREEN,
        ColorCapability::TrueColor,
    )
    .text();
    assert!(full.contains("Trim stale snapshots"));

    // Move to Accounts -> Right into Recent sessions -> Up from first recent session reaches All ›.
    press(&mut home, &model, KeyCode::Tab);
    assert!(home.account_list_focused());
    press(&mut home, &model, KeyCode::Right);
    assert_eq!(home.launch_focus(), LaunchFocus::RecentSession);
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::ResumeSession(sessions[0].clone())
    );
    press(&mut home, &model, KeyCode::Up);
    assert_eq!(home.launch_focus(), LaunchFocus::RecentAll);
    assert_eq!(
        press(&mut home, &model, KeyCode::Enter),
        HomeEffect::Sessions(None)
    );
    // Down from All › returns to first recent session; Left returns to Accounts.
    press(&mut home, &model, KeyCode::Down);
    assert_eq!(home.launch_focus(), LaunchFocus::RecentSession);
    press(&mut home, &model, KeyCode::Left);
    assert!(home.account_list_focused());
}

fn assert_launch_wide_invariants(rows: &[String], text: &str, w: u16, h: u16) {
    assert!(
        text.contains("Recent sessions") && text.contains("All ›"),
        "two-column split missing at {w}x{h}:\n{text}"
    );
    for id in 0..8 {
        assert!(
            text.contains(&format!("claude-{id}")),
            "missing claude-{id} at {w}x{h}:\n{text}"
        );
    }
    let heading_idx = rows
        .iter()
        .position(|r| r.contains("Accounts") && r.contains('─'))
        .expect("Accounts heading");
    let heading_row = &rows[heading_idx];
    let trimmed_len = heading_row.trim_end().chars().count();
    assert!(
        trimmed_len >= usize::from(w - 2),
        "heading right edge {trimmed_len} short of {} at {w}x{h}:\n{heading_row}",
        w - 2
    );
    let top_max_x = rows[1..usize::from(h / 3)]
        .iter()
        .map(|r| r.trim_end().chars().count())
        .max()
        .unwrap_or(0);
    assert!(
        top_max_x >= usize::from(w - 8),
        "mascot not right-anchored (max_x={top_max_x}) at {w}x{h}"
    );
    if w >= 120 {
        let accounts_section_right = heading_row
            .split("Recent sessions")
            .next()
            .expect("left section")
            .trim_end()
            .chars()
            .count();
        let first_acct_row = rows[heading_idx + 1..]
            .iter()
            .find(|r| r.contains("claude-0"))
            .expect("claude-0 table row");
        let acct_left_part = first_acct_row
            .char_indices()
            .take_while(|(byte_idx, _)| {
                first_acct_row[..*byte_idx].chars().count() < accounts_section_right
            })
            .map(|(_, ch)| ch)
            .collect::<String>();
        let acct_right_edge = acct_left_part.trim_end().chars().count();
        assert!(
            acct_right_edge + 2 >= accounts_section_right,
            "table right edge {acct_right_edge} not aligned to section right edge {accounts_section_right} at {w}x{h}:\n{first_acct_row}"
        );
    }
}

#[test]
fn launch_responsive_table_of_sizes_invariants() {
    use crate::ops::sessions::ListedSession;
    use toly_providers::{ProviderSession, SessionState};

    let world = many_accounts(8);
    let model = world.model();
    let mut home = HomeState::default();
    let sessions: Vec<ListedSession> = [
        ("Review the routing queue", "claude-0", 1),
        ("Fix the probe timer", "claude-1", 25),
        ("Quota window parsing", "claude-2", 72),
        ("Trim stale snapshots", "claude-3", 120),
        ("Audit responsive layout", "claude-4", 160),
        ("Align table right edge", "claude-5", 200),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (title, owner, hours))| ListedSession {
        account_id: owner.parse().expect("id"),
        provider: ProviderKind::Claude,
        session: ProviderSession {
            id: format!("sess-{i}").parse().expect("session id"),
            title: Some(title.to_owned()),
            directory: None,
            updated_at: now() - TimeDelta::hours(hours),
            state: SessionState::Saved,
        },
        account_active_pids: 0,
    })
    .collect();
    home.set_recent_sessions(sessions);

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let frame = screen_at(
            &home,
            &model,
            Viewport::new(w, h),
            ColorCapability::Monochrome,
        );
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_footer_at(h - 1, &["Enter Run", "/ Menu", "? Help"]);
        let rows = frame.rows();
        let text = frame.text();
        assert!(!text.contains('\u{00b7}'), "middle dot at {w}x{h}");
        assert!(!text.contains("Toly /"), "title row at {w}x{h}");

        if w >= 100 {
            assert_launch_wide_invariants(&rows, &text, w, h);
            for id in 0..8 {
                assert!(
                    text.contains(&format!("claude-{id}")),
                    "expected all 8 accounts visible at {w}x{h}:\n{text}"
                );
            }
        }
    }
}

#[test]
fn provider_display_names_cover_every_provider() {
    for provider in ProviderKind::ALL {
        assert_ne!(provider_short_name(provider), "");
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]

    #[test]
    fn home_screen_invariants_hold_for_arbitrary_keys_and_sizes(
        keys in proptest::collection::vec(0usize..10, 0..32),
        viewport_idx in 0usize..2,
    ) {
        let model = two_accounts().model();
        let mut state = HomeState::default();
        let palette = [
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::PageDown,
            KeyCode::PageUp,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::Char('/'),
            KeyCode::Esc,
        ];
        for idx in keys {
            let _ = press(&mut state, &model, palette[idx]);
        }

        let theme = ColorCapability::Monochrome.native_theme();
        let mascot = Mascot::new(Motion::Off, ColorMode::Monochrome);
        let viewport = Viewport::ALL[viewport_idx];
        let captured = RenderedFrame::draw(viewport, |frame| {
            HomeFrame {
                state: &state,
                model: &model,
                theme: &theme,
                mascot,
                project: PROJECT,
                status: None,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
        captured.assert_bounds();
        captured.assert_monochrome();
        let text = captured.single_spaced_text();
        if viewport == Viewport::COMPACT {
            if state.is_typing() {
                captured.assert_reserved_footer(&["Esc Back"]);
            } else {
                captured.assert_reserved_footer(&["/ Menu", "? Help"]);
            }
        } else {
            proptest::prop_assert!(text.contains("Menu") || state.is_help() || state.is_typing());
        }
        let has_middle_dot = text.contains('\u{00b7}');
        proptest::prop_assert!(!has_middle_dot);
    }

    #[test]
    fn search_never_panics_and_preserves_valid_sections(
        query in "[ -~]{0,24}",
    ) {
        let model = two_accounts().model();
        let results = model.search(&query);
        for entry in results {
            proptest::prop_assert!(matches!(
                entry.section,
                "DESTINATIONS" | "ACCOUNTS" | "ACTIONS" | "COMMANDS"
            ));
            proptest::prop_assert!(!entry.label.is_empty());
        }
    }

    #[test]
    fn small_terminal_backdrop_never_panics_for_any_undersized_viewport(
        width in 1u16..80,
        height in 1u16..24,
    ) {
        let theme = Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
        terminal
            .draw(|frame| {
                assert!(!render_backdrop(frame, &theme));
            })
            .expect("draw");
    }
}

#[test]
fn menu_and_help_table_of_sizes_invariants() {
    let model = two_accounts().model();
    let mut menu_home = HomeState::default();
    menu_home.open_palette();
    let mut help_home = HomeState::default();
    press(&mut help_home, &model, KeyCode::Char('?'));
    let theme = Theme::default();
    let mascot = Mascot::new(Motion::Off, ColorMode::TrueColor);

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let menu_frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
            HomeFrame {
                state: &menu_home,
                model: &model,
                theme: &theme,
                mascot,
                project: PROJECT,
                status: None,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
        menu_frame.assert_bounds();
        menu_frame.assert_footer_at(h - 1, &["Type Find", "Esc Back"]);
        let menu_text = menu_frame.single_spaced_text();
        assert!(menu_text.contains("DESTINATIONS"), "menu {w}x{h}");
        if w >= 120 {
            assert!(
                menu_text.contains("Run Claude Code on claude-work"),
                "menu label truncated unnecessarily at {w}x{h}:\n{menu_text}"
            );
        }

        let help_frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
            HomeFrame {
                state: &help_home,
                model: &model,
                theme: &theme,
                mascot,
                project: PROJECT,
                status: None,
                elapsed: Duration::ZERO,
            }
            .render(frame, frame.area());
        });
        help_frame.assert_bounds();
        help_frame.assert_footer_at(h - 1, &["Up/Down Scroll", "Esc Close", "? Close"]);
        let help_text = help_frame.single_spaced_text();
        assert!(
            help_text.contains("Here") && help_text.contains("Everywhere"),
            "help {w}x{h}"
        );
    }
}

#[test]
fn recent_sessions_humanize_uuid_titles() {
    use crate::ops::sessions::ListedSession;
    use toly_providers::{ProviderSession, SessionState};

    let uuid = "edd3da60-97c4-48f0-8c94-5c9975acf2ab";
    let world = many_accounts(1);
    let model = world.model();
    let mut home = HomeState::default();
    home.set_recent_sessions(vec![
        ListedSession {
            account_id: "claude-0".parse().expect("id"),
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: uuid.parse().expect("session id"),
                title: None,
                directory: None,
                updated_at: now() - TimeDelta::minutes(5),
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        },
        ListedSession {
            account_id: "claude-0".parse().expect("id"),
            provider: ProviderKind::Claude,
            session: ProviderSession {
                id: "named-1".parse().expect("session id"),
                title: Some("Fix billing retry".to_owned()),
                directory: None,
                updated_at: now() - TimeDelta::minutes(10),
                state: SessionState::Saved,
            },
            account_active_pids: 0,
        },
    ]);

    let text = screen_at(&home, &model, Viewport::LAPTOP, ColorCapability::Monochrome).text();
    assert!(
        text.contains("Untitled session (edd3da60)"),
        "expected humanized UUID fallback:\n{text}"
    );
    assert!(
        !text.contains("edd3da60-97c4"),
        "expected raw UUID not to be displayed:\n{text}"
    );
    assert!(
        text.contains("Fix billing retry"),
        "expected normal titles unchanged:\n{text}"
    );
}

#[test]
fn menu_unavailable_provider_uses_display_name() {
    let model = HomeModel::new(HomeData {
        accounts: &[],
        statuses: &[],
        routes: &[AgentRoute {
            target: AgentTarget::Provider(ProviderKind::Claude),
            selection: Err("no ready account".to_owned()),
        }],
        probed: None,
        update: None,
        now: now(),
    });
    assert!(
        model
            .action_entries()
            .iter()
            .any(|entry| entry.label == "Run Claude Code"),
        "expected display name for unavailable provider, got: {:?}",
        model
            .action_entries()
            .iter()
            .map(|entry| entry.label.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        !model
            .action_entries()
            .iter()
            .any(|entry| entry.label == "Run claude"),
        "expected no lowercase 'Run claude' entry"
    );
}

#[test]
fn launch_accounts_table_hides_auth_marker_and_labels_spend_metric() {
    let mut world = World::default().account("claude-host", ProviderKind::Claude);
    let current = now();
    let status = world.statuses.last_mut().expect("claude-host status");
    status.windows.push(toly_core::QuotaWindow {
        window_name: "auth:pro".to_owned(),
        bucket: ModelBucket::default_bucket(),
        remaining: None,
        resets_at: Some(current + TimeDelta::days(30)),
        remaining_hundredths: None,
    });
    status.metrics.push(toly_core::Metric {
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
    let model = world.model();
    let text = screen_at(
        &HomeState::default(),
        &model,
        Viewport::FULL_SCREEN,
        ColorCapability::TrueColor,
    )
    .single_spaced_text();
    assert!(
        !text.contains("auth:pro"),
        "auth marker leaked into Launch Window column:\n{text}"
    );
    assert!(
        text.contains("Spend"),
        "missing Spend metric label on Launch:\n{text}"
    );
}

#[test]
fn search_settings_keeps_sections_contiguous() {
    let model = two_accounts().model();
    let results = model.search("settings");
    let mut seen_sections: Vec<&str> = Vec::new();
    for entry in &results {
        if seen_sections.last().copied() != Some(entry.section) {
            assert!(
                !seen_sections.contains(&entry.section),
                "section `{}` appeared twice in search results for `settings`: {:?}",
                entry.section,
                results
                    .iter()
                    .map(|e| (e.section, e.label.as_str()))
                    .collect::<Vec<_>>()
            );
            seen_sections.push(entry.section);
        }
    }
    assert_eq!(
        results.first().map(|entry| entry.label.as_str()),
        Some("/settings"),
        "exact command match should stay first"
    );
}
