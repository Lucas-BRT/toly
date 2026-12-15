//! Foundation shell, cell-width, passive-split, and golden `foundation-shell` tests.

use super::{
    ShellHints, ShellSpec, ShellSplit, ShellStatus, action_line, budget_footer_hints,
    display_width, fit_cells, fit_path_cells, group_gap, render_passive_preview, render_shell,
    wrap_cells,
};
use crate::tui::quota::{QuotaReading, health_label};
use crate::tui::testing::assert_local_snapshot;
use crate::tui::theme::{ColorCapability, Theme, ThemeRole};
use chrono::{DateTime, TimeDelta, Utc};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use toly_core::{AccountHealth, AccountStatus, ModelBucket, QuotaWindow, RemainingPercent};
use toly_store::ThemeSetting;

const FIXED_NOW: &str = "2026-01-15T12:00:00Z";

fn render_rows_with_theme(
    width: u16,
    height: u16,
    theme: &Theme,
    spec: &ShellSpec<'_>,
    draw_body: impl FnOnce(&mut ratatui::Frame<'_>, super::ShellRegions),
) -> (Vec<String>, super::ShellRegions) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
    let mut captured = None;
    terminal
        .draw(|frame| {
            let regions = render_shell(frame, frame.area(), spec, theme).expect("shell fits");
            draw_body(frame, regions);
            captured = Some(regions);
        })
        .expect("draw");
    let rows = terminal
        .backend()
        .buffer()
        .content()
        .chunks(usize::from(width))
        .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
        .collect();
    (rows, captured.expect("regions"))
}

#[test]
fn shell_reserves_footer_at_minimum() {
    let theme = Theme::default();
    let spec = ShellSpec {
        title: "Launch",
        title_right: Some("2 ready"),
        context: "~/Projects/toly, most-quota",
        selected_action: Some("Run"),
        hints: ShellHints {
            esc_label: Some("Back"),
            menu: true,
            help: true,
            secondary: &[
                ("o", "Options"),
                ("c", "Continue last"),
                ("a", "Add account"),
                ("i", "Import installed CLIs"),
                ("r", "Probe all accounts"),
            ],
            override_mode: None,
        },
        status: Some(ShellStatus {
            text: "Ready, claude-work [###..] 62% left",
            role: ThemeRole::Healthy,
        }),
        split: ShellSplit::SingleColumn,
    };
    let overflow_body: Vec<String> = (1..=30).map(|i| format!("  Row {i}")).collect();
    let (rows, regions) = render_rows_with_theme(80, 24, &theme, &spec, |frame, regions| {
        frame.render_widget(Paragraph::new(overflow_body.join("\n")), regions.primary);
    });

    assert_eq!(regions.body.height, 20);
    assert_eq!(regions.footer.y, 23);

    for (idx, row) in rows.iter().enumerate() {
        assert!(row.starts_with("  "), "row {idx} missing left inset: {row}");
        assert!(row.ends_with("  "), "row {idx} missing right inset: {row}");
    }
    assert!(
        rows[0].trim().is_empty(),
        "top inset must remain blank: {}",
        rows[0]
    );
    assert!(
        rows[21].contains("Ready, claude-work"),
        "row 21 status: {}",
        rows[21]
    );
    assert!(
        rows[22].trim().is_empty(),
        "row 22 gap must be blank: {}",
        rows[22]
    );
    let footer = &rows[23];
    assert!(footer.contains("Enter Run"), "footer: {footer}");
    assert!(footer.contains("Esc Back"), "footer: {footer}");
    assert!(footer.contains("/ Menu"), "footer: {footer}");
    assert!(footer.contains("? Help"), "footer: {footer}");
    assert!(
        !footer.contains("Row 24"),
        "body leaked into footer: {footer}"
    );
    // Whole optional hints only: "Import installed CLIs" was dropped, not clipped mid-word.
    assert!(
        !footer.contains("Import") && !footer.contains("Probe"),
        "overflowing secondary hint should be dropped whole: {footer}"
    );

    // Also verify budget_footer_hints preserves reserved hints even with very tight width (35 cells).
    let budgeted = budget_footer_hints(Some("Run"), &spec.hints, 35);
    let joined: Vec<String> = budgeted
        .iter()
        .map(|h| format!("{} {}", h.key, h.label))
        .collect();
    let line = joined.join("  ");
    assert!(display_width(&line) <= 35, "{line}");
    assert!(line.contains("Enter Run"), "{line}");
    assert!(line.contains("Esc Back"), "{line}");
    assert!(line.contains("/ Menu"), "{line}");
    assert!(line.contains("? Help"), "{line}");
}

#[test]
fn footer_shows_project_branch_until_hints_need_the_width() {
    let theme = Theme::default();
    let spec = ShellSpec {
        title: "Launch",
        title_right: None,
        context: "~/Projects/toly (main)",
        selected_action: Some("Run"),
        hints: ShellHints {
            esc_label: None,
            menu: true,
            help: true,
            secondary: &[("o", "Options")],
            override_mode: None,
        },
        status: None,
        split: ShellSplit::SingleColumn,
    };
    let (rows, _) = render_rows_with_theme(80, 24, &theme, &spec, |_, _| {});
    assert!(rows[23].contains('('), "footer context: {}", rows[23]);
    assert!(!rows[0].contains("Launch"), "title row: {}", rows[0]);

    let crowded = ShellSpec {
        hints: ShellHints {
            esc_label: Some("Back"),
            menu: true,
            help: true,
            secondary: &[
                ("o", "Options"),
                ("c", "Continue last"),
                ("a", "Add account"),
            ],
            override_mode: None,
        },
        ..spec
    };
    let (rows, _) = render_rows_with_theme(80, 24, &theme, &crowded, |_, _| {});
    assert!(!rows[23].contains("(main)"), "crowded footer: {}", rows[23]);
}

#[test]
fn wide_preview_has_no_focus() {
    let theme = Theme::default();
    let spec = ShellSpec {
        title: "Accounts",
        title_right: Some("2 accounts"),
        context: "Sorted by state",
        selected_action: Some("Details"),
        hints: ShellHints {
            esc_label: Some("Back"),
            menu: true,
            help: true,
            secondary: &[],
            override_mode: None,
        },
        status: None,
        split: ShellSplit::PassivePreview,
    };

    for (w, h, expect_split) in [
        (80, 24, false),
        (119, 30, false),
        (120, 29, false),
        (120, 30, true),
        (128, 38, true),
    ] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("test terminal");
        let mut captured = None;
        terminal
            .draw(|frame| {
                let regions = render_shell(frame, frame.area(), &spec, &theme).expect("fits");
                if let Some(preview) = regions.preview {
                    render_passive_preview(
                        frame,
                        preview,
                        Some("Account summary"),
                        &[
                            Line::raw("Provider: Claude"),
                            Line::raw("Quota: [###..] 62% left"),
                        ],
                        &theme,
                    );
                }
                captured = Some(regions);
            })
            .expect("draw");
        let regions = captured.expect("shell fits");
        assert_eq!(regions.preview.is_some(), expect_split, "size {w}x{h}");
        assert!(!regions.preview_has_focus());
        if let Some(preview) = regions.preview {
            assert_eq!(regions.surface.width, w);
            let inner_w = w - 4;
            let narrow = ((inner_w - 4) * 40) / 100;
            let wide = (inner_w - 4) - narrow;
            assert_eq!(regions.primary.width, wide);
            assert_eq!(preview.x - regions.primary.right(), 4);
            assert_eq!(preview.width, narrow);

            let buffer = terminal.backend().buffer();
            for y in preview.y..preview.bottom() {
                let mut row_text = String::new();
                for x in preview.x..preview.right() {
                    let cell = &buffer[(x, y)];
                    assert!(
                        !cell.modifier.contains(Modifier::REVERSED),
                        "preview cell ({x},{y}) must never carry selection highlight"
                    );
                    row_text.push_str(cell.symbol());
                }
                assert!(
                    !row_text.contains("> "),
                    "preview must never carry selection prefix: {row_text}"
                );
            }
        }
    }
}

#[test]
fn long_ids_fit_display_cells() {
    let wide_id = "claude-中文字-e\u{0301}-very-long-account-identifier-1234567890";
    let fitted = fit_cells(wide_id, 18);
    assert!(
        display_width(&fitted) <= 18,
        "fitted width {} > 18: {fitted}",
        display_width(&fitted)
    );
    assert!(fitted.ends_with('…'), "expected ellipsis: {fitted}");

    // Combining mark must stay with `'e'` or both be omitted before `'…'`.
    let combining_case = fit_cells("abcdefe\u{0301}ghij", 8);
    assert_eq!(combining_case, "abcdefe\u{0301}…");
    assert_eq!(display_width(&combining_case), 8);

    let combining_tight = fit_cells("abcdefe\u{0301}ghij", 7);
    assert_eq!(combining_tight, "abcdef…");
    assert_eq!(display_width(&combining_tight), 7);

    // Wide CJK boundary: cannot fit a 2-cell glyph in 1 remaining cell before `…`.
    let cjk = fit_cells("ab中cd", 4);
    assert_eq!(cjk, "ab…");
    assert_eq!(display_width(&cjk), 3);

    let path = "/home/developer/very-long-workspace-root/sub/project-alpha";
    let fitted_path = fit_path_cells(path, 30);
    assert!(display_width(&fitted_path) <= 30, "{fitted_path}");
    assert!(
        fitted_path.ends_with("/project-alpha"),
        "lost last path component: {fitted_path}"
    );

    let wrapped = wrap_cells(wide_id, 16);
    assert!(wrapped.iter().all(|line| display_width(line) <= 16));
}

#[test]
#[allow(clippy::too_many_lines)]
fn foundation_shell_golden_and_no_color_accept() {
    let now: DateTime<Utc> = FIXED_NOW.parse().expect("instant");
    let bucket = ModelBucket::default_bucket();
    let mut ready_status = AccountStatus::empty("claude-work".parse().expect("id"));
    ready_status.last_probed_at = Some(now);
    ready_status.windows.push(QuotaWindow {
        window_name: "5h".to_owned(),
        bucket: bucket.clone(),
        remaining: RemainingPercent::rounded_up(62.0),
        resets_at: Some(now + TimeDelta::hours(2)),
        remaining_hundredths: None,
    });
    let ready_reading = QuotaReading::from_status(Some(&ready_status), &bucket, now);
    let unknown_reading = QuotaReading::from_status(None, &bucket, now);

    let spec = ShellSpec {
        title: "Launch",
        title_right: Some("2 accounts"),
        context: "~/Projects/toly, policy most-quota",
        selected_action: Some("Run"),
        hints: ShellHints {
            esc_label: Some("Back"),
            menu: true,
            help: true,
            secondary: &[("o", "Options"), ("a", "Add")],
            override_mode: None,
        },
        status: Some(ShellStatus {
            text: "claude-work Ready, 5h [###..] 62% left",
            role: ThemeRole::Healthy,
        }),
        split: ShellSplit::PassivePreview,
    };

    let render_body =
        |frame: &mut ratatui::Frame<'_>, regions: super::ShellRegions, theme: &Theme| {
            let width = usize::from(regions.primary.width);
            let lines = vec![
                action_line(
                    theme,
                    true,
                    &format!(
                        "Run claude-work, {}  {}",
                        health_label(AccountHealth::Ready),
                        ready_reading.format_with_track()
                    ),
                    width,
                ),
                action_line(
                    theme,
                    false,
                    &format!(
                        "Run codex-new, {}  {}",
                        health_label(AccountHealth::Unknown),
                        unknown_reading.format_with_track()
                    ),
                    width,
                ),
                group_gap(),
                action_line(theme, false, "Options", width),
                action_line(theme, false, "Accounts", width),
            ];
            frame.render_widget(Paragraph::new(lines), regions.primary);
            if let Some(preview) = regions.preview {
                render_passive_preview(
                    frame,
                    preview,
                    Some("Selected candidate"),
                    &[
                        Line::raw("Account: claude-work (Claude)"),
                        Line::raw(format!("5h window: {}", ready_reading.format_with_track())),
                        Line::raw(format!("Fallback: {}", unknown_reading.format_with_track())),
                    ],
                    theme,
                );
            }
        };

    let mono_theme = Theme::with_capability(ThemeSetting::Dark, ColorCapability::Monochrome, false);
    let (rows_80, _) = render_rows_with_theme(80, 24, &mono_theme, &spec, |frame, regions| {
        render_body(frame, regions, &mono_theme);
    });
    let snapshot_text = format!(
        "{}\n",
        rows_80
            .iter()
            .map(|row| row.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        !snapshot_text.contains('·'),
        "shared shell snapshot contains a middle dot"
    );
    assert_local_snapshot("foundation-shell", &snapshot_text);

    // Also verify 128x38 under NO_COLOR renders both split panes cleanly with zero colours.
    let mut terminal = Terminal::new(TestBackend::new(128, 38)).expect("test terminal");
    terminal
        .draw(|frame| {
            let regions = render_shell(frame, frame.area(), &spec, &mono_theme).expect("fits");
            assert!(regions.has_split());
            assert!(!regions.preview_has_focus());
            render_body(frame, regions, &mono_theme);
        })
        .expect("draw 128x38");
    for cell in terminal.backend().buffer().content() {
        assert_eq!(cell.fg, ratatui::style::Color::Reset);
        assert_eq!(cell.bg, ratatui::style::Color::Reset);
    }
}
