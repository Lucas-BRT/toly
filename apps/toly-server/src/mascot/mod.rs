pub(crate) mod variants;

use topcoat::{
    context::Cx,
    runtime::{Event, Signal, signal},
    view::{View, component, view},
};

const HERO_ROWS: usize = 15;
const COMPANION_ROWS: usize = 8;
const PLATE_LIGHTENING: u16 = 38;
const GROOVE_DARKENING: u16 = 55;
const FULL_SHARE: u16 = 100;

const MAIN_OPEN: [&str; HERO_ROWS] = [
    "................HHHHHHHHHHHH..............",
    ".............HHHAAAAAAAAAAAAHHH...........",
    ".........EE.HHAAAGAAAGAAAGAAAGAAHH........",
    ".......E.EEHHAAAAGAAAGAAAGAAAGAAAAH.......",
    "......EEEEEHAAAAAGAAAGAAAGAAAGAAAAAH......",
    "......HHHHFFAAAAAGAAAGAAAGAAAGAAAAAAH.....",
    "....HHHFFOOFAAAAAGAAAGAAAGAAAGAAAAAAAH....",
    "..HHFFFFFOOFAAAAAGAAAGAAAGAAAGAAAAAAAAH...",
    "PPFFFFFFFFFFAAAAAGAAAGAAAGAAAGAAAAAAAAAK..",
    "PPFFFFFF....AAAAAGAAAGAAAGAAAGAAAAAAAAAKK.",
    "..FFFF......KKKKKKKKKKKKKKKKKKKKKKKKKK..KK",
    "............KK..KK..........KK..KK.......K",
    "............KK..KK..........KK..KK........",
    "...........CC..CC..........CC..CC.........",
    "D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.",
];

const MAIN_BLINK: [&str; HERO_ROWS] = [
    "................HHHHHHHHHHHH..............",
    ".............HHHAAAAAAAAAAAAHHH...........",
    ".........EE.HHAAAGAAAGAAAGAAAGAAHH........",
    ".......E.EEHHAAAAGAAAGAAAGAAAGAAAAH.......",
    "......EEEEEHAAAAAGAAAGAAAGAAAGAAAAAH......",
    "......HHHHFFAAAAAGAAAGAAAGAAAGAAAAAAH.....",
    "....HHHFFFFFAAAAAGAAAGAAAGAAAGAAAAAAAH....",
    "..HHFFFFFOOFAAAAAGAAAGAAAGAAAGAAAAAAAAH...",
    "PPFFFFFFFFFFAAAAAGAAAGAAAGAAAGAAAAAAAAAK..",
    "PPFFFFFF....AAAAAGAAAGAAAGAAAGAAAAAAAAAKK.",
    "..FFFF......KKKKKKKKKKKKKKKKKKKKKKKKKK..KK",
    "............KK..KK..........KK..KK.......K",
    "............KK..KK..........KK..KK........",
    "...........CC..CC..........CC..CC.........",
    "D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.",
];

const MAIN_SNIFF: [&str; HERO_ROWS] = [
    "................HHHHHHHHHHHH..............",
    ".............HHHAAAAAAAAAAAAHHH...........",
    "........EE..HHAAAGAAAGAAAGAAAGAAHH........",
    "......E.EE.HHAAAAGAAAGAAAGAAAGAAAAH.......",
    ".....EEEEEHHAAAAAGAAAGAAAGAAAGAAAAAH......",
    "....HHHHHFFFAAAAAGAAAGAAAGAAAGAAAAAAH.....",
    "..PPFFFFFOOFAAAAAGAAAGAAAGAAAGAAAAAAAH....",
    "..PPFFFFFOOFAAAAAGAAAGAAAGAAAGAAAAAAAAH...",
    "....FFFFFFFFAAAAAGAAAGAAAGAAAGAAAAAAAAAK..",
    "......FF....AAAAAGAAAGAAAGAAAGAAAAAAAAAKK.",
    "............KKKKKKKKKKKKKKKKKKKKKKKKKK..KK",
    "............KK..KK..........KK..KK.......K",
    "............KK..KK..........KK..KK........",
    "...........CC..CC..........CC..CC.........",
    "D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.",
];

const MAIN_PEEK: [&str; HERO_ROWS] = [
    "..........................................",
    ".............HHHHHHHHHHHH.................",
    "..........HHHAAAAAAAAAAAAHHH..............",
    "........HHAAAGAAAGAAAGAAAGAAHH............",
    "......HHAAAAAGAAAGAAAGAAAGAAAAH...........",
    ".....EEHAAAAAGAAAGAAAGAAAGAAAAAH..........",
    "....EEHHAAAAAGAAAGAAAGAAAGAAAAAAH.........",
    "...HHFFOOFAAAGAAAGAAAGAAAGAAAAAAH.........",
    ".PPFFFFFFFAAAGAAAGAAAGAAAGAAAAAAH.........",
    ".PPFFFFFFAAAAGAAAGAAAGAAAGAAAAAA..........",
    "...FFFF..KKKKKKKKKKKKKKKKKKKKKK...........",
    "...........CC..CC........CC..CC...........",
    "..........................................",
    "..........................................",
    "D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.D.",
];

const COMPANION_OPEN: [&str; COMPANION_ROWS] = [
    "......................",
    "......................",
    "..........HHHHHH......",
    "....EE..HHAAGAGAHH....",
    "....EEHHHHAAGAGAAAAA..",
    "..HHOOFFAAAAAAAAAAAAKK",
    "PPFFFF..KKKK....KKKK..",
    "......CCCC......KKKK..",
];

/// Official armadillo coats from `toly-mascot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Coat {
    Natural,
    Claude,
    Codex,
    Agy,
    Copilot,
    Opencode,
}

impl Coat {
    pub(crate) const ALL: [Self; 6] = [
        Self::Natural,
        Self::Claude,
        Self::Codex,
        Self::Agy,
        Self::Copilot,
        Self::Opencode,
    ];

    pub(crate) const PROVIDERS: [Self; 5] = [
        Self::Claude,
        Self::Codex,
        Self::Agy,
        Self::Copilot,
        Self::Opencode,
    ];

    #[must_use]
    pub(crate) fn from_provider(provider: &str) -> Self {
        match provider.trim().to_ascii_lowercase().as_str() {
            "claude" => Self::Claude,
            "codex" => Self::Codex,
            "agy" | "antigravity" => Self::Agy,
            "copilot" => Self::Copilot,
            "opencode" => Self::Opencode,
            _ => Self::Natural,
        }
    }

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Natural => "Natural",
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Agy => "AGY",
            Self::Copilot => "Copilot",
            Self::Opencode => "OpenCode",
        }
    }

    #[must_use]
    pub(crate) const fn slug(self) -> &'static str {
        match self {
            Self::Natural => "natural",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
            Self::Copilot => "copilot",
            Self::Opencode => "opencode",
        }
    }

    pub(super) fn colors(self) -> (String, String, String) {
        let base = match self {
            Self::Natural => {
                return (
                    "#a8825c".to_owned(),
                    "#d9b98e".to_owned(),
                    "#4a3222".to_owned(),
                );
            }
            Self::Claude => (0xd9, 0x77, 0x57),
            Self::Codex => (0x3f, 0xae, 0x94),
            Self::Agy => (0x5a, 0x8b, 0xe8),
            Self::Copilot => (0xa4, 0x7a, 0xd6),
            Self::Opencode => (0xb9, 0xc0, 0xc9),
        };
        let plate = mix_rgb(base, (0xff, 0xff, 0xff), PLATE_LIGHTENING);
        let groove = mix_rgb(base, (0x00, 0x00, 0x00), GROOVE_DARKENING);
        (rgb_hex(base), rgb_hex(plate), rgb_hex(groove))
    }

    pub(super) fn css_vars(self) -> String {
        let (shell, plate, groove) = self.colors();
        format!("--coat-shell:{shell};--coat-plate:{plate};--coat-groove:{groove}")
    }
}

/// Official armadillo postures on the 34×8 pixel grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Posture {
    Open,
    Peek,
    Blink,
    Sniff,
}

impl Posture {
    pub(crate) const ALL: [Self; 4] = [Self::Open, Self::Peek, Self::Blink, Self::Sniff];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Peek => "Peek",
            Self::Blink => "Blink",
            Self::Sniff => "Sniff",
        }
    }

    const fn grid(self) -> &'static [&'static str; HERO_ROWS] {
        match self {
            Self::Open => &MAIN_OPEN,
            Self::Peek => &MAIN_PEEK,
            Self::Blink => &MAIN_BLINK,
            Self::Sniff => &MAIN_SNIFF,
        }
    }
}

fn mix_rgb(base: (u8, u8, u8), target: (u8, u8, u8), pct: u16) -> (u8, u8, u8) {
    let keep = FULL_SHARE - pct;
    let mix = |a: u8, b: u8| -> u8 {
        let weighted = (u16::from(a) * keep + u16::from(b) * pct + FULL_SHARE / 2) / FULL_SHARE;
        u8::try_from(weighted).unwrap_or(255)
    };
    (
        mix(base.0, target.0),
        mix(base.1, target.1),
        mix(base.2, target.2),
    )
}

fn rgb_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn pigment_fill(ch: u8) -> Option<&'static str> {
    match ch {
        b'A' => Some("var(--coat-shell)"),
        b'H' => Some("var(--coat-plate)"),
        b'G' => Some("var(--coat-groove)"),
        b'K' => Some("#6e5446"),
        b'F' => Some("#96775f"),
        b'C' => Some("#ead9bd"),
        b'O' => Some("#140c08"),
        b'P' => Some("#c08a7c"),
        b'E' => Some("#8a6650"),
        b'D' => Some("#3c4048"),
        _ => None,
    }
}

pub(super) struct PixelRun {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) fill: &'static str,
}

pub(super) fn collect_runs_slice(grid: &[&str]) -> Vec<PixelRun> {
    let mut runs = Vec::new();
    for (y, row) in grid.iter().enumerate() {
        let bytes = row.as_bytes();
        let mut x = 0;
        while x < bytes.len() {
            if let Some(fill) = pigment_fill(bytes[x]) {
                let start = x;
                while x < bytes.len() && bytes[x] == bytes[start] {
                    x += 1;
                }
                runs.push(PixelRun {
                    x: start,
                    y,
                    width: x - start,
                    fill,
                });
            } else {
                x += 1;
            }
        }
    }
    runs
}

fn collect_runs(grid: &[&str; HERO_ROWS]) -> Vec<PixelRun> {
    collect_runs_slice(grid)
}

/// Static 42×15 pixel-block Armadillo for a given coat and posture.
#[component]
pub(crate) async fn armadillo_svg(
    cx: &Cx,
    coat: Coat,
    posture: Posture,
    class: &'static str,
) -> topcoat::Result<impl View> {
    let _ = cx;
    let runs = collect_runs(posture.grid());
    let style = coat.css_vars();

    Ok(view! {
        <svg
            viewBox="0 0 42 15"
            width="336"
            height="120"
            shape-rendering="crispEdges"
            role="img"
            aria-label="toly armadillo"
            style=(style)
            class=(class)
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
    })
}

/// Compact 22×8 pixel-block companion Armadillo (`COMPANION_OPEN`).
#[component]
pub(crate) async fn companion_svg(
    cx: &Cx,
    coat: Coat,
    width_px: u16,
) -> topcoat::Result<impl View> {
    let _ = cx;
    let runs = collect_runs_slice(&COMPANION_OPEN);
    let style = format!("{};width:{width_px}px;height:auto", coat.css_vars());

    Ok(view! {
        <svg
            viewBox="0 0 22 8"
            shape-rendering="crispEdges"
            aria-hidden="true"
            style=(style)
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
    })
}

/// Interactive hero Armadillo with reactive coat and posture terminal switchers.
#[component]
pub(crate) async fn interactive_armadillo(cx: &Cx) -> topcoat::Result<impl View> {
    let coat_idx = signal(cx, || 0_usize);
    let posture_idx = signal(cx, || 0_usize);
    let coat_styles: Vec<String> = Coat::ALL.iter().map(|c| c.css_vars()).collect();
    let s0 = coat_styles[0].clone();
    let s1 = coat_styles[1].clone();
    let s2 = coat_styles[2].clone();
    let s3 = coat_styles[3].clone();
    let s4 = coat_styles[4].clone();
    let s5 = coat_styles[5].clone();

    Ok(view! {
        <div class="flex w-full flex-col items-start gap-4">
            <button
                type="button"
                aria-label="Cycle armadillo posture"
                class="cursor-pointer rounded-md p-1 outline-none focus-visible:ring-2 focus-visible:ring-ring"
                @click=$(|_e: Event| posture_idx.set((posture_idx.get() + 1) % 4))
            >
                <svg
                    viewBox="0 0 42 15"
                    width="336"
                    height="120"
                    shape-rendering="crispEdges"
                    role="img"
                    aria-label="Interactive toly armadillo"
                    class="block h-24 w-auto sm:h-28"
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
                    for (idx, posture) in Posture::ALL.iter().enumerate() {
                        let runs = collect_runs(posture.grid());
                        <g :hidden=$(posture_idx.get() != idx)>
                            for run in &runs {
                                <rect
                                    x=(run.x)
                                    y=(run.y)
                                    width=(run.width)
                                    height="1"
                                    fill=(run.fill)
                                />
                            }
                        </g>
                    }
                </svg>
            </button>

            mascot_controls(
                coat_idx: coat_idx.clone(),
                posture_idx: posture_idx.clone()
            )
        </div>
    })
}

#[component]
async fn mascot_controls(
    cx: &Cx,
    coat_idx: Signal<usize>,
    posture_idx: Signal<usize>,
) -> topcoat::Result<impl View> {
    let _ = cx;
    Ok(view! {
        <div
            class="flex w-full flex-wrap items-center justify-between gap-3 border-y border-border py-2 font-mono text-xs"
        >
            <div
                role="group"
                aria-label="Armadillo coat"
                class="flex flex-wrap items-center gap-1"
            >
                <span class="mr-1 text-muted-foreground">"coat"</span>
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

            <div
                role="group"
                aria-label="Armadillo posture"
                class="flex flex-wrap items-center gap-1"
            >
                <span class="mr-1 text-muted-foreground">"posture"</span>
                for (idx, posture) in Posture::ALL.iter().enumerate() {
                    <button
                        type="button"
                        :aria-pressed=$(if posture_idx.get() == idx {
                            "true"
                        } else {
                            "false"
                        })
                        class="inline-flex min-h-10 cursor-pointer items-center rounded-md border border-transparent px-2.5 text-muted-foreground transition-colors hover:text-foreground aria-[pressed=true]:border-border aria-[pressed=true]:bg-card aria-[pressed=true]:text-foreground"
                        @click=$(|_e: Event| posture_idx.set(idx))
                    >
                        (posture.label())
                    </button>
                }
            </div>
        </div>
    })
}
