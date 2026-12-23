mod chart;
mod filters;
mod table;

use crate::{
    components::{
        alert::{AlertVariant, alert, alert_description, alert_title},
        badge::{BadgeVariant, badge},
        button::{ButtonSize, ButtonVariant, button_variants},
    },
    mascot::{Coat, Posture, armadillo_svg, companion_svg},
    telemetry::{
        model::{ModelWeightReport, PublicReport},
        source::TelemetryService,
    },
};
use serde::Serialize;
use std::collections::BTreeSet;
use topcoat::{
    context::{Cx, context},
    icon::{icon, iconify::iconify_icon},
    metadata::Metadata,
    router::{href, page, query_params},
    runtime::{self, signal},
    view::{View, attributes, component, emit, live, view},
};

/// URL query parameters for `/quota` so filters are shareable and bookmarkable.
#[query_params(error = bad_request)]
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct QuotaQuery {
    pub(crate) window: Option<String>,
    pub(crate) provider: Option<String>,
    pub(crate) model: Option<String>,
}

impl QuotaQuery {
    pub(crate) fn normalized(&self) -> Self {
        Self {
            window: normalize_param(self.window.as_deref()),
            provider: normalize_param(self.provider.as_deref()),
            model: normalize_param(self.model.as_deref()),
        }
    }

    pub(crate) fn with_window(&self, window: Option<String>) -> Self {
        Self {
            window,
            provider: self.provider.clone(),
            model: self.model.clone(),
        }
    }

    pub(crate) fn with_model(&self, model: Option<String>) -> Self {
        Self {
            window: self.window.clone(),
            provider: self.provider.clone(),
            model,
        }
    }
}

fn normalize_param(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("all"))
        .map(str::to_owned)
}

#[page(
    "/quota",
    with(Metadata::new()
        .title("Quota telemetry — toly")
        .description(
            "Live community quota burn rates, token weights, and window capacity estimates.",
        ))
)]
pub(crate) async fn quota_page(cx: &Cx) -> topcoat::Result<impl View> {
    let query = query_params::<QuotaQuery>(cx)?.normalized();
    let service = context::<TelemetryService>(cx).clone();
    let is_connected = runtime::connected(cx);
    let cx = cx.clone();

    Ok(live! {
        let initial = service.snapshot(false).await.ok();
        let mut token = emit! {
            dashboard_body(
                report: initial.as_ref().map(|s| s.report.clone()),
                stale: initial.as_ref().is_some_and(|s| s.stale),
                live_connected: is_connected,
                query: query.clone()
            )
        }?;

        if is_connected {
            let mut updates = service.subscribe_updates();
            while let Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) = updates.recv(

            ).await {
                if let Ok(next) = service.snapshot(true).await {
                    token = emit! {
                        dashboard_body(
                            report: Some(next.report),
                            stale: next.stale,
                            live_connected: true,
                            query: query.clone()
                        )
                    }?;
                }
            }
        }
        Ok(token)
    })
}

fn filter_models(report: &PublicReport, query: &QuotaQuery) -> Vec<ModelWeightReport> {
    report
        .models
        .iter()
        .filter(|m| {
            query
                .window
                .as_deref()
                .is_none_or(|w| m.window_name.eq_ignore_ascii_case(w))
        })
        .filter(|m| {
            query
                .provider
                .as_deref()
                .is_none_or(|p| m.provider.eq_ignore_ascii_case(p))
        })
        .filter(|m| {
            query.model.as_deref().is_none_or(|needle| {
                let needle = needle.to_ascii_lowercase();
                m.model.to_ascii_lowercase().contains(&needle)
                    || m.provider.to_ascii_lowercase().contains(&needle)
            })
        })
        .cloned()
        .collect()
}

#[component]
async fn dashboard_body(
    cx: &Cx,
    report: Option<PublicReport>,
    stale: bool,
    live_connected: bool,
    query: QuotaQuery,
) -> topcoat::Result<impl View> {
    let selected_key = signal(cx, String::new);
    let windows: Vec<String> = report.as_ref().map_or_default(|r| {
        r.models
            .iter()
            .map(|m| m.window_name.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    });
    let providers: Vec<String> = report.as_ref().map_or_default(|r| {
        r.models
            .iter()
            .map(|m| m.provider.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    });
    let filtered = report.as_ref().map_or_default(|r| filter_models(r, &query));
    let filtered_len = filtered.len();
    let report_json = serde_json::to_string_pretty(&filtered).unwrap_or_else(|_| "[]".to_owned());
    let active_coat = query
        .provider
        .as_deref()
        .map_or(Coat::Natural, Coat::from_provider);

    Ok(view! {
        if let Some(report) = report {
            <div class="flex flex-col gap-6">
                workbench_header(
                    coat: active_coat,
                    generated_at: report.generated_at.clone(),
                    stale: stale,
                    live_connected: live_connected,
                    total_samples: report.total_samples,
                    total_turns: report.total_turns,
                    matching: filtered_len,
                    total_models: report.models.len()
                )
                if report.total_samples == 0 {
                    empty_samples_state(coat: active_coat)
                } else {
                    filters::filter_bar(
                        query: query.clone(),
                        windows: windows,
                        providers: providers,
                        all_models: report.models.clone()
                    )
                    if filtered.is_empty() {
                        no_matches_state(coat: active_coat)
                    } else {
                        chart::burn_chart(
                            models: filtered.clone(),
                            selected_key: selected_key.clone()
                        )
                        table::models_table(
                            models: filtered,
                            selected_key: selected_key,
                            report_json: report_json
                        )
                    }
                }
            </div>
        } else {
            unavailable_state()
        }
    })
}

#[component]
async fn workbench_header(
    cx: &Cx,
    coat: Coat,
    generated_at: String,
    stale: bool,
    live_connected: bool,
    total_samples: usize,
    total_turns: i64,
    matching: usize,
    total_models: usize,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <header class="flex flex-col gap-4">
            <div class="flex flex-wrap items-center justify-between gap-4">
                <div class="flex flex-wrap items-center gap-3">
                    companion_svg(coat: coat, width_px: 44)
                    <h1
                        class="font-mono text-2xl font-semibold tracking-tight text-foreground"
                    >
                        "quota"
                    </h1>
                    badge(
                        variant: BadgeVariant::Secondary,
                        attrs: attributes! {
                            class="gap-1.5 border-emerald-500/25 bg-emerald-500/10 font-mono text-emerald-300"
                        },
                        <span class="relative flex size-2">
                            if live_connected {
                                <span
                                    class="absolute inline-flex size-full rounded-full bg-emerald-400 opacity-75 motion-safe:animate-ping"
                                ></span>
                            }
                            <span
                                class="relative inline-flex size-2 rounded-full bg-emerald-400"
                            ></span>
                        </span>
                        <span>"Live"</span>
                    )
                    if stale {
                        badge(variant: BadgeVariant::Destructive, "Stale cache")
                    }
                </div>

                <a
                    href="/v1/report.json"
                    download="toly-quota-report.json"
                    class=(button_variants(ButtonVariant::Outline, ButtonSize::Sm))
                >
                    icon(
                        data: iconify_icon!("lucide:download"),
                        attrs: attributes! { class="size-3.5" }
                    )
                    <span>"Download JSON"</span>
                </a>
            </div>

            <div
                class="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 font-mono text-xs"
            >
                <div class="flex flex-wrap items-center gap-x-6 gap-y-1">
                    <span class="text-muted-foreground">
                        "samples "
                        <strong class="font-medium text-foreground tabular-nums">
                            (total_samples)
                        </strong>
                    </span>
                    <span class="text-muted-foreground">
                        "turns "
                        <strong class="font-medium text-foreground tabular-nums">
                            (total_turns)
                        </strong>
                    </span>
                    <span class="text-muted-foreground">
                        "models "
                        <strong class="font-medium text-foreground tabular-nums">
                            (matching)
                            "/"
                            (total_models)
                        </strong>
                    </span>
                </div>
                <time datetime=(generated_at.clone()) class="text-muted-foreground">
                    "updated "
                    (generated_at)
                </time>
            </div>
        </header>
    })
}

#[component]
async fn empty_samples_state(cx: &Cx, coat: Coat) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <section class="flex flex-col items-start gap-4 border-y border-border py-8">
            armadillo_svg(coat: coat, posture: Posture::Peek, class: "h-12 w-auto")
            alert(
                variant: AlertVariant::Neutral,
                icon(data: iconify_icon!("lucide:radar"))
                alert_title("Waiting for live samples")
                alert_description(
                    "This workbench updates live as opt-in toly clients report quota-drop intervals."
                )
            )
            <div class="flex flex-wrap items-center gap-2">
                runtime::link(
                    href: href!(crate::landing::index),
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Sm))
                    },
                    "Install toly CLI"
                )
                <a
                    href="/openapi.json"
                    class=(button_variants(ButtonVariant::Outline, ButtonSize::Sm))
                >
                    "Inspect ingest API"
                </a>
            </div>
        </section>
    })
}

#[component]
async fn no_matches_state(cx: &Cx, coat: Coat) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <section
            class="flex flex-wrap items-center justify-between gap-4 border-b border-border py-6"
        >
            <div class="flex items-center gap-4">
                armadillo_svg(coat: coat, posture: Posture::Peek, class: "h-10 w-auto")
                <p class="font-mono text-sm text-muted-foreground">
                    "No tracked model windows match the active filters."
                </p>
            </div>
            runtime::link(
                href: href!(crate::telemetry::views::quota_page),
                attrs: attributes! {
                    class=(button_variants(ButtonVariant::Outline, ButtonSize::Sm))
                },
                "Reset filters"
            )
        </section>
    })
}

#[component]
async fn unavailable_state(cx: &Cx) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <section class="flex flex-col gap-4 border-y border-border py-8">
            alert(
                variant: AlertVariant::Destructive,
                icon(data: iconify_icon!("lucide:triangle-alert"))
                alert_title("Snapshot fetch failed")
                alert_description(
                    "Could not load the latest quota snapshot. Try reloading in a moment."
                )
            )
            <div class="flex flex-wrap items-center gap-2">
                <a
                    href="/quota"
                    class=(button_variants(ButtonVariant::Primary, ButtonSize::Sm))
                >
                    "Reload dashboard"
                </a>
                runtime::link(
                    href: href!(crate::landing::index),
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Outline, ButtonSize::Sm))
                    },
                    "Back to overview"
                )
            </div>
        </section>
    })
}
