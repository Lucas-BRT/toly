use super::*;
use crate::doctor::CheckItem;
use crate::ops::account::NewAccount;
use crate::ops::autocompact::CalibrationApplyOutcome;
use crate::ops::import::{ImportCandidate, Imported};
use crate::run::agents::{AgentRoute, AgentTarget};
use crate::run::decision::RunPlan;
use crate::run::observer::RunObserver;
use crate::run::routing::RunRequest;
use crate::run::spawn::AgentExit;
use crate::tui::accounts::{AddPreview, FolderSize};
use crate::tui::maintenance::UpdateOutcome;
use crate::tui::probe::ProbeJob;
use crate::tui::routing::{RoutingChange, RoutingView};
use crate::tui::run::screen::{Manage, import_notice};
use crate::tui::settings::{PreferenceChange, Preferences};
use anyhow::Result;
use chrono::Utc;
use std::path::Path;
use std::sync::{Arc, Mutex};
use toly_core::ProbeFailure;
use toly_core::{
    AccountConfig, AccountId, AccountLabel, AutocompactPreset, ChainName, Priority, ProviderKind,
};
use toly_store::RefreshSettings;
use toly_store::RuntimeState;

#[test]
fn decline_keeps_terminal_usable() {
    use crate::tui::terminal::TerminalSession;
    use toly_mascot::{ColorMode, Motion};

    struct FakeTerminal(bool);
    impl TerminalSession for FakeTerminal {
        fn draw_frame(&mut self, render: impl FnOnce(&mut ratatui::Frame<'_>)) -> Result<()> {
            assert!(self.0, "dashboard must own the terminal when drawing");
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24))?;
            terminal.draw(render)?;
            Ok(())
        }
        fn release(&mut self) {
            self.0 = false;
        }
        fn reclaim(&mut self) -> Result<()> {
            self.0 = true;
            Ok(())
        }
        fn discard_typed_ahead(&mut self) -> Result<()> {
            Ok(())
        }
    }

    let dir = tempfile::tempdir().expect("temporary home");
    let mut host = Probing {
        accounts: vec![],
        state_file: dir.path().join("state.json"),
        asked: Arc::new(Mutex::new(vec![])),
    };
    let account: AccountId = "work".parse().expect("account");
    let handoff = crate::tui::launch::flow::Handoff {
        asked: "codex".into(),
        account: Some(account.clone()),
        request: RunRequest::on_account(account),
    };
    let look = crate::tui::launch::flow::Look {
        theme: Theme::default(),
        mascot: Mascot::new(Motion::Off, ColorMode::TrueColor),
    };
    let mut terminal = FakeTerminal(true);
    let end = crate::tui::launch::flow::run_session_with(&mut terminal, look, &mut host, handoff)
        .expect("handoff");
    assert!(end.record.account().is_none());
    assert!(end.result.is_err());
    terminal
        .draw_frame(|_| {})
        .expect("dashboard remains usable");
}

/// A host whose probes save a reading, failing for the account `down`.
struct Probing {
    accounts: Vec<AccountConfig>,
    state_file: std::path::PathBuf,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Host for Probing {
    fn accounts(&self) -> &[AccountConfig] {
        &self.accounts
    }

    fn probe_job(&self, only: Option<&AccountId>) -> ProbeJob {
        let id = only
            .expect("the schedule probes one account at a time")
            .clone();
        self.asked.lock().expect("lock").push(id.to_string());
        let file = self.state_file.clone();
        Box::new(move |_, _| {
            RuntimeState::update_locked(&file, |state| {
                let status = state.status_for_mut(&id);
                status.last_probed_at = Some(Utc::now());
                if id.as_str() == "down" {
                    status.set_probe_failure(ProbeFailure::other("offline"));
                }
            })?;
            Ok(String::new())
        })
    }

    fn routes(&self, _: &RuntimeState) -> Vec<AgentRoute> {
        unimplemented!()
    }
    fn set_enabled(&mut self, _: &AccountId, _: bool) -> Result<()> {
        unimplemented!()
    }
    fn edit_account(
        &mut self,
        _: &AccountId,
        _: Option<&AccountId>,
        _: Option<AccountLabel>,
        _: Option<Priority>,
    ) -> Result<()> {
        unimplemented!()
    }
    fn profile_size(&self, _: &AccountId) -> Option<FolderSize> {
        unimplemented!()
    }
    fn remove_account(&mut self, _: &AccountId, _: bool) -> Result<()> {
        unimplemented!()
    }
    fn add_preview(&self, _: ProviderKind, _: Option<&AccountId>) -> AddPreview {
        unimplemented!()
    }
    fn add_account(&mut self, _: NewAccount) -> Result<AccountId> {
        unimplemented!()
    }
    fn import_candidates(&self) -> Vec<ImportCandidate> {
        unimplemented!()
    }
    fn import(&mut self, _: Vec<ProviderKind>) -> Result<Vec<Imported>> {
        unimplemented!()
    }
    fn routing(&mut self, _: &RuntimeState) -> Result<RoutingView> {
        unimplemented!()
    }
    fn set_routing(&mut self, _: RoutingChange) -> Result<()> {
        unimplemented!()
    }
    fn describe_project(&self) -> (String, String, Vec<ChainName>) {
        unimplemented!()
    }
    fn preferences(&mut self) -> Result<Preferences> {
        Ok(Preferences::of(&toly_store::AppConfig::default()))
    }
    fn set_preference(&mut self, _: PreferenceChange) -> Result<UiOptions> {
        unimplemented!()
    }
    fn calibrate_autocompact(&mut self, _: AutocompactPreset) -> Result<CalibrationApplyOutcome> {
        unimplemented!()
    }
    fn finish_setup(&mut self) -> Result<()> {
        unimplemented!()
    }
    fn release_check_job(&self) -> ReleaseCheckJob {
        unimplemented!()
    }
    fn update(&mut self, _: &str) -> UpdateOutcome {
        unimplemented!()
    }
    fn doctor(&mut self) -> Result<Vec<CheckItem>> {
        Ok(Vec::new())
    }
    fn profile_of(&self, _: &AccountConfig) -> String {
        unimplemented!()
    }
    fn plan(&self, _: &RunRequest, _: &RuntimeState) -> Result<RunPlan> {
        unimplemented!()
    }
    fn run_agent(&mut self, _: &RunRequest, _: &mut dyn RunObserver) -> Result<AgentExit> {
        anyhow::bail!("paid usage was not accepted")
    }
    fn login(&mut self, _: &AccountId) -> Result<()> {
        unimplemented!()
    }
    fn cwd(&self) -> &Path {
        Path::new(".")
    }
    fn sessions_job(
        &self,
        _: &RuntimeState,
        _: &crate::ops::sessions::SessionFilter,
    ) -> crate::tui::run::host::SessionsJob {
        Box::new(crate::ops::sessions::SessionScanReport::default)
    }
    fn telemetry_job(&self) -> TelemetryJob {
        let accounts = self.accounts.clone();
        Box::new(move || {
            let summaries = accounts
                .into_iter()
                .map(|acc| {
                    let mut sum = AccountTelemetrySummary::empty(acc.id, acc.provider);
                    sum.turns = 7;
                    sum
                })
                .collect();
            (summaries, toly_store::TelemetryStore::default())
        })
    }
}

#[test]
fn automatic_refreshes_take_in_readings_without_a_status_and_back_off_failures() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state_file = dir.path().join("state.json");
    let account = |id: &str| {
        AccountConfig::new(
            id.parse().expect("id"),
            ProviderKind::Codex,
            id.parse().expect("label"),
        )
    };
    let host = Probing {
        accounts: vec![account("up"), account("down")],
        state_file: state_file.clone(),
        asked: Arc::default(),
    };
    let mut feed = Feed::new(&state_file, RefreshSettings::default());
    let (mut state, mut status) = (RuntimeState::default(), String::new());
    let opened = Utc::now();

    feed.refresh(&host, &state, opened);
    while !feed.refreshing.is_empty() {
        std::thread::yield_now();
        feed.sync(&mut state, &mut status);
    }

    assert_eq!(state.statuses.len(), 2);
    assert_eq!(status, "");
    // Past the interval but within the doubled wait of the failed one.
    feed.refresh(&host, &state, opened + chrono::TimeDelta::seconds(450));
    assert_eq!(*host.asked.lock().expect("lock"), ["up", "down", "up"]);
}

#[test]
fn automatic_refreshes_wait_while_the_user_watches_a_probe() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state_file = dir.path().join("state.json");
    let host = Probing {
        accounts: vec![AccountConfig::new(
            "up".parse().expect("id"),
            ProviderKind::Codex,
            "up".parse().expect("label"),
        )],
        state_file: state_file.clone(),
        asked: Arc::default(),
    };
    let mut feed = Feed::new(&state_file, RefreshSettings::default());
    let state = RuntimeState::default();
    let id = host.accounts[0].id.clone();

    assert!(feed.probe(&host, Some(&id), &state));
    feed.refresh(&host, &state, Utc::now() + chrono::TimeDelta::hours(1));

    assert_eq!(feed.refreshing.len(), 0);
    assert_eq!(*host.asked.lock().expect("lock"), ["up"]);
}

#[test]
fn only_a_run_that_measures_quota_first_launches_without_a_plan() {
    let preview = |require_quota| Preview {
        request: Ok(RunRequest {
            require_quota,
            ..AgentTarget::Provider(toly_core::ProviderKind::Claude).request(false)
        }),
        plan: Err("no account has quota left".to_owned()),
    };

    assert_eq!(
        preview(false).launchable(),
        Err("no account has quota left".to_owned())
    );
    assert!(preview(true).launchable().is_ok());
}

#[test]
fn the_import_notice_names_the_accounts_still_to_sign_in() {
    let imported = |id: &str, needs_login| Imported {
        id: id.parse().expect("id"),
        needs_login,
    };

    assert_eq!(import_notice(&[]), "Nothing was imported.");
    assert_eq!(
        import_notice(&[imported("claude-host", false)]),
        "Imported claude-host."
    );
    assert_eq!(
        import_notice(&[imported("claude-host", false), imported("agy-host", true)]),
        "Imported claude-host, agy-host. Log in: agy-host."
    );
}

#[test]
fn live_telemetry_refresh_polls_host_while_telemetry_screen_is_open() {
    use std::time::Duration;

    let dir = tempfile::tempdir().expect("temp dir");
    let id: AccountId = "claude-main".parse().expect("id");
    let host = Probing {
        accounts: vec![AccountConfig::new(
            id.clone(),
            ProviderKind::Claude,
            "Claude".parse().expect("label"),
        )],
        state_file: dir.path().join("state.json"),
        asked: Arc::default(),
    };
    let options = UiOptions::resolve(&toly_store::AppConfig::default(), |_| None);
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));
    interface.telemetry_refreshed_at = Instant::now().checked_sub(Duration::from_secs(10));

    // Idle on Home: does not poll telemetry unnecessarily.
    interface.screen = Screen::Home;
    interface.maybe_refresh_telemetry(&host);
    assert!(interface.telemetry_job.is_none());

    // Open Telemetry screen: spawns background refresh and receives updated summaries.
    interface.screen = Screen::Telemetry;
    interface.maybe_refresh_telemetry(&host);
    assert!(interface.telemetry_job.is_some());
    for _ in 0..200 {
        interface.receive_telemetry();
        if interface.telemetry_job.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(interface.telemetry_job.is_none());
    assert_eq!(
        interface
            .account_telemetry
            .get(&id)
            .map(|summary| summary.turns),
        Some(7)
    );
}

#[test]
fn load_telemetry_and_doctor_run_off_ui_thread_and_cache_revisits() {
    use std::time::Duration;

    let dir = tempfile::tempdir().expect("temp dir");
    let id: AccountId = "claude-main".parse().expect("id");
    let mut host = Probing {
        accounts: vec![AccountConfig::new(
            id.clone(),
            ProviderKind::Claude,
            "Claude".parse().expect("label"),
        )],
        state_file: dir.path().join("state.json"),
        asked: Arc::default(),
    };
    let state = RuntimeState::default();
    let options = UiOptions::resolve(&toly_store::AppConfig::default(), |_| None);
    let mut interface = Interface::new(options, std::path::PathBuf::from("."));

    // Usage loads off-thread: spawns job and populates state once polled.
    interface.load_telemetry(&mut host, &state, None);
    assert!(interface.telemetry_job.is_some());
    for _ in 0..200 {
        interface.poll_background(&mut host);
        if interface.telemetry_job.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(interface.telemetry_job.is_none());
    assert!(interface.telemetry_refreshed_at.is_some());
    assert_eq!(
        interface
            .account_telemetry
            .get(&id)
            .map(|summary| summary.turns),
        Some(7)
    );

    // Doctor runs off-thread and preserves cached findings when reopened.
    interface.doctor.open();
    interface.check(&mut host);
    assert!(interface.doctor_job.is_some());
    for _ in 0..200 {
        interface.poll_background(&mut host);
        if interface.doctor_job.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(interface.doctor_job.is_none());
    interface.doctor.open();
    assert!(
        interface.doctor.has_findings(),
        "reopening Doctor must render cached findings immediately"
    );
}

fn no_color_options() -> UiOptions {
    let mut options = UiOptions::resolve(&toly_store::AppConfig::default(), |key| {
        (key == "NO_COLOR").then(|| std::ffi::OsString::from("1"))
    });
    options.first_run = false;
    options
}

struct NavFixture {
    accounts: Vec<AccountConfig>,
    routes: Vec<AgentRoute>,
    state: RuntimeState,
    surroundings: Surroundings<'static>,
}

impl NavFixture {
    fn new() -> Self {
        let claude = AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Work".parse().expect("label"),
        );
        let codex = AccountConfig::new(
            "codex-home".parse().expect("id"),
            ProviderKind::Codex,
            "Home".parse().expect("label"),
        );
        let route = AgentRoute {
            target: AgentTarget::Provider(ProviderKind::Claude),
            selection: Ok(crate::run::decision::Selection {
                account: claude.clone(),
                bucket: toly_core::ModelBucket::default_bucket(),
                reason: crate::run::decision::SelectionReason::Policy,
            }),
        };
        Self {
            accounts: vec![claude, codex],
            routes: vec![route],
            state: RuntimeState::default(),
            surroundings: Surroundings {
                state_file: Path::new("state.json"),
                project: "~/demo".to_owned(),
                default_policy: "most-quota".to_owned(),
                chains: Vec::new(),
                update: None,
            },
        }
    }

    fn model(&self) -> HomeModel {
        HomeModel::new(HomeData {
            accounts: &self.accounts,
            statuses: &self.state.statuses,
            routes: &self.routes,
            probed: None,
            update: None,
            now: Utc::now(),
        })
    }

    fn shown<'a>(
        &'a self,
        model: &'a HomeModel,
        profile: &'a dyn Fn(&AccountConfig) -> String,
    ) -> Shown<'a> {
        Shown {
            surroundings: &self.surroundings,
            routes: &self.routes,
            preview: None,
            model,
            data: AccountsData {
                accounts: &self.accounts,
                statuses: &self.state.statuses,
                now: Utc::now(),
            },
            probed: None,
            profile,
        }
    }
}

fn format_hints(hints: &[crate::tui::run::screen::ActionHint]) -> String {
    hints
        .iter()
        .map(|h| format!("{} {}", h.key, h.label))
        .collect::<Vec<_>>()
        .join("   ")
}

fn draw_interface_text(
    interface: &Interface,
    shown: Shown<'_>,
    cols: u16,
    rows: u16,
) -> (
    Vec<String>,
    Vec<(ratatui::style::Color, ratatui::style::Color)>,
) {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::time::Duration;

    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("test terminal");
    interface
        .draw(&mut terminal, shown, Duration::ZERO)
        .expect("draw");
    let buf = terminal.backend().buffer();
    let colors = buf.content().iter().map(|c| (c.fg, c.bg)).collect();
    let lines = buf
        .content()
        .chunks(usize::from(cols))
        .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
        .collect();
    (lines, colors)
}

fn render_text_snapshot(cols: u16, rows: u16, body: String) -> String {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::widgets::Paragraph;

    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("test terminal");
    terminal
        .draw(|frame| {
            frame.render_widget(Paragraph::new(body), frame.area());
        })
        .expect("draw");
    let rendered: Vec<String> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(usize::from(cols))
        .map(|row| {
            let line: String = row.iter().map(ratatui::buffer::Cell::symbol).collect();
            line.trim_end().to_owned()
        })
        .collect();
    format!("{}\n", rendered.join("\n"))
}

#[test]
fn startup_renders_without_tab_cursor_at_80x24_and_128x38_no_color() {
    use crate::tui::testing::{VIEWPORTS, with_single_spaces};
    use ratatui::style::Color;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);
    let interface = Interface::new(no_color_options(), std::path::PathBuf::from("."));

    for (cols, rows) in VIEWPORTS {
        let (lines, colors) = draw_interface_text(&interface, shown, cols, rows);
        for (fg, bg) in colors {
            assert_eq!(fg, Color::Reset, "NO_COLOR must not emit fg color");
            assert_eq!(bg, Color::Reset, "NO_COLOR must not emit bg color");
        }
        let text = with_single_spaces(&lines);
        assert!(
            !text.contains("1 Home") && !text.contains("▸1"),
            "no top-level tab bar or tab cursor on startup at {cols}x{rows}:\n{text}"
        );
        assert!(
            text.contains("Enter Run") && text.contains("? Help"),
            "startup footer missing named action or exit at {cols}x{rows}:\n{text}"
        );
        assert!(
            text.contains("Claude Code on claude-work"),
            "recommended launch target missing at {cols}x{rows}:\n{text}"
        );
    }
}

#[test]
fn launch_recheck_uses_no_color_at_all_responsive_sizes() {
    use ratatui::style::Color;
    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);
    let mut interface = Interface::new(no_color_options(), std::path::PathBuf::from("."));
    let account: AccountId = "claude-work".parse().expect("id");
    interface.recheck = Some(crate::tui::launch::flow::Handoff {
        asked: "Claude".into(),
        account: Some(account.clone()),
        request: RunRequest::on_account(account),
    });
    interface.recheck_reason = Some("highest-ranked available account".into());
    for (cols, rows) in [
        (80, 24),
        (100, 30),
        (120, 40),
        (140, 45),
        (200, 55),
        (235, 55),
        (300, 60),
    ] {
        let (lines, colors) = draw_interface_text(&interface, shown, cols, rows);
        assert!(lines[0].contains("claude-work"));
        assert!(lines[usize::from(rows - 1)].contains("Esc Back"));
        assert!(
            colors
                .iter()
                .all(|&(fg, bg)| fg == Color::Reset && bg == Color::Reset)
        );
    }
}

#[test]
fn interaction_uses_isolated_home_xdg_and_cache_first_feed() {
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::ffi::OsString;
    use std::time::Duration;

    let temp = tempfile::TempDir::new().expect("isolated temp root");
    let home_dir = temp.path().join("home");
    let xdg_config = temp.path().join("xdg-config");
    let xdg_data = temp.path().join("xdg-data");
    let xdg_cache = temp.path().join("xdg-cache");
    for dir in [&home_dir, &xdg_config, &xdg_data, &xdg_cache] {
        std::fs::create_dir_all(dir).expect("create isolated dir");
    }

    let fixture = NavFixture::new();
    let state_file = xdg_data.join("state.json");
    let host = Probing {
        accounts: fixture.accounts.clone(),
        state_file: state_file.clone(),
        asked: Arc::default(),
    };
    let config = toly_store::AppConfig {
        accounts: fixture.accounts.clone(),
        ..Default::default()
    };
    let mut options = UiOptions::resolve(&config, |key| match key {
        "HOME" => Some(OsString::from(&home_dir)),
        "XDG_CONFIG_HOME" => Some(OsString::from(&xdg_config)),
        "XDG_DATA_HOME" => Some(OsString::from(&xdg_data)),
        "XDG_CACHE_HOME" => Some(OsString::from(&xdg_cache)),
        "NO_COLOR" => Some(OsString::from("1")),
        _ => None,
    });
    options.first_run = false;

    let _feed = Feed::new(&state_file, options.refresh);
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let mut interface = Interface::new(options, temp.path().to_path_buf());
    assert_eq!(
        interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO),
        crate::tui::run::screen::Step::Stay
    );
    assert!(matches!(
        interface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO),
        crate::tui::run::screen::Step::Launch(_)
    ));
    assert_eq!(
        interface.on_key(
            KeyCode::Char('2'),
            KeyModifiers::NONE,
            shown,
            Duration::ZERO
        ),
        crate::tui::run::screen::Step::Stay
    );
    assert_eq!(interface.screen, Screen::Accounts);
    assert!(host.asked.lock().expect("lock").is_empty());
}

#[test]
fn navigation_origin_snapshot() {
    use crate::tui::snapshots::assert_snapshot;
    use crate::tui::testing::{VIEWPORTS, with_single_spaces};
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::time::Duration;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);
    let mut interface = Interface::new(no_color_options(), std::path::PathBuf::from("."));

    let start_crumb = interface.visits.breadcrumb();
    let start_mode = format!("{:?}", interface.capture_mode());
    let start_hints = format_hints(&interface.action_hints(shown));

    interface.on_key(
        KeyCode::Char('2'),
        KeyModifiers::NONE,
        shown,
        Duration::ZERO,
    );
    interface.on_key(KeyCode::Down, KeyModifiers::NONE, shown, Duration::ZERO);
    let accounts_crumb = interface.visits.breadcrumb();

    interface.on_key(
        KeyCode::Char('/'),
        KeyModifiers::NONE,
        shown,
        Duration::ZERO,
    );
    let menu_origin_label = interface
        .menu_origin
        .as_ref()
        .map_or_else(|| "none".to_owned(), |m| m.origin.screen.label().to_owned());
    let menu_mode = format!("{:?}", interface.capture_mode());

    for (cols, rows) in VIEWPORTS {
        let (menu_lines, _) = draw_interface_text(&interface, shown, cols, rows);
        let menu_text = with_single_spaces(&menu_lines);
        assert!(
            menu_text.contains("Toly / Accounts / codex-home / Menu")
                && menu_text.contains("From Accounts"),
            "menu origin bar missing at {cols}x{rows}:\n{menu_text}"
        );
    }

    for ch in "doctor".chars() {
        interface.on_key(KeyCode::Char(ch), KeyModifiers::NONE, shown, Duration::ZERO);
    }
    interface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO);
    let doctor_crumb = interface.visits.breadcrumb();
    let doctor_hints = format_hints(&interface.action_hints(shown));

    interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    let return_crumb = interface.visits.breadcrumb();
    let return_login = interface.on_key(
        KeyCode::Char('l'),
        KeyModifiers::NONE,
        shown,
        Duration::ZERO,
    );

    interface.on_key(KeyCode::Enter, KeyModifiers::NONE, shown, Duration::ZERO);
    interface.on_key(
        KeyCode::Char('T'),
        KeyModifiers::SHIFT,
        shown,
        Duration::ZERO,
    );
    let usage_crumb = interface.visits.breadcrumb();
    let stack_depth = interface.visits.entries().len();

    let lines = [
        format!("  {usage_crumb}"),
        format!(
            "  Stack depth: {stack_depth}   Active screen: {}",
            interface.screen.label()
        ),
        String::new(),
        format!("  Startup       {start_crumb} [{start_mode}]"),
        format!("  Startup keys  {start_hints}"),
        String::new(),
        format!("  Digit 2       {accounts_crumb} -> row: codex-home"),
        format!("  Menu /        origin: {menu_origin_label} [{menu_mode}]"),
        format!("  Menu -> Doc   {doctor_crumb}"),
        format!("  Doctor keys   {doctor_hints}"),
        String::new(),
        format!("  Esc Back      {return_crumb} -> {return_login:?}"),
        format!("  Detail -> T   {usage_crumb}"),
    ];
    assert_snapshot(
        "navigation-origin",
        &render_text_snapshot(80, 24, lines.join("\n")),
    );
}

struct StartupSessionHost {
    cwd: std::path::PathBuf,
    accounts: Vec<AccountConfig>,
    release_scan: Arc<Mutex<Option<std::sync::mpsc::Receiver<()>>>>,
    seen_filter: Arc<Mutex<Option<crate::ops::sessions::SessionFilter>>>,
}

impl Host for StartupSessionHost {
    fn accounts(&self) -> &[AccountConfig] {
        &self.accounts
    }
    fn probe_job(&self, _: Option<&AccountId>) -> ProbeJob {
        Box::new(|_, _| Ok(String::new()))
    }
    fn routes(&self, _: &RuntimeState) -> Vec<AgentRoute> {
        unimplemented!()
    }
    fn set_enabled(&mut self, _: &AccountId, _: bool) -> Result<()> {
        unimplemented!()
    }
    fn edit_account(
        &mut self,
        _: &AccountId,
        _: Option<&AccountId>,
        _: Option<AccountLabel>,
        _: Option<Priority>,
    ) -> Result<()> {
        unimplemented!()
    }
    fn profile_size(&self, _: &AccountId) -> Option<FolderSize> {
        unimplemented!()
    }
    fn remove_account(&mut self, _: &AccountId, _: bool) -> Result<()> {
        unimplemented!()
    }
    fn add_preview(&self, _: ProviderKind, _: Option<&AccountId>) -> AddPreview {
        unimplemented!()
    }
    fn add_account(&mut self, _: NewAccount) -> Result<AccountId> {
        unimplemented!()
    }
    fn import_candidates(&self) -> Vec<ImportCandidate> {
        Vec::new()
    }
    fn import(&mut self, _: Vec<ProviderKind>) -> Result<Vec<Imported>> {
        unimplemented!()
    }
    fn routing(&mut self, _: &RuntimeState) -> Result<RoutingView> {
        unimplemented!()
    }
    fn set_routing(&mut self, _: RoutingChange) -> Result<()> {
        unimplemented!()
    }
    fn describe_project(&self) -> (String, String, Vec<ChainName>) {
        unimplemented!()
    }
    fn preferences(&mut self) -> Result<Preferences> {
        unimplemented!()
    }
    fn set_preference(&mut self, _: PreferenceChange) -> Result<UiOptions> {
        unimplemented!()
    }
    fn calibrate_autocompact(&mut self, _: AutocompactPreset) -> Result<CalibrationApplyOutcome> {
        unimplemented!()
    }
    fn finish_setup(&mut self) -> Result<()> {
        unimplemented!()
    }
    fn release_check_job(&self) -> ReleaseCheckJob {
        unimplemented!()
    }
    fn update(&mut self, _: &str) -> UpdateOutcome {
        unimplemented!()
    }
    fn doctor(&mut self) -> Result<Vec<CheckItem>> {
        Ok(Vec::new())
    }
    fn profile_of(&self, _: &AccountConfig) -> String {
        unimplemented!()
    }
    fn plan(&self, _: &RunRequest, _: &RuntimeState) -> Result<RunPlan> {
        unimplemented!()
    }
    fn run_agent(&mut self, _: &RunRequest, _: &mut dyn RunObserver) -> Result<AgentExit> {
        unimplemented!()
    }
    fn login(&mut self, _: &AccountId) -> Result<()> {
        unimplemented!()
    }
    fn cwd(&self) -> &Path {
        &self.cwd
    }
    fn sessions_job(
        &self,
        _: &RuntimeState,
        filter: &crate::ops::sessions::SessionFilter,
    ) -> crate::tui::run::host::SessionsJob {
        use crate::ops::sessions::{ListedSession, SessionScanReport};
        use toly_providers::{ProviderSession, SessionState};

        *self.seen_filter.lock().expect("lock") = Some(filter.clone());
        let gate = self.release_scan.lock().expect("lock").take();
        let cwd = self.cwd.clone();
        Box::new(move || {
            if let Some(rx) = gate {
                let _ = rx.recv();
            }
            SessionScanReport {
                sessions: vec![ListedSession {
                    account_id: "claude-work".parse().expect("id"),
                    provider: ProviderKind::Claude,
                    session: ProviderSession {
                        id: "sess-startup".parse().expect("session id"),
                        title: Some("Startup scanned thread".to_owned()),
                        directory: Some(cwd),
                        updated_at: Utc::now(),
                        state: SessionState::Saved,
                    },
                    account_active_pids: 0,
                }],
                warnings: Vec::new(),
            }
        })
    }
    fn telemetry_job(&self) -> TelemetryJob {
        unimplemented!()
    }
}

#[test]
fn launch_startup_session_scan_populates_recent_sessions_without_opening_sessions() {
    use crate::tui::testing::with_single_spaces;
    use std::sync::mpsc;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tx, rx) = mpsc::channel();
    let host = StartupSessionHost {
        cwd: std::path::PathBuf::from("/repo/demo"),
        accounts: fixture.accounts.clone(),
        release_scan: Arc::new(Mutex::new(Some(rx))),
        seen_filter: Arc::default(),
    };
    let mut options = no_color_options();
    options.first_run = false;

    let mut interface = init_interface(&host, &RuntimeState::default(), options, None);
    assert_eq!(interface.screen, Screen::Home);
    assert_eq!(interface.cwd, Path::new("/repo/demo"));
    assert_eq!(
        host.seen_filter
            .lock()
            .expect("lock")
            .as_ref()
            .and_then(|f| f.directory.as_deref()),
        Some(Path::new("/repo/demo"))
    );

    let (first_lines, _) = draw_interface_text(&interface, shown, 120, 40);
    let first_text = with_single_spaces(&first_lines);
    assert!(
        first_text.contains("No recent sessions in demo"),
        "first frame must show empty Recent sessions before scan finishes:\n{first_text}"
    );
    assert!(
        !first_text.contains("Startup scanned thread"),
        "session must not appear before scan completes:\n{first_text}"
    );

    tx.send(()).expect("release startup scan");
    let deadline = Instant::now() + std::time::Duration::from_secs(2);
    while interface.sessions_job.is_some() && Instant::now() < deadline {
        interface.receive_sessions();
        std::thread::yield_now();
    }
    assert!(
        interface.sessions_job.is_none(),
        "startup session job did not finish in time"
    );
    assert_eq!(interface.screen, Screen::Home);

    let (after_lines, _) = draw_interface_text(&interface, shown, 120, 40);
    let after_text = with_single_spaces(&after_lines);
    assert!(
        after_text.contains("Startup scanned thread"),
        "startup session scan must populate Launch Recent sessions:\n{after_text}"
    );
}

#[derive(Clone, Copy)]
struct StalledTarget {
    provider: ProviderKind,
    id_eq: Option<&'static str>,
}

type PreviewQueue = Arc<Mutex<Vec<(StalledTarget, std::sync::mpsc::Receiver<AddPreview>)>>>;

struct StalledDiscoveryHost {
    accounts: Vec<AccountConfig>,
    cwd: std::path::PathBuf,
    welcome_rx: Arc<Mutex<Vec<std::sync::mpsc::Receiver<Vec<ImportCandidate>>>>>,
    profile_rx: Arc<Mutex<Option<std::sync::mpsc::Receiver<Option<FolderSize>>>>>,
    add_rxs: PreviewQueue,
}

impl StalledDiscoveryHost {
    fn new(accounts: Vec<AccountConfig>) -> Self {
        Self {
            accounts,
            cwd: std::path::PathBuf::from("/tmp/toly-stalled-test"),
            welcome_rx: Arc::default(),
            profile_rx: Arc::default(),
            add_rxs: Arc::default(),
        }
    }
}

impl Host for StalledDiscoveryHost {
    fn accounts(&self) -> &[AccountConfig] {
        &self.accounts
    }
    fn probe_job(&self, _: Option<&AccountId>) -> ProbeJob {
        Box::new(|_, _| Ok(String::new()))
    }
    fn set_enabled(&mut self, _: &AccountId, _: bool) -> Result<()> {
        unimplemented!()
    }
    fn edit_account(
        &mut self,
        _: &AccountId,
        _: Option<&AccountId>,
        _: Option<AccountLabel>,
        _: Option<Priority>,
    ) -> Result<()> {
        unimplemented!()
    }
    fn profile_size(&self, _: &AccountId) -> Option<FolderSize> {
        panic!("profile_size must not run synchronously on the input thread")
    }
    fn profile_size_job(&self, _: &AccountId) -> Box<dyn FnOnce() -> Option<FolderSize> + Send> {
        let rx = self.profile_rx.lock().expect("lock").take();
        Box::new(move || rx.and_then(|rx| rx.recv().ok().flatten()))
    }
    fn remove_account(&mut self, _: &AccountId, _: bool) -> Result<()> {
        unimplemented!()
    }
    fn add_preview(&self, _: ProviderKind, _: Option<&AccountId>) -> AddPreview {
        panic!("add_preview must not run synchronously on the input thread")
    }
    fn add_preview_job(
        &self,
        provider: ProviderKind,
        id: Option<&AccountId>,
    ) -> Box<dyn FnOnce() -> AddPreview + Send> {
        let mut queue = self.add_rxs.lock().expect("lock");
        let idx = queue.iter().position(|(target, _)| {
            target.provider == provider && target.id_eq == id.map(AccountId::as_str)
        });
        let rx = idx.map(|i| queue.remove(i).1);
        let default_id: AccountId = match provider {
            ProviderKind::Claude => "claude",
            ProviderKind::Codex => "codex",
            ProviderKind::Agy => "agy",
            ProviderKind::Copilot => "copilot",
            ProviderKind::Opencode => "opencode",
        }
        .parse()
        .expect("default id");
        Box::new(move || {
            rx.and_then(|rx| rx.recv().ok()).unwrap_or(AddPreview {
                default_id,
                saved_login: false,
            })
        })
    }
    fn add_account(&mut self, _: NewAccount) -> Result<AccountId> {
        unimplemented!()
    }
    fn import_candidates(&self) -> Vec<ImportCandidate> {
        panic!("import_candidates must not run synchronously on the input thread")
    }
    fn import_candidates_job(&self) -> Box<dyn FnOnce() -> Vec<ImportCandidate> + Send> {
        let rx = {
            let mut q = self.welcome_rx.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        Box::new(move || rx.and_then(|rx| rx.recv().ok()).unwrap_or_default())
    }
    fn import(&mut self, _: Vec<ProviderKind>) -> Result<Vec<Imported>> {
        Err(anyhow::anyhow!("partial import failure"))
    }
    fn routing(&mut self, _: &RuntimeState) -> Result<RoutingView> {
        unimplemented!()
    }
    fn routes(&self, _: &RuntimeState) -> Vec<AgentRoute> {
        Vec::new()
    }
    fn set_routing(&mut self, _: RoutingChange) -> Result<()> {
        unimplemented!()
    }
    fn describe_project(&self) -> (String, String, Vec<ChainName>) {
        (String::new(), String::new(), Vec::new())
    }
    fn preferences(&mut self) -> Result<Preferences> {
        Ok(Preferences::of(&toly_store::AppConfig::default()))
    }
    fn set_preference(&mut self, _: PreferenceChange) -> Result<UiOptions> {
        Ok(no_color_options())
    }
    fn calibrate_autocompact(&mut self, _: AutocompactPreset) -> Result<CalibrationApplyOutcome> {
        unimplemented!()
    }
    fn finish_setup(&mut self) -> Result<()> {
        Ok(())
    }
    fn release_check_job(&self) -> ReleaseCheckJob {
        Box::new(|| Err(anyhow::anyhow!("disabled")))
    }
    fn update(&mut self, _: &str) -> UpdateOutcome {
        unimplemented!()
    }
    fn doctor(&mut self) -> Result<Vec<CheckItem>> {
        Ok(Vec::new())
    }
    fn profile_of(&self, _: &AccountConfig) -> String {
        String::new()
    }
    fn plan(&self, _: &RunRequest, _: &RuntimeState) -> Result<RunPlan> {
        unimplemented!()
    }
    fn run_agent(&mut self, _: &RunRequest, _: &mut dyn RunObserver) -> Result<AgentExit> {
        unimplemented!()
    }
    fn login(&mut self, _: &AccountId) -> Result<()> {
        unimplemented!()
    }
    fn cwd(&self) -> &Path {
        &self.cwd
    }
    fn sessions_job(
        &self,
        _: &RuntimeState,
        _: &crate::ops::sessions::SessionFilter,
    ) -> crate::tui::run::host::SessionsJob {
        Box::new(|| crate::ops::sessions::SessionScanReport {
            sessions: Vec::new(),
            warnings: Vec::new(),
        })
    }
    fn telemetry_job(&self) -> TelemetryJob {
        Box::new(|| (Vec::new(), toly_store::TelemetryStore::default()))
    }
}

fn render_all_tiers_no_color(interface: &Interface, shown: Shown<'_>) -> Vec<((u16, u16), String)> {
    use crate::tui::testing::with_single_spaces;
    [(80, 24), (120, 40), (200, 55)]
        .into_iter()
        .map(|(cols, rows)| {
            let (lines, colors) = draw_interface_text(interface, shown, cols, rows);
            assert!(
                colors.iter().all(|(fg, bg)| {
                    !matches!(fg, ratatui::style::Color::Rgb(..))
                        && !matches!(bg, ratatui::style::Color::Rgb(..))
                }),
                "NO_COLOR at {cols}x{rows} must not emit RGB truecolor escapes"
            );
            let populated = lines.iter().filter(|line| !line.trim().is_empty()).count();
            assert!(
                populated >= 4,
                "rendered screen at {cols}x{rows} left too much empty body ({populated} rows)"
            );
            assert!(
                !lines[usize::from(rows - 1)].trim().is_empty(),
                "footer row must be populated at {cols}x{rows}"
            );
            ((cols, rows), with_single_spaces(&lines))
        })
        .collect()
}

#[test]
fn stalled_welcome_scan_accepts_escape() {
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::Duration;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tx, rx) = mpsc::channel();
    let mut host = StalledDiscoveryHost::new(fixture.accounts.clone());
    host.welcome_rx.lock().expect("lock").push(rx);

    let mut options = no_color_options();
    options.first_run = true;
    let mut interface = init_interface(&host, &RuntimeState::default(), options, None);
    assert_eq!(interface.screen, Screen::Welcome);

    for ((cols, rows), text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            text.contains("Welcome") || text.contains("Looking for") || text.contains("import"),
            "unexpected welcome text at {cols}x{rows}:\n{text}"
        );
    }

    let step = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    let Step::Manage(change) = step else {
        panic!("Esc on Welcome must ask to finish setup, got {step:?}");
    };
    let mut state = RuntimeState::default();
    interface.manage(&mut host, &mut state, change);
    assert_eq!(interface.screen, Screen::Home);
    interface.poll_background(&mut host);
    let _ = tx.send(Vec::new());
}

#[test]
fn stalled_profile_size_preserves_input() {
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::Duration;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tx, rx) = mpsc::channel();
    let mut host = StalledDiscoveryHost::new(fixture.accounts.clone());
    *host.profile_rx.lock().expect("lock") = Some(rx);

    let mut options = no_color_options();
    options.first_run = false;
    let mut interface = init_interface(&host, &RuntimeState::default(), options, None);
    let target = fixture.accounts[0].id.clone();
    interface.screen = Screen::Accounts;
    interface.accounts.open(Some(target.clone()));

    let mut state = RuntimeState::default();
    interface.manage(&mut host, &mut state, Manage::MeasureProfile(target));

    for (_, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            text.contains("Remove") || text.contains("Cancel") || text.contains("Keep"),
            "expected accounts view while profile size scan stalls:\n{text}"
        );
    }

    // Input remains responsive (Esc / navigation / Quit) while size scan is stalled.
    let back_step = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    assert!(matches!(back_step, Step::Stay));
    let quit_step = interface.on_key(
        KeyCode::Char('q'),
        KeyModifiers::NONE,
        shown,
        Duration::ZERO,
    );
    assert!(matches!(quit_step, Step::Quit));
    let _ = tx.send(None);
}

#[test]
fn stale_preview_cannot_authorize_replacement() {
    use crate::tui::testing::with_single_spaces;
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::Duration;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tx_first, rx_first) = mpsc::channel();
    let (tx_second, rx_second) = mpsc::channel();
    let mut host = StalledDiscoveryHost::new(fixture.accounts.clone());
    host.add_rxs.lock().expect("lock").push((
        StalledTarget {
            provider: ProviderKind::Claude,
            id_eq: None,
        },
        rx_first,
    ));
    host.add_rxs.lock().expect("lock").push((
        StalledTarget {
            provider: ProviderKind::Claude,
            id_eq: Some("work"),
        },
        rx_second,
    ));

    let mut options = no_color_options();
    options.first_run = false;
    let mut interface = init_interface(&host, &RuntimeState::default(), options, None);
    interface.screen = Screen::Accounts;
    interface.accounts.open(None);

    let Step::Manage(open_add) = interface.on_key(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
        shown,
        Duration::ZERO,
    ) else {
        panic!("pressing a on Accounts must start Add preview");
    };
    let mut state = RuntimeState::default();
    interface.manage(&mut host, &mut state, open_add);

    // Move from Provider to Name and rename target to "work" before first preview finishes.
    let _ = interface.on_key(KeyCode::Down, KeyModifiers::NONE, shown, Duration::ZERO);
    for ch in "work".chars() {
        if let Step::Manage(change) =
            interface.on_key(KeyCode::Char(ch), KeyModifiers::NONE, shown, Duration::ZERO)
        {
            interface.manage(&mut host, &mut state, change);
        }
    }

    // Release the STALE preview (Claude, None, saved_login = true) and poll background.
    tx_first
        .send(AddPreview {
            default_id: "claude".parse().expect("id"),
            saved_login: true,
        })
        .expect("send stale preview");
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }

    // Late answer from first preview must NOT authorize overwrite warning on "work".
    for (size, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            !text.contains("Delete saved login"),
            "stale preview leaked overwrite prompt at {size:?}:\n{text}"
        );
    }
    let attempted_stale_submit = NewAccount {
        provider: ProviderKind::Claude,
        id: Some("work".parse().expect("id")),
        label: AccountLabel::default(),
        priority: Priority::default(),
        binary: None,
        isolate_tools: false,
        isolate_keyring: false,
        share_between_accounts: toly_core::ShareBetweenAccounts::default(),
        share: Vec::new(),
        replace_login: true,
    };
    assert!(
        interface
            .account_reads
            .can_dispatch_add(&attempted_stale_submit)
            .is_err(),
        "stale or pending preview must not authorize replace_login submission"
    );

    let esc = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    assert!(matches!(esc, Step::Stay));
    let _ = with_single_spaces;
    let _ = tx_second.send(AddPreview {
        default_id: "claude".parse().expect("id"),
        saved_login: false,
    });
}

#[test]
fn partial_import_rescan_is_async() {
    use crate::tui::welcome::WelcomeEffect;
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::Duration;

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tx_initial, rx_initial) = mpsc::channel();
    let (tx_rescan, rx_rescan) = mpsc::channel();
    let mut host = StalledDiscoveryHost::new(fixture.accounts.clone());
    {
        let mut q = host.welcome_rx.lock().expect("lock");
        q.push(rx_initial);
        q.push(rx_rescan);
    }

    let mut options = no_color_options();
    options.first_run = true;
    let mut interface = init_interface(&host, &RuntimeState::default(), options, None);
    let _ = tx_initial.send(Vec::new());

    let mut state = RuntimeState::default();
    // Partial import fails; rescan of import_candidates MUST be async, not sync.
    interface.manage(
        &mut host,
        &mut state,
        Manage::Welcome(WelcomeEffect::Import(vec![ProviderKind::Claude])),
    );

    for (_, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            text.contains("Could not import") || text.contains("partial import failure"),
            "partial import failure notice missing while async rescan stalls:\n{text}"
        );
    }

    // User can escape Welcome before the stalled rescan settles.
    let step = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    assert!(matches!(
        step,
        Step::Manage(Manage::Welcome(WelcomeEffect::Finish))
    ));
    let _ = tx_rescan.send(Vec::new());
}

struct SyncBlockedSettingsHost {
    accounts: Vec<AccountConfig>,
    cwd: std::path::PathBuf,
    setup_apply_calls: std::sync::atomic::AtomicUsize,
    applied_changes: Arc<Mutex<Vec<PreferenceChange>>>,
    prefs_rxs:
        Arc<Mutex<Vec<std::sync::mpsc::Receiver<Result<crate::tui::run::host::PreferencesScan>>>>>,
    tools_rxs: Arc<Mutex<Vec<std::sync::mpsc::Receiver<Result<crate::ops::tools::ToolsView>>>>>,
    providers_rxs: Arc<
        Mutex<Vec<std::sync::mpsc::Receiver<Vec<crate::ops::providers::ProviderUpdateTarget>>>>,
    >,
    setup_rxs: Arc<Mutex<Vec<std::sync::mpsc::Receiver<Result<crate::ops::setup::SetupStatus>>>>>,
    setup_apply_rxs:
        Arc<Mutex<Vec<std::sync::mpsc::Receiver<Result<crate::ops::setup::SetupOutcome>>>>>,
    prefer_rxs:
        Arc<Mutex<Vec<std::sync::mpsc::Receiver<Result<crate::tui::run::host::PreferenceSave>>>>>,
    release_rxs: Arc<Mutex<Vec<std::sync::mpsc::Receiver<Result<ReleaseCheck>>>>>,
}

impl SyncBlockedSettingsHost {
    fn new(accounts: Vec<AccountConfig>) -> Self {
        Self {
            accounts,
            cwd: std::path::PathBuf::from("/tmp/toly-settings-sync-blocked"),
            setup_apply_calls: std::sync::atomic::AtomicUsize::new(0),
            applied_changes: Arc::default(),
            prefs_rxs: Arc::default(),
            tools_rxs: Arc::default(),
            providers_rxs: Arc::default(),
            setup_rxs: Arc::default(),
            setup_apply_rxs: Arc::default(),
            prefer_rxs: Arc::default(),
            release_rxs: Arc::default(),
        }
    }
}

impl Host for SyncBlockedSettingsHost {
    fn accounts(&self) -> &[AccountConfig] {
        &self.accounts
    }
    fn routes(&self, _: &RuntimeState) -> Vec<AgentRoute> {
        Vec::new()
    }
    fn set_enabled(&mut self, _: &AccountId, _: bool) -> Result<()> {
        Ok(())
    }
    fn edit_account(
        &mut self,
        _: &AccountId,
        _: Option<&AccountId>,
        _: Option<AccountLabel>,
        _: Option<Priority>,
    ) -> Result<()> {
        Ok(())
    }
    fn profile_size(&self, _: &AccountId) -> Option<FolderSize> {
        None
    }
    fn remove_account(&mut self, _: &AccountId, _: bool) -> Result<()> {
        Ok(())
    }
    fn add_preview(&self, _: ProviderKind, _: Option<&AccountId>) -> AddPreview {
        unreachable!()
    }
    fn add_account(&mut self, _: NewAccount) -> Result<AccountId> {
        unreachable!()
    }
    fn import_candidates(&self) -> Vec<ImportCandidate> {
        Vec::new()
    }
    fn import(&mut self, _: Vec<ProviderKind>) -> Result<Vec<Imported>> {
        Ok(Vec::new())
    }
    fn routing(&mut self, _: &RuntimeState) -> Result<RoutingView> {
        unreachable!()
    }
    fn set_routing(&mut self, _: RoutingChange) -> Result<()> {
        Ok(())
    }
    fn describe_project(&self) -> (String, String, Vec<ChainName>) {
        (String::new(), String::new(), Vec::new())
    }
    fn cached_preferences(&self) -> Option<Preferences> {
        Some(Preferences::of(&toly_store::AppConfig::default()))
    }
    fn preferences(&mut self) -> Result<Preferences> {
        panic!("preferences must not run synchronously on the input thread")
    }
    fn preferences_job(&self) -> Option<crate::tui::run::host::PreferencesJob> {
        let rx = {
            let mut q = self.prefs_rxs.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        Some(Box::new(move || match rx {
            Some(rx) => rx.recv().unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
            None => Ok((Preferences::of(&toly_store::AppConfig::default()), None)),
        }))
    }
    fn set_preference(&mut self, _: PreferenceChange) -> Result<UiOptions> {
        panic!("set_preference must not run synchronously on the input thread")
    }
    fn prefer_job(&self, change: &PreferenceChange) -> Option<crate::tui::run::host::PreferJob> {
        self.applied_changes
            .lock()
            .expect("lock")
            .push(change.clone());
        let rx = {
            let mut q = self.prefer_rxs.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        let change = change.clone();
        Some(Box::new(move || {
            if let Some(rx) = rx {
                rx.recv().unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")))
            } else {
                let mut cfg = toly_store::AppConfig::default();
                change.apply(&mut cfg);
                Ok((no_color_options(), Some(cfg)))
            }
        }))
    }
    fn calibrate_autocompact(&mut self, _: AutocompactPreset) -> Result<CalibrationApplyOutcome> {
        Ok(CalibrationApplyOutcome::default())
    }
    fn release_check_job(&self) -> ReleaseCheckJob {
        let rx = self.release_rxs.lock().expect("lock").remove(0);
        Box::new(move || rx.recv().unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))))
    }
    fn update(&mut self, _: &str) -> UpdateOutcome {
        unreachable!()
    }
    fn provider_update_targets(&self) -> Vec<crate::ops::providers::ProviderUpdateTarget> {
        panic!("provider_update_targets must not run synchronously on the input thread")
    }
    fn provider_targets_job(&self) -> Option<crate::tui::run::host::ProviderTargetsJob> {
        let rx = {
            let mut q = self.providers_rxs.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        Some(Box::new(move || {
            rx.and_then(|rx| rx.recv().ok()).unwrap_or_default()
        }))
    }
    fn tools(&self) -> Result<crate::ops::tools::ToolsView> {
        panic!("tools must not run synchronously on the input thread")
    }
    fn tools_job(&self) -> Option<crate::tui::run::host::ToolsJob> {
        let rx = {
            let mut q = self.tools_rxs.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        Some(Box::new(move || match rx {
            Some(rx) => rx.recv().unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
            None => Ok(crate::ops::tools::ToolsView::default()),
        }))
    }
    fn setup_status(&self) -> Result<crate::ops::setup::SetupStatus> {
        panic!("setup_status must not run synchronously on the input thread")
    }
    fn setup_status_job(&self) -> Option<crate::tui::run::host::SetupStatusJob> {
        let rx = {
            let mut q = self.setup_rxs.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        Some(Box::new(move || match rx {
            Some(rx) => rx.recv().unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
            None => Ok(crate::ops::setup::SetupStatus::default()),
        }))
    }
    fn apply_setup(
        &mut self,
        _: crate::ops::setup::SetupOperation,
    ) -> Result<crate::ops::setup::SetupOutcome> {
        panic!("apply_setup must not run synchronously on the input thread")
    }
    fn setup_apply_job(
        &self,
        _: crate::ops::setup::SetupOperation,
    ) -> Option<crate::tui::run::host::SetupApplyJob> {
        self.setup_apply_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let rx = {
            let mut q = self.setup_apply_rxs.lock().expect("lock");
            if q.is_empty() {
                None
            } else {
                Some(q.remove(0))
            }
        };
        Some(Box::new(move || match rx {
            Some(rx) => rx.recv().unwrap_or_else(|e| Err(anyhow::anyhow!("{e}"))),
            None => Ok(crate::ops::setup::SetupOutcome {
                lines: Vec::new(),
                summary: "Timer installed".to_owned(),
            }),
        }))
    }
    fn finish_setup(&mut self) -> Result<()> {
        Ok(())
    }
    fn doctor(&mut self) -> Result<Vec<CheckItem>> {
        Ok(Vec::new())
    }
    fn profile_of(&self, _: &AccountConfig) -> String {
        String::new()
    }
    fn plan(&self, _: &RunRequest, _: &RuntimeState) -> Result<RunPlan> {
        unreachable!()
    }
    fn run_agent(&mut self, _: &RunRequest, _: &mut dyn RunObserver) -> Result<AgentExit> {
        unreachable!()
    }
    fn login(&mut self, _: &AccountId) -> Result<()> {
        unreachable!()
    }
    fn probe_job(&self, _: Option<&AccountId>) -> ProbeJob {
        Box::new(|_, _| Ok(String::new()))
    }
    fn cwd(&self) -> &Path {
        &self.cwd
    }
    fn sessions_job(
        &self,
        _: &RuntimeState,
        _: &crate::ops::sessions::SessionFilter,
    ) -> crate::tui::run::host::SessionsJob {
        Box::new(|| crate::ops::sessions::SessionScanReport {
            sessions: Vec::new(),
            warnings: Vec::new(),
        })
    }
}

#[test]
fn settings_accepts_back_during_tools_scan() {
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tools_tx, tools_rx) = mpsc::channel();
    let mut host = SyncBlockedSettingsHost::new(fixture.accounts.clone());
    host.tools_rxs.lock().expect("lock").push(tools_rx);
    let mut interface = init_interface(&host, &RuntimeState::default(), no_color_options(), None);
    let mut state = RuntimeState::default();

    let step = interface.on_key(
        KeyCode::Char('5'),
        KeyModifiers::NONE,
        shown,
        Duration::ZERO,
    );
    let Step::Manage(change) = step else {
        panic!("expected ReadPreferences on entering Settings, got {step:?}");
    };
    interface.manage(&mut host, &mut state, change);
    for (_, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(text.contains("Interface"), "Settings missing:\n{text}");
    }
    let back = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    assert!(matches!(back, Step::Stay));
    assert_eq!(interface.screen, Screen::Home);

    // Completing the held tools scan after leaving Settings delivers the result cleanly.
    let _ = tools_tx.send(Ok(crate::ops::tools::ToolsView::default()));
    let deadline = Instant::now() + Duration::from_secs(1);
    while interface.has_background_job() && Instant::now() < deadline {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(interface.screen, Screen::Home);
}

#[test]
fn slow_timer_discovery_does_not_block_keys() {
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (setup_tx, setup_rx) = mpsc::channel();
    let (prov_tx, prov_rx) = mpsc::channel();
    let mut host = SyncBlockedSettingsHost::new(fixture.accounts.clone());
    host.setup_rxs.lock().expect("lock").push(setup_rx);
    host.providers_rxs.lock().expect("lock").push(prov_rx);
    let mut interface = init_interface(&host, &RuntimeState::default(), no_color_options(), None);
    let mut state = RuntimeState::default();

    let step =
        interface.open_maintenance_in_settings(crate::tui::maintenance::MaintenanceStart::Setup);
    let Step::Manage(change) = step else {
        panic!("expected ReadPreferences, got {step:?}");
    };
    interface.manage(&mut host, &mut state, change);
    for (_, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            text.contains("Install timer") || text.contains("Timer interval"),
            "Background view missing while timer scan held:\n{text}"
        );
    }
    assert_eq!(
        interface.on_key(KeyCode::Down, KeyModifiers::NONE, shown, Duration::ZERO),
        Step::Stay
    );

    let _ = setup_tx.send(Ok(crate::ops::setup::SetupStatus::default()));
    let _ = prov_tx.send(Vec::new());
    let deadline = Instant::now() + Duration::from_secs(1);
    while interface.has_background_job() && Instant::now() < deadline {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn late_metadata_cannot_replace_new_settings() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use toly_store::{AppConfig, ThemeSetting};

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (stale_tx, stale_rx) = mpsc::channel();
    let (fresh_tx, fresh_rx) = mpsc::channel();
    let mut host = SyncBlockedSettingsHost::new(fixture.accounts.clone());
    {
        let mut q = host.prefs_rxs.lock().expect("lock");
        q.push(stale_rx);
        q.push(fresh_rx);
    }
    let mut interface = init_interface(&host, &RuntimeState::default(), no_color_options(), None);
    let mut state = RuntimeState::default();
    interface.screen = Screen::Settings;
    interface
        .settings
        .open_tab(crate::tui::settings::Tab::Interface);

    // Start first read (stale Light theme still in flight), then save Dark theme.
    interface.manage(&mut host, &mut state, Manage::ReadPreferences);
    interface.manage(
        &mut host,
        &mut state,
        Manage::Prefer(PreferenceChange::Theme(ThemeSetting::Dark)),
    );
    let save_deadline = Instant::now() + Duration::from_secs(1);
    while host.applied_changes.lock().expect("lock").is_empty() && Instant::now() < save_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    // Wait until the Dark preference write settles and triggers G2 read.
    for _ in 0..20 {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }

    // Late G1 metadata carrying ThemeSetting::Light arrives AFTER the Dark write.
    let stale_cfg = AppConfig {
        theme: ThemeSetting::Light,
        ..AppConfig::default()
    };
    let _ = stale_tx.send(Ok((Preferences::of(&stale_cfg), None)));
    for _ in 0..10 {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }

    for (_, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            !text.contains("Theme ‹ light ›"),
            "late G1 metadata overwrote newly saved dark theme:\n{text}"
        );
        assert!(
            text.contains("Theme ‹ dark ›"),
            "newly saved dark theme must stay visible:\n{text}"
        );
    }

    let fresh_cfg = AppConfig {
        theme: ThemeSetting::Dark,
        ..AppConfig::default()
    };
    let _ = fresh_tx.send(Ok((Preferences::of(&fresh_cfg), None)));
}

#[test]
fn apply_is_not_submitted_twice() {
    use crate::ops::setup::{SetupOperation, SetupOutcome};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let fixture = NavFixture::new();
    let (apply_tx, apply_rx) = mpsc::channel();
    let mut host = SyncBlockedSettingsHost::new(fixture.accounts.clone());
    host.setup_apply_rxs.lock().expect("lock").push(apply_rx);
    let mut interface = init_interface(&host, &RuntimeState::default(), no_color_options(), None);
    let mut state = RuntimeState::default();
    let op = SetupOperation::InstallTimer(crate::minutes::Minutes::declared(15));

    interface.manage(&mut host, &mut state, Manage::ApplySetup(op));
    interface.manage(&mut host, &mut state, Manage::ApplySetup(op));
    assert_eq!(
        host.setup_apply_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1,
        "duplicate in-flight apply must be rejected"
    );

    let _ = apply_tx.send(Ok(SetupOutcome {
        lines: Vec::new(),
        summary: "Timer installed".to_owned(),
    }));
    let deadline = Instant::now() + Duration::from_secs(1);
    while interface.has_background_job() && Instant::now() < deadline {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn update_finishes_after_leaving_view() {
    use crossterm::event::{KeyCode, KeyModifiers};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let fixture = NavFixture::new();
    let model = fixture.model();
    let profile = |_: &AccountConfig| String::new();
    let shown = fixture.shown(&model, &profile);

    let (tx, rx) = mpsc::channel();
    let mut host = SyncBlockedSettingsHost::new(fixture.accounts.clone());
    host.release_rxs.lock().expect("lock").push(rx);
    let mut interface = init_interface(&host, &RuntimeState::default(), no_color_options(), None);
    let mut state = RuntimeState::default();

    let step =
        interface.open_maintenance_in_settings(crate::tui::maintenance::MaintenanceStart::Menu);
    interface.manage(&mut host, &mut state, Manage::SearchRelease);
    let _ = step;
    // Navigate away to Home before release check completes.
    let _ = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    let _ = interface.on_key(KeyCode::Esc, KeyModifiers::NONE, shown, Duration::ZERO);
    assert_eq!(interface.screen, Screen::Home);

    tx.send(Ok(ReleaseCheck {
        latest: "v9.8.0".to_owned(),
        is_newer: true,
    }))
    .expect("send release check");
    let deadline = Instant::now() + Duration::from_secs(1);
    while interface.searching.is_some() && Instant::now() < deadline {
        interface.poll_background(&mut host);
        std::thread::sleep(Duration::from_millis(5));
    }

    let mut surroundings = Surroundings {
        state_file: Path::new("state.json"),
        project: String::new(),
        default_policy: String::new(),
        chains: Vec::new(),
        update: None,
    };
    interface.describe(&host, &mut surroundings);
    assert_eq!(
        surroundings.update.as_deref(),
        Some("v9.8.0"),
        "completed release check after leaving view must surface to Home/surroundings"
    );

    // Returning to Settings -> Updates still shows the completed release result.
    let step =
        interface.open_maintenance_in_settings(crate::tui::maintenance::MaintenanceStart::Menu);
    if let Step::Manage(change) = step {
        interface.manage(&mut host, &mut state, change);
    }
    for (_, text) in render_all_tiers_no_color(&interface, shown) {
        assert!(
            text.contains("v9.8.0 available") && text.contains("Install v9.8.0"),
            "completed release result lost after re-entering Updates:\n{text}"
        );
    }
}
