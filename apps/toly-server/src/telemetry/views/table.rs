use crate::{
    components::{
        badge::{BadgeVariant, badge},
        button::{ButtonSize, ButtonVariant, button},
        table::{
            table, table_body, table_caption, table_cell, table_head, table_header, table_row,
        },
    },
    telemetry::model::ModelWeightReport,
};
use topcoat::{
    context::Cx,
    icon::{icon, iconify::iconify_icon},
    runtime::{Event, Signal, signal},
    view::{View, attributes, component, view},
};

struct TableRowData {
    key: String,
    provider: String,
    model: String,
    window_name: String,
    samples: usize,
    avg_burn: String,
    est_turns: String,
    mae_pct: String,
    confidence: String,
    badge_variant: BadgeVariant,
}

fn prepare_rows(models: Vec<ModelWeightReport>) -> Vec<TableRowData> {
    let mut sorted = models;
    sorted.sort_by(|a, b| {
        b.samples
            .cmp(&a.samples)
            .then_with(|| a.model.cmp(&b.model))
    });
    sorted
        .into_iter()
        .map(|item| {
            let key = item.key();
            let model = item.display_model();
            let est_turns = item
                .estimated_turns_per_window()
                .map_or_else(|| "—".to_owned(), |v| v.to_string());
            let badge_variant = match item.confidence.as_str() {
                "high" => BadgeVariant::Primary,
                "medium" => BadgeVariant::Secondary,
                _ => BadgeVariant::Outline,
            };
            TableRowData {
                key,
                provider: item.provider,
                model,
                window_name: item.window_name,
                samples: item.samples,
                avg_burn: format!("{:.3}%", item.avg_quota_per_turn),
                est_turns,
                mae_pct: format!("{:.2}%", item.mae_pct),
                confidence: item.confidence,
                badge_variant,
            }
        })
        .collect()
}

#[component]
pub(crate) async fn models_table(
    cx: &Cx,
    models: Vec<ModelWeightReport>,
    selected_key: Signal<String>,
    report_json: String,
) -> topcoat::Result<impl View> {
    let sort_col = signal(cx, || "samples".to_owned());
    let sort_asc = signal(cx, || false);
    let copied_json = signal(cx, || false);
    let sort_announcement = signal(cx, String::new);
    let rows = prepare_rows(models);

    Ok(view! {
        <section aria-label="Model quota weights" class="flex flex-col gap-3">
            <div class="flex flex-wrap items-center justify-between gap-3">
                <h2 class="font-mono text-sm font-medium text-foreground">
                    "model_weights"
                </h2>
                button(
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    attrs: attributes! {
                        type="button"
                        @click=$(|_e: Event| {
                            raw!("navigator.clipboard?.writeText(${report_json})", ());
                            copied_json.set(true);
                        })
                    },
                    icon(
                        data: iconify_icon!("lucide:copy"),
                        attrs: attributes! { class="size-3.5" }
                    )
                    <span>
                        $(if copied_json.get() { "Copied JSON" } else { "Copy JSON" })
                    </span>
                )
            </div>

            <div role="status" class="sr-only">$(sort_announcement.get())</div>

            table(
                attrs: attributes! { id="quota-models-table" class="border-y border-border" },
                table_caption(
                    attrs: attributes! { class="pb-2 text-left font-mono text-xs" },
                    "Observed quota burn rates and fitted token weights per provider and window."
                )
                table_headers(
                    column: sort_col,
                    ascending: sort_asc,
                    announcement: sort_announcement
                )
                table_rows(rows: rows, selected_key: selected_key)
            )
        </section>
    })
}

#[component]
async fn table_headers(
    cx: &Cx,
    column: Signal<String>,
    ascending: Signal<bool>,
    announcement: Signal<String>,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        table_header(
            table_row(
                sortable_head(
                    label: "Provider",
                    col: "provider",
                    align_right: false,
                    sort_col: column.clone(),
                    sort_asc: ascending.clone(),
                    sort_announcement: announcement.clone()
                )
                sortable_head(
                    label: "Model",
                    col: "model",
                    align_right: false,
                    sort_col: column.clone(),
                    sort_asc: ascending.clone(),
                    sort_announcement: announcement.clone()
                )
                sortable_head(
                    label: "Window",
                    col: "window",
                    align_right: false,
                    sort_col: column.clone(),
                    sort_asc: ascending.clone(),
                    sort_announcement: announcement.clone()
                )
                sortable_head(
                    label: "Samples",
                    col: "samples",
                    align_right: true,
                    sort_col: column.clone(),
                    sort_asc: ascending.clone(),
                    sort_announcement: announcement.clone()
                )
                sortable_head(
                    label: "Avg % / turn",
                    col: "burn",
                    align_right: true,
                    sort_col: column.clone(),
                    sort_asc: ascending.clone(),
                    sort_announcement: announcement.clone()
                )
                sortable_head(
                    label: "Est. turns",
                    col: "est_turns",
                    align_right: true,
                    sort_col: column.clone(),
                    sort_asc: ascending.clone(),
                    sort_announcement: announcement.clone()
                )
                sortable_head(
                    label: "MAE %",
                    col: "mae",
                    align_right: true,
                    sort_col: column,
                    sort_asc: ascending,
                    sort_announcement: announcement
                )
                table_head(attrs: attributes! { scope="col" }, "Confidence")
            )
        )
    })
}

#[component]
async fn table_rows(
    cx: &Cx,
    rows: Vec<TableRowData>,
    selected_key: Signal<String>,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        table_body(
            for item in &rows {
                let row_key = item.key.clone();
                table_row(
                    attrs: attributes! {
                        :hidden=$(if selected_key.get().is_empty() {
                            false
                        } else {
                            selected_key.get() != row_key
                        })
                    },
                    table_cell(
                        attrs: attributes! { class="font-medium text-foreground" },
                        (item.provider.clone())
                    )
                    table_cell(
                        attrs: attributes! { class="font-mono text-xs text-foreground" },
                        (item.model.clone())
                    )
                    table_cell(
                        badge(
                            variant: BadgeVariant::Outline,
                            (item.window_name.clone())
                        )
                    )
                    table_cell(
                        attrs: attributes! { class="text-right font-mono tabular-nums" },
                        (item.samples)
                    )
                    table_cell(
                        attrs: attributes! { class="text-right font-mono text-primary tabular-nums" },
                        (item.avg_burn.clone())
                    )
                    table_cell(
                        attrs: attributes! { class="text-right font-mono tabular-nums" },
                        (item.est_turns.clone())
                    )
                    table_cell(
                        attrs: attributes! {
                            class="text-right font-mono text-muted-foreground tabular-nums"
                        },
                        (item.mae_pct.clone())
                    )
                    table_cell(
                        badge(variant: item.badge_variant, (item.confidence.clone()))
                    )
                )
            }
        )
    })
}

#[component]
async fn sortable_head(
    cx: &Cx,
    label: &'static str,
    col: &'static str,
    align_right: bool,
    sort_col: Signal<String>,
    sort_asc: Signal<bool>,
    sort_announcement: Signal<String>,
) -> topcoat::Result<impl View> {
    let col_str = col.to_owned();
    let asc_msg = format!("Sorted by {label}, ascending");
    let desc_msg = format!("Sorted by {label}, descending");

    Ok(view! {
        table_head(
            attrs: attributes! {
                scope="col"
                class=(if align_right { "p-0 text-right" } else { "p-0" })
                :aria-sort=$(if sort_col.get() == col_str {
                    Some(if sort_asc.get() { "ascending" } else { "descending" })
                } else {
                    None
                })
            },
            <button
                type="button"
                aria-description="Sortable"
                class=(if align_right {
                    "inline-flex min-h-10 w-full items-center justify-end gap-1 px-3 py-2 text-right font-medium text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
                } else {
                    "inline-flex min-h-10 w-full items-center justify-start gap-1 px-3 py-2 text-left font-medium text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
                })
                @click=$(|_e: Event| {
                    let next_asc = if sort_col.get() == col_str {
                        !sort_asc.get()
                    } else {
                        true
                    };
                    sort_col.set(col_str.clone());
                    sort_asc.set(next_asc);
                    sort_announcement.set(
                        if next_asc { asc_msg.clone() } else { desc_msg.clone() },
                    );
                    raw!(
                        "(() => {\
                            const table = document.getElementById('quota-models-table');\
                            if (!table || !table.tBodies[0]) return;\
                            const tbody = table.tBodies[0];\
                            const colMap = { provider: 0, model: 1, window: 2, samples: 3, burn: 4, est_turns: 5, mae: 6 };\
                            const idx = colMap[${col_str}];\
                            if (idx === undefined) return;\
                            const numeric = idx >= 3;\
                            const factor = ${next_asc} ? 1 : -1;\
                            const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });\
                            const rows = [...tbody.rows];\
                            rows.sort((a, b) => {\
                                const av = a.cells[idx]?.textContent?.trim() ?? '';\
                                const bv = b.cells[idx]?.textContent?.trim() ?? '';\
                                if (numeric) {\
                                    const an = parseFloat(av.replace(/[^0-9.-]/g, '')) || 0;\
                                    const bn = parseFloat(bv.replace(/[^0-9.-]/g, '')) || 0;\
                                    return factor * (an - bn);\
                                }\
                                return factor * collator.compare(av, bv);\
                            });\
                            for (const row of rows) {\
                                if (tbody.moveBefore) tbody.moveBefore(row, null);\
                                else tbody.appendChild(row);\
                            }\
                        })()",
                        (),
                    );
                })
            >
                <span>(label)</span>
                <span aria-hidden="true" class="sort-indicator"></span>
            </button>
        )
    })
}
