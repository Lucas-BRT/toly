use crate::{
    components::{
        badge::{BadgeVariant, badge},
        button::{ButtonSize, ButtonVariant, button, button_variants},
        dialog::{
            dialog, dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title,
        },
        input::input,
        select::select,
        tabs::{tabs, tabs_list, tabs_trigger},
    },
    telemetry::{model::ModelWeightReport, views::QuotaQuery},
};
use topcoat::{
    context::Cx,
    icon::{icon, iconify::iconify_icon},
    router::href,
    runtime::{self, Event, Signal, signal},
    view::{View, attributes, component, element_id, view},
};

#[component]
pub(crate) async fn filter_bar(
    cx: &Cx,
    query: QuotaQuery,
    windows: Vec<String>,
    providers: Vec<String>,
    all_models: Vec<ModelWeightReport>,
) -> topcoat::Result<impl View> {
    let search_open = signal(cx, || false);
    let has_filters = query.window.is_some() || query.provider.is_some() || query.model.is_some();

    Ok(view! {
        <section
            aria-label="Filters"
            class="flex flex-col gap-3 border-y border-border py-4"
        >
            <div class="flex flex-wrap items-center justify-between gap-3">
                tabs(
                    tabs_list(
                        tabs_trigger(
                            active: query.window.is_none(),
                            attrs: attributes! {
                                href=(href!(crate::telemetry::views::quota_page).query(
                                    query.with_window(None),
                                ))
                            },
                            "All windows"
                        )
                        for window in &windows {
                            tabs_trigger(
                                active: query.window.as_deref() == Some(window.as_str()),
                                attrs: attributes! {
                                    href=(href!(crate::telemetry::views::quota_page).query(
                                        query.with_window(Some(window.clone())),
                                    ))
                                },
                                (window.clone())
                            )
                        }
                    )
                )

                <div class="flex items-center gap-2">
                    button(
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        attrs: attributes! {
                            type="button"
                            @click=$(|_e: Event| search_open.set(true))
                        },
                        icon(
                            data: iconify_icon!("lucide:search"),
                            attrs: attributes! { class="size-3.5 text-muted-foreground" }
                        )
                        <span>"Quick jump"</span>
                    )
                    if has_filters {
                        runtime::link(
                            href: href!(crate::telemetry::views::quota_page),
                            attrs: attributes! {
                                class=(button_variants(ButtonVariant::Ghost, ButtonSize::Sm))
                            },
                            "Clear"
                        )
                    }
                </div>
            </div>

            filter_form(query: query.clone(), providers: providers)
            quick_jump_dialog(
                search_open: search_open,
                query: query.clone(),
                all_models: all_models
            )
        </section>
    })
}

#[component]
async fn filter_form(
    cx: &Cx,
    query: QuotaQuery,
    providers: Vec<String>,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <form
            method="get"
            action="/quota"
            class="grid gap-3 sm:grid-cols-[12rem_1fr_auto]"
        >
            if let Some(window) = &query.window {
                <input type="hidden" name="window" value=(window.clone())>
            }
            select(
                attrs: attributes! { name="provider" aria-label="Filter by provider" },
                <option value="" selected=(query.provider.is_none())>
                    "All providers"
                </option>
                for provider in &providers {
                    <option
                        value=(provider.clone())
                        selected=(query.provider.as_deref() == Some(provider.as_str()))
                    >
                        (provider.clone())
                    </option>
                }
            )
            input(
                attrs: attributes! {
                    type="search"
                    name="model"
                    value=(query.model.clone().unwrap_or_default())
                    placeholder="Filter by model name (e.g. sonnet, gpt, gemini)..."
                    aria-label="Filter by model name"
                }
            )
            button(
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Md,
                attrs: attributes! { type="submit" },
                icon(
                    data: iconify_icon!("lucide:sliders-horizontal"),
                    attrs: attributes! { class="size-4" }
                )
                <span>"Apply"</span>
            )
        </form>
    })
}

fn build_haystacks(models: &[ModelWeightReport]) -> Vec<String> {
    models
        .iter()
        .map(|item| {
            format!(
                "{} {} {}",
                item.provider.to_ascii_lowercase(),
                item.model.to_ascii_lowercase(),
                item.window_name.to_ascii_lowercase()
            )
        })
        .collect()
}

#[component]
async fn quick_jump_dialog(
    cx: &Cx,
    search_open: Signal<bool>,
    query: QuotaQuery,
    all_models: Vec<ModelWeightReport>,
) -> topcoat::Result<impl View> {
    let quick_query = signal(cx, String::new);
    let input_id = element_id(cx);
    let haystacks = build_haystacks(&all_models);

    Ok(view! {
        dialog(
            open: $(search_open.get()),
            attrs: attributes! { aria-label="Quick model search" },
            dialog_content(
                dialog_header(
                    dialog_title("Jump to model")
                    dialog_description(
                        "Type to filter and select a tracked model window."
                    )
                )
                <div>
                    <label for=(input_id.clone()) class="sr-only">
                        "Search models"
                    </label>
                    input(
                        attrs: attributes! {
                            id=(input_id)
                            type="search"
                            aria-label="Search models"
                            placeholder="Type to narrow models..."
                            :value=$(quick_query.get())
                            @input=$(|e: Event| quick_query.set(e.target.value))
                        }
                    )
                </div>
                <div class="flex max-h-64 flex-col gap-1 overflow-y-auto">
                    for (item, haystack) in all_models.iter().zip(haystacks.iter()) {
                        let haystack_str = haystack.clone();
                        runtime::link(
                            href: href!(crate::telemetry::views::quota_page).query(
                                query.with_model(Some(item.model.clone())),
                            ),
                            attrs: attributes! {
                                class="flex min-h-10 items-center justify-between gap-3 rounded-md px-3 py-2 text-sm transition-colors hover:bg-foreground/5"
                                :hidden=$({
                                    let q = quick_query.get();
                                    if q.is_empty() {
                                        false
                                    } else {
                                        raw!("!${haystack_str}.includes(${q}.toLowerCase())", false)
                                    }
                                })
                                @click=$(|_e: Event| search_open.set(false))
                            },
                            <span class="truncate font-mono text-xs text-foreground">
                                (item.model.clone())
                            </span>
                            <span class="flex shrink-0 items-center gap-1.5">
                                badge(
                                    variant: BadgeVariant::Secondary,
                                    (item.provider.clone())
                                )
                                badge(
                                    variant: BadgeVariant::Outline,
                                    (item.window_name.clone())
                                )
                            </span>
                        )
                    }
                    <p
                        class="py-4 text-center font-mono text-xs text-muted-foreground"
                        :hidden=$({
                            let q = quick_query.get();
                            if q.is_empty() {
                                true
                            } else {
                                raw!(
                                    "${haystacks}.some((h) => h.includes(${q}.toLowerCase()))",
                                    true,
                                )
                            }
                        })
                    >
                        "No matching models"
                    </p>
                </div>
                dialog_footer(
                    button(
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        attrs: attributes! {
                            type="button"
                            @click=$(|_e: Event| search_open.set(false))
                        },
                        "Close"
                    )
                )
            )
        )
    })
}
