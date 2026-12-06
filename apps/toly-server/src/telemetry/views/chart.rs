use crate::{
    components::{
        badge::{BadgeVariant, badge},
        button::{ButtonSize, ButtonVariant, button},
    },
    telemetry::model::ModelWeightReport,
};
use topcoat::{
    context::Cx,
    runtime::{Event, Signal, signal},
    view::{View, attributes, component, view},
};

const MAX_CHART_SERIES: usize = 10;
const SVG_WIDTH: f64 = 720.0;
const LABEL_WIDTH: f64 = 188.0;
const VALUE_GUTTER: f64 = 84.0;
const ROW_HEIGHT: f64 = 36.0;
const BAR_HEIGHT: f64 = 16.0;
const TOP_PAD: f64 = 10.0;

const CARAPACE_SERIES_COLORS: [&str; 6] = [
    "#d9b98e", // carapace plate
    "#a8825c", // carapace shell
    "#c08a7c", // nose rose
    "#ead9bd", // claw cream
    "#96775f", // face ochre
    "#8a6650", // ear umber
];

#[derive(Clone)]
struct ChartBar {
    key: String,
    short_label: String,
    legend_label: String,
    window_name: String,
    hover_title: String,
    hover_metrics: String,
    value_text: String,
    color: &'static str,
    bar_y: String,
    text_y: String,
    bar_w: String,
}

fn build_bars(models: Vec<ModelWeightReport>, plot_width: f64) -> (Vec<ChartBar>, String) {
    let mut ranked = models;
    ranked.sort_by(|a, b| {
        b.avg_quota_per_turn
            .total_cmp(&a.avg_quota_per_turn)
            .then_with(|| a.model.cmp(&b.model))
    });
    ranked.truncate(MAX_CHART_SERIES);

    let max_burn = ranked
        .iter()
        .map(|m| m.avg_quota_per_turn)
        .fold(0.0_f64, f64::max)
        .max(0.01);
    let count = f64::from(u32::try_from(ranked.len()).unwrap_or(0));
    let svg_height = TOP_PAD * 2.0 + count * ROW_HEIGHT;
    let view_box = format!("0 0 {SVG_WIDTH:.0} {svg_height:.0}");

    let bars = ranked
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let row_idx = f64::from(u32::try_from(idx).unwrap_or(0));
            let y = TOP_PAD + row_idx * ROW_HEIGHT;
            let bar_y = y + (ROW_HEIGHT - BAR_HEIGHT) / 2.0;
            let text_y = y + ROW_HEIGHT / 2.0 + 4.0;
            let bar_w = ((item.avg_quota_per_turn / max_burn) * plot_width).max(4.0);
            let est_turns = item
                .estimated_turns_per_window()
                .map_or_else(|| "—".to_owned(), |n| format!("~{n} turns/window"));
            let factor_note = item
                .quota_hundredths_per_usd
                .map_or_else(String::new, |hundredths| {
                    format!(" · {:.2}%/$", hundredths / 100.0)
                });
            ChartBar {
                key: item.key(),
                short_label: truncate_label(&item.display_model(), 22),
                legend_label: truncate_label(&item.display_model(), 18),
                window_name: item.window_name.clone(),
                hover_title: format!(
                    "{} · {} ({})",
                    item.provider,
                    item.display_model(),
                    item.window_name
                ),
                hover_metrics: format!(
                    "{:.3}%/turn{factor_note} · {} · {} samples",
                    item.avg_quota_per_turn, est_turns, item.samples
                ),
                value_text: format!("{:.2}%", item.avg_quota_per_turn),
                color: CARAPACE_SERIES_COLORS[idx % CARAPACE_SERIES_COLORS.len()],
                bar_y: format!("{bar_y:.1}"),
                text_y: format!("{text_y:.1}"),
                bar_w: format!("{bar_w:.1}"),
            }
        })
        .collect();

    (bars, view_box)
}

#[component]
pub(crate) async fn burn_chart(
    cx: &Cx,
    models: Vec<ModelWeightReport>,
    selected_key: Signal<String>,
) -> topcoat::Result<impl View> {
    let hovered_label = signal(cx, String::new);
    let hovered_detail = signal(cx, String::new);
    let plot_width = SVG_WIDTH - LABEL_WIDTH - VALUE_GUTTER;
    let (bars, view_box) = build_bars(models, plot_width);

    Ok(view! {
        <section
            aria-label="Average quota burn per turn"
            class="flex flex-col gap-3 border-b border-border pb-6"
        >
            <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex flex-wrap items-baseline gap-3">
                    <h2 class="font-mono text-sm font-medium text-foreground">
                        "avg_quota_per_turn"
                    </h2>
                    <span class="font-mono text-xs text-muted-foreground">
                        $(if hovered_label.get().is_empty() {
                            "hover or focus a bar to inspect · click to isolate".to_owned(

                            )
                        } else {
                            hovered_label.get()
                        })
                    </span>
                </div>
                <div class="flex items-center gap-3">
                    <span class="font-mono text-xs text-primary tabular-nums">
                        $(hovered_detail.get())
                    </span>
                    button(
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        attrs: attributes! {
                            type="button"
                            :hidden=$(selected_key.get().is_empty())
                            @click=$(|_e: Event| selected_key.set("".to_owned()))
                        },
                        "Clear selection"
                    )
                </div>
            </div>

            chart_svg(
                bars: bars.clone(),
                view_box: view_box,
                plot_width: plot_width,
                selected_key: selected_key.clone(),
                hovered_label: hovered_label,
                hovered_detail: hovered_detail
            )
            chart_legend(bars: bars, selected_key: selected_key.clone())
        </section>
    })
}

#[component]
async fn chart_svg(
    cx: &Cx,
    bars: Vec<ChartBar>,
    view_box: String,
    plot_width: f64,
    selected_key: Signal<String>,
    hovered_label: Signal<String>,
    hovered_detail: Signal<String>,
) -> topcoat::Result<impl View> {
    let _ = cx;
    let label_x = format!("{LABEL_WIDTH:.1}");
    let plot_w = format!("{plot_width:.1}");
    let bar_h = format!("{BAR_HEIGHT:.1}");
    let value_x = format!("{:.1}", LABEL_WIDTH + plot_width + 10.0);

    Ok(view! {
        <div class="w-full overflow-x-auto">
            <svg
                viewBox=(view_box)
                role="img"
                aria-label="Average quota burn per turn by model"
                class="h-auto w-full min-w-[540px]"
            >
                for bar in &bars {
                    let bar_key = bar.key.clone();
                    let hover_title = bar.hover_title.clone();
                    let hover_metrics = bar.hover_metrics.clone();
                    <g
                        tabindex="0"
                        role="button"
                        aria-label=(bar.hover_title.clone())
                        class="cursor-pointer transition-opacity outline-none focus-visible:outline-2 focus-visible:outline-ring"
                        :opacity=$(if selected_key.get().is_empty() {
                            "1"
                        } else if selected_key.get() == bar_key {
                            "1"
                        } else {
                            "0.3"
                        })
                        @mouseenter=$(|_e: Event| {
                            hovered_label.set(hover_title.clone());
                            hovered_detail.set(hover_metrics.clone());
                        })
                        @focus=$(|_e: Event| {
                            hovered_label.set(hover_title.clone());
                            hovered_detail.set(hover_metrics.clone());
                        })
                        @click=$(|_e: Event| {
                            if selected_key.get() == bar_key {
                                selected_key.set("".to_owned());
                            } else {
                                selected_key.set(bar_key.clone());
                            }
                        })
                    >
                        <text
                            x="4"
                            y=(bar.text_y.clone())
                            fill="currentColor"
                            class="fill-muted-foreground font-mono text-xs"
                        >
                            (bar.short_label.clone())
                        </text>
                        <rect
                            x=(label_x.clone())
                            y=(bar.bar_y.clone())
                            width=(plot_w.clone())
                            height=(bar_h.clone())
                            rx="2"
                            class="fill-card"
                        />
                        <rect
                            x=(label_x.clone())
                            y=(bar.bar_y.clone())
                            width=(bar.bar_w.clone())
                            height=(bar_h.clone())
                            rx="2"
                            fill=(bar.color)
                        />
                        <text
                            x=(value_x.clone())
                            y=(bar.text_y.clone())
                            fill="currentColor"
                            class="fill-foreground font-mono text-xs tabular-nums"
                        >
                            (bar.value_text.clone())
                        </text>
                    </g>
                }
            </svg>
        </div>
    })
}

#[component]
async fn chart_legend(
    cx: &Cx,
    bars: Vec<ChartBar>,
    selected_key: Signal<String>,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <div class="flex flex-wrap items-center gap-2 pt-1">
            for bar in &bars {
                let legend_key = bar.key.clone();
                <button
                    type="button"
                    :aria-pressed=$(if selected_key.get() == legend_key {
                        "true"
                    } else {
                        "false"
                    })
                    class="inline-flex min-h-10 items-center gap-1.5 rounded-md border border-border px-2.5 py-1.5 text-xs text-muted-foreground transition-colors hover:border-primary/50 hover:text-foreground aria-[pressed=true]:border-primary aria-[pressed=true]:bg-primary/10 aria-[pressed=true]:text-foreground"
                    @click=$(|_e: Event| {
                        if selected_key.get() == legend_key {
                            selected_key.set("".to_owned());
                        } else {
                            selected_key.set(legend_key.clone());
                        }
                    })
                >
                    <span
                        class="size-2 rounded-xs"
                        style=(format!("background:{}", bar.color))
                    ></span>
                    <span class="font-mono">(bar.legend_label.clone())</span>
                    badge(variant: BadgeVariant::Outline, (bar.window_name.clone()))
                </button>
            }
        </div>
    })
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
