//! Drawing the responsive screen that adds an account.

use super::add::{AddForm, OldLogin, Row};
use super::detail::provider_limit;
use super::modes::provider_display_name;
use super::view::{AccountsFrame, fit_with_pad, rule_heading};
use crate::tui::theme::ThemeRole;
use crate::tui::view::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, SELECTION_PREFIX, ShellHints, ShellStatus,
    SpanningBands, TrackOrder, UNSELECTED_PREFIX, fit_cells, group_gap, render_responsive_shell,
    wrap_cells,
};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::ProviderKind;

/// Minimum width reserved for field values in the Add form.
const MIN_VALUE_WIDTH: usize = 16;
/// Maximum label column width in the Add form.
const MAX_LABEL_WIDTH: usize = 21;

impl AccountsFrame<'_> {
    pub(super) fn render_add(&self, frame: &mut Frame<'_>, area: Rect, form: &AddForm) {
        let selected = form.selected_row();
        let status_text = self.state.notice.as_deref().or(self.status);
        let status = status_text.map(|text| ShellStatus {
            text,
            role: ThemeRole::Attention,
        });
        let spec = ResponsiveShellSpec {
            title: "Accounts / Add",
            title_right: None,
            context: "Local profile",
            selected_action: Some(selected.verb()),
            hints: ShellHints {
                esc_label: Some("Cancel"),
                menu: false,
                help: false,
                secondary: &[("Ctrl-G", "Create"), ("Space", "Mark")],
                override_mode: None,
            },
            status,
            tracks: BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            bands: SpanningBands::default(),
            footer: FooterBehavior::Responsive { content_rows: 16 },
        };
        let Some(regions) = render_responsive_shell(frame, area, &spec, self.theme) else {
            return;
        };

        let left_area = regions.tracks.map_or(regions.primary, |t| t.left);
        let left_w = usize::from(left_area.width);
        let mut left_lines = self.build_add_left_lines(form, left_w);
        if regions.tracks.is_none() {
            left_lines.push(group_gap());
            self.append_add_notes(&mut left_lines, form, left_w, true);
        }
        let left_vis: Vec<Line<'static>> = left_lines
            .into_iter()
            .take(usize::from(left_area.height))
            .collect();
        frame.render_widget(Paragraph::new(left_vis), left_area);

        if let Some(tracks) = regions.tracks {
            let right_w = usize::from(tracks.right.width);
            let right_lines = self.build_add_right_lines(form, right_w);
            let right_vis: Vec<Line<'static>> = right_lines
                .into_iter()
                .take(usize::from(tracks.right.height))
                .collect();
            frame.render_widget(Paragraph::new(right_vis), tracks.right);
        }
    }

    fn build_add_left_lines(&self, form: &AddForm, width: usize) -> Vec<Line<'static>> {
        let selected = form.selected_row();
        let label_w = (width / 2).clamp(14, MAX_LABEL_WIDTH);
        let val_w = width
            .saturating_sub(2 + label_w + 1)
            .max(MIN_VALUE_WIDTH.min(width));
        let mut lines = Vec::new();

        for row in form.rows() {
            let here = row == selected;
            let prefix = if here {
                SELECTION_PREFIX
            } else {
                UNSELECTED_PREFIX
            };
            match row {
                Row::Create => {
                    let label = fit_cells(&form.create_label(), width.saturating_sub(2));
                    let style = if here {
                        self.theme.role(ThemeRole::Selection)
                    } else {
                        self.theme
                            .role(ThemeRole::Action)
                            .add_modifier(Modifier::BOLD)
                    };
                    lines.push(Line::styled(format!("{prefix}{label}"), style));
                    lines.push(group_gap());
                }
                Row::Advanced => {
                    let glyph = if form.advanced { "▾" } else { "›" };
                    let text =
                        fit_cells(&format!("{glyph} {}", row.name()), width.saturating_sub(2));
                    let style = if here {
                        self.theme.role(ThemeRole::Selection)
                    } else {
                        self.theme.role(ThemeRole::Ink)
                    };
                    lines.push(Line::styled(format!("{prefix}{text}"), style));
                }
                Row::Cancel => {
                    lines.push(group_gap());
                    let style = if here {
                        self.theme.role(ThemeRole::Selection)
                    } else {
                        self.theme.role(ThemeRole::Supporting)
                    };
                    lines.push(Line::styled(format!("{prefix}Cancel"), style));
                }
                _ => {
                    let val = field_value(form, row, here, val_w.saturating_sub(4));
                    let line = if here {
                        Line::styled(
                            format!(
                                "{prefix}{} {}",
                                fit_with_pad(row.name(), label_w),
                                fit_cells(&val, val_w)
                            ),
                            self.theme.role(ThemeRole::Selection),
                        )
                    } else {
                        let val_role = match row {
                            Row::SavedLogin if form.old_login == OldLogin::Delete => {
                                ThemeRole::Failure
                            }
                            Row::SavedLogin => ThemeRole::Attention,
                            _ => ThemeRole::Ink,
                        };
                        Line::from(vec![
                            Span::styled(
                                format!("{prefix}{} ", fit_with_pad(row.name(), label_w)),
                                self.theme.role(ThemeRole::Supporting),
                            ),
                            Span::styled(fit_cells(&val, val_w), self.theme.role(val_role)),
                        ])
                    };
                    lines.push(line);
                }
            }
        }
        lines
    }

    fn build_add_right_lines(&self, form: &AddForm, width: usize) -> Vec<Line<'static>> {
        let mut lines = vec![
            rule_heading("Profile", width, self.theme),
            group_gap(),
            Line::styled(
                provider_display_name(form.provider),
                self.theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
            ),
        ];

        let display_id = form.display_id();
        let id_note = if form.name.trim().is_empty() {
            format!("{display_id} (suggested)")
        } else {
            display_id.clone()
        };
        lines.push(Line::from(vec![
            Span::styled("Account ID  ", self.theme.role(ThemeRole::Supporting)),
            Span::styled(
                fit_cells(&id_note, width.saturating_sub(12)),
                self.theme.role(ThemeRole::Ink),
            ),
        ]));

        let path = format!(
            "~/.local/share/toly/profiles/{}/{}",
            form.provider, display_id
        );
        for chunk in wrap_cells(&path, width) {
            lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
        }

        lines.push(group_gap());
        let after = if form.log_in {
            "After create  Opens provider login"
        } else {
            "After create  Creates isolated profile only"
        };
        lines.push(Line::styled(
            fit_cells(after, width),
            self.theme.role(ThemeRole::Ink),
        ));
        for chunk in wrap_cells(&format!("Tools  {}", tools_value(form)), width) {
            lines.push(Line::styled(chunk, self.theme.role(ThemeRole::Supporting)));
        }

        lines.push(group_gap());
        self.append_add_notes(&mut lines, form, width, false);
        lines
    }

    fn append_add_notes(
        &self,
        lines: &mut Vec<Line<'static>>,
        form: &AddForm,
        width: usize,
        indent: bool,
    ) {
        let pad = if indent { UNSELECTED_PREFIX } else { "" };
        let pad_w = width.saturating_sub(pad.len());
        for chunk in wrap_cells(hint(form.selected_row()), pad_w) {
            lines.push(Line::styled(
                format!("{pad}{chunk}"),
                self.theme.role(ThemeRole::Supporting),
            ));
        }
        if let Some(limit) = provider_limit(form.provider) {
            lines.push(group_gap());
            for chunk in wrap_cells(&format!("Limit: {limit}"), pad_w) {
                lines.push(Line::styled(
                    format!("{pad}{chunk}"),
                    self.theme.role(ThemeRole::Attention),
                ));
            }
        }
        if form.saved_login() {
            lines.push(group_gap());
            let warning = match form.old_login {
                OldLogin::Keep => {
                    "An earlier profile with this ID holds a saved login. Pick another Account ID or switch Saved login to replace it."
                }
                OldLogin::Delete => {
                    "Replacing saved login will overwrite existing credentials for this Account ID."
                }
            };
            for chunk in wrap_cells(warning, pad_w) {
                lines.push(Line::styled(
                    format!("{pad}{chunk}"),
                    self.theme.role(ThemeRole::Failure),
                ));
            }
        }
    }
}

/// What the line shows after its name.
fn field_value(form: &AddForm, row: Row, here: bool, width: usize) -> String {
    let typed = |value: &str, empty: &str| {
        if value.is_empty() && !here {
            return empty.to_owned();
        }
        // The end of a long value, where the typing happens, stays in view.
        let skipped = value.chars().count().saturating_sub(width);
        let shown: String = value.chars().skip(skipped).collect();
        let cursor = if here { "_" } else { "" };
        format!("[{shown}{cursor}]")
    };
    match row {
        Row::Create => form.create_label(),
        Row::Provider => format!("‹ {} ›", provider_display_name(form.provider)),
        Row::Name => {
            let default = form
                .preview
                .as_ref()
                .map(|preview| preview.default_id.as_str());
            match default {
                Some(default) if form.name.is_empty() => {
                    if here {
                        format!("[_] {default} (suggested)")
                    } else {
                        format!("{default} (suggested)")
                    }
                }
                _ => typed(&form.name, ""),
            }
        }
        Row::Binary => typed(&form.binary, "Default CLI"),
        Row::SavedLogin => match form.old_login {
            OldLogin::Keep => "‹ Keep existing ›",
            OldLogin::Delete => "‹ Replace saved login ›",
        }
        .to_owned(),
        Row::LogIn => if form.log_in { "●" } else { "○" }.to_owned(),
        Row::Tools => {
            let mark = if form.isolate_tools { "●" } else { "○" };
            let desc = if form.isolate_tools {
                "Isolated"
            } else {
                "Shared with home"
            };
            format!("{mark} {desc}")
        }
        Row::Advanced => if form.advanced { "Shown" } else { "Hidden" }.to_owned(),
        Row::Label => typed(&form.label, "None"),
        Row::Priority => typed(&form.priority, ""),
        Row::Share => typed(&form.share, "None"),
        Row::Cancel => String::new(),
    }
}

fn tools_value(form: &AddForm) -> &'static str {
    match form.provider {
        _ if !form.isolate_tools => "shared with real home (login still isolated)",
        ProviderKind::Claude | ProviderKind::Codex | ProviderKind::Copilot => {
            "isolated: provider login and gh are separate"
        }
        _ => "isolated: share only skills and settings",
    }
}

/// How to fill in the selected line.
const fn hint(row: Row) -> &'static str {
    match row {
        Row::Create => "Enter or Ctrl-G creates this profile.",
        Row::Provider => "Space or Left/Right chooses the agent.",
        Row::Name => "Leave blank for the suggested ID, or type a custom ID.",
        Row::LogIn => "Space toggles whether to sign in right after creating.",
        Row::Tools => "Space toggles tool isolation (logins are always isolated).",
        Row::Advanced => "Enter or Space shows label, priority, binary and extra sharing.",
        Row::SavedLogin => "Space or Left/Right chooses to keep or replace the saved login.",
        Row::Share => "Extra home paths to symlink, comma-separated (never logins).",
        Row::Priority => "Lower priority is preferred first (0 to 255).",
        Row::Binary => "Optional custom CLI path or binary name.",
        Row::Label => "Optional human-friendly label.",
        Row::Cancel => "Esc or Enter returns without creating an account.",
    }
}
