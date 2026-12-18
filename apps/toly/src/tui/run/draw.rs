//! Drawing the screen that is shown.

use crate::tui::EVENT_POLL_MS;
use crate::tui::accounts::AccountsFrame;
use crate::tui::doctor::DoctorFrame;
use crate::tui::home::HomeFrame;
use crate::tui::options::view::OptionsFrame;
use crate::tui::routing::RoutingFrame;
use crate::tui::run::Interface;
use crate::tui::run::screen::{Screen, Shown};
use crate::tui::sessions::SessionsFrame;
use crate::tui::settings::SettingsFrame;
use crate::tui::telemetry::TelemetryFrame;
use crate::tui::theme::Theme;
use crate::tui::view::{fits_minimum, render_backdrop, render_tab_bar_focus_overlay, truncate_end};
use crate::tui::welcome::WelcomeFrame;
use anyhow::Result;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use std::time::Duration;

/// Minimum frame width required to draw the transient Menu origin bar.
const MIN_ORIGIN_BAR_WIDTH: u16 = 4;
/// Minimum frame height required to draw the transient Menu origin bar.
const MIN_ORIGIN_BAR_HEIGHT: u16 = 6;
/// Minimum spacing between left breadcrumb and right origin tag.
const ORIGIN_BAR_MIN_GAP: usize = 2;

/// Shorter poll interval while a background scan or check is in flight so results land quickly.
const BACKGROUND_POLL_MS: u64 = 25;

impl Interface {
    /// Draws the open screen and returns how long it may stay as it is.
    pub(in crate::tui::run) fn draw(
        &self,
        terminal: &mut Terminal<impl Backend>,
        shown: Shown<'_>,
        elapsed: Duration,
    ) -> Result<(Rect, Duration)> {
        let status = Some(self.status.as_str()).filter(|text| !text.is_empty());
        let home = HomeFrame {
            state: &self.home,
            model: shown.model,
            theme: &self.theme,
            mascot: self.mascot,
            project: &shown.surroundings.project,
            status,
            elapsed,
        };
        let accounts = AccountsFrame {
            state: &self.accounts,
            data: shown.data,
            theme: &self.theme,
            probed: shown.probed,
            profile: shown.profile,
            status,
            telemetry: Some(&self.account_telemetry),
        };
        let area = terminal
            .draw(|frame| {
                if !render_backdrop(frame, &self.theme) || self.render_preflight(frame) {
                    return;
                }
                match (self.screen, &self.ended) {
                    (Screen::Accounts, _) => accounts.render(frame, frame.area()),
                    (Screen::Settings, _) => SettingsFrame {
                        state: &self.settings,
                        theme: &self.theme,
                    }
                    .render(frame, frame.area()),
                    (Screen::Doctor, _) => DoctorFrame {
                        state: &self.doctor,
                        theme: &self.theme,
                    }
                    .render(frame, frame.area()),
                    (Screen::Welcome, _) => WelcomeFrame {
                        state: &self.welcome,
                        theme: &self.theme,
                        mascot: self.mascot,
                        elapsed,
                    }
                    .render(frame, frame.area()),
                    (Screen::Routing, _) => RoutingFrame {
                        state: &self.routing,
                        theme: &self.theme,
                    }
                    .render(frame, frame.area()),
                    (Screen::Sessions, _) => SessionsFrame {
                        state: &self.sessions,
                        theme: &self.theme,
                    }
                    .render(frame, frame.area()),
                    (Screen::Telemetry, _) => TelemetryFrame {
                        state: &self.telemetry,
                        statuses: shown.data.statuses,
                        now: shown.data.now,
                        theme: &self.theme,
                    }
                    .render(frame, frame.area()),
                    (Screen::Summary, Some(ended)) => {
                        crate::tui::run::keys::launch::summary(self, ended, shown, elapsed)
                            .render(frame);
                    }
                    (Screen::Options, _) => self.render_options(frame, shown),
                    (Screen::Home | Screen::Summary, _) => home.render(frame, frame.area()),
                }
                if self.menu_origin.is_some() {
                    self.render_menu_layer(frame, &home, shown);
                }
                if self.legacy_tab_focus && self.screen != Screen::Welcome {
                    render_tab_bar_focus_overlay(frame, self.active_tab().step(true), &self.theme);
                }
                self.render_origin(frame);
            })
            .map_err(|error| anyhow::anyhow!("failed to draw TUI frame: {error}"))?
            .area;
        let idle = if self.has_background_job() {
            Duration::from_millis(BACKGROUND_POLL_MS)
        } else {
            Duration::from_millis(EVENT_POLL_MS)
        };
        let wait = Some(self.screen)
            .filter(|&screen| screen == Screen::Home && fits_minimum(area))
            .and_then(|_| home.next_change())
            .map_or(idle, |change| change.min(idle));
        Ok((area, wait))
    }

    fn render_origin(&self, frame: &mut ratatui::Frame<'_>) {
        if let Some(menu) = &self.menu_origin {
            let area = frame.area();
            if area.width >= MIN_ORIGIN_BAR_WIDTH && area.height >= MIN_ORIGIN_BAR_HEIGHT {
                let bar = Rect::new(area.x + 1, area.y, area.width - 2, 1);
                frame.render_widget(Clear, bar);
                render_menu_origin_bar(
                    frame,
                    bar,
                    &self.visits.breadcrumb(),
                    menu.origin.screen.label(),
                    self.home.is_help(),
                    &self.theme,
                );
            }
        }
    }

    fn render_menu_layer(
        &self,
        frame: &mut ratatui::Frame<'_>,
        home: &HomeFrame<'_>,
        shown: Shown<'_>,
    ) {
        frame.render_widget(Clear, frame.area());
        if self.home.is_help() {
            let hints = self.help_bindings(shown);
            let rows: Vec<_> = hints.iter().map(|hint| (hint.key, hint.label)).collect();
            home.render_context_help(frame, frame.area(), &rows);
        } else {
            home.render(frame, frame.area());
        }
    }

    fn render_options(&self, frame: &mut ratatui::Frame<'_>, shown: Shown<'_>) {
        if let (Some(state), Some(preview)) = (&self.options, shown.preview) {
            OptionsFrame {
                state,
                data: shown.options_data(),
                theme: &self.theme,
                plan: &preview.plan,
                default_policy: &shown.surroundings.default_policy,
                now: shown.data.now,
            }
            .render(frame);
        }
    }
}

fn render_menu_origin_bar(
    frame: &mut ratatui::Frame<'_>,
    bar: Rect,
    breadcrumb: &str,
    origin_label: &str,
    help: bool,
    theme: &Theme,
) {
    let total = usize::from(bar.width);
    let right = format!("From {origin_label} ");
    let right_len = right.chars().count();
    let max_left = total.saturating_sub(right_len + ORIGIN_BAR_MIN_GAP);
    let title = if help { "Help" } else { "Menu" };
    let left_raw = format!(" {breadcrumb} / {title}");
    let left = truncate_end(&left_raw, max_left);
    let left_len = left.chars().count();
    let gap = total.saturating_sub(left_len + right_len);
    let mut spans = vec![Span::styled(left, theme.heading())];
    if gap > 0 {
        spans.push(Span::raw(" ".repeat(gap)));
    }
    if left_len + right_len <= total {
        spans.push(Span::styled(right, theme.muted()));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), bar);
}
