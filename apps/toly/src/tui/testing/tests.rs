use super::fixtures::{
    FIXED_NOW_RFC3339, FakeAccounts, IsolatedTestPaths, SAMPLE_COMBINING_TEXT, SAMPLE_LONG_PATH,
    SAMPLE_WIDE_TEXT, fixed_now,
};
use super::*;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use toly_core::ProviderKind;
use toly_store::ThemeSetting;

/// Draws a minimal borderless layout matching the redesign grid (header, body, reserved footer).
fn draw_grid_screen(
    viewport: Viewport,
    frame: &mut Frame<'_>,
    theme: &Theme,
    body_lines: Vec<Line<'static>>,
    footer_text: &str,
) {
    let area = viewport.area();
    frame.render_widget(Block::default().style(theme.base()), area);
    let body_height = viewport.rows.saturating_sub(2);
    let body_area = Rect::new(2, 1, viewport.columns.saturating_sub(4), body_height);
    frame.render_widget(Paragraph::new(body_lines), body_area);

    let footer_area = Rect::new(
        2,
        viewport.footer_row(),
        viewport.columns.saturating_sub(4),
        1,
    );
    frame.render_widget(
        Paragraph::new(Line::styled(footer_text.to_owned(), theme.muted())),
        footer_area,
    );
}

#[test]
fn helper_counts_display_cells() {
    assert_eq!(display_cells("a"), 1);
    assert_eq!(display_cells("e\u{0301}"), 1);
    assert_eq!(display_cells("あ"), 2);
    assert_eq!(display_cells("cafe\u{0301} あ"), 7);
    assert_eq!(display_cells(SAMPLE_COMBINING_TEXT), 11);
    assert_eq!(SAMPLE_COMBINING_TEXT.chars().count(), 14);
    assert_eq!(display_cells(SAMPLE_WIDE_TEXT), 20);
    assert_eq!(SAMPLE_WIDE_TEXT.chars().count(), 10);

    // Unmigrated rounded-border screen containing both a combining character and a wide glyph
    // must pass `assert_frame_invariants` at 80x24 when every row fills 80 display cells.
    let text = assert_frame_invariants(
        COLUMNS,
        ROWS,
        &[SAMPLE_COMBINING_TEXT, SAMPLE_WIDE_TEXT],
        |frame| {
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded);
            let inner = block.inner(frame.area());
            frame.render_widget(block, frame.area());
            let lines = vec![
                Line::raw(SAMPLE_COMBINING_TEXT),
                Line::raw(SAMPLE_WIDE_TEXT),
            ];
            frame.render_widget(Paragraph::new(lines), inner);
        },
    );
    assert!(text.contains(SAMPLE_COMBINING_TEXT));
    assert!(text.contains(SAMPLE_WIDE_TEXT));
}

#[test]
fn helper_catches_colour_in_monochrome() {
    for viewport in Viewport::ALL {
        let clean = RenderedFrame::draw(viewport, |frame| {
            let line = Line::from(Span::styled(
                "> Run",
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            ));
            frame.render_widget(Paragraph::new(line), frame.area());
        });
        assert!(
            clean
                .check_color_capability(ColorCapability::Monochrome)
                .is_ok(),
            "clean monochrome frame at {viewport} should pass"
        );
        clean.assert_monochrome();

        let foreground_leak = RenderedFrame::draw(viewport, |frame| {
            let line = Line::from(Span::styled("Error", Style::default().fg(Color::Red)));
            frame.render_widget(Paragraph::new(line), frame.area());
        });
        let fg_err = foreground_leak
            .check_color_capability(ColorCapability::Monochrome)
            .expect_err("monochrome check must reject non-reset fg colour");
        assert!(fg_err.contains("Red"), "unexpected error: {fg_err}");

        let background_leak = RenderedFrame::draw(viewport, |frame| {
            let line = Line::from(Span::styled(
                "Selected",
                Style::default().bg(Color::Rgb(23, 28, 22)),
            ));
            frame.render_widget(Paragraph::new(line), frame.area());
        });
        let bg_err = background_leak
            .check_color_capability(ColorCapability::Monochrome)
            .expect_err("monochrome check must reject non-reset bg colour");
        assert!(bg_err.contains("Rgb"), "unexpected error: {bg_err}");
    }
}

#[test]
fn helper_catches_overwritten_footer() {
    for viewport in Viewport::ALL {
        let valid = RenderedFrame::draw(viewport, |frame| {
            let footer_area = Rect::new(0, viewport.footer_row(), viewport.columns, 1);
            frame.render_widget(Paragraph::new("  Enter Run   / Menu   ? Help"), footer_area);
        });
        assert!(
            valid
                .check_reserved_footer(&["Enter Run", "/ Menu", "? Help"])
                .is_ok(),
            "valid footer at {viewport} should pass"
        );

        let overwritten = RenderedFrame::draw(viewport, |frame| {
            let footer_area = Rect::new(0, viewport.footer_row(), viewport.columns, 1);
            frame.render_widget(Paragraph::new("  Enter Run   / Menu   ? Help"), footer_area);
            // Simulate a body list overflowing into the reserved footer row.
            frame.render_widget(
                Paragraph::new("  leaked body row overwriting footer"),
                footer_area,
            );
        });
        let err = overwritten
            .check_reserved_footer(&["Enter Run", "/ Menu", "? Help"])
            .expect_err("overwritten footer must be caught");
        assert!(err.contains("reserved footer"), "unexpected error: {err}");

        let blank_footer = RenderedFrame::draw(viewport, |frame| {
            frame.render_widget(Paragraph::new("  Body only"), frame.area());
        });
        assert!(
            blank_footer.check_reserved_footer(&["? Help"]).is_err(),
            "blank footer row at {viewport} must fail"
        );
    }
}

#[test]
fn both_viewports_preserve_selection_marker() {
    let theme = ColorCapability::Monochrome.native_theme();
    let captured = RenderedFrame::draw_both_viewports(|viewport, frame| {
        draw_grid_screen(
            viewport,
            frame,
            &theme,
            vec![
                Line::raw("Toly / Launch"),
                Line::raw(""),
                Line::styled("  > Run Claude Code", theme.selected()),
                Line::raw("    Accounts (3)"),
                Line::raw("    Sessions"),
            ],
            "Enter Run   / Menu   ? Help",
        );
    });

    for (viewport, frame) in &captured {
        let text = frame.assert_layout_invariants(
            ColorCapability::Monochrome,
            &["Enter Run", "/ Menu", "? Help"],
            SELECTION_MARKER,
            &["Toly / Launch", "Run Claude Code", "Accounts (3)"],
        );
        assert!(text.contains("Sessions"), "missing item at {viewport}");
        frame.assert_text_style(
            "Run Claude Code",
            |cell| {
                cell.modifier.contains(Modifier::REVERSED)
                    && cell.modifier.contains(Modifier::BOLD)
                    && cell.fg == Color::Reset
                    && cell.bg == Color::Reset
            },
            "monochrome selection must use reversed+bold without colour",
        );
    }

    for viewport in Viewport::ALL {
        let missing = RenderedFrame::draw(viewport, |frame| {
            let lines = vec![
                Line::raw("    Run Claude Code"),
                Line::raw("    Accounts (3)"),
            ];
            frame.render_widget(Paragraph::new(lines), frame.area());
        });
        assert!(
            missing.check_unique_marker(SELECTION_MARKER).is_err(),
            "missing selection marker at {viewport} must fail"
        );

        let duplicated = RenderedFrame::draw(viewport, |frame| {
            let lines = vec![
                Line::raw("  > Run Claude Code"),
                Line::raw("  > Accounts (3)"),
            ];
            frame.render_widget(Paragraph::new(lines), frame.area());
        });
        let dup_err = duplicated
            .check_unique_marker(SELECTION_MARKER)
            .expect_err("duplicate selection marker must fail");
        assert!(
            dup_err.contains("found 2 times"),
            "unexpected duplicate error: {dup_err}"
        );
        assert!(
            duplicated.check_unique_marker("").is_err(),
            "empty marker must be rejected"
        );
    }
}

#[test]
fn wide_combining_and_long_path_preserve_bounds_and_coordinates() {
    let theme = ColorCapability::Monochrome.native_theme();
    for viewport in Viewport::ALL {
        let frame = RenderedFrame::draw(viewport, |frame| {
            draw_grid_screen(
                viewport,
                frame,
                &theme,
                vec![
                    Line::raw(format!("  {SAMPLE_WIDE_TEXT}  {SAMPLE_COMBINING_TEXT}")),
                    Line::styled(format!("  > {SAMPLE_LONG_PATH}"), theme.selected()),
                ],
                "Enter Open   Esc Back   ? Help",
            );
        });

        assert_eq!(frame.viewport(), viewport);
        assert_eq!(frame.buffer().area, viewport.area());
        frame.assert_bounds();
        frame.assert_monochrome();
        frame.assert_reserved_footer(&["Enter Open", "Esc Back", "? Help"]);
        frame.assert_unique_marker(SELECTION_MARKER);

        // Cell lookup after a wide glyph + combining text must map to display-cell columns.
        let (combining_x, combining_y) = frame
            .find_text(SAMPLE_COMBINING_TEXT)
            .expect("combining text present");
        assert_eq!(combining_y, 1);
        // 2-cell left inset + 2-cell prefix + 20-cell wide text + 2-cell gap = column 26.
        assert_eq!(combining_x, 26);
        frame.assert_cell_symbol(combining_x, combining_y, "c");

        let (wide_x, wide_y) = frame
            .find_text(SAMPLE_WIDE_TEXT)
            .expect("wide text present");
        assert_eq!((wide_x, wide_y), (4, 1));
        frame.assert_cell_symbol(wide_x, wide_y, "日");

        // Long path clips cleanly at the body boundary without overflowing the viewport.
        let (path_x, path_y) = frame.find_text("/home/developer").expect("path prefix");
        assert_eq!((path_x, path_y), (6, 2));
        assert!(frame.cell(viewport.columns, 0).is_none());
    }
}

#[test]
fn deterministic_buffer_to_text_stays_identical_across_renders() {
    let theme = ColorCapability::Monochrome.native_theme();
    let render = || {
        RenderedFrame::draw(Viewport::MINIMUM, |frame| {
            draw_grid_screen(
                Viewport::MINIMUM,
                frame,
                &theme,
                vec![
                    Line::raw(format!("  {SAMPLE_WIDE_TEXT}")),
                    Line::styled(format!("  > {SAMPLE_COMBINING_TEXT}"), theme.selected()),
                ],
                "Enter Run   ? Help",
            );
        })
        .text()
    };

    let first = render();
    let second = render();
    assert_eq!(first, second);
    assert!(first.ends_with('\n'));
    // Wide glyphs must not emit phantom trailing spaces from ratatui's hidden continuation cell.
    assert!(first.contains(&format!("  {SAMPLE_WIDE_TEXT}\n")));
}

#[test]
fn deliberate_out_of_bounds_and_wide_glyph_corruption_are_caught() {
    for viewport in Viewport::ALL {
        let frame = RenderedFrame::draw(viewport, |frame| {
            frame.render_widget(Paragraph::new("ok"), frame.area());
        });
        assert!(
            frame.check_cell_symbol(viewport.columns, 0, " ").is_err(),
            "out-of-bounds x must fail at {viewport}"
        );
        assert!(
            frame.check_cell_symbol(0, viewport.rows, " ").is_err(),
            "out-of-bounds y must fail at {viewport}"
        );
        assert!(
            frame.check_cell_symbol(0, 0, "x").is_err(),
            "wrong cell symbol must fail"
        );
        assert!(
            frame.check_cell_modifier(0, 0, Modifier::BOLD).is_err(),
            "missing modifier must fail"
        );
        assert!(
            frame
                .check_cell_style(0, 0, Style::default().fg(Color::Green))
                .is_err(),
            "style mismatch must fail"
        );
    }

    // Overwritten trailing continuation cell of a wide glyph must be caught by `check_bounds`.
    let mut split_buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    split_buf[(0, 0)].set_symbol("あ");
    split_buf[(1, 0)].set_symbol("X");
    let split_err = RenderedFrame::from_buffer(split_buf)
        .check_bounds()
        .expect_err("overwritten wide continuation cell must fail");
    assert!(
        split_err.contains("overwritten"),
        "unexpected error: {split_err}"
    );

    // Wide glyph placed on the right-most column overflows the viewport width.
    let mut overflow_buf = Buffer::empty(Rect::new(0, 0, 10, 2));
    overflow_buf[(9, 0)].set_symbol("あ");
    let overflow_err = RenderedFrame::from_buffer(overflow_buf)
        .check_bounds()
        .expect_err("wide glyph at last column must fail");
    assert!(
        overflow_err.contains("overflows right edge"),
        "unexpected error: {overflow_err}"
    );
}

#[test]
fn capability_fixtures_verify_native_basic16_ansi256_and_no_color_styles() {
    // Monochrome (`NO_COLOR=1`) overrides even explicit Dark/Light themes.
    for setting in [ThemeSetting::Auto, ThemeSetting::Dark, ThemeSetting::Light] {
        let mono = ColorCapability::Monochrome.theme(setting);
        let frame = RenderedFrame::draw(Viewport::MINIMUM, |frame| {
            draw_grid_screen(
                Viewport::MINIMUM,
                frame,
                &mono,
                vec![
                    Line::styled("  Title", mono.heading()),
                    Line::styled("  > Ready", mono.selected()),
                    Line::styled("  Warning", mono.warn()),
                    Line::styled("  Error", mono.danger()),
                ],
                "Enter Run   ? Help",
            );
        });
        frame.assert_monochrome();
    }

    // Native TrueColor leaves paper/ink (`base`) untouched while colouring semantic accents.
    let native = ColorCapability::TrueColor.native_theme();
    let native_frame = RenderedFrame::draw(Viewport::MINIMUM, |frame| {
        draw_grid_screen(
            Viewport::MINIMUM,
            frame,
            &native,
            vec![
                Line::styled("  Ready", native.leaf()),
                Line::styled("  > Action", native.selected()),
            ],
            "Enter Run   ? Help",
        );
    });
    native_frame.assert_bounds();
    native_frame.assert_cell_style(0, 0, Style::default());
    native_frame.assert_text_style(
        "Ready",
        |cell| matches!(cell.fg, Color::Rgb(_, _, _)),
        "native truecolor semantic accent should emit RGB fg",
    );
    native_frame.assert_text_style(
        "Action",
        |cell| cell.modifier.contains(Modifier::REVERSED | Modifier::BOLD),
        "native selection should remain reversed+bold",
    );

    // Basic-16 capability permits named ANSI colours and catches Indexed/Rgb leaks.
    let basic_ok = RenderedFrame::draw(Viewport::MINIMUM, |frame| {
        let lines = vec![
            Line::styled("Ready", Style::default().fg(Color::Green)),
            Line::styled("Warn", Style::default().fg(Color::Yellow)),
            Line::styled("Fail", Style::default().fg(Color::LightRed)),
        ];
        frame.render_widget(Paragraph::new(lines), frame.area());
    });
    basic_ok.assert_color_capability(ColorCapability::Basic16);

    let indexed_leak = RenderedFrame::draw(Viewport::MINIMUM, |frame| {
        frame.render_widget(
            Paragraph::new(Line::styled(
                "Indexed",
                Style::default().fg(Color::Indexed(108)),
            )),
            frame.area(),
        );
    });
    assert!(
        indexed_leak
            .check_color_capability(ColorCapability::Basic16)
            .is_err(),
        "Basic16 must reject 256-palette Color::Indexed"
    );
    indexed_leak.assert_color_capability(ColorCapability::Ansi256);

    let rgb_leak = RenderedFrame::draw(Viewport::MINIMUM, |frame| {
        frame.render_widget(
            Paragraph::new(Line::styled(
                "True",
                Style::default().fg(Color::Rgb(143, 181, 115)),
            )),
            frame.area(),
        );
    });
    assert!(
        rgb_leak
            .check_color_capability(ColorCapability::Basic16)
            .is_err(),
        "Basic16 must reject RGB colours"
    );
    assert!(
        rgb_leak
            .check_color_capability(ColorCapability::Ansi256)
            .is_err(),
        "Ansi256 must reject RGB colours"
    );
    rgb_leak.assert_color_capability(ColorCapability::TrueColor);
    // Ensure Basic16 env fixture resolves a Theme cleanly without panicking.
    let _basic_theme = ColorCapability::Basic16.native_theme();
}

#[test]
fn fake_clock_data_and_isolated_paths_are_deterministic_and_sandboxed() {
    let now = fixed_now();
    assert_eq!(now.to_rfc3339(), "2026-01-15T12:00:00+00:00");
    assert_eq!(FIXED_NOW_RFC3339, "2026-01-15T12:00:00Z");

    let mix = FakeAccounts::standard_mix();
    assert_eq!(mix.now(), now);
    assert_eq!(mix.accounts().len(), 4);
    assert_eq!(mix.statuses().len(), 4);
    assert_eq!(mix.accounts()[0].provider, ProviderKind::Claude);
    assert_eq!(mix.accounts()[1].provider, ProviderKind::Codex);
    assert!(!mix.accounts()[3].enabled);

    let unmeasured = FakeAccounts::default().add_unmeasured(
        "opencode-free",
        ProviderKind::Opencode,
        SAMPLE_WIDE_TEXT,
    );
    assert_eq!(unmeasured.statuses()[0].windows.len(), 0);
    assert_eq!(unmeasured.accounts()[0].label.as_str(), SAMPLE_WIDE_TEXT);

    let paths = IsolatedTestPaths::new();
    let env = paths.env_map();
    assert!(paths.home().is_dir());
    assert!(paths.xdg_config_home().is_dir());
    assert_eq!(env.get("HOME").expect("HOME"), paths.home().as_os_str());
    assert!(env.contains_key("XDG_CONFIG_HOME"));
    assert!(env.contains_key("XDG_DATA_HOME"));
    assert!(env.contains_key("XDG_CACHE_HOME"));
    assert!(env.contains_key("XDG_STATE_HOME"));

    // Legacy helpers remain usable across `VIEWPORTS`.
    assert_eq!(VIEWPORTS, [(80, 24), (128, 38)]);
    assert_eq!(TARGET_VIEWPORTS, [(80, 24), (120, 40), (200, 55)]);
    assert_eq!(
        Viewport::TARGETS,
        [Viewport::COMPACT, Viewport::LAPTOP, Viewport::FULL_SCREEN]
    );
    let legacy_rows = rows_drawn(|frame| {
        frame.render_widget(Paragraph::new("hello   world"), frame.area());
    });
    assert_eq!(legacy_rows.len(), usize::from(ROWS));
    assert!(with_single_spaces(&legacy_rows).starts_with("hello world"));
}

#[test]
fn target_viewports_semantic_roles_and_density_helpers_work_and_catch_regressions() {
    let theme = ColorCapability::Basic16.native_theme();
    let targets = RenderedFrame::draw_target_viewports(|viewport, frame| {
        let area = viewport.area();
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(
                    "  Toly / Launch",
                    theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
                ),
                Line::styled("  Ready", theme.role(ThemeRole::Healthy)),
                Line::styled("  Cooldown", theme.role(ThemeRole::Attention)),
                Line::styled("  Error", theme.role(ThemeRole::Failure)),
                Line::styled("  > Run", theme.role(ThemeRole::Selection)),
            ]),
            area,
        );
        let footer_y = if viewport == Viewport::COMPACT {
            viewport.footer_row()
        } else {
            6
        };
        frame.render_widget(
            Paragraph::new("  Enter Run  / Menu  ? Help"),
            Rect::new(0, footer_y, viewport.columns, 1),
        );
    });

    assert_eq!(targets[0].0, Viewport::COMPACT);
    assert_eq!(targets[1].0, Viewport::LAPTOP);
    assert_eq!(targets[2].0, Viewport::FULL_SCREEN);

    for (viewport, frame) in &targets {
        frame.assert_bounds();
        frame.assert_color_capability(ColorCapability::Basic16);
        frame.assert_theme_roles(
            &theme,
            &[
                ("Ready", ThemeRole::Healthy),
                ("Cooldown", ThemeRole::Attention),
                ("Error", ThemeRole::Failure),
                ("> Run", ThemeRole::Selection),
            ],
        );
        frame.assert_text_has_modifier("Toly / Launch", Modifier::BOLD);
        assert!(
            frame
                .check_text_role("Ready", &theme, ThemeRole::Failure)
                .is_err(),
            "mismatched semantic role must fail"
        );
        let expected_footer_y = if *viewport == Viewport::COMPACT {
            viewport.footer_row()
        } else {
            6
        };
        frame.assert_footer_at(expected_footer_y, &["Enter Run", "/ Menu", "? Help"]);
    }

    // Density check: passes when >= 2/3 filled on both axes, fails on narrow column, short height,
    // or empty paragraph allocation.
    let body = Rect::new(2, 3, 96, 12);
    let gutter = Rect::new(58, 3, 4, 12);
    let dense = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        for y in body.top()..body.bottom() {
            let left = "A".repeat(50);
            let right = "B".repeat(32);
            frame.render_widget(Paragraph::new(left), Rect::new(2, y, 56, 1));
            frame.render_widget(Paragraph::new(right), Rect::new(62, y, 36, 1));
        }
    });
    let mut extents = RecordedExtents::new();
    extents.record(Rect::new(2, 3, 56, 12));
    for y in body.top()..body.bottom() {
        extents.record_span(62, y, 36);
    }
    let measured = dense.assert_body_density(body, Some(gutter), Some(&extents), true);
    assert_eq!(measured.available_cells, 92 * 12);
    assert_eq!(measured.occupied_cells, 82 * 12);

    // Narrow-column regression (uses only 30 of 92 usable columns) must fail horizontal density.
    let narrow_only = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        for y in body.top()..body.bottom() {
            frame.render_widget(Paragraph::new("X".repeat(30)), Rect::new(2, y, 30, 1));
        }
    });
    let narrow_err = narrow_only
        .check_body_density(body, Some(gutter), None, true)
        .expect_err("narrow column leaving > 1/3 empty must fail");
    assert!(narrow_err.contains("horizontal"), "{narrow_err}");

    // Empty paragraph allocation inside recorded extents must not count as occupied cells.
    let empty_para = RenderedFrame::draw(Viewport::LAPTOP, |frame| {
        frame.render_widget(Paragraph::new("   "), Rect::new(2, 3, 56, 12));
    });
    let empty_err = empty_para
        .check_body_density(body, Some(gutter), Some(&extents), true)
        .expect_err("empty paragraph must count 0 occupied cells");
    assert!(empty_err.contains("body density too low"), "{empty_err}");

    // Out-of-bounds or gutter-overlapping recorded extent must fail.
    let mut bad_extents = RecordedExtents::new();
    bad_extents.record(Rect::new(57, 3, 4, 2));
    assert!(
        dense
            .check_recorded_extents(body, Some(gutter), &bad_extents)
            .is_err()
    );
}
