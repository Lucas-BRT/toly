//! TDD and invariant tests for the responsive three-tier shell geometry, ordered unequal
//! tracks, spanning bands, attached/pinned footer, and resize stability.

use super::{
    BodyTracks, FooterBehavior, ResponsiveShellSpec, SIDE_INSET, ShellHints, ShellLayout,
    ShellStatus, ShellTier, SpanningBands, TRACK_GUTTER_WIDTH, TrackOrder, action_line,
    clip_line_cells, display_width, fit_cells, render_clipped_lines, render_passive_track,
    render_responsive_shell, scroll_offset, wrap_prose,
};
use crate::tui::quota::{QuotaReading, health_label, health_style};
use crate::tui::testing::fixtures::{FakeAccounts, SAMPLE_LONG_PATH, SAMPLE_WIDE_TEXT};
use crate::tui::testing::{
    ColorCapability, RecordedExtents, RenderedFrame, SELECTION_MARKER, Viewport,
};
use crate::tui::theme::{Theme, ThemeRole};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use toly_core::{AccountHealth, ModelBucket, ProviderKind};

fn base_spec(
    tracks: BodyTracks,
    bands: SpanningBands,
    footer: FooterBehavior,
    status: Option<ShellStatus<'_>>,
) -> ResponsiveShellSpec<'_> {
    ResponsiveShellSpec {
        title: "Toly / Accounts",
        title_right: Some("8 accounts"),
        context: "~/Projects/demo · problems first",
        selected_action: Some("Details"),
        hints: ShellHints {
            esc_label: Some("Back"),
            menu: true,
            help: true,
            secondary: &[("f", "Filters"), ("a", "Add"), ("r", "Probe")],
            override_mode: None,
        },
        status,
        tracks,
        bands,
        footer,
    }
}

#[test]
fn full_screen_uses_both_outer_tracks() {
    let theme = Theme::default();
    for (width, height, expected_narrow, expected_wide) in [
        (160u16, 50u16, 60u16, 92u16),
        (200, 55, 76, 116),
        (220, 60, 84, 128),
    ] {
        let area = Rect::new(0, 0, width, height);
        let wider_first = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 10 },
            false,
        )
        .expect("full screen fits");

        assert_eq!(wider_first.tier, ShellTier::FullScreen, "{width}x{height}");
        assert_eq!(
            wider_first.surface, area,
            "surface must be uncapped at {width}x{height}"
        );
        let tracks = wider_first
            .tracks
            .expect("full screen must compute two tracks");
        assert_eq!(tracks.left.x, SIDE_INSET);
        assert_eq!(tracks.left.width, expected_wide);
        assert_eq!(tracks.gutter.width, TRACK_GUTTER_WIDTH);
        assert_eq!(tracks.right.width, expected_narrow);
        assert_eq!(tracks.right.right(), width - SIDE_INSET);

        let narrower_first = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 10 },
            false,
        )
        .expect("full screen fits");
        let narrow_tracks = narrower_first.tracks.expect("tracks");
        assert_eq!(narrow_tracks.left.width, expected_narrow);
        assert_eq!(narrow_tracks.right.width, expected_wide);
        assert_eq!(narrow_tracks.narrower(), narrow_tracks.left);
        assert_eq!(narrow_tracks.wider(), narrow_tracks.right);

        // Verify actual rendered text lands in both outer tracks up to the 2-cell inset.
        let spec = base_spec(
            BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 4 },
            None,
        );
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        let mut captured = None;
        terminal
            .draw(|frame| {
                let regions =
                    render_responsive_shell(frame, frame.area(), &spec, &theme).expect("draws");
                let pair = regions.tracks.expect("tracks");
                frame.render_widget(
                    Paragraph::new(vec![action_line(
                        &theme,
                        true,
                        "Run Claude Code",
                        usize::from(pair.left.width),
                    )]),
                    pair.left,
                );
                let right_text = format!(
                    "{}END",
                    ".".repeat(usize::from(pair.right.width).saturating_sub(3))
                );
                frame.render_widget(Paragraph::new(right_text), pair.right);
                captured = Some(regions);
            })
            .expect("draw");
        let regions = captured.expect("regions");
        let pair = regions.tracks.expect("tracks");
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(SIDE_INSET, pair.left.y)].symbol(), ">");
        assert_eq!(buffer[(width - SIDE_INSET - 1, pair.right.y)].symbol(), "D");
    }
}

#[test]
fn short_content_attaches_hints() {
    let theme = Theme::default();
    for (width, height) in [(120u16, 40u16), (160, 50), (200, 55), (220, 60)] {
        // Without status: 6 content rows (y=3..9), 1 blank gap (y=9), footer attached at y=10.
        let spec = base_spec(
            BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 6 },
            None,
        );
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        let mut captured = None;
        terminal
            .draw(|frame| {
                captured = render_responsive_shell(frame, frame.area(), &spec, &theme);
            })
            .expect("draw");
        let regions = captured.expect("fits");
        assert!(regions.footer_attached, "{width}x{height} should attach");
        assert!(!regions.overflow);
        assert_eq!(regions.body.y, 3);
        assert_eq!(regions.body.height, 6);
        assert_eq!(regions.footer.y, 10);
        assert!(regions.footer.y < height - 1);

        // With status: status sits immediately below content (y=9), footer at y=10.
        let with_status = base_spec(
            BodyTracks::TwoTracks(TrackOrder::NarrowerFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 6 },
            Some(ShellStatus {
                text: "codex-home needs login · l Log in",
                role: ThemeRole::Attention,
            }),
        );
        let regions_status = ShellLayout::compute_responsive(
            Rect::new(0, 0, width, height),
            with_status.tracks,
            with_status.bands,
            with_status.footer,
            true,
        )
        .expect("fits");
        assert!(regions_status.footer_attached);
        assert_eq!(regions_status.status.y, 9);
        assert_eq!(regions_status.footer.y, 10);
    }
}

#[test]
fn overflow_pins_hints_and_keeps_last_row_reachable() {
    let theme = Theme::default();
    for (width, height, has_status) in [
        (80u16, 24u16, true),
        (80, 24, false),
        (120, 40, false),
        (120, 40, true),
        (200, 55, false),
        (200, 55, true),
        (220, 60, true),
    ] {
        let total_rows = 90usize;
        let status = has_status.then_some(ShellStatus {
            text: "More items below · scroll to continue",
            role: ThemeRole::Supporting,
        });
        let spec = base_spec(
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive {
                content_rows: u16::try_from(total_rows).expect("rows"),
            },
            status,
        );
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        let mut captured = None;
        terminal
            .draw(|frame| {
                let regions =
                    render_responsive_shell(frame, frame.area(), &spec, &theme).expect("fits");
                let visible_h = usize::from(regions.primary.height);
                let offset = scroll_offset(total_rows - 1, visible_h);
                let visible_lines: Vec<Line<'static>> = (1..=total_rows)
                    .skip(offset)
                    .take(visible_h)
                    .map(|idx| {
                        action_line(
                            &theme,
                            idx == total_rows,
                            &format!("Record #{idx}"),
                            usize::from(regions.primary.width),
                        )
                    })
                    .collect();
                frame.render_widget(Paragraph::new(visible_lines), regions.primary);
                captured = Some(regions);
            })
            .expect("draw");
        let regions = captured.expect("fits");
        assert!(regions.overflow, "{width}x{height} status={has_status}");
        assert!(!regions.footer_attached);
        assert_eq!(regions.footer.y, height - 1);
        if has_status {
            assert_eq!(regions.status.height, 1);
            assert!(regions.body.bottom() <= regions.status.y);
            if regions.tier != ShellTier::Compact {
                assert_eq!(regions.status.y, height - 2);
                assert_eq!(regions.body.bottom(), regions.status.y);
            }
        } else if regions.tier != ShellTier::Compact {
            // Preceding row is NOT reserved when status is absent.
            assert_eq!(regions.body.bottom(), regions.footer.y);
        }

        let rows: Vec<String> = terminal
            .backend()
            .buffer()
            .content()
            .chunks(usize::from(width))
            .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
            .collect();
        let last_body_row = &rows[usize::from(regions.primary.bottom() - 1)];
        assert!(
            last_body_row.contains("> Record #90"),
            "last row unreachable at {width}x{height} status={has_status}: {last_body_row}"
        );
        assert!(rows[usize::from(height - 1)].contains("Enter Details"));
    }
}

#[test]
fn mixed_dimensions_choose_largest_fitting_tier() {
    let cases = [
        // Below minimum
        (79, 24, None),
        (80, 23, None),
        (79, 55, None),
        (200, 23, None),
        // Compact: 80x24 and just below Laptop width or height
        (80, 24, Some(ShellTier::Compact)),
        (119, 30, Some(ShellTier::Compact)),
        (119, 55, Some(ShellTier::Compact)),
        (120, 29, Some(ShellTier::Compact)),
        (160, 29, Some(ShellTier::Compact)),
        (220, 24, Some(ShellTier::Compact)),
        // Laptop: 120x30 and just below FullScreen width or height
        (120, 30, Some(ShellTier::Laptop)),
        (120, 40, Some(ShellTier::Laptop)),
        (159, 50, Some(ShellTier::Laptop)),
        (159, 60, Some(ShellTier::Laptop)),
        (160, 49, Some(ShellTier::Laptop)),
        (200, 49, Some(ShellTier::Laptop)),
        (220, 49, Some(ShellTier::Laptop)),
        // FullScreen: >= 160x50
        (160, 50, Some(ShellTier::FullScreen)),
        (200, 55, Some(ShellTier::FullScreen)),
        (220, 60, Some(ShellTier::FullScreen)),
    ];

    for (w, h, expected) in cases {
        let area = Rect::new(0, 0, w, h);
        assert_eq!(ShellTier::for_area(area), expected, "tier for {w}x{h}");
        let regions = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 10 },
            false,
        );
        assert_eq!(regions.map(|r| r.tier), expected, "layout tier for {w}x{h}");
        if let Some(r) = regions {
            assert_eq!(r.surface, area, "uncapped surface at {w}x{h}");
            assert_eq!(
                r.tracks.is_some(),
                expected.is_some_and(ShellTier::supports_tracks),
                "tracks presence at {w}x{h}"
            );
        }
    }

    // Wide/short resize sequence: FullScreen -> Laptop -> Compact -> FullScreen.
    let sequence = [
        (200, 55, ShellTier::FullScreen, true, 51),
        (200, 49, ShellTier::Laptop, true, 45),
        (200, 24, ShellTier::Compact, false, 18),
        (160, 50, ShellTier::FullScreen, true, 46),
        (220, 60, ShellTier::FullScreen, true, 56),
    ];
    for (w, h, expected_tier, expect_tracks, expected_overflow_body_h) in sequence {
        let regions = ShellLayout::compute_responsive(
            Rect::new(0, 0, w, h),
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands::default(),
            FooterBehavior::Responsive { content_rows: 80 },
            false,
        )
        .expect("fits");
        assert_eq!(regions.tier, expected_tier, "resize {w}x{h}");
        assert_eq!(regions.tracks.is_some(), expect_tracks, "resize {w}x{h}");
        assert_eq!(
            regions.body.height, expected_overflow_body_h,
            "visible row budget at {w}x{h}"
        );
    }
}

#[test]
fn spanning_bands_and_track_roles_never_overlap() {
    for (w, h) in [(80u16, 24u16), (120, 40), (160, 50), (200, 55), (220, 60)] {
        let area = Rect::new(0, 0, w, h);
        let regions = ShellLayout::compute_responsive(
            area,
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands {
                top_rows: 3,
                bottom_rows: 2,
            },
            FooterBehavior::Responsive { content_rows: 14 },
            true,
        )
        .expect("fits");

        let top = regions.top_band.expect("top spanning band");
        let bottom = regions.bottom_band.expect("bottom spanning band");
        assert_eq!(top.width, regions.body.width);
        assert_eq!(bottom.width, regions.body.width);
        assert_eq!(top.y, regions.body.y);
        assert!(top.bottom() < regions.primary.y, "1-row gap after top band");
        assert!(
            regions.primary.bottom() < bottom.y,
            "1-row gap before bottom band"
        );
        assert_eq!(bottom.bottom(), regions.body.bottom());
        assert!(regions.body.bottom() <= regions.status.y);
        assert!(regions.status.bottom() <= regions.footer.y);

        if let Some(pair) = regions.tracks {
            assert_eq!(pair.primary(), pair.left);
            assert_eq!(pair.supporting(), pair.right);
            assert_eq!(pair.wider(), pair.left);
            assert_eq!(pair.narrower(), pair.right);
            assert_eq!(pair.primary().y, regions.primary.y);
            assert_eq!(pair.primary().height, regions.primary.height);
            assert_eq!(pair.gutter.left(), pair.left.right());
            assert_eq!(pair.right.left(), pair.gutter.right());
        }
    }
}

#[test]
fn display_cell_clipping_and_prose_wrapping_preserve_styles_and_bounds() {
    let theme = Theme::default();
    let multi_span = Line::from(vec![
        Span::styled("> ", theme.role(ThemeRole::Action)),
        Span::styled("claude-日本語-", theme.role(ThemeRole::Ink)),
        Span::styled("cafe\u{0301}-error", theme.role(ThemeRole::Failure)),
    ]);
    let clipped = clip_line_cells(&multi_span, 18);
    let plain: String = clipped.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(display_width(&plain) <= 18, "clipped width: {plain}");
    assert!(plain.ends_with('…'), "expected ellipsis: {plain}");

    // Prose wraps at min(region_width, 72).
    let long_prose = "Automatic selection skips this cooling account until its reset window expires and another eligible account is ready for launch.";
    let wide_wrap = wrap_prose(long_prose, 116);
    assert!(wide_wrap.iter().all(|line| display_width(line) <= 72));
    assert!(wide_wrap.len() >= 2);
    let narrow_wrap = wrap_prose(long_prose, 44);
    assert!(narrow_wrap.iter().all(|line| display_width(line) <= 44));

    // Passive track strips `"> "`, preserves span styles, and clips at track width.
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    terminal
        .draw(|frame| {
            let regions = ShellLayout::compute_responsive(
                frame.area(),
                BodyTracks::TwoTracks(TrackOrder::WiderFirst),
                SpanningBands::default(),
                FooterBehavior::Responsive { content_rows: 4 },
                false,
            )
            .expect("fits");
            render_clipped_lines(frame, regions.primary, std::slice::from_ref(&multi_span));
            let supporting = regions.preview.expect("supporting track");
            render_passive_track(frame, supporting, Some("Supporting"), &[multi_span], &theme);
        })
        .expect("draw");
    let buf = terminal.backend().buffer();
    // Primary keeps `>` at x=2; supporting (x=74) stripped `> `.
    assert_eq!(buf[(2, 3)].symbol(), ">");
    assert_eq!(buf[(74, 4)].symbol(), "c");
}

fn seeded_accounts(count: usize) -> FakeAccounts {
    let mut fixture = FakeAccounts::standard_mix();
    for idx in 4..count {
        let id = format!("acct-{idx:02}-prod");
        let label = if idx % 7 == 0 {
            format!("Team {idx} {SAMPLE_WIDE_TEXT}")
        } else {
            format!("Workspace {idx}")
        };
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
    fixture
}

fn render_showcase_top_band(
    frame: &mut ratatui::Frame<'_>,
    top: Rect,
    tier: ShellTier,
    account: &toly_core::AccountConfig,
    theme: &Theme,
    extents: &mut RecordedExtents,
) {
    let banner = Line::from(vec![
        Span::styled("Active selection: ", theme.role(ThemeRole::Supporting)),
        Span::styled(
            account.id.as_str(),
            theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  ·  {}  ·  {SAMPLE_LONG_PATH}", account.provider),
            theme.role(ThemeRole::Supporting),
        ),
    ]);
    let col_hdr = match tier {
        ShellTier::Compact => "  Account        Provider  State       Quota / Next window",
        ShellTier::Laptop => {
            "  Account        Provider  State           5h window                     Supporting detail"
        }
        ShellTier::FullScreen => {
            "  Account        Provider  State           5h window             Reset       Age        Selected detail & policy context"
        }
    };
    render_clipped_lines(
        frame,
        top,
        &[
            banner,
            Line::styled(
                col_hdr,
                theme.role(ThemeRole::Heading).add_modifier(Modifier::BOLD),
            ),
        ],
    );
    extents.record(top);
}

fn render_showcase_primary(
    frame: &mut ratatui::Frame<'_>,
    primary: Rect,
    tier: ShellTier,
    fixture: &FakeAccounts,
    selected_idx: usize,
    theme: &Theme,
    extents: &mut RecordedExtents,
) {
    let accounts = fixture.accounts();
    let statuses = fixture.statuses();
    let bucket = ModelBucket::default_bucket();
    let visible_h = usize::from(primary.height);
    let offset = scroll_offset(selected_idx, visible_h);
    let primary_w = usize::from(primary.width);
    let mut rows = Vec::with_capacity(visible_h);
    for (idx, account) in accounts.iter().enumerate().skip(offset).take(visible_h) {
        let status = &statuses[idx];
        let reading = QuotaReading::from_status(Some(status), &bucket, fixture.now());
        let health = if !account.enabled {
            AccountHealth::Disabled
        } else if status.last_probe_error.is_some() {
            AccountHealth::AuthRequired
        } else if let Some(cd) = status.active_cooldown(&bucket, fixture.now()) {
            AccountHealth::Cooling(cd.remaining(fixture.now()))
        } else if status.windows.is_empty() {
            AccountHealth::Unknown
        } else {
            AccountHealth::Ready
        };
        let prefix = if idx == selected_idx { "> " } else { "  " };
        let id_col = fit_cells(account.id.as_str(), 14);
        let prov_col = fit_cells(&account.provider.to_string(), 8);
        let state_col = fit_cells(&health_label(health), 14);
        let quota_col = reading.format_with_track();
        let detail_note = match health {
            AccountHealth::Cooling(_) => "resets in 1h30m · checked 12m ago".to_owned(),
            AccountHealth::AuthRequired => "login expired · run login to check".to_owned(),
            AccountHealth::Disabled => "excluded from routing · disabled".to_owned(),
            AccountHealth::Unknown => "no saved reading · probe to measure".to_owned(),
            _ => format!("resets 16:40 · checked 12m ago · {}", account.label),
        };
        let row_text = match tier {
            ShellTier::Compact | ShellTier::Laptop => {
                format!("{id_col:<14} {prov_col:<8} {state_col:<14} {quota_col:<20} {detail_note}")
            }
            ShellTier::FullScreen => format!(
                "{id_col:<14} {prov_col:<8} {state_col:<14} {quota_col:<22} {detail_note:<38} {}",
                account.label
            ),
        };
        let fitted_row = fit_cells(&row_text, primary_w.saturating_sub(2));
        let row_style = if idx == selected_idx {
            theme.role(ThemeRole::Selection)
        } else {
            health_style(health, theme)
        };
        rows.push(Line::from(vec![
            Span::styled(prefix, row_style),
            Span::styled(fitted_row, row_style),
        ]));
    }
    render_clipped_lines(frame, primary, &rows);
    if !rows.is_empty() {
        extents.record(Rect::new(
            primary.x,
            primary.y,
            primary.width,
            u16::try_from(rows.len()).expect("len"),
        ));
    }
}

fn render_showcase_supporting(
    frame: &mut ratatui::Frame<'_>,
    supporting: Rect,
    fixture: &FakeAccounts,
    selected_idx: usize,
    theme: &Theme,
    extents: &mut RecordedExtents,
) {
    let sel_acc = &fixture.accounts()[selected_idx];
    let sel_status = &fixture.statuses()[selected_idx];
    let bucket = ModelBucket::default_bucket();
    let reading = QuotaReading::from_status(Some(sel_status), &bucket, fixture.now());
    let mut detail_lines = vec![
        Line::styled(
            format!(
                "Provider: {}  ·  Priority {}",
                sel_acc.provider, sel_acc.priority
            ),
            theme.role(ThemeRole::Ink),
        ),
        Line::styled(
            format!(
                "Label: {}  ·  Quota: {}",
                sel_acc.label,
                reading.format_with_track()
            ),
            theme.role(ThemeRole::Supporting),
        ),
        Line::styled(
            format!("Profile path: {SAMPLE_LONG_PATH}"),
            theme.role(ThemeRole::Supporting),
        ),
    ];
    for wrapped in wrap_prose(
        "Automatic selection inspects all configured accounts using cached quota freshness, active cooldowns, and project routing rules before handoff.",
        usize::from(supporting.width),
    ) {
        detail_lines.push(Line::styled(wrapped, theme.role(ThemeRole::Ink)));
    }
    for extra in 0..usize::from(supporting.height) {
        detail_lines.push(Line::styled(
            format!(
                "Window #{:<2}  {:<24}  Checked 12m ago  Policy priority {}",
                extra + 1,
                reading.text(),
                sel_acc.priority
            ),
            theme.role(ThemeRole::Supporting),
        ));
    }
    render_passive_track(
        frame,
        supporting,
        Some(sel_acc.id.as_str()),
        &detail_lines,
        theme,
    );
    extents.record(supporting);
}

fn render_responsive_showcase(
    viewport: Viewport,
    theme: &Theme,
    fixture: &FakeAccounts,
    selected_idx: usize,
    short_mode: bool,
) -> (RenderedFrame, super::ShellRegions, RecordedExtents) {
    let total_rows = fixture.accounts().len();
    let mut captured_regions = None;
    let mut extents = RecordedExtents::new();
    let status_line = (!short_mode).then_some(ShellStatus {
        text: "codex-home Cooldown · resets in 1h30m · More accounts below",
        role: ThemeRole::Attention,
    });
    let title_right = format!("{total_rows} accounts");
    let spec = ResponsiveShellSpec {
        title: "Toly / Accounts",
        title_right: Some(&title_right),
        context: "~/Projects/acme-platform · problems first · all providers",
        selected_action: Some("Details"),
        hints: ShellHints {
            esc_label: Some("Back"),
            menu: true,
            help: true,
            secondary: &[
                ("f", "Filters"),
                ("a", "Add"),
                ("i", "Import"),
                ("r", "Probe"),
            ],
            override_mode: None,
        },
        status: status_line,
        tracks: BodyTracks::TwoTracks(TrackOrder::WiderFirst),
        bands: SpanningBands {
            top_rows: 2,
            bottom_rows: 0,
        },
        footer: FooterBehavior::Responsive {
            content_rows: u16::try_from(total_rows + 3).expect("rows"),
        },
    };

    let frame = RenderedFrame::draw(viewport, |frame| {
        let regions =
            render_responsive_shell(frame, frame.area(), &spec, theme).expect("viewport fits");
        if let Some(top) = regions.top_band {
            render_showcase_top_band(
                frame,
                top,
                regions.tier,
                &fixture.accounts()[selected_idx],
                theme,
                &mut extents,
            );
        }
        render_showcase_primary(
            frame,
            regions.primary,
            regions.tier,
            fixture,
            selected_idx,
            theme,
            &mut extents,
        );
        if let Some(supporting) = regions.preview {
            render_showcase_supporting(
                frame,
                supporting,
                fixture,
                selected_idx,
                theme,
                &mut extents,
            );
        }
        captured_regions = Some(regions);
    });

    (frame, captured_regions.expect("regions"), extents)
}

#[test]
fn responsive_shell_snapshots_density_no_color_and_ansi16_at_all_three_targets() {
    let overflowing = seeded_accounts(60);
    let mono = ColorCapability::Monochrome.native_theme();
    let ansi16 = ColorCapability::Basic16.native_theme();

    for (viewport, golden) in [
        (Viewport::COMPACT, "responsive-shell-80x24"),
        (Viewport::LAPTOP, "responsive-shell-120x40"),
        (Viewport::FULL_SCREEN, "responsive-shell-200x55"),
    ] {
        let (mono_frame, regions, extents) =
            render_responsive_showcase(viewport, &mono, &overflowing, 0, false);
        mono_frame.assert_bounds();
        mono_frame.assert_monochrome();
        mono_frame.assert_unique_marker(SELECTION_MARKER);
        mono_frame.assert_footer_at(
            regions.footer.y,
            &["Enter Details", "Esc Back", "/ Menu", "? Help"],
        );
        mono_frame.assert_body_density(
            regions.body,
            regions.tracks.map(|t| t.gutter),
            Some(&extents),
            true,
        );
        mono_frame.assert_snapshot(golden);

        let (ansi_frame, ansi_regions, ansi_extents) =
            render_responsive_showcase(viewport, &ansi16, &overflowing, 0, false);
        ansi_frame.assert_bounds();
        ansi_frame.assert_color_capability(ColorCapability::Basic16);
        ansi_frame.assert_unique_marker(SELECTION_MARKER);
        ansi_frame.assert_text_role("Toly / Accounts", &ansi16, ThemeRole::Ink);
        ansi_frame.assert_text_has_modifier("Toly / Accounts", Modifier::BOLD);
        ansi_frame.assert_text_role(
            "codex-home Cooldown · resets in 1h30m · More accounts below",
            &ansi16,
            ThemeRole::Attention,
        );
        ansi_frame.assert_body_density(
            ansi_regions.body,
            ansi_regions.tracks.map(|t| t.gutter),
            Some(&ansi_extents),
            true,
        );
    }

    // Short finite content attaches footer below gap on Laptop (120x40) and FullScreen (200x55).
    let short_mix = FakeAccounts::standard_mix();
    let (short_frame, short_regions, _) =
        render_responsive_showcase(Viewport::LAPTOP, &mono, &short_mix, 0, true);
    assert!(short_regions.footer_attached);
    assert!(!short_regions.overflow);
    assert!(short_regions.footer.y < Viewport::LAPTOP.footer_row());
    short_frame.assert_bounds();
    short_frame.assert_monochrome();
    short_frame.assert_footer_at(
        short_regions.footer.y,
        &["Enter Details", "Esc Back", "/ Menu", "? Help"],
    );
    short_frame.assert_snapshot("responsive-shell-120x40-attached");
}

#[test]
fn stable_identity_survives_resize_across_all_tiers() {
    let fixture = seeded_accounts(50);
    let selected_id = fixture.accounts()[27].id.clone();
    let theme = ColorCapability::Monochrome.native_theme();
    let sequence = [
        (80u16, 24u16, Some(ShellTier::Compact)),
        (120, 40, Some(ShellTier::Laptop)),
        (200, 55, Some(ShellTier::FullScreen)),
        (160, 49, Some(ShellTier::Laptop)),
        (200, 24, Some(ShellTier::Compact)),
        (79, 23, None),
        (220, 60, Some(ShellTier::FullScreen)),
    ];

    for (cols, rows, expected_tier) in sequence {
        let viewport = Viewport::new(cols, rows);
        let selected_idx = fixture
            .accounts()
            .iter()
            .position(|a| a.id == selected_id)
            .expect("selected account remains present");
        let Some(regions) = ShellLayout::compute_responsive(
            viewport.area(),
            BodyTracks::TwoTracks(TrackOrder::WiderFirst),
            SpanningBands {
                top_rows: 2,
                bottom_rows: 0,
            },
            FooterBehavior::Responsive {
                content_rows: u16::try_from(fixture.accounts().len() + 3).expect("rows"),
            },
            true,
        ) else {
            assert!(
                expected_tier.is_none(),
                "expected {expected_tier:?} at {viewport}"
            );
            continue;
        };
        assert_eq!(Some(regions.tier), expected_tier);
        let (frame, _, _) =
            render_responsive_showcase(viewport, &theme, &fixture, selected_idx, false);
        frame.assert_bounds();
        frame.assert_unique_marker(SELECTION_MARKER);
        let text = frame.single_spaced_text();
        assert!(
            text.contains(&format!("> {selected_id}")),
            "selected identity `{selected_id}` lost after resize to {viewport}:\n{text}"
        );
    }
}
