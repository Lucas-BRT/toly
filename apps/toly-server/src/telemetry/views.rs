use crate::{
    html::HtmlTemplate,
    telemetry::{
        model::{MIN_SAMPLES_FOR_WEIGHTS, ModelWeightReport, PublicReport},
        source::TelemetryService,
    },
};
use askama::Template;
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::collections::BTreeMap;

const DEFAULT_PREFERRED_WINDOW: &str = "5h";
const ALL_WINDOWS_VALUE: &str = "all";
const MAX_INLINE_PROVIDERS: usize = 5;
const MIN_RATE_THRESHOLD: f64 = 0.01;
const MIN_AXIS_STEP: f64 = 0.01;
const RATIO_DIFF_TOLERANCE: f64 = 1e-9;

/// URL query parameters controlling `/quota` and `/quota/partial`.
#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct QuotaQuery {
    #[serde(default)]
    pub(crate) window: Option<String>,
    #[serde(default)]
    pub(crate) provider: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) hide_low: Option<String>,
    #[serde(default)]
    pub(crate) sort: Option<String>,
    #[serde(default)]
    pub(crate) group: Option<String>,
    #[serde(default)]
    pub(crate) table_open: Option<String>,
    #[serde(default)]
    pub(crate) table_sort: Option<String>,
    #[serde(default)]
    pub(crate) table_dir: Option<String>,
    #[serde(default)]
    pub(crate) refresh: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChartSort {
    Lightest,
    Evidence,
    Heaviest,
}

impl ChartSort {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("evidence") => Self::Evidence,
            Some("heaviest") => Self::Heaviest,
            _ => Self::Lightest,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Lightest => "lightest",
            Self::Evidence => "evidence",
            Self::Heaviest => "heaviest",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupBy {
    Model,
    Provider,
}

impl GroupBy {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("provider") => Self::Provider,
            _ => Self::Model,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Provider => "provider",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableColumn {
    Model,
    Rate,
    EstTurns,
    Window,
    Samples,
    Turns,
    Uncached,
    CacheRead,
    Output,
    Mae,
    Confidence,
}

impl TableColumn {
    const ALL: [Self; 11] = [
        Self::Model,
        Self::Rate,
        Self::EstTurns,
        Self::Window,
        Self::Samples,
        Self::Turns,
        Self::Uncached,
        Self::CacheRead,
        Self::Output,
        Self::Mae,
        Self::Confidence,
    ];

    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("model") => Self::Model,
            Some("est_turns") => Self::EstTurns,
            Some("window") => Self::Window,
            Some("samples") => Self::Samples,
            Some("turns") => Self::Turns,
            Some("uncached") => Self::Uncached,
            Some("cache_read") => Self::CacheRead,
            Some("output") => Self::Output,
            Some("mae") => Self::Mae,
            Some("confidence") => Self::Confidence,
            _ => Self::Rate,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Rate => "rate",
            Self::EstTurns => "est_turns",
            Self::Window => "window",
            Self::Samples => "samples",
            Self::Turns => "turns",
            Self::Uncached => "uncached",
            Self::CacheRead => "cache_read",
            Self::Output => "output",
            Self::Mae => "mae",
            Self::Confidence => "confidence",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::Rate => "%/turn",
            Self::EstTurns => "Est. turns",
            Self::Window => "Window",
            Self::Samples => "Intervals",
            Self::Turns => "Turns",
            Self::Uncached => "Uncached / 1M",
            Self::CacheRead => "Cache read / 1M",
            Self::Output => "Output / 1M",
            Self::Mae => "Error",
            Self::Confidence => "Confidence",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Model => "Provider and model name",
            Self::Rate => "Average percentage of the quota window burned per turn",
            Self::EstTurns => {
                "Estimated turns in a full 100% quota window at the average burn rate"
            }
            Self::Window => "Quota window length",
            Self::Samples => "Number of measured quota-drop intervals",
            Self::Turns => "Total observed turns across all intervals",
            Self::Uncached => "Estimated % of quota burned per 1M uncached input tokens",
            Self::CacheRead => "Estimated % of quota burned per 1M cached input tokens",
            Self::Output => "Estimated % of quota burned per 1M output tokens",
            Self::Mae => "Mean absolute error of the fitted token formula in percentage points",
            Self::Confidence => "Confidence tier based on measured interval count",
        }
    }

    fn is_numeric(self) -> bool {
        !matches!(self, Self::Model | Self::Window | Self::Confidence)
    }

    fn default_dir(self) -> SortDir {
        match self {
            Self::Model | Self::Rate | Self::Window | Self::Mae => SortDir::Asc,
            Self::EstTurns
            | Self::Samples
            | Self::Turns
            | Self::Uncached
            | Self::CacheRead
            | Self::Output
            | Self::Confidence => SortDir::Desc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortDir {
    Asc,
    Desc,
}

impl SortDir {
    fn parse(raw: Option<&str>, fallback: Self) -> Self {
        match raw.map(str::trim) {
            Some("asc") => Self::Asc,
            Some("desc") => Self::Desc,
            _ => fallback,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }

    fn aria_sort(self) -> &'static str {
        match self {
            Self::Asc => "ascending",
            Self::Desc => "descending",
        }
    }

    fn flipped(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

#[derive(Clone)]
struct ResolvedParams {
    window: String,
    provider: String,
    model: String,
    hide_low: bool,
    sort: ChartSort,
    group: GroupBy,
    table_open: bool,
    table_sort: TableColumn,
    table_dir: SortDir,
}

impl ResolvedParams {
    fn to_url(&self, base_path: &str, force_refresh: bool) -> String {
        let mut pairs: Vec<(&'static str, String)> = Vec::new();
        if !self.window.is_empty() {
            pairs.push(("window", self.window.clone()));
        }
        if !self.provider.is_empty() {
            pairs.push(("provider", self.provider.clone()));
        }
        if !self.model.is_empty() {
            pairs.push(("model", self.model.clone()));
        }
        if self.hide_low {
            pairs.push(("hide_low", "1".to_owned()));
        }
        if self.sort != ChartSort::Lightest {
            pairs.push(("sort", self.sort.as_str().to_owned()));
        }
        if self.group != GroupBy::Model {
            pairs.push(("group", self.group.as_str().to_owned()));
        }
        if self.table_open {
            pairs.push(("table_open", "1".to_owned()));
        }
        if self.table_sort != TableColumn::Rate || self.table_dir != TableColumn::Rate.default_dir()
        {
            pairs.push(("table_sort", self.table_sort.key().to_owned()));
            pairs.push(("table_dir", self.table_dir.as_str().to_owned()));
        }
        if force_refresh {
            pairs.push(("refresh", "1".to_owned()));
        }
        if pairs.is_empty() {
            return base_path.to_owned();
        }
        let encoded = pairs
            .into_iter()
            .map(|(key, value)| format!("{key}={}", encode_query_component(&value)))
            .collect::<Vec<_>>()
            .join("&");
        format!("{base_path}?{encoded}")
    }
}

pub(crate) struct ChoiceView {
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) url: String,
    pub(crate) active: bool,
}

pub(crate) struct SummaryHighlight {
    pub(crate) model: String,
    pub(crate) provider: String,
    pub(crate) rate_label: String,
    pub(crate) est_turns_label: String,
    pub(crate) spread_note: String,
    pub(crate) window_label: String,
}

pub(crate) struct BarRowView {
    pub(crate) key: String,
    pub(crate) model: String,
    pub(crate) provider: String,
    pub(crate) rate_label: String,
    pub(crate) est_turns_label: String,
    pub(crate) width_pct: String,
    pub(crate) turns_label: String,
    pub(crate) intervals_label: String,
    pub(crate) confidence: String,
    pub(crate) confidence_label: String,
    pub(crate) confidence_pips: u8,
    pub(crate) is_lightest: bool,
    pub(crate) arithmetic: String,
    pub(crate) confidence_note: String,
    pub(crate) uncached_label: String,
    pub(crate) cache_read_label: String,
    pub(crate) output_label: String,
    pub(crate) ratio_label: String,
    pub(crate) mae_label: String,
}

pub(crate) struct TableHeaderView {
    pub(crate) label: String,
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) numeric: bool,
    pub(crate) aria_sort: String,
}

pub(crate) struct TableRowView {
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) rate_label: String,
    pub(crate) est_turns_label: String,
    pub(crate) window_name: String,
    pub(crate) samples_label: String,
    pub(crate) turns_label: String,
    pub(crate) uncached_label: String,
    pub(crate) cache_read_label: String,
    pub(crate) output_label: String,
    pub(crate) mae_label: String,
    pub(crate) confidence: String,
    pub(crate) confidence_label: String,
    pub(crate) confidence_pips: u8,
}

pub(crate) struct ProviderGroupView {
    pub(crate) provider: String,
    pub(crate) samples_label: String,
    pub(crate) turns_label: String,
    pub(crate) model_count_label: String,
    pub(crate) rows: Vec<TableRowView>,
}

pub(crate) struct QuotaViewModel {
    pub(crate) generated_at: String,
    pub(crate) generated_display: String,
    pub(crate) freshness_prefix: &'static str,
    pub(crate) total_samples_label: String,
    pub(crate) total_turns_label: String,
    pub(crate) chart_status: String,
    pub(crate) summary: Option<SummaryHighlight>,
    pub(crate) active_window: String,
    pub(crate) chart_window_label: String,
    pub(crate) window_choices: Vec<ChoiceView>,
    pub(crate) provider_choices: Vec<ChoiceView>,
    pub(crate) hide_low: bool,
    pub(crate) hide_low_toggle_url: String,
    pub(crate) has_active_filters: bool,
    pub(crate) sort_choices: Vec<ChoiceView>,
    pub(crate) active_sort: String,
    pub(crate) group_by: String,
    pub(crate) group_model_url: String,
    pub(crate) group_provider_url: String,
    pub(crate) table_open: bool,
    pub(crate) scale_mid_label: String,
    pub(crate) scale_max_label: String,
    pub(crate) scale_caption: String,
    pub(crate) trusted_bars: Vec<BarRowView>,
    pub(crate) low_bars: Vec<BarRowView>,
    pub(crate) table_headers: Vec<TableHeaderView>,
    pub(crate) flat_rows: Vec<TableRowView>,
    pub(crate) grouped_rows: Vec<ProviderGroupView>,
    pub(crate) empty_heading: String,
    pub(crate) empty_reason: String,
    pub(crate) clear_filters_url: String,
    pub(crate) refresh_url: String,
    pub(crate) poll_url: String,
}

impl QuotaViewModel {
    pub(crate) fn has_bars(&self) -> bool {
        !self.trusted_bars.is_empty() || !self.low_bars.is_empty()
    }

    pub(crate) fn has_rows(&self) -> bool {
        !self.flat_rows.is_empty()
    }

    pub(crate) fn show_inline_providers(&self) -> bool {
        self.provider_choices.len() <= MAX_INLINE_PROVIDERS + 1
    }
}

#[derive(Template)]
#[template(path = "quota/page.html")]
pub(crate) struct QuotaPageTemplate {
    pub(crate) vm: QuotaViewModel,
}

#[derive(Template)]
#[template(path = "quota/report.html")]
pub(crate) struct QuotaReportPartial {
    pub(crate) vm: QuotaViewModel,
}

pub(crate) async fn quota_page(
    State(service): State<TelemetryService>,
    headers: HeaderMap,
    Query(query): Query<QuotaQuery>,
) -> Result<Response, StatusCode> {
    let force_refresh = is_truthy(query.refresh.as_deref());
    let snapshot = service.snapshot(force_refresh).await?;
    let vm = build_view_model(
        &snapshot.report,
        &query,
        snapshot.stale,
        snapshot.upstream_live,
    );
    let is_htmx = headers
        .get("HX-Request")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    if is_htmx {
        Ok(HtmlTemplate(QuotaReportPartial { vm }).into_response())
    } else {
        Ok(HtmlTemplate(QuotaPageTemplate { vm }).into_response())
    }
}

pub(crate) async fn quota_partial(
    State(service): State<TelemetryService>,
    Query(query): Query<QuotaQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let force_refresh = is_truthy(query.refresh.as_deref());
    let snapshot = service.snapshot(force_refresh).await?;
    let vm = build_view_model(
        &snapshot.report,
        &query,
        snapshot.stale,
        snapshot.upstream_live,
    );
    Ok(HtmlTemplate(QuotaReportPartial { vm }))
}

#[allow(clippy::too_many_lines)]
fn build_view_model(
    report: &PublicReport,
    query: &QuotaQuery,
    stale: bool,
    upstream_live: bool,
) -> QuotaViewModel {
    let windows = collect_unique_sorted(report.models.iter().map(|m| m.window_name.as_str()));
    let default_window = if windows.iter().any(|w| w == DEFAULT_PREFERRED_WINDOW) {
        DEFAULT_PREFERRED_WINDOW.to_owned()
    } else {
        windows.first().cloned().unwrap_or_default()
    };

    let requested_window = query
        .window
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let active_window = match requested_window {
        Some(ALL_WINDOWS_VALUE) => ALL_WINDOWS_VALUE.to_owned(),
        Some(value) if windows.iter().any(|w| w == value) => value.to_owned(),
        _ => default_window.clone(),
    };
    let all_windows_selected = active_window == ALL_WINDOWS_VALUE;

    let by_window: Vec<&ModelWeightReport> = report
        .models
        .iter()
        .filter(|model| all_windows_selected || model.window_name == active_window)
        .collect();

    let providers = collect_unique_sorted(by_window.iter().map(|m| m.provider.as_str()));
    let active_provider = query
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|value| providers.iter().any(|p| p == value))
        .unwrap_or("")
        .to_owned();

    let by_provider: Vec<&ModelWeightReport> = by_window
        .iter()
        .copied()
        .filter(|model| active_provider.is_empty() || model.provider == active_provider)
        .collect();

    let model_options = collect_unique_sorted(by_provider.iter().map(|m| m.model.as_str()));
    let active_model = query
        .model
        .as_deref()
        .map(str::trim)
        .filter(|value| model_options.iter().any(|m| m == value))
        .unwrap_or("")
        .to_owned();

    let hide_low = is_truthy(query.hide_low.as_deref());
    let sort = ChartSort::parse(query.sort.as_deref());
    let group = GroupBy::parse(query.group.as_deref());
    let table_open = is_truthy(query.table_open.as_deref());
    let table_sort = TableColumn::parse(query.table_sort.as_deref());
    let table_dir = SortDir::parse(query.table_dir.as_deref(), table_sort.default_dir());

    let params = ResolvedParams {
        window: active_window.clone(),
        provider: active_provider.clone(),
        model: active_model.clone(),
        hide_low,
        sort,
        group,
        table_open,
        table_sort,
        table_dir,
    };

    let shown: Vec<&ModelWeightReport> = by_provider
        .iter()
        .copied()
        .filter(|model| {
            (active_model.is_empty() || model.model == active_model)
                && (!hide_low || !model.is_low_confidence())
        })
        .collect();

    let chart_window = if all_windows_selected {
        if windows.iter().any(|w| w == DEFAULT_PREFERRED_WINDOW) {
            DEFAULT_PREFERRED_WINDOW.to_owned()
        } else {
            shown
                .first()
                .map(|m| m.window_name.clone())
                .unwrap_or(default_window)
        }
    } else {
        active_window.clone()
    };

    let mut comparable: Vec<&ModelWeightReport> = shown
        .iter()
        .copied()
        .filter(|model| model.window_name == chart_window)
        .collect();
    sort_chart_models(&mut comparable, sort);

    let max_rate = compute_axis_max(
        report
            .models
            .iter()
            .filter(|model| model.window_name == chart_window)
            .map(|model| model.avg_quota_per_turn)
            .fold(0.0_f64, f64::max),
    );

    let lightest_trusted_key = comparable
        .iter()
        .filter(|model| !model.is_low_confidence() && model.avg_quota_per_turn > 0.0)
        .min_by(|a, b| a.avg_quota_per_turn.total_cmp(&b.avg_quota_per_turn))
        .map(|model| model.key());

    let summary = build_summary(&comparable, &chart_window);

    let mut trusted_bars = Vec::new();
    let mut low_bars = Vec::new();
    for model in &comparable {
        let is_lightest = lightest_trusted_key
            .as_deref()
            .is_some_and(|key| key == model.key());
        let bar = build_bar_row(model, max_rate, is_lightest);
        if model.is_low_confidence() {
            low_bars.push(bar);
        } else {
            trusted_bars.push(bar);
        }
    }

    let shown_intervals: usize = comparable.iter().map(|model| model.samples).sum();
    let chart_status = if comparable.is_empty() {
        if report.models.is_empty() {
            "No quota intervals recorded yet.".to_owned()
        } else {
            "No models match the current filters.".to_owned()
        }
    } else if all_windows_selected {
        format!(
            "Showing {} of {} intervals ({} window in chart; all windows in table).",
            format_int(shown_intervals),
            format_int(report.total_samples),
            display_window(&chart_window),
        )
    } else {
        format!(
            "{} intervals across {} models in the {} window.",
            format_int(shown_intervals),
            comparable.len(),
            display_window(&chart_window),
        )
    };

    let mut window_choices = Vec::with_capacity(windows.len() + 1);
    for win in &windows {
        let mut next = params.clone();
        next.window.clone_from(win);
        next.model.clear();
        window_choices.push(ChoiceView {
            label: display_window(win),
            value: win.clone(),
            url: next.to_url("/quota", false),
            active: active_window == *win,
        });
    }
    if windows.len() > 1 {
        let mut next = params.clone();
        ALL_WINDOWS_VALUE.clone_into(&mut next.window);
        next.model.clear();
        window_choices.push(ChoiceView {
            label: "All windows".to_owned(),
            value: ALL_WINDOWS_VALUE.to_owned(),
            url: next.to_url("/quota", false),
            active: all_windows_selected,
        });
    }

    let mut provider_choices = Vec::with_capacity(providers.len() + 1);
    {
        let mut next = params.clone();
        next.provider.clear();
        next.model.clear();
        provider_choices.push(ChoiceView {
            label: "All providers".to_owned(),
            value: String::new(),
            url: next.to_url("/quota", false),
            active: active_provider.is_empty(),
        });
    }
    for prov in &providers {
        let mut next = params.clone();
        next.provider.clone_from(prov);
        next.model.clear();
        provider_choices.push(ChoiceView {
            label: prov.clone(),
            value: prov.clone(),
            url: next.to_url("/quota", false),
            active: active_provider == *prov,
        });
    }

    let sort_choices = [
        (ChartSort::Lightest, "Lowest burn"),
        (ChartSort::Evidence, "Most intervals"),
        (ChartSort::Heaviest, "Highest burn"),
    ]
    .into_iter()
    .map(|(mode, label)| {
        let mut next = params.clone();
        next.sort = mode;
        ChoiceView {
            label: label.to_owned(),
            value: mode.as_str().to_owned(),
            url: next.to_url("/quota", false),
            active: sort == mode,
        }
    })
    .collect();

    let mut hide_low_next = params.clone();
    hide_low_next.hide_low = !hide_low;
    let hide_low_toggle_url = hide_low_next.to_url("/quota", false);

    let mut clear_next = params.clone();
    clear_next.provider.clear();
    clear_next.model.clear();
    clear_next.hide_low = false;
    let clear_filters_url = clear_next.to_url("/quota", false);

    let mut group_model_next = params.clone();
    group_model_next.group = GroupBy::Model;
    group_model_next.table_open = true;
    let group_model_url = group_model_next.to_url("/quota", false);

    let mut group_provider_next = params.clone();
    group_provider_next.group = GroupBy::Provider;
    group_provider_next.table_open = true;
    let group_provider_url = group_provider_next.to_url("/quota", false);

    let table_headers = TableColumn::ALL
        .into_iter()
        .map(|col| {
            let mut next = params.clone();
            next.table_open = true;
            next.table_sort = col;
            next.table_dir = if table_sort == col {
                table_dir.flipped()
            } else {
                col.default_dir()
            };
            TableHeaderView {
                label: col.label().to_owned(),
                title: col.title().to_owned(),
                url: next.to_url("/quota", false),
                numeric: col.is_numeric(),
                aria_sort: if table_sort == col {
                    table_dir.aria_sort().to_owned()
                } else {
                    String::new()
                },
            }
        })
        .collect();

    let mut sorted_table_models = shown.clone();
    sort_table_models(&mut sorted_table_models, table_sort, table_dir);

    let flat_rows: Vec<TableRowView> = sorted_table_models
        .iter()
        .map(|model| build_table_row(model))
        .collect();

    let grouped_rows = build_provider_groups(&sorted_table_models);

    let mut active_parts = Vec::new();
    if !active_provider.is_empty() {
        active_parts.push(format!("provider {active_provider}"));
    }
    if !active_model.is_empty() {
        active_parts.push(format!("model {active_model}"));
    }
    if hide_low {
        active_parts.push(format!("at least {MIN_SAMPLES_FOR_WEIGHTS} intervals"));
    }
    let has_active_filters = !active_parts.is_empty();
    let active_filter_summary = active_parts.join(", ");

    let (empty_heading, empty_reason) = if report.models.is_empty() {
        (
            "No quota samples yet".to_owned(),
            "Opt in from the Toly CLI to contribute anonymous quota-drop intervals.".to_owned(),
        )
    } else if has_active_filters {
        (
            "No models match these filters".to_owned(),
            format!("Nothing recorded for {active_filter_summary}."),
        )
    } else {
        (
            "No intervals in this window".to_owned(),
            format!(
                "No single-model intervals have been recorded for the {} window yet.",
                display_window(&chart_window)
            ),
        )
    };

    let scale_mid_label = format_axis_tick(max_rate / 2.0);
    let scale_max_label = format_axis_tick(max_rate);
    let scale_caption = format!(
        "Full bar = {scale_max_label} of the {} quota window per turn.",
        display_window(&chart_window)
    );

    let freshness_prefix = if stale {
        "Refresh failed — showing"
    } else if upstream_live {
        "Live · updated"
    } else {
        "Updated"
    };

    QuotaViewModel {
        generated_display: format_utc_fallback(&report.generated_at),
        generated_at: report.generated_at.clone(),
        freshness_prefix,
        total_samples_label: format_int(report.total_samples),
        total_turns_label: format_i64(report.total_turns),
        chart_status,
        summary,
        active_window,
        chart_window_label: display_window(&chart_window),
        window_choices,
        provider_choices,
        hide_low,
        hide_low_toggle_url,
        has_active_filters,
        sort_choices,
        active_sort: sort.as_str().to_owned(),
        group_by: group.as_str().to_owned(),
        group_model_url,
        group_provider_url,
        table_open,
        scale_mid_label,
        scale_max_label,
        scale_caption,
        trusted_bars,
        low_bars,
        table_headers,
        flat_rows,
        grouped_rows,
        empty_heading,
        empty_reason,
        clear_filters_url,
        refresh_url: params.to_url("/quota/partial", true),
        poll_url: params.to_url("/quota/partial", false),
    }
}

fn build_summary(
    comparable: &[&ModelWeightReport],
    chart_window: &str,
) -> Option<SummaryHighlight> {
    let trusted: Vec<&ModelWeightReport> = comparable
        .iter()
        .copied()
        .filter(|model| !model.is_low_confidence() && model.avg_quota_per_turn > 0.0)
        .collect();
    let pool = if trusted.is_empty() {
        comparable
            .iter()
            .copied()
            .filter(|model| model.avg_quota_per_turn > 0.0)
            .collect::<Vec<_>>()
    } else {
        trusted
    };
    let lightest = pool
        .iter()
        .copied()
        .min_by(|a, b| a.avg_quota_per_turn.total_cmp(&b.avg_quota_per_turn))?;
    let heaviest = pool
        .iter()
        .copied()
        .max_by(|a, b| a.avg_quota_per_turn.total_cmp(&b.avg_quota_per_turn))?;

    let spread_note = if pool.len() > 1 && lightest.avg_quota_per_turn > 0.0 {
        let ratio = heaviest.avg_quota_per_turn / lightest.avg_quota_per_turn;
        if ratio >= 1.15 {
            format!("{ratio:.1}× lighter than {}", heaviest.model)
        } else {
            format!("Closest in the {} window", display_window(chart_window))
        }
    } else {
        format!(
            "{} confidence · {} intervals",
            capitalize(&lightest.confidence),
            format_int(lightest.samples)
        )
    };

    Some(SummaryHighlight {
        model: lightest.model.clone(),
        provider: lightest.provider.clone(),
        rate_label: format_rate(lightest.avg_quota_per_turn),
        est_turns_label: format_est_turns(lightest.estimated_turns_per_window()),
        spread_note,
        window_label: display_window(chart_window),
    })
}

fn build_bar_row(model: &ModelWeightReport, max_rate: f64, is_lightest: bool) -> BarRowView {
    let width = if max_rate > 0.0 {
        (100.0 * model.avg_quota_per_turn / max_rate).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let rate_str = format_rate(model.avg_quota_per_turn);
    let rounded_exact =
        ((model.avg_quota_per_turn * 100.0).round() / 100.0 - model.avg_quota_per_turn).abs()
            < RATIO_DIFF_TOLERANCE;
    let eq_sign = if rounded_exact { "=" } else { "≈" };
    let arithmetic = if model.total_turns > 0 {
        format!(
            "{} {} ÷ {} {} {} {} per turn",
            format_i64(model.total_quota_pct),
            plural(
                model.total_quota_pct,
                "percentage point",
                "percentage points"
            ),
            format_i64(model.total_turns),
            plural(model.total_turns, "turn", "turns"),
            eq_sign,
            rate_str,
        )
    } else {
        "No observed turns for this model.".to_owned()
    };

    let confidence_note = match model.confidence.as_str() {
        "high" => format!(
            "High confidence from {} measured intervals (25+).",
            format_int(model.samples)
        ),
        "medium" => format!(
            "Medium confidence from {} measured intervals (10–24).",
            format_int(model.samples)
        ),
        "early" => format!(
            "Early estimate from {} measured intervals (4–9).",
            format_int(model.samples)
        ),
        _ => format!(
            "Low confidence — only {} {} so far (below {MIN_SAMPLES_FOR_WEIGHTS}). Treat as rough.",
            format_int(model.samples),
            if model.samples == 1 {
                "interval"
            } else {
                "intervals"
            }
        ),
    };

    BarRowView {
        key: model.key(),
        model: model.model.clone(),
        provider: model.provider.clone(),
        rate_label: rate_str,
        est_turns_label: format_est_turns(model.estimated_turns_per_window()),
        width_pct: format!("{width:.2}"),
        turns_label: format!(
            "{} {}",
            format_i64(model.total_turns),
            plural(model.total_turns, "turn", "turns")
        ),
        intervals_label: format!(
            "{} {}",
            format_int(model.samples),
            if model.samples == 1 {
                "interval"
            } else {
                "intervals"
            }
        ),
        confidence: model.confidence.clone(),
        confidence_label: capitalize(&model.confidence),
        confidence_pips: model.confidence_rank(),
        is_lightest,
        arithmetic,
        confidence_note,
        uncached_label: format!("{:.2}%", model.uncached_pct_per_mtok),
        cache_read_label: format!("{:.2}%", model.cache_read_pct_per_mtok),
        output_label: format!("{:.2}%", model.output_pct_per_mtok),
        ratio_label: format!(
            "1 : {:.2} : {:.1}",
            model.cache_read_ratio, model.output_ratio
        ),
        mae_label: format!("{:.2} pp", model.mae_pct),
    }
}

fn build_table_row(model: &ModelWeightReport) -> TableRowView {
    TableRowView {
        provider: model.provider.clone(),
        model: model.model.clone(),
        rate_label: format!("{:.3}%", model.avg_quota_per_turn),
        est_turns_label: format_est_turns_short(model.estimated_turns_per_window()),
        window_name: display_window(&model.window_name),
        samples_label: format_int(model.samples),
        turns_label: format_i64(model.total_turns),
        uncached_label: format!("{:.2}%", model.uncached_pct_per_mtok),
        cache_read_label: format!("{:.2}%", model.cache_read_pct_per_mtok),
        output_label: format!("{:.2}%", model.output_pct_per_mtok),
        mae_label: format!("{:.2} pp", model.mae_pct),
        confidence: model.confidence.clone(),
        confidence_label: capitalize(&model.confidence),
        confidence_pips: model.confidence_rank(),
    }
}

fn build_provider_groups(models: &[&ModelWeightReport]) -> Vec<ProviderGroupView> {
    let mut grouped: BTreeMap<&str, Vec<&ModelWeightReport>> = BTreeMap::new();
    for model in models {
        grouped
            .entry(model.provider.as_str())
            .or_default()
            .push(*model);
    }
    grouped
        .into_iter()
        .map(|(provider, list)| {
            let sum_samples: usize = list.iter().map(|m| m.samples).sum();
            let sum_turns: i64 = list.iter().map(|m| m.total_turns).sum();
            let count = list.len();
            ProviderGroupView {
                provider: provider.to_owned(),
                samples_label: format_int(sum_samples),
                turns_label: format_i64(sum_turns),
                model_count_label: format!(
                    "{count} {}",
                    if count == 1 { "model" } else { "models" }
                ),
                rows: list.into_iter().map(build_table_row).collect(),
            }
        })
        .collect()
}

fn sort_chart_models(models: &mut [&ModelWeightReport], sort: ChartSort) {
    models.sort_by(|a, b| match sort {
        ChartSort::Lightest => a
            .avg_quota_per_turn
            .total_cmp(&b.avg_quota_per_turn)
            .then_with(|| b.samples.cmp(&a.samples))
            .then_with(|| a.model.cmp(&b.model)),
        ChartSort::Heaviest => b
            .avg_quota_per_turn
            .total_cmp(&a.avg_quota_per_turn)
            .then_with(|| b.samples.cmp(&a.samples))
            .then_with(|| a.model.cmp(&b.model)),
        ChartSort::Evidence => b
            .samples
            .cmp(&a.samples)
            .then_with(|| a.avg_quota_per_turn.total_cmp(&b.avg_quota_per_turn))
            .then_with(|| a.model.cmp(&b.model)),
    });
}

fn sort_table_models(models: &mut [&ModelWeightReport], column: TableColumn, dir: SortDir) {
    models.sort_by(|a, b| {
        let ord = match column {
            TableColumn::Model => a
                .model
                .to_ascii_lowercase()
                .cmp(&b.model.to_ascii_lowercase())
                .then_with(|| a.provider.cmp(&b.provider)),
            TableColumn::Rate => a.avg_quota_per_turn.total_cmp(&b.avg_quota_per_turn),
            TableColumn::EstTurns => a
                .estimated_turns_per_window()
                .cmp(&b.estimated_turns_per_window()),
            TableColumn::Window => a.window_name.cmp(&b.window_name),
            TableColumn::Samples => a.samples.cmp(&b.samples),
            TableColumn::Turns => a.total_turns.cmp(&b.total_turns),
            TableColumn::Uncached => a.uncached_pct_per_mtok.total_cmp(&b.uncached_pct_per_mtok),
            TableColumn::CacheRead => a
                .cache_read_pct_per_mtok
                .total_cmp(&b.cache_read_pct_per_mtok),
            TableColumn::Output => a.output_pct_per_mtok.total_cmp(&b.output_pct_per_mtok),
            TableColumn::Mae => a.mae_pct.total_cmp(&b.mae_pct),
            TableColumn::Confidence => a
                .confidence_rank()
                .cmp(&b.confidence_rank())
                .then_with(|| a.samples.cmp(&b.samples)),
        };
        let directed = match dir {
            SortDir::Asc => ord,
            SortDir::Desc => ord.reverse(),
        };
        directed.then_with(|| b.samples.cmp(&a.samples))
    });
}

fn compute_axis_max(highest: f64) -> f64 {
    if highest <= 0.0 || !highest.is_finite() {
        return 1.0;
    }
    let step = 10.0_f64.powf(highest.log10().floor()).max(MIN_AXIS_STEP);
    (highest / step).ceil().mul_add(step, 0.0).max(step)
}

fn format_axis_tick(value: f64) -> String {
    let raw = format!("{value:.3}");
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}%")
}

fn format_rate(value: f64) -> String {
    if value > 0.0 && value < MIN_RATE_THRESHOLD {
        "<0.01%".to_owned()
    } else {
        format!("{value:.2}%")
    }
}

fn format_est_turns(turns: Option<u64>) -> String {
    match turns {
        Some(value) => format!("~{} turns / window", format_u64(value)),
        None => "—".to_owned(),
    }
}

fn format_est_turns_short(turns: Option<u64>) -> String {
    match turns {
        Some(value) => format!("~{}", format_u64(value)),
        None => "—".to_owned(),
    }
}

fn display_window(raw: &str) -> String {
    match raw {
        "weekly" => "Weekly".to_owned(),
        other => other.to_owned(),
    }
}

fn capitalize(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn plural<'a>(count: i64, singular: &'a str, plural_form: &'a str) -> &'a str {
    if count == 1 { singular } else { plural_form }
}

fn format_int(value: usize) -> String {
    format_u64(value as u64)
}

fn format_i64(value: i64) -> String {
    if value < 0 {
        format!("-{}", format_u64(value.unsigned_abs()))
    } else {
        format_u64(value.unsigned_abs())
    }
}

fn format_u64(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn format_utc_fallback(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso).map_or_else(
        |_| iso.to_owned(),
        |dt| dt.format("%b %-d, %H:%M UTC").to_string(),
    )
}

fn collect_unique_sorted<'a>(iter: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut values: Vec<String> = iter.map(ToOwned::to_owned).collect();
    values.sort();
    values.dedup();
    values
}

fn is_truthy(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim),
        Some("1" | "true" | "on" | "yes" | "TRUE")
    )
}

fn encode_query_component(value: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
