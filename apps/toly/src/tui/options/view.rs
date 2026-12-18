//! Drawing the two-column run options screen (fields left, live preview right) inside 80x24.

use super::{Field, OptionsData, OptionsState, Target, shell_command};
use crate::run::decision::RunPlan;
use crate::tui::quota::windows_left;
use crate::tui::theme::Theme;
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, ShellHints, SpanningBands, TrackOrder,
    locked_options_line, locked_selector_text, plain_account_error, policy_description,
    render_keys, render_responsive_shell,
};
use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use toly_core::{ProviderKind, StatusLookup};

/// Width of field labels in the left column.
const LABEL_WIDTH: usize = 31;
/// Minimum width to split fields and explanation into two borderless columns.
const TWO_COL_MIN_WIDTH: u16 = 72;
/// Width of the left fields column when compact `80x24` splits side-by-side.
const COMPACT_LEFT_WIDTH: u16 = 41;
/// Maximum skipped accounts shown in the live preview.
const MAX_PREVIEW_SKIPPED: usize = 5;

const fn agent_name(agent: ProviderKind) -> &'static str {
    match agent {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude Code",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "GitHub Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

/// Help entries for the run options screen.
const OPTIONS_KEYS: &[(&str, &str)] = &[
    ("1-6", "jump to a top tab"),
    ("↑↓ / tab", "move between fields"),
    ("space / enter", "toggle probe or lock selector"),
    ("←→ (locked)", "cycle options; enter saves, esc restores"),
    ("w", "show why and command"),
    ("L", "log in to target account when not ready"),
    ("ctrl+u / ctrl+w", "clear arguments / delete word"),
    ("Home / End", "jump cursor in arguments"),
    ("? / esc", "close help / back to Home"),
    ("ctrl+c", "quit"),
];

/// Everything one frame of the run options is drawn from.
pub(in crate::tui) struct OptionsFrame<'a> {
    pub(in crate::tui) state: &'a OptionsState,
    pub(in crate::tui) data: OptionsData<'a>,
    pub(in crate::tui) theme: &'a Theme,
    /// Live plan computed for the current options, or why nothing would launch.
    pub(in crate::tui) plan: &'a Result<RunPlan, String>,
    /// The policy used when the run names none, and where it comes from.
    pub(in crate::tui) default_policy: &'a str,
    pub(in crate::tui) now: DateTime<Utc>,
}

impl OptionsFrame<'_> {
    fn field_value(&self, field: Field, arg_room: usize) -> String {
        let state = self.state;
        if let Some(reason) = state.not_applicable(field) {
            return format!("n/a ({reason})");
        }
        let chip = |text: &str| {
            if state.is_locked(field) {
                locked_selector_text(text)
            } else {
                format!("‹ {text} ›")
            }
        };
        match field {
            Field::Agent => chip(&state.agent.to_string()),
            Field::Target => match &state.target {
                Target::Automatic => chip("automatic"),
                Target::Account(id) => chip(id.as_str()),
                Target::Chain(name) => chip(&format!("chain {name}")),
            },
            Field::Model => state
                .model
                .as_ref()
                .map_or_else(|| chip("default"), |model| chip(model.as_ref())),
            Field::Policy => state
                .policy
                .map_or_else(|| chip(self.default_policy), |policy| chip(policy.as_str())),
            Field::Arguments => {
                let room = arg_room.max(8);
                let shown = state
                    .arguments
                    .visible_window(room, state.focus == Field::Arguments);
                format!("[{shown:<room$}]")
            }
            Field::RequireQuota => {
                let mark = if state.require_quota { "●" } else { "○" };
                mark.to_owned()
            }
            Field::Launch => String::new(),
        }
    }

    fn left_lines(&self, width: usize) -> Vec<Line<'static>> {
        let theme = self.theme;
        let label_w = width.saturating_sub(18).clamp(23, LABEL_WIDTH);
        let arg_room = width.saturating_sub(label_w + 6);
        let fields = [
            (Field::Agent, "Agent"),
            (Field::Target, "Target"),
            (Field::Model, "Model"),
            (Field::Policy, "Policy"),
            (Field::Arguments, "Arguments"),
            (Field::RequireQuota, "Require measured quota"),
        ];
        let account = self
            .plan
            .as_ref()
            .ok()
            .map(|plan| plan.decision.selection.account.id.to_string())
            .or_else(|| match &self.state.target {
                Target::Account(id) => Some(id.to_string()),
                _ => self
                    .data
                    .accounts
                    .iter()
                    .find(|account| account.provider == self.state.agent && account.enabled)
                    .map(|account| account.id.to_string()),
            })
            .unwrap_or_else(|| "automatic".to_owned());
        let mut lines = vec![Line::styled(
            format!("{} on {account}", agent_name(self.state.agent)),
            theme.heading(),
        )];
        for (field, label) in fields {
            let focused = self.state.focus == field;
            let na = self.state.not_applicable(field).is_some();
            let marker = if focused { "▸ " } else { "  " };
            let val = self.field_value(field, arg_room);
            let value_style = if na { theme.muted() } else { theme.ink() };
            let mut line = Line::from(vec![
                Span::styled(format!("{marker}{label:<label_w$}"), theme.muted()),
                Span::styled(val, value_style),
            ]);
            if focused {
                line = line.style(theme.selected());
            }
            lines.push(line);
            if self.state.is_locked(field)
                && let Some((labels, cursor)) = self.state.locked_options(self.data)
            {
                let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                lines.push(locked_options_line(&refs, cursor, 3, width, theme));
            }
        }
        lines.push(Line::raw(""));
        let mut btn_spans = vec![Span::raw("  ")];
        btn_spans.push(Span::styled(
            format!("  Run {}", agent_name(self.state.agent)),
            theme.accent().add_modifier(Modifier::BOLD),
        ));
        lines.push(Line::from(btn_spans));
        if let Some(notice) = &self.state.notice {
            lines.push(Line::raw(""));
            lines.push(Line::styled(format!("! {notice}"), theme.warn()));
        }
        lines
    }

    #[allow(clippy::too_many_lines)]
    fn preview_lines(&self) -> Vec<Line<'static>> {
        if !self.state.show_why {
            return Vec::new();
        }
        let theme = self.theme;
        let mut lines = Vec::new();
        match self.plan {
            Ok(plan) => {
                let decision = &plan.decision;
                let selection = &decision.selection;
                let id = &selection.account.id;
                let quota = self
                    .data
                    .statuses
                    .status_for(id)
                    .and_then(|status| windows_left(status, &selection.bucket, self.now))
                    .unwrap_or_else(|| "quota not measured".to_owned());
                lines.push(Line::styled("WILL RUN", theme.heading()));
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {id}"),
                        theme.accent().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            " ({}, group {})",
                            selection.account.provider, selection.bucket
                        ),
                        theme.muted(),
                    ),
                ]));
                let probe_note = if self.state.require_quota {
                    " (probes live on launch)"
                } else {
                    ""
                };
                lines.push(Line::styled(format!("  {quota}{probe_note}"), theme.ink()));
                lines.push(Line::raw(""));
                lines.push(Line::styled("WHY", theme.heading()));
                lines.push(Line::raw(format!("  {}", selection.reason)));
                lines.push(Line::styled(
                    format!(
                        "  policy {} — {}",
                        decision.policy,
                        policy_description(decision.policy)
                    ),
                    theme.muted(),
                ));
                if let Some(chain) = &decision.chain {
                    lines.push(Line::styled(format!("  chain: {chain}"), theme.muted()));
                }
                if let Some(pref) = &decision.project_preference {
                    lines.push(Line::styled(
                        format!("  project prefers: {pref}"),
                        theme.muted(),
                    ));
                }
                if !decision.skipped.is_empty() {
                    lines.push(Line::raw(""));
                    lines.push(Line::styled("SKIPPED", theme.heading()));
                    for skipped in decision.skipped.iter().take(MAX_PREVIEW_SKIPPED) {
                        lines.push(Line::styled(format!("   {skipped}"), theme.muted()));
                    }
                    if decision.skipped.len() > MAX_PREVIEW_SKIPPED {
                        lines.push(Line::styled(
                            format!("   +{} more", decision.skipped.len() - MAX_PREVIEW_SKIPPED),
                            theme.muted(),
                        ));
                    }
                }
            }
            Err(reason) => {
                lines.push(Line::styled("WILL RUN", theme.heading()));
                let login_id = self.state.login_fix_account(self.data);
                let (summary, fix) = plain_account_error(
                    reason,
                    login_id.as_ref().map(toly_core::AccountId::as_str),
                    login_id.is_some(),
                );
                if self.state.require_quota {
                    lines.push(Line::styled(
                        format!("  Will probe live quota first ({summary})"),
                        theme.muted(),
                    ));
                } else {
                    lines.push(Line::styled(format!("  ! {summary}"), theme.warn()));
                    if let Some(hint) = fix {
                        lines.push(Line::styled(format!("  Fix: {hint}"), theme.accent()));
                    }
                }
            }
        }
        lines.push(Line::raw(""));
        lines.push(Line::styled("COMMAND", theme.heading()));
        match self.state.request() {
            Ok(request) => lines.push(Line::styled(
                format!("  {}", shell_command(&request)),
                theme.leaf(),
            )),
            Err(error) => lines.push(Line::styled(format!("  {error}"), theme.danger())),
        }
        lines
    }

    pub(in crate::tui) fn render(&self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let selected_action = if self.state.is_locked(self.state.focus) {
            Some("Save")
        } else if self.state.not_applicable(self.state.focus).is_some() {
            None
        } else {
            match self.state.focus {
                Field::Launch => Some("Launch"),
                Field::RequireQuota => Some("Toggle"),
                Field::Arguments => Some("Next"),
                _ => Some("Edit"),
            }
        };
        let tracks = if self.state.show_why {
            BodyTracks::TwoTracks(TrackOrder::WiderFirst)
        } else {
            BodyTracks::SingleColumn
        };
        let spec = ResponsiveShellSpec {
            title: "Run options",
            title_right: None,
            context: agent_name(self.state.agent),
            selected_action,
            hints: ShellHints {
                esc_label: Some("Back"),
                menu: false,
                help: true,
                secondary: &[("Ctrl+G", "Launch")],
                override_mode: None,
            },
            status: None,
            tracks,
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows: 10 },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };
        let primary = regions.primary;
        if !self.state.show_why {
            let left_lines = self.left_lines(usize::from(primary.width));
            frame.render_widget(
                Paragraph::new(left_lines).wrap(Wrap { trim: false }),
                primary,
            );
        } else if let Some(preview) = regions.preview {
            let left_lines = self.left_lines(usize::from(primary.width));
            frame.render_widget(
                Paragraph::new(left_lines).wrap(Wrap { trim: false }),
                primary,
            );
            frame.render_widget(
                Paragraph::new(self.preview_lines()).wrap(Wrap { trim: false }),
                preview,
            );
        } else if primary.width >= TWO_COL_MIN_WIDTH {
            let [left, _gap, right] = Layout::horizontal([
                Constraint::Length(COMPACT_LEFT_WIDTH),
                Constraint::Length(2),
                Constraint::Min(30),
            ])
            .areas(primary);
            let left_lines = self.left_lines(usize::from(left.width));
            frame.render_widget(Paragraph::new(left_lines).wrap(Wrap { trim: false }), left);
            frame.render_widget(
                Paragraph::new(self.preview_lines()).wrap(Wrap { trim: false }),
                right,
            );
        } else {
            let left_lines = self.left_lines(usize::from(primary.width));
            let top_h = u16::try_from(left_lines.len()).unwrap_or(11);
            let [top, _gap, bot] = Layout::vertical([
                Constraint::Length(top_h),
                Constraint::Length(1),
                Constraint::Min(4),
            ])
            .areas(primary);
            frame.render_widget(Paragraph::new(left_lines).wrap(Wrap { trim: false }), top);
            frame.render_widget(
                Paragraph::new(self.preview_lines()).wrap(Wrap { trim: false }),
                bot,
            );
        }
        if self.state.help {
            render_keys(frame, area, OPTIONS_KEYS, self.theme);
        }
    }
}
