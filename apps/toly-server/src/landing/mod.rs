use crate::{
    components::button::{ButtonSize, ButtonVariant, button, button_variants},
    mascot::{Coat, companion_svg, interactive_armadillo, variants::mascot_studies},
    telemetry::source::TelemetryService,
};
use topcoat::{
    context::{Cx, context},
    icon::{icon, iconify::iconify_icon},
    metadata::Metadata,
    router::{href, page},
    runtime::{self, Event, signal},
    view::{View, attributes, component, view},
};

const INSTALL_COMMAND: &str = "curl -fsSL https://toly.lucasbrt.dev/install.sh | sh";

#[page(
    "/",
    with(Metadata::new()
        .title("toly — quota-aware AI CLI switcher")
        .description("Quota-aware AI CLI account switcher and community telemetry."))
)]
pub(crate) async fn index(cx: &Cx) -> topcoat::Result<impl View> {
    let version = env!("CARGO_PKG_VERSION");
    let service = context::<TelemetryService>(cx);
    let snapshot = service.snapshot(false).await.ok();
    let total_samples = snapshot.as_ref().map_or(0, |s| s.report.total_samples);
    let total_turns = snapshot.as_ref().map_or(0, |s| s.report.total_turns);
    let tracked_models = snapshot.as_ref().map_or(0, |s| s.report.models.len());

    let copied = signal(cx, || false);

    Ok(view! {
        <div class="mx-auto flex max-w-3xl flex-col gap-10 py-6 sm:py-10">
            <section class="flex flex-col items-start gap-6">
                interactive_armadillo()

                <div class="flex flex-col gap-2">
                    <div class="flex items-baseline gap-3">
                        <h1
                            class="font-mono text-3xl font-semibold tracking-tight text-foreground sm:text-4xl"
                        >
                            "toly"
                        </h1>
                        <span class="font-mono text-xs text-primary">
                            "v"
                            (version)
                        </span>
                    </div>
                    <p class="max-w-xl text-base leading-relaxed text-muted-foreground">
                        "Quota-aware account switcher for AI coding CLIs, backed by opt-in community burn-rate telemetry."
                    </p>
                </div>

                <div
                    class="flex w-full items-center justify-between gap-3 border border-border bg-card px-3.5 py-2"
                >
                    <code
                        class="overflow-x-auto font-mono text-xs text-foreground sm:text-sm"
                    >
                        <span class="mr-2 select-none text-primary">"$"</span>
                        (INSTALL_COMMAND)
                    </code>
                    button(
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        attrs: attributes! {
                            type="button"
                            class="shrink-0 font-mono text-xs"
                            @click=$(|_e: Event| {
                                raw!(
                                    "navigator.clipboard?.writeText('curl -fsSL https://toly.lucasbrt.dev/install.sh | sh')",
                                    (),
                                );
                                copied.set(true);
                            })
                        },
                        icon(
                            data: iconify_icon!("lucide:copy"),
                            attrs: attributes! { class="size-3.5" }
                        )
                        <span>$(if copied.get() { "Copied" } else { "Copy" })</span>
                    )
                </div>

                <div class="flex flex-wrap items-center gap-3">
                    runtime::link(
                        href: href!(crate::telemetry::views::quota_page),
                        attrs: attributes! {
                            class=(button_variants(
                                ButtonVariant::Primary,
                                ButtonSize::Md,
                            ))
                        },
                        icon(
                            data: iconify_icon!("lucide:activity"),
                            attrs: attributes! { class="size-4" }
                        )
                        <span>"Quota telemetry"</span>
                    )
                    <a
                        href="/v1/report.json"
                        class=(button_variants(ButtonVariant::Outline, ButtonSize::Md))
                    >
                        icon(
                            data: iconify_icon!("lucide:braces"),
                            attrs: attributes! { class="size-4" }
                        )
                        <span>"report.json"</span>
                    </a>
                </div>
            </section>

            provider_pack()
            mascot_studies()
            telemetry_ledger(
                total_samples: total_samples,
                total_turns: total_turns,
                tracked_models: tracked_models
            )
        </div>
    })
}

#[component]
async fn provider_pack(cx: &Cx) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <section aria-label="Provider pack" class="flex flex-col gap-3">
            <p class="font-mono text-xs text-muted-foreground">"provider_pack"</p>
            <div class="grid grid-cols-2 gap-2 sm:grid-cols-5">
                for coat in Coat::PROVIDERS {
                    let href_url = format!("/quota?provider={}", coat.slug());
                    <a
                        href=(href_url)
                        class="flex min-h-14 flex-col items-start justify-center gap-1.5 border border-border bg-card/50 px-3 py-2.5 font-mono text-xs text-muted-foreground transition-colors hover:border-primary/60 hover:text-foreground"
                    >
                        companion_svg(coat: coat, width_px: 44)
                        <span>(coat.slug())</span>
                    </a>
                }
            </div>
        </section>
    })
}

#[component]
async fn telemetry_ledger(
    cx: &Cx,
    total_samples: usize,
    total_turns: i64,
    tracked_models: usize,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <section
            aria-label="Live telemetry summary"
            class="flex flex-wrap items-center gap-x-8 gap-y-3 border-y border-border py-4 font-mono text-xs"
        >
            <div class="flex items-baseline gap-2">
                <span class="text-muted-foreground">"samples"</span>
                <span class="text-sm font-medium text-foreground tabular-nums">
                    (total_samples)
                </span>
            </div>
            <div class="flex items-baseline gap-2">
                <span class="text-muted-foreground">"turns"</span>
                <span class="text-sm font-medium text-foreground tabular-nums">
                    (total_turns)
                </span>
            </div>
            <div class="flex items-baseline gap-2">
                <span class="text-muted-foreground">"models"</span>
                <span class="text-sm font-medium text-foreground tabular-nums">
                    (tracked_models)
                </span>
            </div>
        </section>
    })
}
