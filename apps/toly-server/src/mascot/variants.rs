use crate::mascot::{Coat, PixelRun, collect_runs_slice};
use topcoat::{
    context::Cx,
    runtime::{Event, signal},
    view::{View, component, view},
};

/// Five original pixel-block Armadillo studies compatible with every [`Coat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MascotVariant {
    Chibi,
    Rolled,
    Scout,
    Hacker,
    Mech,
}

impl MascotVariant {
    pub(crate) const ALL: [Self; 5] = [
        Self::Chibi,
        Self::Rolled,
        Self::Scout,
        Self::Hacker,
        Self::Mech,
    ];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Chibi => "Chibi",
            Self::Rolled => "Rolled",
            Self::Scout => "Scout",
            Self::Hacker => "Hacker",
            Self::Mech => "Mech",
        }
    }

    #[must_use]
    pub(crate) const fn caption(self) -> &'static str {
        match self {
            Self::Chibi => "chunky buddy",
            Self::Rolled => "cooldown ball",
            Self::Scout => "alert lookout",
            Self::Hacker => "visor mode",
            Self::Mech => "cyber carapace",
        }
    }

    const fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Chibi => (16, 10),
            Self::Rolled => (14, 12),
            Self::Scout => (14, 14),
            Self::Hacker => (18, 10),
            Self::Mech => (20, 11),
        }
    }

    const fn grid(self) -> &'static [&'static str] {
        match self {
            Self::Chibi => &CHIBI_ART,
            Self::Rolled => &ROLLED_ART,
            Self::Scout => &SCOUT_ART,
            Self::Hacker => &HACKER_ART,
            Self::Mech => &MECH_ART,
        }
    }

    fn runs(self) -> Vec<PixelRun> {
        collect_runs_slice(self.grid())
    }
}

const CHIBI_ART: [&str; 10] = [
    "....HHHHHHHH....",
    "..HHAAGAAGAAHH..",
    ".EEHAGAAGAAGAAH.",
    ".EEHAGAAGAAGAAA.",
    ".FFHAGAAGAAGAAA.",
    "PFFOOFAAAAAAAAA.",
    "PFFOOFAAAAAAAAA.",
    "..FFFFAAAAAAAA..",
    "...KKK....KKK...",
    "..CCC.....CCC...",
];

const ROLLED_ART: [&str; 12] = [
    "....HHHHHH....",
    "..HHAAAAAAGH..",
    ".HAAAGGAAAAAH.",
    ".HAGAAAAAGGAA.",
    "HAAGAAHHAAAGAA",
    "HAAGAHGGHAAAGA",
    "HAAGAHFFHAAAGA",
    "HAAGAAEEAAAGAA",
    ".HAGPPFFAGGAA.",
    ".HAAAGGAAAAAH.",
    "..HHAAAAAAGH..",
    "....HHHHHH....",
];

const SCOUT_ART: [&str; 14] = [
    "...EE....EE...",
    "...EE....EE...",
    "...HHHHHHHH...",
    "..HFFOOFHAAH..",
    ".PPFFFFFHGAH..",
    "..FFFFFAHGAA..",
    "...HHAAAGAAH..",
    "..HAAAGAAGAA..",
    "..HAAAGAAGAA..",
    "..CCAAAGAAAH..",
    "...HHAAAGAA...",
    "....KK..KK....",
    "....KK..KK....",
    "...CCC..CCC...",
];

const HACKER_ART: [&str; 10] = [
    "......HHHHHHHH....",
    "....HHAAGAAGAAHH..",
    "..EEHAGAAGAAGAAAH.",
    "..HHHHHGAAGAAAGAAG",
    ".PHOOOHGAAGAAAGAAG",
    ".PHHHHHAAAAAAAAAAA",
    "..FFFFFAAAAAAAAAKK",
    "....KKK......KKKKK",
    "...CCC........CCCC",
    "..................",
];

const MECH_ART: [&str; 11] = [
    "........H...........",
    "........K...........",
    ".....HHHHHHHHHH.....",
    "...HHGGAAAGGAAAHH...",
    "..HFFHHAAAGGAAAAAH..",
    ".PFFHHOOHHGGAAAAAAH.",
    "..FFFHHHHAAAAAAAAKK.",
    "....KKAAAGGAAAAKK...",
    "...KK....KK...KK....",
    "..KK.....KK....KK...",
    ".CCC....CCC...CCC...",
];

/// Hairline-ruled interactive gallery showcasing all 5 new pixel-block mascots across all 6 coats.
#[component]
pub(crate) async fn mascot_studies(cx: &Cx) -> topcoat::Result<impl View> {
    let coat_idx = signal(cx, || 0_usize);
    let coat_styles: Vec<String> = Coat::ALL.iter().map(|c| c.css_vars()).collect();
    let s0 = coat_styles[0].clone();
    let s1 = coat_styles[1].clone();
    let s2 = coat_styles[2].clone();
    let s3 = coat_styles[3].clone();
    let s4 = coat_styles[4].clone();
    let s5 = coat_styles[5].clone();

    Ok(view! {
        <section aria-label="Mascot studies" class="flex flex-col gap-3">
            <div class="flex flex-wrap items-center justify-between gap-3">
                <p class="font-mono text-xs text-muted-foreground">"mascot_studies"</p>
                <div
                    role="group"
                    aria-label="Gallery coat"
                    class="flex flex-wrap items-center gap-1 font-mono text-xs"
                >
                    for (idx, coat) in Coat::ALL.iter().enumerate() {
                        let (swatch, _, _) = coat.colors();
                        <button
                            type="button"
                            :aria-pressed=$(if coat_idx.get() == idx {
                                "true"
                            } else {
                                "false"
                            })
                            class="inline-flex min-h-10 cursor-pointer items-center gap-1.5 rounded-md border border-transparent px-2.5 text-muted-foreground transition-colors hover:text-foreground aria-[pressed=true]:border-border aria-[pressed=true]:bg-card aria-[pressed=true]:text-foreground"
                            @click=$(|_e: Event| coat_idx.set(idx))
                        >
                            <span
                                class="size-2 rounded-xs"
                                style=(format!("background:{swatch}"))
                            ></span>
                            <span>(coat.label())</span>
                        </button>
                    }
                </div>
            </div>

            <div
                class="grid grid-cols-2 gap-2 border-y border-border py-4 sm:grid-cols-5"
                :style=$(if coat_idx.get() == 0 {
                    s0.clone()
                } else if coat_idx.get() == 1 {
                    s1.clone()
                } else if coat_idx.get() == 2 {
                    s2.clone()
                } else if coat_idx.get() == 3 {
                    s3.clone()
                } else if coat_idx.get() == 4 {
                    s4.clone()
                } else {
                    s5.clone()
                })
            >
                for variant in MascotVariant::ALL {
                    let (w, h) = variant.dimensions();
                    let runs = variant.runs();
                    let view_box = format!("0 0 {w} {h}");
                    <figure
                        class="flex flex-col items-center justify-between gap-3 border border-border bg-card/40 px-3 py-4"
                    >
                        <div class="flex h-20 items-center justify-center">
                            <svg
                                viewBox=(view_box)
                                width=(w * 5)
                                height=(h * 5)
                                shape-rendering="crispEdges"
                                role="img"
                                aria-label=(format!("{} armadillo", variant.label()))
                                class="block"
                            >
                                for run in &runs {
                                    <rect
                                        x=(run.x)
                                        y=(run.y)
                                        width=(run.width)
                                        height="1"
                                        fill=(run.fill)
                                    />
                                }
                            </svg>
                        </div>
                        <figcaption
                            class="flex flex-col items-center gap-0.5 text-center font-mono"
                        >
                            <span class="text-xs font-medium text-foreground">
                                (variant.label())
                            </span>
                            <span class="text-xs text-muted-foreground">
                                (variant.caption())
                            </span>
                        </figcaption>
                    </figure>
                }
            </div>
        </section>
    })
}
