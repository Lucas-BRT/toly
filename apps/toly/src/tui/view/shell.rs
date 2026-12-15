//! Common terminal shell layout, centered viewport, passive split, and reserved footer hints.

#![cfg_attr(not(test), allow(dead_code))]

use super::text::{clip_line_cells, display_width, fit_cells};
use super::{fits_minimum, render_backdrop};
use crate::tui::theme::{Theme, ThemeRole};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

/// Minimum terminal width (`80`) for the Compact tier.
pub(in crate::tui) const COMPACT_MIN_WIDTH: u16 = 80;
/// Minimum terminal height (`24`) for the Compact tier.
pub(in crate::tui) const COMPACT_MIN_HEIGHT: u16 = 24;
/// Minimum terminal width (`120`) for the Laptop tier.
pub(in crate::tui) const LAPTOP_MIN_WIDTH: u16 = 120;
/// Minimum terminal height (`30`) for the Laptop tier.
pub(in crate::tui) const LAPTOP_MIN_HEIGHT: u16 = 30;
/// Minimum terminal width (`160`) for the `FullScreen` tier.
pub(in crate::tui) const FULL_SCREEN_MIN_WIDTH: u16 = 160;
/// Minimum terminal height (`50`) for the `FullScreen` tier.
pub(in crate::tui) const FULL_SCREEN_MIN_HEIGHT: u16 = 50;
/// Empty columns kept on both left and right edges of the surface.
pub(in crate::tui) const SIDE_INSET: u16 = 2;
/// Blank gutter columns separating two body tracks.
pub(in crate::tui) const TRACK_GUTTER_WIDTH: u16 = 4;
/// Percentage of post-inset, post-gutter width allocated to the narrower track (`floor(40%)`).
const NARROW_TRACK_PERCENT: u16 = 40;
/// Top inset retained above the first body row.
const HEADER_ROWS: u16 = 1;
/// Rows reserved at the bottom of the compact/legacy shell: status, blank gap, footer.
const FOOTER_BAND_ROWS: u16 = 3;
/// Spacing between adjacent footer hints.
const HINT_SEPARATOR: &str = "  ";
/// Spacing width between adjacent footer hints.
const HINT_SEPARATOR_WIDTH: usize = 2;

/// Responsive layout tier selected from terminal dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::tui) enum ShellTier {
    /// Minimum and narrow/short terminals (`>= 80x24`). Single scrolling column.
    Compact,
    /// Mid-size terminals (`>= 120x30`). Two unequal tracks (`floor(40%)` / rest) + 4-cell gutter.
    Laptop,
    /// Large terminals (`>= 160x50`). Uncapped proportional tracks + full comparison/detail.
    FullScreen,
}

impl ShellTier {
    /// Returns the largest tier for which both width and height qualify, or `None` below `80x24`.
    pub(in crate::tui) const fn for_area(area: Rect) -> Option<Self> {
        if area.width < COMPACT_MIN_WIDTH || area.height < COMPACT_MIN_HEIGHT {
            return None;
        }
        if area.width >= FULL_SCREEN_MIN_WIDTH && area.height >= FULL_SCREEN_MIN_HEIGHT {
            return Some(Self::FullScreen);
        }
        if area.width >= LAPTOP_MIN_WIDTH && area.height >= LAPTOP_MIN_HEIGHT {
            return Some(Self::Laptop);
        }
        Some(Self::Compact)
    }

    /// Whether side-by-side tracks are supported in this tier.
    pub(in crate::tui) const fn supports_tracks(self) -> bool {
        !matches!(self, Self::Compact)
    }
}

/// Relative ordering of the two unequal body tracks on `Laptop` and `FullScreen`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum TrackOrder {
    /// Wider track first (left), narrower supporting track second (right). Used for lists.
    WiderFirst,
    /// Narrower track first (left), wider supporting track second (right). Used for Launch, forms, categories, Summary.
    NarrowerFirst,
}

/// Body column arrangement requested by a screen.
/// Collapses to a single column in `Compact` tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) enum BodyTracks {
    /// One full-width column across all tiers.
    #[default]
    SingleColumn,
    /// Two unequal tracks (`floor(40%)` narrow, rest wide, 4-cell gutter) when `tier >= Laptop`.
    TwoTracks(TrackOrder),
}

/// Computed non-overlapping track rectangles inside the body area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct TrackPair {
    pub(in crate::tui) left: Rect,
    pub(in crate::tui) gutter: Rect,
    pub(in crate::tui) right: Rect,
    pub(in crate::tui) order: TrackOrder,
}

impl TrackPair {
    /// Primary/leading track rectangle (`left`).
    pub(in crate::tui) const fn primary(&self) -> Rect {
        self.left
    }

    /// Secondary/supporting track rectangle (`right`).
    pub(in crate::tui) const fn supporting(&self) -> Rect {
        self.right
    }

    /// Narrower track (`floor(40%)` of post-gutter width).
    pub(in crate::tui) const fn narrower(&self) -> Rect {
        match self.order {
            TrackOrder::NarrowerFirst => self.left,
            TrackOrder::WiderFirst => self.right,
        }
    }

    /// Wider track (remainder of post-gutter width).
    pub(in crate::tui) const fn wider(&self) -> Rect {
        match self.order {
            TrackOrder::WiderFirst => self.left,
            TrackOrder::NarrowerFirst => self.right,
        }
    }
}

/// Optional full-width bands spanning above and/or below the body tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) struct SpanningBands {
    /// Height in rows of a top spanning band (`0` = none).
    pub(in crate::tui) top_rows: u16,
    /// Height in rows of a bottom spanning band (`0` = none).
    pub(in crate::tui) bottom_rows: u16,
}

/// Controls whether hints attach after short content or pin to the bottom row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) enum FooterBehavior {
    /// Legacy/unmigrated screens: pin footer at bottom (`height - 1`) with 3-row band.
    #[default]
    PinnedLegacyBand,
    /// Section 5 vertical rhythm: attaches hints below short content on wider tiers,
    /// or pins hints to the last row on overflow / compact.
    Responsive { content_rows: u16 },
}

/// Inputs to draw one frame of the responsive shell.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(in crate::tui) struct ResponsiveShellSpec<'a> {
    pub(in crate::tui) title: &'a str,
    pub(in crate::tui) title_right: Option<&'a str>,
    pub(in crate::tui) context: &'a str,
    pub(in crate::tui) selected_action: Option<&'a str>,
    pub(in crate::tui) hints: ShellHints<'a>,
    pub(in crate::tui) status: Option<ShellStatus<'a>>,
    pub(in crate::tui) tracks: BodyTracks,
    pub(in crate::tui) bands: SpanningBands,
    pub(in crate::tui) footer: FooterBehavior,
}

/// Whether a screen allows a passive read-only preview beside its list at `>= 120x30`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui) enum ShellSplit {
    /// Always use one reading column (e.g., Launch).
    #[default]
    SingleColumn,
    /// Split into `64` list + `4` gutter + remaining preview when `area >= 120x30`.
    PassivePreview,
}

/// Single status or issue line drawn on row `height - 2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct ShellStatus<'a> {
    pub(in crate::tui) text: &'a str,
    pub(in crate::tui) role: ThemeRole,
}

/// Ordered footer hint specification.
///
/// Reserved hints (`Enter <verb>`, `Esc <back>`, `/ Menu`, `? Help`) are budgeted
/// before `secondary` hints; overflowing secondary hints are dropped whole.
#[derive(Debug, Clone)]
pub(in crate::tui) struct ShellHints<'a> {
    pub(in crate::tui) esc_label: Option<&'a str>,
    pub(in crate::tui) menu: bool,
    pub(in crate::tui) help: bool,
    pub(in crate::tui) secondary: &'a [(&'a str, &'a str)],
    /// When set (e.g., inline text edit, confirmation, or help), replaces the standard footer.
    pub(in crate::tui) override_mode: Option<&'a [(&'a str, &'a str)]>,
}

impl Default for ShellHints<'_> {
    fn default() -> Self {
        Self {
            esc_label: None,
            menu: true,
            help: true,
            secondary: &[],
            override_mode: None,
        }
    }
}

/// Inputs to draw one frame of the common shell.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(in crate::tui) struct ShellSpec<'a> {
    pub(in crate::tui) title: &'a str,
    pub(in crate::tui) title_right: Option<&'a str>,
    pub(in crate::tui) context: &'a str,
    pub(in crate::tui) selected_action: Option<&'a str>,
    pub(in crate::tui) hints: ShellHints<'a>,
    pub(in crate::tui) status: Option<ShellStatus<'a>>,
    pub(in crate::tui) split: ShellSplit,
}

/// Layout regions returned by [`render_shell`] or [`ShellLayout::compute`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) struct ShellRegions {
    pub(in crate::tui) tier: ShellTier,
    pub(in crate::tui) surface: Rect,
    pub(in crate::tui) title: Rect,
    pub(in crate::tui) context: Rect,
    pub(in crate::tui) body: Rect,
    pub(in crate::tui) top_band: Option<Rect>,
    pub(in crate::tui) primary: Rect,
    pub(in crate::tui) preview: Option<Rect>,
    pub(in crate::tui) tracks: Option<TrackPair>,
    pub(in crate::tui) bottom_band: Option<Rect>,
    pub(in crate::tui) status: Rect,
    pub(in crate::tui) footer: Rect,
    pub(in crate::tui) footer_attached: bool,
    pub(in crate::tui) overflow: bool,
}

impl ShellRegions {
    /// Whether the wide passive split (`>= 120x30`) is active.
    #[allow(dead_code)]
    pub(in crate::tui) const fn has_split(&self) -> bool {
        self.preview.is_some()
    }

    /// Passive preview never owns keyboard focus or a selection stop.
    #[allow(clippy::unused_self)]
    pub(in crate::tui) const fn preview_has_focus(&self) -> bool {
        false
    }
}

struct VerticalBand {
    body: Rect,
    status: Rect,
    footer: Rect,
    footer_attached: bool,
    overflow: bool,
}

fn compute_vertical_band(
    surface: Rect,
    inner_x: u16,
    inner_w: u16,
    tier: ShellTier,
    footer_behavior: FooterBehavior,
    has_status: bool,
) -> VerticalBand {
    let body_y = surface.y + HEADER_ROWS;
    let available = surface.height.saturating_sub(HEADER_ROWS);

    match footer_behavior {
        FooterBehavior::PinnedLegacyBand => {
            let body_h = available.saturating_sub(FOOTER_BAND_ROWS);
            VerticalBand {
                body: Rect::new(inner_x, body_y, inner_w, body_h),
                status: Rect::new(inner_x, surface.bottom().saturating_sub(3), inner_w, 1),
                footer: Rect::new(inner_x, surface.bottom().saturating_sub(1), inner_w, 1),
                footer_attached: false,
                overflow: false,
            }
        }
        FooterBehavior::Responsive { content_rows } if matches!(tier, ShellTier::Compact) => {
            let body_h = available.saturating_sub(FOOTER_BAND_ROWS);
            VerticalBand {
                body: Rect::new(inner_x, body_y, inner_w, body_h),
                status: Rect::new(inner_x, surface.bottom().saturating_sub(3), inner_w, 1),
                footer: Rect::new(inner_x, surface.bottom().saturating_sub(1), inner_w, 1),
                footer_attached: false,
                overflow: content_rows > body_h,
            }
        }
        FooterBehavior::Responsive { content_rows } => {
            if content_rows.saturating_add(2) <= available {
                let status_y = body_y + content_rows;
                return VerticalBand {
                    body: Rect::new(inner_x, body_y, inner_w, content_rows),
                    status: Rect::new(inner_x, status_y, inner_w, u16::from(has_status)),
                    footer: Rect::new(inner_x, status_y + 1, inner_w, 1),
                    footer_attached: true,
                    overflow: false,
                };
            }
            let reserved_bottom = 1 + u16::from(has_status);
            let body_h = available.saturating_sub(reserved_bottom);
            let footer_y = surface.bottom().saturating_sub(1);
            let status = if has_status {
                Rect::new(inner_x, footer_y.saturating_sub(1), inner_w, 1)
            } else {
                Rect::new(inner_x, footer_y, inner_w, 0)
            };
            VerticalBand {
                body: Rect::new(inner_x, body_y, inner_w, body_h),
                status,
                footer: Rect::new(inner_x, footer_y, inner_w, 1),
                footer_attached: false,
                overflow: content_rows > body_h,
            }
        }
    }
}

struct BodyPartition {
    top_band: Option<Rect>,
    primary: Rect,
    preview: Option<Rect>,
    tracks: Option<TrackPair>,
    bottom_band: Option<Rect>,
}

fn compute_body_regions(
    body: Rect,
    tier: ShellTier,
    body_tracks: BodyTracks,
    bands: SpanningBands,
) -> BodyPartition {
    let mut top = body.y;
    let mut bottom = body.bottom();

    let top_band = if bands.top_rows > 0 && top < bottom {
        let h = bands.top_rows.min(bottom - top);
        let rect = Rect::new(body.x, top, body.width, h);
        top += h;
        if top < bottom {
            top += 1;
        }
        Some(rect)
    } else {
        None
    };

    let bottom_band = if bands.bottom_rows > 0 && top < bottom {
        let h = bands.bottom_rows.min(bottom - top);
        let rect = Rect::new(body.x, bottom - h, body.width, h);
        bottom -= h;
        if top < bottom {
            bottom -= 1;
        }
        Some(rect)
    } else {
        None
    };

    let middle = Rect::new(body.x, top, body.width, bottom.saturating_sub(top));
    let (primary, preview, tracks) = match body_tracks {
        BodyTracks::TwoTracks(order)
            if tier.supports_tracks() && middle.width > TRACK_GUTTER_WIDTH + 1 =>
        {
            let usable = middle.width - TRACK_GUTTER_WIDTH;
            let narrow_w = (usable * NARROW_TRACK_PERCENT) / 100;
            let wide_w = usable - narrow_w;
            let (left_w, right_w) = match order {
                TrackOrder::WiderFirst => (wide_w, narrow_w),
                TrackOrder::NarrowerFirst => (narrow_w, wide_w),
            };
            let left = Rect::new(middle.x, middle.y, left_w, middle.height);
            let gutter = Rect::new(
                middle.x + left_w,
                middle.y,
                TRACK_GUTTER_WIDTH,
                middle.height,
            );
            let right = Rect::new(
                middle.x + left_w + TRACK_GUTTER_WIDTH,
                middle.y,
                right_w,
                middle.height,
            );
            (
                left,
                Some(right),
                Some(TrackPair {
                    left,
                    gutter,
                    right,
                    order,
                }),
            )
        }
        _ => (middle, None, None),
    };

    BodyPartition {
        top_band,
        primary,
        preview,
        tracks,
        bottom_band,
    }
}

/// Computes shell geometry without mutating a frame.
pub(in crate::tui) struct ShellLayout;

impl ShellLayout {
    /// Computes shell regions for `area` using legacy compatibility inputs, returning `None` below `80x24`.
    pub(in crate::tui) fn compute(area: Rect, split: ShellSplit) -> Option<ShellRegions> {
        let tracks = match split {
            ShellSplit::SingleColumn => BodyTracks::SingleColumn,
            ShellSplit::PassivePreview => BodyTracks::TwoTracks(TrackOrder::WiderFirst),
        };
        Self::compute_responsive(
            area,
            tracks,
            SpanningBands::default(),
            FooterBehavior::PinnedLegacyBand,
            false,
        )
    }

    /// Computes responsive shell regions with tier, track ordering, spanning bands, and
    /// attached/pinned footer behavior, returning `None` below `80x24`.
    pub(in crate::tui) fn compute_responsive(
        area: Rect,
        body_tracks: BodyTracks,
        bands: SpanningBands,
        footer_behavior: FooterBehavior,
        has_status: bool,
    ) -> Option<ShellRegions> {
        if !fits_minimum(area) {
            return None;
        }
        let tier = ShellTier::for_area(area)?;
        let surface = area;
        let inner_x = surface.x + SIDE_INSET;
        let inner_w = surface.width.saturating_sub(SIDE_INSET * 2);

        let title = Rect::new(inner_x, surface.y, inner_w, 0);
        let context = Rect::new(inner_x, surface.y, inner_w, 0);
        let vertical =
            compute_vertical_band(surface, inner_x, inner_w, tier, footer_behavior, has_status);
        let partitioned = compute_body_regions(vertical.body, tier, body_tracks, bands);

        Some(ShellRegions {
            tier,
            surface,
            title,
            context,
            body: vertical.body,
            top_band: partitioned.top_band,
            primary: partitioned.primary,
            preview: partitioned.preview,
            tracks: partitioned.tracks,
            bottom_band: partitioned.bottom_band,
            status: vertical.status,
            footer: vertical.footer,
            footer_attached: vertical.footer_attached,
            overflow: vertical.overflow,
        })
    }
}

/// One resolved footer hint entry `(key, label, is_primary_action)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct BudgetedHint {
    pub(in crate::tui) key: String,
    pub(in crate::tui) label: String,
    pub(in crate::tui) is_primary: bool,
}

fn hint_cell_width(key: &str, label: &str) -> usize {
    display_width(key) + 1 + display_width(label)
}

fn hints_total_width<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> usize {
    let mut total = 0usize;
    for (idx, (key, label)) in items.enumerate() {
        if idx > 0 {
            total += HINT_SEPARATOR_WIDTH;
        }
        total += hint_cell_width(key, label);
    }
    total
}

/// Budgets footer hints within `max_cells`, reserving `Enter <verb>`, `Esc <back>`,
/// `/ Menu`, and `? Help` before adding whole `secondary` hints in priority order.
pub(in crate::tui) fn budget_footer_hints(
    selected_action: Option<&str>,
    hints: &ShellHints<'_>,
    max_cells: usize,
) -> Vec<BudgetedHint> {
    if max_cells == 0 {
        return Vec::new();
    }
    if let Some(override_hints) = hints.override_mode {
        let mut out = Vec::new();
        let mut used = 0usize;
        for &(key, label) in override_hints {
            let item_w = hint_cell_width(key, label);
            let sep = if out.is_empty() {
                0
            } else {
                HINT_SEPARATOR_WIDTH
            };
            if used + sep + item_w <= max_cells {
                out.push(BudgetedHint {
                    key: key.to_owned(),
                    label: label.to_owned(),
                    is_primary: false,
                });
                used += sep + item_w;
            } else {
                break;
            }
        }
        return out;
    }

    let primary = selected_action.map(|verb| ("Enter", verb));
    let mut nav: Vec<(&str, &str)> = Vec::with_capacity(3);
    if let Some(esc) = hints.esc_label {
        nav.push(("Esc", esc));
    }
    if hints.menu {
        nav.push(("/", "Menu"));
    }
    if hints.help {
        nav.push(("?", "Help"));
    }

    let mut chosen_secondary: Vec<(&str, &str)> = Vec::new();
    for &candidate in hints.secondary {
        let width_with_candidate = hints_total_width(
            primary
                .iter()
                .copied()
                .chain(chosen_secondary.iter().copied())
                .chain(std::iter::once(candidate))
                .chain(nav.iter().copied()),
        );
        if width_with_candidate <= max_cells {
            chosen_secondary.push(candidate);
        } else {
            // Stop on first overflow to preserve strict priority order and drop whole hints.
            break;
        }
    }

    let mut out = Vec::new();
    if let Some((key, verb)) = primary {
        let nav_w = hints_total_width(nav.iter().copied());
        let reserved_sep = if nav.is_empty() {
            0
        } else {
            HINT_SEPARATOR_WIDTH
        };
        let max_verb_cells =
            max_cells.saturating_sub(nav_w + reserved_sep + display_width(key) + 1);
        let fitted_verb = fit_cells(verb, max_verb_cells);
        out.push(BudgetedHint {
            key: key.to_owned(),
            label: fitted_verb,
            is_primary: true,
        });
    }
    for (key, label) in chosen_secondary {
        out.push(BudgetedHint {
            key: key.to_owned(),
            label: label.to_owned(),
            is_primary: false,
        });
    }
    for (key, label) in nav {
        let current_w = hints_total_width(out.iter().map(|h| (h.key.as_str(), h.label.as_str())));
        let sep = if out.is_empty() {
            0
        } else {
            HINT_SEPARATOR_WIDTH
        };
        if current_w + sep + hint_cell_width(key, label) <= max_cells {
            out.push(BudgetedHint {
                key: key.to_owned(),
                label: label.to_owned(),
                is_primary: false,
            });
        }
    }
    out
}

/// Paints the responsive terminal shell chrome (optional status row and
/// attached or pinned footer hints) and returns the computed layout regions, or `None` below `80x24`.
pub(in crate::tui) fn render_responsive_shell(
    frame: &mut Frame<'_>,
    area: Rect,
    spec: &ResponsiveShellSpec<'_>,
    theme: &Theme,
) -> Option<ShellRegions> {
    if !render_backdrop(frame, theme) {
        return None;
    }
    let regions = ShellLayout::compute_responsive(
        area,
        spec.tracks,
        spec.bands,
        spec.footer,
        spec.status.is_some(),
    )?;

    if let Some(status) = spec.status
        && regions.status.height > 0
    {
        let text = fit_cells(status.text, usize::from(regions.status.width));
        frame.render_widget(
            Paragraph::new(Line::styled(text, theme.role(status.role))),
            regions.status,
        );
    }
    render_shell_footer_line(
        frame,
        regions.footer,
        spec.selected_action,
        &spec.hints,
        project_context(),
        theme,
    );
    Some(regions)
}

/// Paints the terminal shell chrome (optional status row and footer hints)
/// and returns the resulting layout regions, or `None` when the viewport is below `80x24`.
pub(in crate::tui) fn render_shell(
    frame: &mut Frame<'_>,
    area: Rect,
    spec: &ShellSpec<'_>,
    theme: &Theme,
) -> Option<ShellRegions> {
    if !render_backdrop(frame, theme) {
        return None;
    }
    let regions = ShellLayout::compute(area, spec.split)?;

    if let Some(status) = spec.status {
        let text = fit_cells(status.text, usize::from(regions.status.width));
        frame.render_widget(
            Paragraph::new(Line::styled(text, theme.role(status.role))),
            regions.status,
        );
    }
    render_shell_footer_line(
        frame,
        regions.footer,
        spec.selected_action,
        &spec.hints,
        project_context(),
        theme,
    );
    Some(regions)
}

/// Project directory and current branch, cached for the dashboard lifetime.
fn project_context() -> Option<&'static str> {
    static CONTEXT: OnceLock<Option<String>> = OnceLock::new();
    if cfg!(test) {
        return Some("~/Projects/toly (main)");
    }
    CONTEXT
        .get_or_init(|| {
            let cwd = std::env::current_dir().ok()?;
            let branch = Command::new("git")
                .args(["-C"])
                .arg(&cwd)
                .args(["branch", "--show-current"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())?;
            if branch.is_empty() {
                return None;
            }
            let root = Command::new("git")
                .arg("-C")
                .arg(&cwd)
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map_or_else(
                    || cwd.to_string_lossy().into_owned(),
                    |output| String::from_utf8_lossy(&output.stdout).trim().to_owned(),
                );
            let project = project_directory(Path::new(&root));
            Some(format!("{project} ({branch})"))
        })
        .as_deref()
}

fn project_directory(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from)
        && let Ok(relative) = path.strip_prefix(home)
    {
        let suffix = relative.to_string_lossy();
        return if suffix.is_empty() {
            "~".to_owned()
        } else {
            format!("~/{suffix}")
        };
    }
    path.to_string_lossy().into_owned()
}

fn render_shell_footer_line(
    frame: &mut Frame<'_>,
    area: Rect,
    selected_action: Option<&str>,
    hints: &ShellHints<'_>,
    context: Option<&str>,
    theme: &Theme,
) {
    let width = usize::from(area.width);
    let all_hints = budget_footer_hints(selected_action, hints, usize::MAX);
    let all_hint_width = hints_total_width(
        all_hints
            .iter()
            .map(|hint| (hint.key.as_str(), hint.label.as_str())),
    );
    let context =
        context.filter(|text| all_hint_width + HINT_SEPARATOR_WIDTH + display_width(text) <= width);
    let hint_budget = context.map_or(width, |text| {
        width.saturating_sub(display_width(text) + HINT_SEPARATOR_WIDTH)
    });
    let budgeted = budget_footer_hints(selected_action, hints, hint_budget);
    let mut spans = Vec::with_capacity(budgeted.len() * 4 + usize::from(context.is_some()) * 2);
    for (idx, hint) in budgeted.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(HINT_SEPARATOR, theme.role(ThemeRole::Ink)));
        }
        spans.push(Span::styled(
            hint.key.clone(),
            theme.role(ThemeRole::Heading),
        ));
        spans.push(Span::styled(" ", theme.role(ThemeRole::Ink)));
        let label_style = if hint.is_primary {
            theme.role(ThemeRole::Action).add_modifier(Modifier::BOLD)
        } else {
            theme.role(ThemeRole::Ink)
        };
        spans.push(Span::styled(hint.label.clone(), label_style));
    }
    if let Some(context) = context {
        let used = hints_total_width(
            budgeted
                .iter()
                .map(|hint| (hint.key.as_str(), hint.label.as_str())),
        );
        spans.push(Span::raw(
            " ".repeat(width.saturating_sub(used + display_width(context))),
        ));
        spans.push(Span::styled(
            context.to_owned(),
            theme.role(ThemeRole::Supporting),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Renders read-only passive preview lines into `preview` without any focus marker.
#[allow(dead_code)]
pub(in crate::tui) fn render_passive_preview(
    frame: &mut Frame<'_>,
    preview: Rect,
    heading: Option<&str>,
    lines: &[Line<'static>],
    theme: &Theme,
) {
    let max_w = usize::from(preview.width);
    let max_h = usize::from(preview.height);
    let mut out: Vec<Line<'static>> = Vec::with_capacity(max_h);
    if let Some(title) = heading
        && out.len() < max_h
    {
        out.push(Line::styled(
            fit_cells(title, max_w),
            theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));
    }
    for line in lines {
        if out.len() >= max_h {
            break;
        }
        let plain: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        let sanitized = plain.strip_prefix("> ").map_or(plain.as_str(), |rest| rest);
        let trimmed = fit_cells(sanitized, max_w);
        out.push(Line::styled(trimmed, theme.role(ThemeRole::Supporting)));
    }
    frame.render_widget(Paragraph::new(out), preview);
}

/// Renders styled lines into `area`, clipping each line to `area.width` display cells
/// and taking at most `area.height` rows so no cell escapes its region.
#[allow(dead_code)]
pub(in crate::tui) fn render_clipped_lines(frame: &mut Frame<'_>, area: Rect, lines: &[Line<'_>]) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let max_w = usize::from(area.width);
    let max_h = usize::from(area.height);
    let clipped: Vec<Line<'static>> = lines
        .iter()
        .take(max_h)
        .map(|line| clip_line_cells(line, max_w))
        .collect();
    frame.render_widget(Paragraph::new(clipped), area);
}

/// Renders a read-only supporting track preserving span styles while stripping any accidental
/// `"> "` focus marker and clipping every row to display-cell width.
#[allow(dead_code)]
pub(in crate::tui) fn render_passive_track(
    frame: &mut Frame<'_>,
    track: Rect,
    heading: Option<&str>,
    lines: &[Line<'_>],
    theme: &Theme,
) {
    if track.width == 0 || track.height == 0 {
        return;
    }
    let max_w = usize::from(track.width);
    let max_h = usize::from(track.height);
    let mut out: Vec<Line<'static>> = Vec::with_capacity(max_h);
    if let Some(title) = heading
        && out.len() < max_h
    {
        out.push(Line::styled(
            fit_cells(title, max_w),
            theme.role(ThemeRole::Ink).add_modifier(Modifier::BOLD),
        ));
    }
    for line in lines {
        if out.len() >= max_h {
            break;
        }
        let sanitized = strip_selection_prefix(line);
        out.push(clip_line_cells(&sanitized, max_w));
    }
    frame.render_widget(Paragraph::new(out), track);
}

fn strip_selection_prefix(line: &Line<'_>) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(line.spans.len());
    let mut skipped = 0usize;
    let prefix = "> ";
    let mut matching_prefix = true;
    for span in &line.spans {
        let content = span.content.as_ref();
        if matching_prefix && skipped < prefix.len() {
            let need = prefix.len() - skipped;
            let take = need.min(content.len());
            if content.starts_with(&prefix[skipped..skipped + take]) {
                skipped += take;
                let rest = &content[take..];
                if !rest.is_empty() {
                    spans.push(Span::styled(rest.to_owned(), span.style));
                }
                continue;
            }
            // Only strip if the full `"> "` matched at the start of the line.
            matching_prefix = false;
            if skipped > 0 {
                spans.push(Span::styled(prefix[..skipped].to_owned(), span.style));
            }
        }
        spans.push(Span::styled(content.to_owned(), span.style));
    }
    Line::from(spans).style(line.style)
}

#[cfg(test)]
mod tests {
    use super::{ShellHints, render_shell_footer_line};
    use crate::tui::theme::Theme;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn footer(context: &str, secondary: &[(&str, &str)]) -> String {
        let hints = ShellHints {
            esc_label: None,
            menu: true,
            help: true,
            secondary,
            override_mode: None,
        };
        let mut terminal = Terminal::new(TestBackend::new(80, 1)).expect("terminal");
        terminal
            .draw(|frame| {
                render_shell_footer_line(
                    frame,
                    frame.area(),
                    Some("Run"),
                    &hints,
                    Some(context),
                    &Theme::default(),
                );
            })
            .expect("draw");
        terminal.backend().buffer().content()[..80]
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect()
    }

    #[test]
    fn context_keeps_main_branch_and_drops_when_hints_overflow() {
        let context = "~/Projects/toly (main)";
        assert!(footer(context, &[]).contains("(main)"));
        assert!(
            !footer(
                context,
                &[
                    ("o", "Options and arguments"),
                    ("c", "Continue last conversation"),
                    ("a", "Add account profile"),
                ]
            )
            .contains("(main)")
        );
    }
}
