use super::*;
use crate::tui::theme::Theme;
use toly_store::RefreshInterval;

fn interval(seconds: u64) -> RefreshInterval {
    RefreshInterval::from_secs(seconds).expect("interval")
}

fn opened() -> SettingsState {
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&AppConfig::default()));
    press(&mut state, KeyCode::Right);
    state
}

fn press(state: &mut SettingsState, code: KeyCode) -> SettingsEffect {
    state.handle_key(code, KeyModifiers::NONE)
}

/// Locks the currently focused selector, steps once in `direction`, and confirms with `Enter`.
fn lock_step_save(state: &mut SettingsState, direction: KeyCode) -> SettingsEffect {
    assert_eq!(press(state, KeyCode::Enter), SettingsEffect::None);
    assert_eq!(press(state, direction), SettingsEffect::None);
    press(state, KeyCode::Enter)
}

fn go_tab(state: &mut SettingsState, target: Tab) {
    if state.pane != SettingsPane::Categories {
        press(state, KeyCode::Left);
        if state.pane != SettingsPane::Categories {
            press(state, KeyCode::Esc);
        }
    }
    let idx = Tab::ALL
        .iter()
        .position(|tab| *tab == target)
        .expect("tab index");
    let count = Tab::ALL.len() + 1;
    let cur = state.index_cursor();
    let steps = (idx + count - cur) % count;
    for _ in 0..steps {
        press(state, KeyCode::Down);
    }
    if target == Tab::Routing {
        state.tab = Tab::Routing;
        state.doctor_selected = false;
        state.pane = SettingsPane::Items;
    } else {
        press(state, KeyCode::Right);
    }
    assert_eq!(state.tab, target);
    assert_eq!(state.pane, SettingsPane::Items);
}

fn assert_settings_frame(
    columns: u16,
    rows: u16,
    required: &[&str],
    state: &SettingsState,
    theme: &Theme,
) -> String {
    let frame = crate::tui::testing::RenderedFrame::draw_at(columns, rows, |f| {
        SettingsFrame { state, theme }.render(f, f.area());
    });
    frame.assert_bounds();
    let text = frame.single_spaced_text();
    for needle in required {
        assert!(
            text.contains(needle),
            "missing `{needle}` at {columns}x{rows} in:\n{text}"
        );
    }
    text
}

fn screen_at(state: &SettingsState, columns: u16, rows: u16) -> String {
    let theme = Theme::default();
    crate::tui::testing::RenderedFrame::draw_at(columns, rows, |frame| {
        SettingsFrame {
            state,
            theme: &theme,
        }
        .render(frame, frame.area());
    })
    .single_spaced_text()
}

fn screen(state: &SettingsState) -> String {
    screen_at(state, 80, 24)
}

fn shows(state: &SettingsState, lines: &[&str]) {
    let shown = screen(state);
    for line in lines {
        assert!(shown.contains(line), "no `{line}` in:\n{shown}");
    }
}

#[test]
fn each_tab_shows_its_settings_and_their_values() {
    let mut state = opened();
    shows(
        &state,
        &[
            "▸ Theme ‹ auto ›",
            "Animations ‹ auto ›",
            "Mascot ‹ drawn ›",
            "Mouse ○ off",
        ],
    );
    assert!(!screen(&state).contains("see 6 Doctor"));

    go_tab(&mut state, Tab::Statusline);
    shows(
        &state,
        &[
            "▸ Show status line ○ off",
            "Show for ● agy ● claude ● codex ● copilot ● opencode",
            "Count ‹ left › (left / used)",
            "Format ‹ percent ›",
            "Show reset time ○ off",
            "Color ‹ mascot ›",
            "Show summary ○ off",
            "Detail ‹ compact › cache, context",
        ],
    );

    go_tab(&mut state, Tab::Quota);
    shows(
        &state,
        &[
            "▸ Refresh while open ● on",
            "claude ‹ every 10 min ›",
            "codex ‹ every 5 min ›",
        ],
    );

    go_tab(&mut state, Tab::Autocompact);
    let autocompact_wide = screen_at(&state, 120, 40);
    for line in [
        "▸ Mode ‹ native ›",
        "Preset ‹ balanced ›",
        "Model profile",
        "[ Calibrate ]",
    ] {
        assert!(
            autocompact_wide.contains(line),
            "no `{line}` in:\n{autocompact_wide}"
        );
    }

    go_tab(&mut state, Tab::Routing);
    shows(&state, &["▸ Default policy ‹ most-quota ›"]);

    go_tab(&mut state, Tab::Privacy);
    shows(
        &state,
        &[
            "▸ Share quota telemetry ○ off",
            "Numbers only: tokens, % drop, model. No ids/paths/prompts.",
            "[ View what is sent ] [ View local ledger ]",
        ],
    );

    go_tab(&mut state, Tab::Advanced);
    shows(
        &state,
        &[
            "▸ Diagnostics ○ off",
            "Savings estimate ○ off",
            "Break-even point ○ off",
            "Cache hits ‹ default (off) › ‹ default ›",
            "Context used ‹ default (off) › ‹ default ›",
        ],
    );
}

/// #194: settings sync is on by default and toggles off from the Profiles tab.
#[test]
fn profiles_tab_shows_config_sync_on_by_default_and_toggles_it() {
    let mut config = AppConfig::default();
    let mut state = opened();
    go_tab(&mut state, Tab::Profiles);
    shows(&state, &["▸ Sync from your home ● on"]);

    let SettingsEffect::Save(change) = press(&mut state, KeyCode::Char(' ')) else {
        panic!("expected inline bool toggle");
    };
    assert_eq!(change, PreferenceChange::ConfigSync(false));
    change.apply(&mut config);
    assert!(!config.config_sync);
    state.show(Preferences::of(&config));
    shows(&state, &["▸ Sync from your home ○ off"]);
}

#[test]
fn updates_and_background_tabs_show_maintenance_controls() {
    let mut state = opened();
    go_tab(&mut state, Tab::Updates);
    shows(
        &state,
        &[
            "[ Check now ]",
            "Check for updates ● on",
            "Release channel ‹ stable ›",
            "toly uninstall",
        ],
    );

    go_tab(&mut state, Tab::Background);
    shows(&state, &["Install timer (15m)", "Install wrappers"]);
}

#[test]
fn inline_editing_toggles_booleans_cycles_enums_and_edits_compound_rows() {
    let mut config = AppConfig::default();
    let mut state = opened();

    // Unlocked arrow on a selector does NOT change its value; ← returns to categories.
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Items);
    assert_eq!(press(&mut state, KeyCode::Left), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Categories);
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Items);

    // Enter locks Theme selector (◀ [ auto ] ▶ + options), ←→ cycles, Esc restores old value.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    shows(&state, &["◀ [ auto ] ▶", "[auto], dark, light"]);
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    shows(&state, &["◀ [ dark ] ▶", "auto, [dark], light"]);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    shows(&state, &["▸ Theme ‹ auto ›"]);

    // Lock, cycle to dark, and Enter saves.
    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected inline enum save");
    };
    assert_eq!(change, PreferenceChange::Theme(ThemeSetting::Dark));
    change.apply(&mut config);
    state.show(Preferences::of(&config));

    // Arrow on a checkbox NEVER toggles it; only Space or Enter toggles Mouse.
    for _ in 0..3 {
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    assert!(!config.mouse);
    let SettingsEffect::Save(change) = press(&mut state, KeyCode::Char(' ')) else {
        panic!("expected inline bool toggle");
    };
    assert_eq!(change, PreferenceChange::Mouse(true));
    change.apply(&mut config);
    assert!(config.mouse);

    // Status line provider checkbox row: → moves focus to copilot without toggling; space toggles.
    go_tab(&mut state, Tab::Statusline);
    press(&mut state, KeyCode::Down);
    for _ in 0..3 {
        assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    }
    assert!(config.effective_statusline().providers.copilot);
    let SettingsEffect::Save(change) = press(&mut state, KeyCode::Char(' ')) else {
        panic!("expected copilot checkbox toggle");
    };
    assert_eq!(
        change,
        PreferenceChange::StatuslineProvider(ProviderKind::Copilot, false)
    );
    change.apply(&mut config);
    assert!(!config.effective_statusline().providers.copilot);

    // Advanced metric row: enter locks shown, → moves unlocked focus to style without changing it.
    go_tab(&mut state, Tab::Advanced);
    for _ in 0..3 {
        press(&mut state, KeyCode::Down);
    }
    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected metric shown save");
    };
    assert_eq!(
        change,
        PreferenceChange::StatuslineMetricEnabled(toly_store::TelemetryMetric::Hit, Some(true))
    );
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected metric style save");
    };
    assert_eq!(
        change,
        PreferenceChange::StatuslineMetricStyle(
            toly_store::TelemetryMetric::Hit,
            toly_store::StatuslineTelemetryStyle::Percent,
        )
    );

    // Privacy action buttons: View what is sent modal and View local ledger effect.
    go_tab(&mut state, Tab::Privacy);
    press(&mut state, KeyCode::Down);
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    shows(&state, &["What quota telemetry sends", "Never sent:"]);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    press(&mut state, KeyCode::Right);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::OpenTelemetry
    );

    PreferenceChange::Interval(ProviderKind::Codex, RefreshInterval::OFF).apply(&mut config);
    assert_eq!(config.refresh.interval(ProviderKind::Codex), None);
    PreferenceChange::StatuslineDirection(StatuslineDirection::Used).apply(&mut config);
    PreferenceChange::StatuslineStyle(StatuslineStyle::Blocks).apply(&mut config);
    PreferenceChange::StatuslineColor(StatuslineColor::Theme).apply(&mut config);
    PreferenceChange::StatuslineShowReset(true).apply(&mut config);
    PreferenceChange::StatuslineTelemetry(true).apply(&mut config);
    PreferenceChange::StatuslineCompactDiagnostics(true).apply(&mut config);
    PreferenceChange::StatuslineCompactSavings(true).apply(&mut config);
    PreferenceChange::StatuslineCompactBreakEven(true).apply(&mut config);
    PreferenceChange::StatuslineProvider(ProviderKind::Codex, false).apply(&mut config);
    let effective = config.effective_statusline();
    assert_eq!(effective.direction, StatuslineDirection::Used);
    assert!(effective.show_compact_diagnostics);
    assert!(effective.show_compact_savings);
    assert!(effective.show_compact_break_even);
    assert_eq!(effective.style, StatuslineStyle::Blocks);
    assert_eq!(effective.color, StatuslineColor::Theme);
    assert!(effective.show_reset);
    assert!(effective.show_telemetry);
    assert!(!effective.providers.codex);
}

#[test]
fn statusline_style_choices_omit_ascii() {
    let prefs = Preferences::of(&AppConfig::default());

    let format_labels: Vec<String> = statusline_choices(Setting::StatuslineStyle, &prefs)
        .into_iter()
        .map(|(label, _, _)| label)
        .collect();
    assert_eq!(format_labels, ["percent", "blocks", "compact"]);

    let summary_labels: Vec<String> = statusline_choices(Setting::StatuslineTelemetryStyle, &prefs)
        .into_iter()
        .map(|(label, _, _)| label)
        .collect();
    assert_eq!(summary_labels, ["default", "percent", "blocks", "compact"]);

    let metric_labels: Vec<String> = statusline_metric_style_choices(TelemetryMetric::Hit, &prefs)
        .into_iter()
        .map(|(label, _, _)| label)
        .collect();
    assert_eq!(metric_labels, ["default", "percent", "blocks", "compact"]);

    let mut state = opened();
    go_tab(&mut state, Tab::Statusline);
    // Move to Format (row 3: Bridge -> For -> Count -> Format).
    for _ in 0..3 {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    let rendered = screen(&state);
    assert!(
        rendered.contains("[percent], blocks, compact"),
        "{rendered}"
    );
    assert!(!rendered.contains("ascii"), "{rendered}");
}

#[test]
fn an_interval_written_by_hand_stays_on_offer() {
    let mut config = AppConfig::default();
    config.refresh.agy = interval(90);
    let mut state = SettingsState::default();
    state.show(Preferences::of(&config));
    go_tab(&mut state, Tab::Quota);
    press(&mut state, KeyCode::Down);
    shows(&state, &["▸ agy ‹ every 90 s ›"]);
    press(&mut state, KeyCode::Enter);

    shows(
        &state,
        &[
            "◀ [ every 90 s ] ▶",
            "[every 90 s]",
            "every 1 min",
            "every 2 min",
        ],
    );
    press(&mut state, KeyCode::Right);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::Save(PreferenceChange::Interval(ProviderKind::Agy, interval(120)))
    );
}

#[test]
fn older_accounts_are_warned_about_and_escape_goes_back() {
    let mut preferences = Preferences::of(&AppConfig::default());
    preferences.older_accounts = 2;
    let mut state = SettingsState::default();
    state.show(preferences);

    shows(&state, &["! 2 accounts share as when added: see 6 Doctor"]);
    go_tab(&mut state, Tab::Quota);
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Enter);
    // 1st Esc unlocks selector; 2nd Esc returns to Categories; 3rd Esc returns to top tabs.
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Items);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Categories);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::Back);
}

#[test]
fn autocompact_tab_shows_inline_cost_curve_without_modal() {
    let mut state = opened();
    go_tab(&mut state, Tab::Autocompact);
    shows(
        &state,
        &[
            "COST PER TURN",
            "claude-opus-5-5",
            "1000k window",
            "Need 3 more clean sessions",
        ],
    );
}

#[test]
fn autocompact_preview_uses_observed_context_window_when_unoverridden() {
    use toly_core::{ProviderKind, TokenUsage};
    use toly_store::ObservedModelStats;

    let mut prefs = Preferences::of(&AppConfig::default());
    prefs.observed_models.insert(
        "claude/claude-opus-5-5".to_owned(),
        ObservedModelStats {
            provider: ProviderKind::Claude,
            model: "claude-opus-5-5".to_owned(),
            sessions: 1,
            turns: 10,
            compactions: 0,
            total_usage: TokenUsage::default(),
            total_reported_cost_usd: 0.0,
            max_context_tokens: 83_501,
            observed_context_window: Some(200_000),
            avg_cache_hit_percent: None,
            last_seen: None,
        },
    );
    let mut state = SettingsState::default();
    state.open();
    state.show(prefs);
    go_tab(&mut state, Tab::Autocompact);
    shows(
        &state,
        &["200k window", "from logs", "Need 3 more clean sessions"],
    );
}

#[test]
fn autocompact_tab_lists_observed_and_provider_wildcard_models_in_selector() {
    use toly_core::{ProviderKind, TokenUsage};
    use toly_store::ObservedModelStats;

    let mut prefs = Preferences::of(&AppConfig::default());
    prefs.observed_models.insert(
        "codex/gpt-5.4".to_owned(),
        ObservedModelStats {
            provider: ProviderKind::Codex,
            model: "gpt-5.4".to_owned(),
            sessions: 1,
            turns: 3,
            compactions: 0,
            total_usage: TokenUsage::default(),
            total_reported_cost_usd: 0.0,
            max_context_tokens: 120_000,
            observed_context_window: Some(400_000),
            avg_cache_hit_percent: None,
            last_seen: None,
        },
    );
    let mut state = SettingsState::default();
    state.open();
    state.show(prefs);
    go_tab(&mut state, Tab::Autocompact);
    let select_idx = Tab::Autocompact
        .lines(state.preferences.as_ref())
        .iter()
        .position(|s| *s == Setting::ModelSelect)
        .expect("ModelSelect");
    for _ in 0..select_idx {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    shows(&state, &["◀ [", "claude/claude-opus-5-5"]);
    // Cycle to the observed codex model and verify wildcard entries are reachable too.
    let mut saw_observed = false;
    for _ in 0..30 {
        press(&mut state, KeyCode::Right);
        if screen(&state).contains("codex/gpt-5.4") {
            saw_observed = true;
            break;
        }
    }
    assert!(
        saw_observed,
        "expected codex/gpt-5.4 in locked model selector"
    );
    press(&mut state, KeyCode::Esc);
    press(&mut state, KeyCode::Enter);
    press(&mut state, KeyCode::Left);
    shows(&state, &["◀ [", "opencode/*"]);
}

#[test]
fn advanced_tab_edits_account_override_and_remaining_model_fields() {
    use toly_core::{
        AccountConfig, AccountId, AutocompactMode, ModelProfileOverride, ProviderKind,
    };

    let account_id: AccountId = "claude-work".parse().expect("account id");
    let mut config = AppConfig {
        accounts: vec![AccountConfig::new(
            account_id.clone(),
            ProviderKind::Claude,
            "Claude Work".parse().expect("label"),
        )],
        ..AppConfig::default()
    };
    config.autocompact.models.insert(
        "claude/claude-opus-5-5".to_owned(),
        ModelProfileOverride {
            output_usd_per_mtok: Some(12.50),
            ..ModelProfileOverride::default()
        },
    );

    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&config));
    go_tab(&mut state, Tab::Advanced);

    let lines = state.visible_settings();
    let acc_idx = lines
        .iter()
        .position(|s| matches!(s, Setting::AutocompactAccount(0)))
        .expect("AutocompactAccount");
    for _ in 0..acc_idx {
        press(&mut state, KeyCode::Down);
    }
    shows(&state, &["▸ claude-work ‹ default ›"]);
    // Lock and cycle: default -> native -> observe.
    let SettingsEffect::Save(c1) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected native save");
    };
    c1.apply(&mut config);
    state.show(Preferences::of(&config));
    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected account override save");
    };
    assert_eq!(
        change,
        PreferenceChange::AutocompactAccount(account_id.clone(), Some(AutocompactMode::Observe))
    );
    change.apply(&mut config);
    assert_eq!(
        config.autocompact.accounts.get(&account_id).copied(),
        Some(AutocompactMode::Observe)
    );

    let long_in_idx = lines
        .iter()
        .position(|s| *s == Setting::ModelLongContextInputMult)
        .expect("ModelLongContextInputMult");
    for _ in acc_idx..long_in_idx {
        press(&mut state, KeyCode::Down);
    }
    shows(&state, &["▸ Long-ctx in mult ‹ default (1.0x) ›"]);

    let output_usd_idx = lines
        .iter()
        .position(|s| *s == Setting::ModelOutputUsd)
        .expect("ModelOutputUsd");
    for _ in long_in_idx..output_usd_idx {
        press(&mut state, KeyCode::Down);
    }
    shows(
        &state,
        &[
            "Long-ctx out mult ‹ default (1.0x) ›",
            "▸ Output $/MTok ‹ $12.50/M ›",
        ],
    );

    let key = "claude/claude-opus-5-5".to_owned();
    PreferenceChange::ModelLongContextInputMult(key.clone(), Some(2.0)).apply(&mut config);
    PreferenceChange::ModelLongContextOutputMult(key.clone(), Some(1.5)).apply(&mut config);
    PreferenceChange::ModelOutputUsd(key.clone(), Some(15.0)).apply(&mut config);
    let ovr = config.autocompact.models.get(&key).expect("override");
    assert_eq!(ovr.long_context_input_mult, Some(2.0));
    assert_eq!(ovr.long_context_output_mult, Some(1.5));
    assert_eq!(ovr.output_usd_per_mtok, Some(15.0));

    PreferenceChange::ModelLongContextInputMult(key.clone(), None).apply(&mut config);
    PreferenceChange::ModelLongContextOutputMult(key.clone(), None).apply(&mut config);
    PreferenceChange::ModelOutputUsd(key.clone(), None).apply(&mut config);
    assert!(!config.autocompact.models.contains_key(&key));
}

#[test]
fn settings_autocompact_tab_keeps_cursor_and_hint_visible_on_every_row_across_viewports() {
    use toly_core::{AccountConfig, AccountId, ProviderKind};

    let account_id: AccountId = "claude-enterprise-prod".parse().expect("id");
    let config = AppConfig {
        accounts: vec![AccountConfig::new(
            account_id,
            ProviderKind::Claude,
            "Enterprise".parse().expect("label"),
        )],
        ..AppConfig::default()
    };
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&config));
    go_tab(&mut state, Tab::Autocompact);

    let total_lines = state.visible_settings().len();
    let theme = Theme::default();
    for _ in 0..total_lines {
        let setting = state.visible_settings()[state.line];
        let label = if setting == Setting::AutocompactActionsRow {
            "Calibrate".to_owned()
        } else {
            setting.name(state.preferences.as_ref())
        };
        for &(w, h) in &crate::tui::testing::VIEWPORTS {
            assert_settings_frame(w, h, &["▸ ", label.trim()], &state, &theme);
        }
        press(&mut state, KeyCode::Down);
    }
}

proptest::proptest! {
    #[test]
    fn settings_screen_invariants_hold_for_arbitrary_keys_and_sizes(
        actions in proptest::collection::vec(0u8..10, 1..40),
        width in 80u16..140,
        height in 24u16..42,
    ) {
        use toly_core::{AccountConfig, AccountId, ProviderKind};

        let acc: AccountId = "codex-staging".parse().expect("id");
        let config = AppConfig {
            accounts: vec![AccountConfig::new(
                acc,
                ProviderKind::Codex,
                "Staging".parse().expect("label"),
            )],
            ..AppConfig::default()
        };
        let mut state = SettingsState::default();
        state.open();
        state.show(Preferences::of(&config));

        for op in actions {
            let key = match op {
                0 => KeyCode::Tab,
                1 => KeyCode::BackTab,
                2 => KeyCode::Down,
                3 => KeyCode::Up,
                4 => KeyCode::Left,
                5 => KeyCode::Right,
                6 => KeyCode::Char(' '),
                7 => KeyCode::Enter,
                8 => KeyCode::Esc,
                _ => KeyCode::Char('?'),
            };
            let effect = press(&mut state, key);
            if let SettingsEffect::Save(change) = effect {
                let mut updated = config.clone();
                change.apply(&mut updated);
                state.show(Preferences::of(&updated));
            }
        }

        let theme = Theme::default();
        let expected_marker = match &state.overlay {
            SettingsOverlay::Help => "Everywhere",
            SettingsOverlay::CalibrationInline(_) => "CALIBRATE (",
            SettingsOverlay::UpdateConfirm { .. } => "Update to",
            SettingsOverlay::PrivacyInfo => "What quota telemetry sends",
            SettingsOverlay::Locked(_) | SettingsOverlay::ToolInput { .. } => "Esc Cancel",
            SettingsOverlay::None => "Esc Back",
        };
        let text = assert_settings_frame(width, height, &[expected_marker], &state, &theme);
        if matches!(state.overlay, SettingsOverlay::None) && state.pane == SettingsPane::Items {
            let current = state.visible_settings()[state.line];
            let label = match current {
                Setting::AutocompactActionsRow => "Calibrate".to_owned(),
                Setting::PrivacyActionsRow => "View what is sent".to_owned(),
                Setting::StatuslineProvidersRow => "opencode".to_owned(),
                Setting::UpdatesActionsRow => "toly v".to_owned(),
                Setting::ProviderUpdatesRow => "Update all".to_owned(),
                Setting::BackgroundTimerRow => "timer".to_owned(),
                Setting::BackgroundShellRow => "wrappers".to_owned(),
                Setting::RoutingOpenRow => "Open Routing".to_owned(),
                other => other.name(state.preferences.as_ref()),
            };
            proptest::prop_assert!(
                text.contains(label.trim()),
                "missing `{}` in:\n{text}",
                label.trim()
            );
        }
    }
}

#[test]
fn autocompact_preset_saves_and_calibrate_button_emits_effect() {
    let mut config = AppConfig::default();
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&config));
    go_tab(&mut state, Tab::Autocompact);

    // Move to preset -> lock, cycle right to Focus, save.
    press(&mut state, KeyCode::Down);
    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected preset save");
    };
    assert_eq!(
        change,
        PreferenceChange::AutocompactPreset(toly_core::AutocompactPreset::Focus)
    );
    change.apply(&mut config);
    assert_eq!(
        config.autocompact.preset,
        toly_core::AutocompactPreset::Focus
    );

    // Move to actions button row (index 5) and open inline [ Calibrate ] diff.
    state.show(Preferences::of(&config));
    for _ in 0..4 {
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    assert!(matches!(
        state.overlay,
        SettingsOverlay::CalibrationInline(_)
    ));
    shows(&state, &["CALIBRATE (focus)", "[ Save ]", "[ Discard ]"]);
    // Default focus is Discard (index 1); Enter on Discard saves nothing.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    assert!(matches!(state.overlay, SettingsOverlay::None));

    // Re-open, switch to Save, and confirm.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    press(&mut state, KeyCode::Left);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::CalibrateAutocompact(toly_core::AutocompactPreset::Focus)
    );
}

#[test]
fn autocompact_calibration_schedule_and_model_mode_save_and_clear_auto_calibrated() {
    use toly_core::{AutocompactMode, ModelProfileOverride};
    use toly_store::{CalibrationInterval, CalibrationType};

    let mut config = AppConfig::default();
    config.autocompact.models.insert(
        "claude/claude-opus-5-5".to_owned(),
        ModelProfileOverride {
            mode: Some(AutocompactMode::Observe),
            auto_calibrated: true,
            ..ModelProfileOverride::default()
        },
    );
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&config));
    go_tab(&mut state, Tab::Autocompact);

    // Move to `Calibration` (row 2) -> lock, cycle right to `periodic`, save.
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down);
    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected calibration type save");
    };
    assert_eq!(
        change,
        PreferenceChange::AutocompactCalibrationType(CalibrationType::Periodic)
    );
    change.apply(&mut config);
    assert_eq!(
        config.autocompact.calibration_type,
        CalibrationType::Periodic
    );

    // Move to `Calibration interval` (row 3) -> lock, cycle left twice to `24h` (7d -> 3d -> 24h).
    state.show(Preferences::of(&config));
    press(&mut state, KeyCode::Down);
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    assert_eq!(press(&mut state, KeyCode::Left), SettingsEffect::None);
    assert_eq!(press(&mut state, KeyCode::Left), SettingsEffect::None);
    let SettingsEffect::Save(change) = press(&mut state, KeyCode::Enter) else {
        panic!("expected calibration interval save");
    };
    assert_eq!(
        change,
        PreferenceChange::AutocompactCalibrationInterval(CalibrationInterval::ONE_DAY)
    );
    change.apply(&mut config);
    assert_eq!(
        config.autocompact.calibration_interval,
        CalibrationInterval::ONE_DAY
    );

    // Manual model mode change clears `auto_calibrated` so scheduled runs preserve it.
    let model_change = PreferenceChange::ModelMode(
        "claude/claude-opus-5-5".to_owned(),
        Some(AutocompactMode::Adaptive),
    );
    model_change.apply(&mut config);
    let ovr = config
        .autocompact
        .models
        .get("claude/claude-opus-5-5")
        .expect("model override");
    assert_eq!(ovr.mode, Some(AutocompactMode::Adaptive));
    assert!(!ovr.auto_calibrated);
}

#[test]
fn autocompact_calibration_table_and_real_data_preview_render_observed_rates() {
    use toly_core::{
        AutocompactPreset, CalibrationConfidence, CalibrationRecommendation,
        CounterfactualReplayResult, EmpiricalModelMetrics, ModelCalibrationReport, ProviderKind,
        default_model_profile,
    };

    let mut config = AppConfig::default();
    config.autocompact.mode = toly_core::AutocompactMode::Adaptive;
    let report = ModelCalibrationReport {
        model_key: "claude/claude-opus-5-5".to_owned(),
        provider: ProviderKind::Claude,
        model: "claude-opus-5-5".to_owned(),
        preset: AutocompactPreset::Balanced,
        confidence: CalibrationConfidence::High,
        recommendation: CalibrationRecommendation::Adaptive {
            warm_trigger_tokens: 92_000,
            cold_trigger_tokens: 64_000,
        },
        metrics: EmpiricalModelMetrics {
            clean_sessions: 8,
            clean_turns: 160,
            observed_compactions: 4,
            quota_burn_samples: 6,
            observed_context_window: Some(1_000_000),
            l0_median_tokens: Some(14_000),
            l_post_median_tokens: Some(22_000),
            effective_floor_tokens: 22_000,
            static_overhead_tokens: Some(12_000),
            growth_per_turn_median: 4_200.0,
            avg_output_tokens: 800.0,
            cold_miss_rate: 0.15,
            empirical_ttl_secs: Some(3_600),
            rebuild_fraction: 0.25,
            reread_surge_tokens: 3_000.0,
            summary_output_tokens: 1_500.0,
            quota_pct_per_mtok_eq: Some(1.2),
            effective_read_weight: 0.1,
            effective_write_weight: 1.25,
            effective_output_weight: 5.0,
            weights_refined_from_quota: true,
        },
        replay: CounterfactualReplayResult {
            replayed_sessions: 8,
            replayed_turns: 160,
            baseline_eq_tokens: 1_000_000.0,
            calibrated_eq_tokens: 850_000.0,
            savings_pct: 15.0,
            estimated_quota_pct_saved: Some(0.18),
            simulated_compactions: 3,
            dead_compactions: 0,
            avg_turns_per_cycle: 18.0,
        },
        base_profile: default_model_profile(ProviderKind::Claude, Some("claude-opus-5-5")),
        calibrated_override: None,
    };

    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&config).with_calibration_reports(vec![report.clone()]));
    go_tab(&mut state, Tab::Autocompact);

    let theme = Theme::default();
    for (w, h, min_y_rows) in [(160, 50, 8), (120, 36, 5), (80, 24, 1)] {
        let heading = if w >= 160 {
            "floor 22k, growth 4.2k/turn"
        } else {
            "22k+4.2k/t"
        };
        let drawn = assert_settings_frame(
            w,
            h,
            &[
                "$/turn",
                heading,
                "compact here ▲ ~92k, saves ~15%",
                "250k",
                "1000k",
            ],
            &state,
            &theme,
        );
        assert!(
            drawn.matches('┤').count() >= min_y_rows,
            "expected >= {min_y_rows} Y-axis plot rows at {w}x{h}:\n{drawn}"
        );
        assert!(
            drawn.contains('└'),
            "missing X-axis corner at {w}x{h}:\n{drawn}"
        );
    }
    assert_native_optimal_chart_marks_native_trigger(&config, report, &theme);
}

fn assert_native_optimal_chart_marks_native_trigger(
    config: &AppConfig,
    mut native_report: toly_core::ModelCalibrationReport,
    theme: &Theme,
) {
    native_report.metrics.observed_context_window = Some(200_000);
    native_report.recommendation = toly_core::CalibrationRecommendation::KeepNative {
        reason: toly_core::KeepNativeReason::MarginalSavings,
    };
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(config).with_calibration_reports(vec![native_report]));
    go_tab(&mut state, Tab::Autocompact);
    let native_drawn = assert_settings_frame(
        100,
        30,
        &[
            "native ▲ ~184k, native optimal",
            "50k",
            "100k",
            "150k",
            "200k",
        ],
        &state,
        theme,
    );
    assert!(!native_drawn.contains("context200k"), "{native_drawn}");
}

#[test]
#[allow(clippy::too_many_lines)]
fn calibration_inline_diff_explains_consequences_and_preserves_manual_overrides() {
    use toly_core::{
        AutocompactMode, AutocompactPreset, CalibrationConfidence, CalibrationRecommendation,
        CounterfactualReplayResult, EmpiricalModelMetrics, ModelCalibrationReport,
        ModelProfileOverride, ProviderKind, default_model_profile,
    };

    let mut config = AppConfig::default();
    config.autocompact.models.insert(
        "codex/gpt-5.3-codex".to_owned(),
        ModelProfileOverride {
            mode: Some(AutocompactMode::Observe),
            auto_calibrated: false,
            ..ModelProfileOverride::default()
        },
    );
    let make_report =
        |key: &str, provider: ProviderKind, model: &str, conf: CalibrationConfidence| {
            ModelCalibrationReport {
                model_key: key.to_owned(),
                provider,
                model: model.to_owned(),
                preset: AutocompactPreset::Balanced,
                confidence: conf,
                recommendation: CalibrationRecommendation::Adaptive {
                    warm_trigger_tokens: 90_000,
                    cold_trigger_tokens: 60_000,
                },
                metrics: EmpiricalModelMetrics {
                    clean_sessions: 4,
                    clean_turns: 80,
                    observed_compactions: 2,
                    quota_burn_samples: 3,
                    observed_context_window: Some(200_000),
                    l0_median_tokens: Some(15_000),
                    l_post_median_tokens: Some(20_000),
                    effective_floor_tokens: 20_000,
                    static_overhead_tokens: Some(10_000),
                    growth_per_turn_median: 3_500.0,
                    avg_output_tokens: 700.0,
                    cold_miss_rate: 0.1,
                    empirical_ttl_secs: Some(300),
                    rebuild_fraction: 0.25,
                    reread_surge_tokens: 2_000.0,
                    summary_output_tokens: 1_200.0,
                    quota_pct_per_mtok_eq: Some(1.0),
                    effective_read_weight: 0.1,
                    effective_write_weight: 1.25,
                    effective_output_weight: 5.0,
                    weights_refined_from_quota: true,
                },
                replay: CounterfactualReplayResult {
                    replayed_sessions: 4,
                    replayed_turns: 80,
                    baseline_eq_tokens: 500_000.0,
                    calibrated_eq_tokens: 430_000.0,
                    savings_pct: 14.0,
                    estimated_quota_pct_saved: Some(0.1),
                    simulated_compactions: 2,
                    dead_compactions: 0,
                    avg_turns_per_cycle: 20.0,
                },
                base_profile: default_model_profile(provider, Some(model)),
                calibrated_override: Some(ModelProfileOverride {
                    warm_trigger_tokens: Some(90_000),
                    cold_trigger_tokens: Some(60_000),
                    auto_calibrated: true,
                    ..ModelProfileOverride::default()
                }),
            }
        };
    let reports = vec![
        make_report(
            "claude/claude-opus-5-5",
            ProviderKind::Claude,
            "claude-opus-5-5",
            CalibrationConfidence::High,
        ),
        make_report(
            "codex/gpt-5.3-codex",
            ProviderKind::Codex,
            "gpt-5.3-codex",
            CalibrationConfidence::Medium,
        ),
    ];

    let prefs = Preferences::of(&config).with_calibration_reports(reports);
    let consequences = prefs.preview_calibration();
    assert_eq!(consequences.outcome.adaptive_models_applied, 1);
    assert_eq!(consequences.outcome.manual_overrides_preserved, 1);
    assert!(consequences.rows[0].summary.contains("-> adaptive"));
    assert!(consequences.rows[1].preserved_manual);

    let mut state = SettingsState::default();
    state.open();
    state.show(prefs);
    go_tab(&mut state, Tab::Autocompact);
    let actions_idx = state
        .visible_settings()
        .iter()
        .position(|s| *s == Setting::AutocompactActionsRow)
        .expect("AutocompactActionsRow");
    for _ in 0..actions_idx {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    let theme = Theme::default();
    assert_settings_frame(
        110,
        30,
        &[
            "CALIBRATE (balanced)",
            "1 adaptive, 0 native, 0 cleared, 1 manual kept",
            "claude/claude-opus-5-5",
            "inherit → adaptive (warm 90k / cold 60k)",
            "codex/gpt-5.3-codex",
            "manual override preserved",
        ],
        &state,
        &theme,
    );
}

proptest::proptest! {
    #[test]
    fn settings_autocompact_and_calibration_preview_invariants_hold(
        actions in proptest::collection::vec(0u8..12, 1..40),
        model_count in 0usize..8,
        manual_mask in 0u8..=255u8,
        width in 80u16..140,
        height in 24u16..42,
    ) {
        use toly_core::{
            AutocompactMode, AutocompactPreset, CalibrationConfidence, CalibrationRecommendation,
            CounterfactualReplayResult, EmpiricalModelMetrics, ModelCalibrationReport,
            ModelProfileOverride, ProviderKind, default_model_profile,
        };

        let mut config = AppConfig::default();
        let mut reports = Vec::new();
        for idx in 0..model_count {
            let key = format!("claude/model-{idx}");
            if (manual_mask >> idx) & 1 == 1 {
                config.autocompact.models.insert(
                    key.clone(),
                    ModelProfileOverride {
                        mode: Some(AutocompactMode::Observe),
                        auto_calibrated: false,
                        ..ModelProfileOverride::default()
                    },
                );
            }
            let conf = match idx % 3 {
                0 => CalibrationConfidence::High,
                1 => CalibrationConfidence::Medium,
                _ => CalibrationConfidence::Low,
            };
            reports.push(ModelCalibrationReport {
                model_key: key,
                provider: ProviderKind::Claude,
                model: format!("model-{idx}"),
                preset: AutocompactPreset::Balanced,
                confidence: conf,
                recommendation: CalibrationRecommendation::Adaptive {
                    warm_trigger_tokens: 80_000,
                    cold_trigger_tokens: 55_000,
                },
                metrics: EmpiricalModelMetrics {
                    clean_sessions: 3,
                    clean_turns: 40,
                    observed_compactions: 1,
                    quota_burn_samples: 2,
                    observed_context_window: Some(200_000),
                    l0_median_tokens: Some(12_000),
                    l_post_median_tokens: Some(18_000),
                    effective_floor_tokens: 18_000,
                    static_overhead_tokens: Some(8_000),
                    growth_per_turn_median: 3_000.0,
                    avg_output_tokens: 600.0,
                    cold_miss_rate: 0.1,
                    empirical_ttl_secs: Some(300),
                    rebuild_fraction: 0.2,
                    reread_surge_tokens: 1_500.0,
                    summary_output_tokens: 1_000.0,
                    quota_pct_per_mtok_eq: Some(1.0),
                    effective_read_weight: 0.1,
                    effective_write_weight: 1.25,
                    effective_output_weight: 5.0,
                    weights_refined_from_quota: true,
                },
                replay: CounterfactualReplayResult {
                    replayed_sessions: 3,
                    replayed_turns: 40,
                    baseline_eq_tokens: 300_000.0,
                    calibrated_eq_tokens: 260_000.0,
                    savings_pct: 13.0,
                    estimated_quota_pct_saved: Some(0.08),
                    simulated_compactions: 1,
                    dead_compactions: 0,
                    avg_turns_per_cycle: 18.0,
                },
                base_profile: default_model_profile(ProviderKind::Claude, None),
                calibrated_override: Some(ModelProfileOverride {
                    warm_trigger_tokens: Some(80_000),
                    cold_trigger_tokens: Some(55_000),
                    auto_calibrated: true,
                    ..ModelProfileOverride::default()
                }),
            });
        }

        let prefs = Preferences::of(&config).with_calibration_reports(reports);
        let expected_manual = (0..model_count)
            .filter(|idx| (manual_mask >> idx) & 1 == 1)
            .count();
        let preview = prefs.preview_calibration();
        assert_eq!(preview.outcome.manual_overrides_preserved, expected_manual);

        let mut state = SettingsState::default();
        state.open();
        state.show(prefs);
        // Jump to Autocompact tab.
        state.tab = Tab::Autocompact;

        let theme = Theme::default();
        for op in actions {
            let key = match op {
                0 => KeyCode::Down,
                1 => KeyCode::Up,
                2 => KeyCode::Tab,
                3 => KeyCode::BackTab,
                4 => KeyCode::Enter,
                5 => KeyCode::Esc,
                6 => KeyCode::Left,
                7 => KeyCode::Right,
                8 => KeyCode::PageDown,
                9 => KeyCode::PageUp,
                10 => KeyCode::Char('?'),
                _ => KeyCode::Char('3'),
            };
            let _ = press(&mut state, key);
            let _ = assert_settings_frame(width, height, &["Esc"], &state, &theme);
        }
    }
}

#[test]
fn autocompact_hint_shows_only_selected_mode_description() {
    let mut cfg = AppConfig::default();
    cfg.autocompact.mode = AutocompactMode::Observe;
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&cfg));
    go_tab(&mut state, Tab::Autocompact);
    let shown = screen_at(&state, 120, 40);
    assert!(
        shown.contains("Track context and advise when compaction pays off."),
        "{shown}"
    );
    assert!(!shown.contains("native ="), "{shown}");
    assert!(
        !shown.contains("Auto-tune compaction thresholds"),
        "{shown}"
    );
}

#[test]
fn update_channel_toggles_between_stable_and_preview() {
    let mut config = AppConfig::default();
    let mut state = opened();
    go_tab(&mut state, Tab::Updates);
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down);
    let wide = screen_at(&state, 120, 40);
    for needle in ["▸ Release channel ‹ stable ›", "rolling", "develop"] {
        assert!(wide.contains(needle), "missing `{needle}` in:\n{wide}");
    }

    let SettingsEffect::Save(change) = lock_step_save(&mut state, KeyCode::Right) else {
        panic!("expected update channel save");
    };
    assert_eq!(
        change,
        PreferenceChange::UpdateChannel(toly_store::UpdateChannel::Preview)
    );
    change.apply(&mut config);
    assert_eq!(config.update_channel, toly_store::UpdateChannel::Preview);
}

#[test]
fn nothing_is_looked_for_until_asked_and_only_once_at_a_time() {
    let mut state = opened();
    go_tab(&mut state, Tab::Updates);
    shows(&state, &["not checked yet", "[ Check now ]"]);

    // First Enter asks to check for releases and switches to Checking...
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::CheckRelease
    );
    shows(&state, &["checking releases...", "[ Checking... ]"]);

    // Pressing Enter again while a check is in flight does not start a second check.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
}

#[test]
fn updating_is_offered_only_for_a_newer_release() {
    let mut state = opened();
    go_tab(&mut state, Tab::Updates);

    state.set_release_result(Ok(crate::ops::release::ReleaseCheck {
        latest: format!("v{}", env!("CARGO_PKG_VERSION")),
        is_newer: false,
    }));
    let up_to_date = screen(&state);
    assert!(up_to_date.contains("up to date"), "{up_to_date}");
    assert!(up_to_date.contains("[ Check now ]"), "{up_to_date}");
    assert!(!up_to_date.contains("Install v"), "{up_to_date}");

    state.set_release_result(Ok(crate::ops::release::ReleaseCheck {
        latest: "v9.0.0".to_owned(),
        is_newer: true,
    }));
    shows(&state, &["v9.0.0 available", "[ Install v9.0.0 ]"]);
}

#[test]
fn an_update_starts_on_cancel_and_installs_the_release_that_was_shown() {
    let mut state = opened();
    go_tab(&mut state, Tab::Updates);
    state.set_release_result(Ok(crate::ops::release::ReleaseCheck {
        latest: "v9.2.0".to_owned(),
        is_newer: true,
    }));

    // Enter on [ Install v9.2.0 ] opens inline confirmation starting on Cancel.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    shows(
        &state,
        &["Update to v9.2.0?", "[ ▸ Cancel ]", "[ Install v9.2.0 ]"],
    );

    // Enter immediately cancels without updating.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    assert!(matches!(state.overlay, SettingsOverlay::None));

    // Re-open, move to Install, and confirm: installs the exact tag that was shown.
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    press(&mut state, KeyCode::Right);
    shows(
        &state,
        &["Update to v9.2.0?", "[ Cancel ]", "[ ▸ Install v9.2.0 ]"],
    );
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::UpdateToly("v9.2.0".to_owned())
    );
}

#[test]
fn provider_cli_updates_lists_updatable_and_package_manager_agents() {
    use crate::ops::providers::ProviderUpdateTarget;
    use std::path::PathBuf;
    use toly_core::ProviderKind;

    let mut state = opened();
    state.set_provider_targets(vec![
        ProviderUpdateTarget {
            provider: ProviderKind::Claude,
            binary_path: PathBuf::from("/usr/local/bin/claude"),
            update_args: Some(vec!["update".to_owned()]),
        },
        ProviderUpdateTarget {
            provider: ProviderKind::Codex,
            binary_path: PathBuf::from("/usr/local/bin/codex"),
            update_args: None,
        },
    ]);
    go_tab(&mut state, Tab::Updates);
    shows(
        &state,
        &[
            "claude /usr/local/bin/claude update",
            "codex package manager / manual",
            "[ Update all ]",
        ],
    );

    // Row 3 is ProviderUpdatesRow; Enter triggers UpdateProviders.
    for _ in 0..3 {
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::UpdateProviders
    );
}

#[test]
fn background_tab_configures_timer_interval_and_shell_integrations() {
    use crate::minutes::Minutes;
    use crate::ops::setup::{SetupOperation, SetupStatus, TimerState};

    let mut state = opened();
    state.set_setup_status(SetupStatus {
        systemd_installed: true,
        systemd_interval: Some(Minutes::declared(15)),
        timer_state: TimerState::Active,
        shell_installed: vec![],
        completion_installed: vec![],
    });
    go_tab(&mut state, Tab::Background);
    shows(
        &state,
        &[
            "Timer: active (every 15 min)",
            "▸ Timer interval ‹ 15m ›",
            "[ Install timer (15m) ] [ Enable timer ]",
            "[ Install wrappers ] [ Install completion ]",
        ],
    );

    // Lock Timer interval, step right from 15m -> 30m, and save.
    press(&mut state, KeyCode::Enter);
    press(&mut state, KeyCode::Right);
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    shows(&state, &["Timer interval ‹ 30m ›", "Install timer (30m)"]);

    // Move to BackgroundTimerRow -> Install timer (30m), then Enable timer.
    press(&mut state, KeyCode::Down);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::ApplySetup(SetupOperation::InstallTimer(Minutes::declared(30)))
    );
    press(&mut state, KeyCode::Right);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::ApplySetup(SetupOperation::EnableTimer)
    );

    // Move to BackgroundShellRow -> Install wrappers, then Install completion.
    press(&mut state, KeyCode::Down);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::ApplySetup(SetupOperation::InstallShell)
    );
    press(&mut state, KeyCode::Right);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::ApplySetup(SetupOperation::InstallCompletion)
    );
}

fn tools_view() -> ToolsView {
    use crate::ops::tools::ToolRow;
    ToolsView {
        providers: vec![ProviderKind::Claude, ProviderKind::Codex],
        servers: vec![ToolRow {
            name: "mem".to_owned(),
            cells: vec![ToolCell::On, ToolCell::Off],
        }],
        skills: vec![ToolRow {
            name: "pdf".to_owned(),
            cells: vec![ToolCell::Off, ToolCell::Own],
        }],
    }
}

/// #201 phase 4: the Tools category lists servers and skills with a checkbox per CLI.
#[test]
fn tools_shows_servers_and_skills_with_a_checkbox_per_cli() {
    let mut state = opened();
    state.set_tools(tools_view());
    go_tab(&mut state, Tab::Tools);
    shows(
        &state,
        &[
            "[ Add server… ] [ Add skill… ] [ Sync profiles ]",
            "MCP SERVERS claude codex",
            "mem ● ○",
            "SKILLS claude codex",
            "pdf ○ own",
        ],
    );
}

#[test]
fn tools_toggles_the_cli_under_the_cursor() {
    let mut state = opened();
    state.set_tools(tools_view());
    go_tab(&mut state, Tab::Tools);
    press(&mut state, KeyCode::Down);
    assert_eq!(
        press(&mut state, KeyCode::Char(' ')),
        SettingsEffect::Tool(ToolChange::Toggle {
            kind: ToolKind::Server,
            name: "mem".to_owned(),
            provider: ProviderKind::Claude,
            on: false,
        })
    );
    press(&mut state, KeyCode::Right);
    press(&mut state, KeyCode::Right);
    assert_eq!(state.sub_cursor, 1, "stops at the last CLI");
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::Tool(ToolChange::Toggle {
            kind: ToolKind::Server,
            name: "mem".to_owned(),
            provider: ProviderKind::Codex,
            on: true,
        })
    );
    // The CLI's own skill is left alone, and says so.
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Right);
    assert_eq!(press(&mut state, KeyCode::Char(' ')), SettingsEffect::None);
    shows(&state, &["codex has its own 'pdf'; toly leaves it alone."]);
}

#[test]
fn tools_add_takes_typed_words_and_sync_runs_at_once() {
    let mut state = opened();
    state.set_tools(ToolsView::default());
    go_tab(&mut state, Tab::Tools);
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    for ch in "mem -- npx 'a b'".chars() {
        press(&mut state, KeyCode::Char(ch));
    }
    shows(&state, &["toly mcp add mem -- npx 'a b'"]);
    // `q` is typed, not quitting, while the words are being written.
    assert_eq!(press(&mut state, KeyCode::Char('q')), SettingsEffect::None);
    press(&mut state, KeyCode::Backspace);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::Tool(ToolChange::Add {
            kind: ToolKind::Server,
            words: "mem -- npx 'a b'".to_owned(),
        })
    );
    press(&mut state, KeyCode::Right);
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    shows(&state, &["toly skill add"]);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    assert!(matches!(state.overlay, SettingsOverlay::None));
    press(&mut state, KeyCode::Right);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::Tool(ToolChange::Sync)
    );
}

#[test]
fn tools_without_accounts_or_entries_says_why_it_is_empty() {
    let mut state = opened();
    state.set_tools(ToolsView::default());
    go_tab(&mut state, Tab::Tools);
    shows(&state, &["Add an account first"]);
    state.set_tools(ToolsView {
        providers: vec![ProviderKind::Claude],
        ..ToolsView::default()
    });
    shows(&state, &["No MCP servers in your home's files"]);
}

#[test]
fn settings_index_snapshots_match_prototype() {
    use crate::tui::testing::{ColorCapability, RenderedFrame, SELECTION_MARKER, Viewport};

    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&AppConfig::default()));
    let theme = Theme::default();

    for (viewport, golden) in [
        (Viewport::COMPACT, "settings-index-80x24"),
        (Viewport::LAPTOP, "settings-index-120x40"),
        (Viewport::FULL_SCREEN, "settings-index-200x55"),
    ] {
        let frame = RenderedFrame::draw(viewport, |frame| {
            SettingsFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        frame.assert_bounds();
        frame.assert_color_capability(ColorCapability::TrueColor);
        frame.assert_unique_marker(SELECTION_MARKER);
        let text = frame.text();
        assert!(
            !text.contains("Preferences"),
            "no Preferences heading:\n{text}"
        );
        assert!(!text.contains("1 Home"), "no top tab bar:\n{text}");
        assert!(!text.contains('\u{00b7}'), "no middot:\n{text}");
        let rows = frame.rows();
        assert!(
            rows[1].contains("▸ Interface"),
            "categories must start on first body row at {viewport}:\n{text}"
        );
        if viewport != Viewport::COMPACT {
            assert!(
                text.contains("Theme") && text.contains("auto"),
                "selected category values missing beside index at {viewport}:\n{text}"
            );
            assert!(
                rows[1].contains("Theme"),
                "preview must start on first body row without repeated title at {viewport}:\n{text}"
            );
            assert!(
                !text.contains("Appearance and input in the dashboard"),
                "index preview must not repeat category description:\n{text}"
            );
            assert!(text.contains("Doctor"), "Doctor link missing:\n{text}");
        }
        frame.assert_snapshot(golden);
    }
}

#[test]
fn settings_category_snapshots_match_prototype() {
    use crate::tui::testing::{RenderedFrame, SELECTION_MARKER, Viewport};

    let mut state = opened();
    let theme = Theme::default();
    for (viewport, golden) in [
        (Viewport::COMPACT, "settings-interface-80x24"),
        (Viewport::LAPTOP, "settings-interface-120x40"),
    ] {
        let frame = RenderedFrame::draw(viewport, |frame| {
            SettingsFrame {
                state: &state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        frame.assert_bounds();
        frame.assert_unique_marker(SELECTION_MARKER);
        let text = frame.text();
        assert!(!text.contains("APPEARANCE"), "no group heading:\n{text}");
        assert!(!text.contains("Settings /"), "no title heading:\n{text}");
        assert!(!text.contains('\u{00b7}'), "no middot:\n{text}");
        assert!(
            frame.rows()[1].contains("▸ Theme"),
            "fields must start on first body row at {viewport}:\n{text}"
        );
        frame.assert_snapshot(golden);
    }

    go_tab(&mut state, Tab::Statusline);
    let sl_frame = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        SettingsFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    });
    assert!(!sl_frame.text().contains("GENERAL"), "no group heading");
    assert!(!sl_frame.text().contains('\u{00b7}'), "no middot");
    sl_frame.assert_snapshot("settings-statusline-120x40");

    state.set_tools(tools_view());
    go_tab(&mut state, Tab::Tools);
    let tools_frame = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        SettingsFrame {
            state: &state,
            theme: &theme,
        }
        .render(frame, frame.area());
    });
    assert!(!tools_frame.text().contains('\u{00b7}'), "no middot");
    tools_frame.assert_snapshot("settings-tools-120x40");
}

#[test]
fn arrow_right_opens_category_and_arrow_left_returns_to_index() {
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&AppConfig::default()));
    assert_eq!(state.pane, SettingsPane::Categories);

    // → opens Interface category; ← returns to index.
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Items);
    assert_eq!(state.tab, Tab::Interface);
    assert_eq!(press(&mut state, KeyCode::Left), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Categories);

    // Navigating to Routing and pressing → opens Routing directly.
    for _ in 0..4 {
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(state.tab, Tab::Routing);
    assert_eq!(
        press(&mut state, KeyCode::Right),
        SettingsEffect::OpenRouting
    );

    // Navigating to the end (Doctor) and pressing → or Enter opens Doctor.
    for _ in 0..7 {
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(
        press(&mut state, KeyCode::Right),
        SettingsEffect::OpenDoctor
    );
}

#[test]
fn settings_table_of_sizes_invariants() {
    use crate::tui::testing::{RenderedFrame, SELECTION_MARKER, Viewport};

    let mut index_state = SettingsState::default();
    index_state.open();
    index_state.show(Preferences::of(&AppConfig::default()));
    let mut category_state = opened();
    go_tab(&mut category_state, Tab::Autocompact);
    let theme = Theme::default();

    for (w, h) in [
        (80u16, 24u16),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let index_frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
            SettingsFrame {
                state: &index_state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        index_frame.assert_bounds();
        index_frame.assert_unique_marker(SELECTION_MARKER);
        index_frame.assert_footer_at(h - 1, &["Enter Open", "Esc Back", "? Help"]);
        let text = index_frame.text();
        assert!(
            text.contains("Interface"),
            "index missing Interface at {w}x{h}"
        );
        if w >= 100 {
            assert!(
                text.contains("Theme") && text.contains("auto"),
                "index preview missing at {w}x{h}:\n{text}"
            );
        }

        let cat_frame = RenderedFrame::draw(Viewport::new(w, h), |frame| {
            SettingsFrame {
                state: &category_state,
                theme: &theme,
            }
            .render(frame, frame.area());
        });
        cat_frame.assert_bounds();
        cat_frame.assert_unique_marker(SELECTION_MARKER);
        cat_frame.assert_footer_at(h - 1, &["Esc Back", "? Help"]);
    }
}

#[test]
fn settings_back_restores_category_row() {
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&AppConfig::default()));

    // Move to Quota checks (index 2) and open it.
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down);
    assert_eq!(state.tab, Tab::Quota);
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.pane, SettingsPane::Items);

    press(&mut state, KeyCode::Down);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    assert_eq!(state.pane, SettingsPane::Categories);
    assert_eq!(state.tab, Tab::Quota);
    assert!(screen(&state).contains("▸ Quota checks"));
}

#[test]
fn all_eleven_categories_remain_reachable() {
    assert_eq!(Tab::ALL.len(), 11);
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&AppConfig::default()));

    let mut seen = Vec::new();
    for _ in 0..Tab::ALL.len() {
        seen.push(state.tab);
        if state.tab != Tab::Routing {
            press(&mut state, KeyCode::Enter);
            assert_eq!(state.pane, SettingsPane::Items, "{:?}", state.tab);
            assert!(!state.visible_settings().is_empty(), "{:?}", state.tab);
            press(&mut state, KeyCode::Esc);
            assert_eq!(state.pane, SettingsPane::Categories);
        }
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(seen, Tab::ALL);
    assert!(state.doctor_selected);
}

#[test]
fn doctor_and_routing_open_from_settings() {
    let mut state = SettingsState::default();
    state.open();
    state.show(Preferences::of(&AppConfig::default()));

    while state.tab != Tab::Routing {
        press(&mut state, KeyCode::Down);
    }
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::OpenRouting
    );

    press(&mut state, KeyCode::End);
    assert!(state.doctor_selected);
    assert_eq!(
        press(&mut state, KeyCode::Enter),
        SettingsEffect::OpenDoctor
    );
}

#[test]
fn selector_escape_restores_value() {
    let mut state = opened();
    shows(&state, &["▸ Theme ‹ auto ›"]);
    assert_eq!(press(&mut state, KeyCode::Enter), SettingsEffect::None);
    assert_eq!(press(&mut state, KeyCode::Right), SettingsEffect::None);
    shows(&state, &["◀ [ dark ] ▶"]);
    assert_eq!(press(&mut state, KeyCode::Esc), SettingsEffect::None);
    assert!(matches!(state.overlay, SettingsOverlay::None));
    shows(&state, &["▸ Theme ‹ auto ›"]);
}

#[test]
fn movement_never_toggles_checkbox() {
    let mut state = opened();
    // Row 3 on Interface is Mouse (boolean checkbox, initially off).
    for _ in 0..3 {
        press(&mut state, KeyCode::Down);
    }
    shows(&state, &["▸ Mouse ○ off"]);

    for key in [
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Char('h'),
        KeyCode::Char('l'),
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Tab,
        KeyCode::BackTab,
    ] {
        // Restore focus to Mouse before each horizontal/vertical probe.
        while state.line != 3 {
            let step = if state.line < 3 {
                KeyCode::Down
            } else {
                KeyCode::Up
            };
            assert_eq!(press(&mut state, step), SettingsEffect::None);
        }
        assert_eq!(press(&mut state, key), SettingsEffect::None);
        if state.pane == SettingsPane::Categories {
            press(&mut state, KeyCode::Enter);
        }
    }
    while state.line != 3 {
        let step = if state.line < 3 {
            KeyCode::Down
        } else {
            KeyCode::Up
        };
        press(&mut state, step);
    }
    shows(&state, &["▸ Mouse ○ off"]);

    assert_eq!(
        press(&mut state, KeyCode::Char(' ')),
        SettingsEffect::Save(PreferenceChange::Mouse(true))
    );
}
