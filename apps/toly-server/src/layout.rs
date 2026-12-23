use crate::{
    components::button::{ButtonSize, ButtonVariant, button_variants},
    mascot::{Coat, companion_svg},
};
use topcoat::{
    context::Cx,
    font::{self, Font, fontsource::fontsource_font},
    icon::{icon, iconify::iconify_icon},
    metadata::{Metadata, tags},
    router::{Slot, StatusCode, href, layout, not_found, page},
    runtime,
    view::{View, attributes, class, component, error_boundary, view},
};

const GEIST: Font = fontsource_font!(GEIST, weight: [400, 500, 600, 700], host: Asset);
const JETBRAINS_MONO: Font = fontsource_font!(JETBRAINS_MONO, weight: [400, 500, 600], host: Asset);

#[layout(
    "/",
    with(Metadata::new()
        .title("toly")
        .description("Quota-aware AI CLI account switcher and community telemetry."))
)]
pub(crate) async fn shell(cx: &Cx, slot: Slot<'_>) -> topcoat::Result<impl View> {
    let home_active = href!(crate::landing::index).is_current(cx);
    let quota_active = href!(crate::telemetry::views::quota_page).is_current(cx);

    Ok(view! {
        <!DOCTYPE html>
        <html lang="en" class="dark">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                tags()
                font::link(font: GEIST)
                font::link(font: JETBRAINS_MONO)
                <link rel="stylesheet" href=(topcoat::tailwind::stylesheet!())>
                {
                    topcoat::runtime::script()
                }
                {
                    topcoat::dev::script()
                }
            </head>
            <body
                class="min-h-screen bg-background text-foreground selection:bg-primary/25 selection:text-foreground"
            >
                navbar(home_active: home_active, quota_active: quota_active)
                <main class="mx-auto w-full max-w-6xl px-4 py-8 sm:px-6 sm:py-10">
                    error_boundary(
                        fallback: |err| {
                            tracing::error!(error = %err, "unhandled view error");
                            Ok(view! { internal_error_panel() })
                        },
                        (slot)
                    )
                </main>
            </body>
        </html>
    })
}

#[component]
async fn navbar(cx: &Cx, home_active: bool, quota_active: bool) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <header
            class="sticky top-0 z-40 border-b border-border bg-background/95 backdrop-blur-sm"
        >
            <div
                class="mx-auto flex h-14 max-w-6xl items-center justify-between gap-4 px-4 sm:px-6"
            >
                <div class="flex items-center gap-6">
                    runtime::link(
                        href: href!(crate::landing::index),
                        attrs: attributes! {
                            class="inline-flex min-h-10 items-center gap-2.5 font-mono text-sm font-semibold tracking-tight text-foreground transition-colors hover:text-primary"
                        },
                        companion_svg(coat: Coat::Natural, width_px: 36)
                        <span>"toly"</span>
                    )
                    <nav aria-label="Primary" class="flex items-center gap-1">
                        runtime::link(
                            href: href!(crate::landing::index),
                            attrs: attributes! {
                                aria-current=(home_active.then_some("page"))
                                class=(class!(
                                    "inline-flex min-h-10 items-center rounded-md px-3 text-sm font-medium transition-colors",
                                    "bg-card text-foreground" if home_active else "text-muted-foreground hover:text-foreground",
                                ))
                            },
                            "Overview"
                        )
                        runtime::link(
                            href: href!(crate::telemetry::views::quota_page),
                            attrs: attributes! {
                                aria-current=(quota_active.then_some("page"))
                                class=(class!(
                                    "inline-flex min-h-10 items-center rounded-md px-3 text-sm font-medium transition-colors",
                                    "bg-card text-foreground" if quota_active else "text-muted-foreground hover:text-foreground",
                                ))
                            },
                            "Quota"
                        )
                    </nav>
                </div>
                <a
                    href="/openapi.json"
                    class="inline-flex min-h-10 items-center gap-1.5 rounded-md border border-border px-3 font-mono text-xs text-muted-foreground transition-colors hover:border-primary/50 hover:text-foreground"
                >
                    icon(
                        data: iconify_icon!("lucide:file-json"),
                        attrs: attributes! { class="size-3.5" }
                    )
                    <span>"OpenAPI"</span>
                </a>
            </div>
        </header>
    })
}

#[component]
async fn internal_error_panel(cx: &Cx) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        (StatusCode::INTERNAL_SERVER_ERROR)
        <section class="mx-auto max-w-lg border border-border bg-card p-6">
            <p class="font-mono text-xs uppercase tracking-widest text-destructive">
                "500"
            </p>
            <h1 class="mt-2 text-lg font-semibold text-foreground">
                "Something went wrong"
            </h1>
            <p class="mt-1 text-sm text-muted-foreground">
                "The server hit an unexpected error while rendering this page."
            </p>
            <div class="mt-5 flex items-center gap-2">
                runtime::link(
                    href: href!(crate::landing::index),
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Sm))
                    },
                    "Back to home"
                )
                runtime::link(
                    href: href!(crate::telemetry::views::quota_page),
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Outline, ButtonSize::Sm))
                    },
                    "Open quota"
                )
            </div>
        </section>
    })
}

not_found!();

#[page("/{*rest}", with(Metadata::new().title("Not found — toly")))]
pub(crate) async fn not_found_page(cx: &Cx) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        (StatusCode::NOT_FOUND)
        <section class="mx-auto max-w-lg border border-border bg-card p-6">
            <p class="font-mono text-xs uppercase tracking-widest text-primary">
                "404"
            </p>
            <h1 class="mt-2 text-lg font-semibold text-foreground">"Page not found"</h1>
            <p class="mt-1 text-sm text-muted-foreground">
                "The route you requested does not exist on this toly server."
            </p>
            <div class="mt-5 flex items-center gap-2">
                runtime::link(
                    href: href!(crate::landing::index),
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Sm))
                    },
                    "Go home"
                )
                runtime::link(
                    href: href!(crate::telemetry::views::quota_page),
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Outline, ButtonSize::Sm))
                    },
                    "View quota"
                )
            </div>
        </section>
    })
}
