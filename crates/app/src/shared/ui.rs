//! Design system: the active theme (`themes.rs`, Gentleman-Cute by default)
//! as translucent glass, the gpui-component theme mapped onto it so every
//! stock button, input and menu matches, and shared building blocks
//! (cards, chips, key caps, section labels, entrance animations).
//!
//! Views use these instead of ad-hoc colors so every screen looks alike.

use crate::shared::{button::ActionButton, copy};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use gentle_core::transcript::NoticeLevel;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::popover::PopoverState;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationElement, AnimationExt as _, App, AsKeystroke as _, BoxShadow,
    ClipboardItem, Div, ElementId, EntityId, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, KeyContext, ParentElement as _, Pixels, Rems, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, canvas, div,
    ease_out_quint, point, px, rems, rgb,
};

use crate::shared::themes::{self, Glass, Theme, mix};

// ── Palette ────────────────────────────────────────────────────────────────

/// Every UI role, resolved from a [`Theme`]. Surfaces are the theme's
/// background tinted toward its text and accent, then made translucent so
/// the platform blur shows through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub light: bool,
    /// The theme lays its panels flush ([`flush_panels`]).
    pub flush: bool,
    pub window_bg: Hsla,
    pub panel: Hsla,
    /// The left side (tab sidebar and left rail).
    pub sidebar: Hsla,
    /// The right side (tool panel and right rail).
    pub tools: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub raised: Hsla,
    /// The fill of a selected row or active option ([`raised()`]): `raised`,
    /// or `surface_hover` where `raised` is a card's or a menu's own color.
    pub selected: Hsla,
    /// Selected and hovered rows of the left side, and a line drawn on it.
    pub sidebar_selected: Hsla,
    pub sidebar_hover: Hsla,
    pub sidebar_edge: Hsla,
    /// [`muted`](Self::muted), [`faint`](Self::faint) and
    /// [`warning`](Self::warning) on a selected row of the left side.
    pub sidebar_selected_muted: Hsla,
    pub sidebar_selected_faint: Hsla,
    pub sidebar_selected_warning: Hsla,
    pub well: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    /// Input borders: the strong border, made to meet 3:1 (WCAG AA for
    /// the boundary of a control) where the theme's own is softer.
    pub input: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    /// Links and accent text: meets 4.5:1.
    pub accent: Hsla,
    /// The accent on an icon: 3:1 is enough (WCAG 1.4.11), so it stays
    /// closer to the theme's own color.
    pub accent_icon: Hsla,
    pub accent_icon_tinted: Hsla,
    pub accent_icon_card: Hsla,
    pub accent_active: Hsla,
    pub accent_deep: Hsla,
    pub on_accent: Hsla,
    pub champagne: Hsla,
    pub info: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub danger_hover: Hsla,
    pub danger_active: Hsla,
    pub warning: Hsla,
    /// The diagram palette's purple and teal, which the theme's roles don't
    /// cover: its `info` turned to those hues, so they keep the theme's
    /// lightness and saturation (pastel stays pastel) and never collide
    /// with the accent the way a pink terminal magenta would.
    pub purple: Hsla,
    pub teal: Hsla,
    pub selection: Hsla,
    pub popover: Hsla,
    pub screen: Hsla,
    pub scrollbar_hover: Hsla,
    pub backdrop: Hsla,
}

fn color(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = alpha;
    c
}

/// `hex` turned to `degrees` of hue, its saturation and lightness kept.
fn with_hue(hex: u32, degrees: f32) -> Hsla {
    let mut c = color(hex, 1.);
    c.h = degrees / 360.;
    c
}

impl Palette {
    /// The theme's roles under `glass` (the Appearance sliders).
    ///
    /// Transparency fades every glass role from its solid alpha toward a
    /// floor: the chrome (the window's ground: title bar, the gaps between
    /// panes) and the text areas (panes, sidebars, cards, code and terminal
    /// wells, selected rows) alike. Opacity then lifts the text areas from
    /// that fade (0) to opaque (1); the chrome doesn't follow it.
    ///
    /// Text colors are nudged (toward white or black, whichever is the
    /// smaller change, by the least amount) wherever the theme's own pick
    /// would fall short of WCAG AA on its backings at [`INK_COVERAGE`] over
    /// a black and a white backdrop.
    pub fn new(t: &Theme, glass: Glass) -> Self {
        use gentle_core::contrast::{AA_TEXT, AA_UI, Rgb, WORST_BACKDROPS, ratio, readable};

        let clear = glass.transparency.clamp(0., 1.);
        let opacity = glass.opacity.clamp(0., 1.);
        let fade = |solid: f32, floor: f32| solid - (solid - floor) * clear;
        let opaque =
            gentle_core::glass::opaque(t.solid || t.oled, clear, cfg!(target_os = "windows"));
        // Cards lean toward the text color with a hint of the accent, unless
        // the theme names its tint.
        let tint = t.tint.unwrap_or_else(|| mix(t.fg, t.accent, 0.6));
        let tinted = |amount: f32| mix(t.bg, tint, amount);
        let accent_deep = mix(t.accent, t.bg, 0.2);

        // Each glass role's color, before alpha. OLED: every large surface
        // is true black (blur or a tint would light pixels that should be
        // off); cards and menus sit just above black so they read as layers.
        let black = |other: u32| if t.oled { 0x000000 } else { other };
        let panel_c = black(t.panel_bg.unwrap_or_else(|| tinted(0.045)));
        // Flush panels meet on the window's ground, so it is theirs.
        let window_c = if t.flush {
            panel_c
        } else {
            black(mix(t.bg, t.fg, 0.03))
        };
        // The sides are the panes' color unless the theme names its own.
        let sidebar_c = t.sidebar_bg.map_or(panel_c, black);
        let tools_c = t.tools_bg.map_or(panel_c, black);
        let surface_c = t.surface_bg.unwrap_or_else(|| {
            if t.oled {
                mix(t.bg, t.raised, 0.5)
            } else {
                tinted(0.09)
            }
        });
        let hover_c = t
            .hover_bg
            .unwrap_or_else(|| if t.oled { t.raised } else { tinted(0.15) });
        let raised_c = t.raised;
        let well_c = black(if t.light {
            mix(t.bg, t.fg, 0.035)
        } else {
            tinted(0.02)
        });
        // Menus are cards that float: a theme's card color is theirs too.
        let popover_c = t.surface_bg.unwrap_or_else(|| {
            if t.oled {
                mix(t.bg, t.raised, 0.4)
            } else {
                tinted(0.065)
            }
        });
        let screen_c = black(tinted(0.055));
        // A selected fill must show on the cards and menus it sits on.
        let selected_c = if raised_c == surface_c || raised_c == popover_c {
            hover_c
        } else {
            raised_c
        };
        // The thin line, and the one drawn on the left side. A theme's own
        // sidebar can reach or pass the line's gray, hiding it: there the
        // line takes the same step from the sidebar's fill instead.
        let line_c = if t.oled {
            mix(t.bg, t.border, 0.6)
        } else {
            tinted(0.2)
        };
        let from_ground = |c: u32| ratio(Rgb::hex(c), Rgb::hex(t.bg));
        let sidebar_line_c =
            if t.sidebar_bg.is_some() && from_ground(sidebar_c) >= from_ground(line_c) {
                mix(sidebar_c, tint, 0.2)
            } else {
                line_c
            };

        // Text colors, made to read on every backing text sits on. Glass
        // backings are taken at `INK_COVERAGE` over the worst backdrops, so
        // the theme's text keeps some glass under it, not just a wall.
        let worst = WORST_BACKDROPS.map(Rgb::hex);
        let coverage = if opaque { 1. } else { INK_COVERAGE };
        let mut backings: Vec<Rgb> = [popover_c, screen_c].map(Rgb::hex).to_vec();
        for c in [
            panel_c, sidebar_c, tools_c, surface_c, hover_c, raised_c, well_c,
        ] {
            backings.extend(worst.map(|under| Rgb::hex(c).over(coverage, under)));
        }
        let ink = |hex: u32, target: f64| readable(Rgb::hex(hex), &backings, target).to_hex();
        let fg = ink(t.fg, AA_TEXT);
        let muted = ink(t.muted, AA_TEXT);
        let accent = ink(t.accent, AA_TEXT);
        let accent_icon = ink(t.accent, AA_UI);
        let faint = ink(t.faint, AA_UI);
        let info = ink(t.info, AA_UI);
        let success = ink(t.success, AA_UI);
        let danger = ink(t.danger, AA_UI);
        let warning = ink(t.warning, AA_UI);
        let input = ink(t.border, AA_UI);
        let (purple, teal) = (with_hue(info, 275.), with_hue(info, 172.));

        // A selected row of the left side may be a fill the inks above were
        // not made for. A flush theme's, or one a theme names, gets secondary
        // text that reads on it; the others keep the theme's inks.
        let row = t.sidebar_selected_bg.unwrap_or(selected_c);
        let row_backings = worst.map(|under| Rgb::hex(row).over(coverage, under));
        let on_row = |ink: u32| {
            if t.flush || t.sidebar_selected_bg.is_some() {
                readable(Rgb::hex(ink), &row_backings, AA_TEXT).to_hex()
            } else {
                ink
            }
        };

        // An accent icon also sits on washes that bring its backing closer
        // to it. Each is its own color, so a deep accent is only lifted
        // where the wash asks for it. The plain backings stay in: the hover
        // of a washed control takes the wash away.
        let wash = |tone: Rgb, amount: f32, below: Rgb| tone.over(f64::from(amount), below);
        let mut tinted_backings = backings.clone();
        tinted_backings.extend(
            backings
                .iter()
                .map(|&b| wash(Rgb::hex(accent), ACCENT_WASH, b)),
        );
        let accent_icon_tinted = readable(Rgb::hex(t.accent), &tinted_backings, AA_UI).to_hex();
        let mut card_backings = backings.clone();
        let tones = [
            info, success, warning, danger, accent, t.heading, muted, faint,
        ]
        .map(Rgb::hex)
        .into_iter()
        .chain([purple, teal].map(|c| {
            let c = gpui_kit::Rgba::from(c);
            Rgb([c.r, c.g, c.b].map(f64::from))
        }));
        for tone in tones {
            for base in [surface_c, hover_c] {
                for under in worst {
                    let card = wash(tone, CARD_WASH, Rgb::hex(base).over(coverage, under));
                    card_backings.extend([card, wash(tone, CARD_WASH, card)]);
                }
            }
        }
        let accent_icon_card = readable(Rgb::hex(t.accent), &card_backings, AA_UI).to_hex();
        let on_accent = readable(
            Rgb::hex(if t.light {
                0xffffff
            } else {
                mix(t.bg, t.accent, 0.08)
            }),
            &[Rgb::hex(accent)],
            AA_TEXT,
        )
        .to_hex();

        let window_a = if opaque {
            1.
        } else {
            fade(if t.light { 0.92 } else { 0.9 }, 0.3)
        };
        // A text area's alpha: the transparency's fade, lifted toward opaque
        // by Opacity.
        let text_alpha = |faded: f32| -> f32 {
            if opaque {
                return 1.;
            }
            faded + (1. - faded) * opacity
        };
        let panel_a = text_alpha(fade(0.93, 0.16));
        let surface_a = text_alpha(fade(0.94, 0.4));
        let hover_a = text_alpha(fade(0.96, 0.55));
        let raised_a = text_alpha(fade(0.96, 0.7));
        let well_a = text_alpha(fade(0.92, 0.45));

        let solid = |hex| color(hex, 1.);
        let line_a = if t.oled || t.solid {
            1.
        } else if t.light {
            0.8
        } else {
            0.69
        };
        Self {
            light: t.light,
            flush: t.flush,
            window_bg: color(window_c, window_a),
            panel: color(panel_c, panel_a),
            sidebar: color(sidebar_c, panel_a),
            tools: color(tools_c, panel_a),
            surface: color(surface_c, surface_a),
            surface_hover: color(hover_c, hover_a),
            raised: color(raised_c, raised_a),
            selected: color(selected_c, raised_a),
            sidebar_selected: color(t.sidebar_selected_bg.unwrap_or(selected_c), raised_a),
            sidebar_hover: color(t.sidebar_hover_bg.unwrap_or(hover_c), hover_a),
            sidebar_edge: color(sidebar_line_c, line_a),
            sidebar_selected_muted: solid(on_row(muted)),
            sidebar_selected_faint: solid(on_row(faint)),
            sidebar_selected_warning: solid(on_row(warning)),
            well: color(well_c, well_a),
            border: color(line_c, line_a),
            border_strong: solid(t.border),
            input: solid(input),
            fg: solid(fg),
            muted: solid(muted),
            faint: solid(faint),
            accent: solid(accent),
            accent_icon: solid(accent_icon),
            accent_icon_tinted: solid(accent_icon_tinted),
            accent_icon_card: solid(accent_icon_card),
            accent_active: solid(t.accent_active),
            accent_deep: solid(accent_deep),
            on_accent: solid(on_accent),
            champagne: solid(t.heading),
            info: solid(info),
            success: solid(success),
            danger: solid(danger),
            danger_hover: solid(mix(danger, 0xffffff, 0.2)),
            danger_active: solid(mix(danger, 0x000000, 0.1)),
            warning: solid(warning),
            purple,
            teal,
            selection: color(mix(t.selection, accent_deep, 0.5), 0.6),
            // Menus, the palette and screens float over content: solid, whatever
            // the transparency, so the conversation behind never bleeds through.
            popover: solid(popover_c),
            screen: solid(screen_c),
            scrollbar_hover: solid(mix(t.border, t.fg, 0.2)),
            backdrop: color(
                0x000000,
                if t.oled {
                    0.75
                } else if t.light {
                    0.25
                } else {
                    0.44
                },
            ),
        }
    }
}

/// How much of a glass text area the ink is made to read over (with the
/// worst backdrop showing through the rest). A balance: lower recolors more
/// of a theme (0.85 turned Solarized's blue and Gruvbox's orange pale); 1
/// only fixes colors that fail on the theme's own background.
pub const INK_COVERAGE: f64 = 0.92;

/// The strongest wash of the accent an accent icon sits on.
pub const ACCENT_WASH: f32 = 0.16;
/// How much of its tone a diagram card's fill takes; a data model's header
/// takes it twice, over the card.
pub const CARD_WASH: f32 = 0.14;

/// Panes, sidebars and screens.
pub fn panel() -> Hsla {
    themes::palette(|p| p.panel)
}
/// Draw this test thread's views in the default theme, flush or not, until
/// the guard drops: other tests swapping the active theme don't reach them.
#[cfg(test)]
pub(crate) fn flush_for_test(flush: bool) -> impl Drop {
    let mut palette = themes::builtin_palette_for_test(themes::DEFAULT_THEME);
    palette.flush = flush;
    themes::palette_for_test(palette)
}

/// What is painted exactly over `bounds`: its visible frame's widths
/// (top, right, bottom, left, in px), that frame's color, its roundest
/// corner and its fill.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct Painted {
    pub widths: [f32; 4],
    pub line: Option<gpui_kit::Hsla>,
    pub radius: f32,
    pub fill: Vec<gpui_kit::Hsla>,
}

#[cfg(test)]
pub(crate) fn painted_at(
    bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    cx: &mut gpui_kit::VisualTestContext,
) -> Painted {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let mut painted = Painted::default();
        let near = |a: f32, b: gpui_kit::Pixels| (a / scale - f32::from(b)).abs() <= 1.;
        for quad in window.painted_quads() {
            let at = quad.bounds;
            if !(near(at.origin.x.as_f32(), bounds.origin.x)
                && near(at.origin.y.as_f32(), bounds.origin.y)
                && near(at.size.width.as_f32(), bounds.size.width)
                && near(at.size.height.as_f32(), bounds.size.height))
            {
                continue;
            }
            // GPUI draws a square box's border as strips: the whole box in
            // the border's color, clipped to one side.
            let seen = at.intersect(&quad.content_mask.bounds);
            let width = seen.size.width.as_f32() / scale;
            let height = seen.size.height.as_f32() / scale;
            let color = quad.border_color;
            if color.a > 0. && quad.background.as_solid() == Some(color) && width.min(height) <= 3.
            {
                if width <= 0. || height <= 0. {
                    continue;
                }
                // Top, right, bottom, left, as `widths`.
                let side = if width < height {
                    let left = (seen.origin.x - at.origin.x).as_f32() / scale;
                    if left <= 1. { 3 } else { 1 }
                } else {
                    let top = (seen.origin.y - at.origin.y).as_f32() / scale;
                    if top <= 1. { 0 } else { 2 }
                };
                painted.widths[side] = width.min(height).round();
                painted.line = Some(color);
                continue;
            }
            let corners = quad.corner_radii;
            for corner in [
                corners.top_left,
                corners.top_right,
                corners.bottom_right,
                corners.bottom_left,
            ] {
                painted.radius = painted.radius.max(corner.as_f32() / scale);
            }
            if let Some(fill) = quad.background.as_solid().filter(|c| c.a > 0.)
                && !painted.fill.contains(&fill)
            {
                painted.fill.push(fill);
            }
            let widths = quad.border_widths;
            let widths =
                [widths.top, widths.right, widths.bottom, widths.left].map(|w| w.as_f32() / scale);
            if color.a > 0. && widths.iter().any(|w| *w > 0.) {
                painted.widths = widths.map(f32::round);
                painted.line = Some(color);
            }
        }
        painted
    })
}

#[cfg(test)]
pub(crate) fn painted(selector: &'static str, cx: &mut gpui_kit::VisualTestContext) -> Painted {
    let bounds = cx.debug_bounds(selector).expect(selector);
    painted_at(bounds, cx)
}

/// Whether the active theme is flat (`"flush": true`): panels run to the
/// window's edges, square, with one edge between zones and neutral controls.
pub fn flush_panels() -> bool {
    themes::palette(|p| p.flush)
}
/// The corner of a flush theme's rows, tabs and fields, in rems at 16 px.
pub const FLUSH_RADIUS: f32 = 8.;
/// The label on an accent fill.
pub fn on_accent() -> Hsla {
    themes::palette(|p| p.on_accent)
}
/// The left side: the tab sidebar and the left rail.
pub fn sidebar_panel() -> Hsla {
    themes::palette(|p| p.sidebar)
}
/// The right side: the tool panel and the right rail.
pub fn tools_panel() -> Hsla {
    themes::palette(|p| p.tools)
}
/// The authored message fill (`userMessageBg`), for user messages on a pane.
pub fn message_bg() -> Hsla {
    themes::palette(|p| p.raised)
}
/// Cards and fields.
pub fn surface() -> Hsla {
    themes::palette(|p| p.surface)
}
pub fn surface_hover() -> Hsla {
    themes::palette(|p| p.surface_hover)
}
/// Selected rows and active options: the theme's raised fill, or one that
/// still shows on a card where that is the card's own color.
pub fn raised() -> Hsla {
    themes::palette(|p| p.selected)
}
/// A selected row of the left side.
pub fn sidebar_selected() -> Hsla {
    themes::palette(|p| p.sidebar_selected)
}
/// A hovered row of the left side.
pub fn sidebar_hover() -> Hsla {
    themes::palette(|p| p.sidebar_hover)
}
/// Secondary text of a left-side row: [`muted`], [`faint`] and [`warning`],
/// or on a `selected` one a color that reads on its fill.
pub fn sidebar_muted(selected: bool) -> Hsla {
    themes::palette(|p| {
        if selected {
            p.sidebar_selected_muted
        } else {
            p.muted
        }
    })
}
pub fn sidebar_faint(selected: bool) -> Hsla {
    themes::palette(|p| {
        if selected {
            p.sidebar_selected_faint
        } else {
            p.faint
        }
    })
}
pub fn sidebar_warning(selected: bool) -> Hsla {
    themes::palette(|p| {
        if selected {
            p.sidebar_selected_warning
        } else {
            p.warning
        }
    })
}
/// A thin line drawn on the left side: [`border`], or one that still shows.
pub fn sidebar_edge() -> Hsla {
    themes::palette(|p| p.sidebar_edge)
}
/// Code blocks and terminal wells, darker than a card.
pub fn well() -> Hsla {
    themes::palette(|p| p.well)
}
pub fn border() -> Hsla {
    themes::palette(|p| p.border)
}
pub fn border_strong() -> Hsla {
    themes::palette(|p| p.border_strong)
}
/// Borders of text fields: at least 3:1 against what is around them.
pub fn input() -> Hsla {
    themes::palette(|p| p.input)
}
pub fn fg() -> Hsla {
    themes::palette(|p| p.fg)
}
pub fn muted() -> Hsla {
    themes::palette(|p| p.muted)
}
pub fn faint() -> Hsla {
    themes::palette(|p| p.faint)
}
/// Interactive accent: links, focus, selected state.
pub fn accent() -> Hsla {
    themes::palette(|p| p.accent)
}
/// The accent on an icon or a spinner, never on text: held to 3:1 instead of
/// 4.5:1, so a deep accent keeps its own color.
pub fn accent_icon() -> Hsla {
    themes::palette(|p| p.accent_icon)
}
/// [`accent_icon`] over a wash of the accent (a selected button or row, an
/// icon's tile), up to [`ACCENT_WASH`].
pub fn accent_icon_tinted() -> Hsla {
    themes::palette(|p| p.accent_icon_tinted)
}
/// [`accent_icon`] on a diagram card, over [`CARD_WASH`] of any [`tint`].
pub fn accent_icon_card() -> Hsla {
    themes::palette(|p| p.accent_icon_card)
}
/// The brand color (the theme's accent; Gentle Shell's pink by default).
pub fn petal() -> Hsla {
    themes::palette(|p| p.accent)
}
pub fn petal_active() -> Hsla {
    themes::palette(|p| p.accent_active)
}
/// Tool titles, headings, inline code.
pub fn champagne() -> Hsla {
    themes::palette(|p| p.champagne)
}
/// Informational blue (running state, models).
pub fn info() -> Hsla {
    themes::palette(|p| p.info)
}
pub fn success() -> Hsla {
    themes::palette(|p| p.success)
}
pub fn danger() -> Hsla {
    themes::palette(|p| p.danger)
}
pub fn warning() -> Hsla {
    themes::palette(|p| p.warning)
}
pub fn purple() -> Hsla {
    themes::palette(|p| p.purple)
}
pub fn teal() -> Hsla {
    themes::palette(|p| p.teal)
}

/// A diagram element's named color in this theme's tones.
pub fn tint(tint: gentle_core::genui::style::Tint) -> Hsla {
    use gentle_core::genui::style::Tint;
    match tint {
        Tint::Blue => info(),
        Tint::Green => success(),
        Tint::Yellow => warning(),
        Tint::Red => danger(),
        Tint::Purple => purple(),
        Tint::Teal => teal(),
        Tint::Pink => accent(),
        Tint::Gold => champagne(),
        Tint::Gray => muted(),
    }
}

/// Opaque-ish glass for full-window screens and palettes.
pub fn screen_bg() -> Hsla {
    themes::palette(|p| p.screen)
}
/// Floating cards, menus and the task island: solid at any transparency, so
/// what is behind them never bleeds through.
pub fn popover_bg() -> Hsla {
    themes::palette(|p| p.popover)
}
/// The dimmed layer behind screens and dialogs.
pub fn backdrop() -> Hsla {
    themes::palette(|p| p.backdrop)
}

/// The monospace families the app uses when the user hasn't chosen one: the
/// first installed, else the first (Linux distributions ship different ones,
/// and a missing family makes the text system fall back to a proportional
/// font).
const DEFAULT_MONO_CANDIDATES: &[&str] = if cfg!(target_os = "macos") {
    &["Menlo"]
} else if cfg!(target_os = "windows") {
    &["Consolas"]
} else {
    &[
        "DejaVu Sans Mono",
        "Noto Sans Mono",
        "Adwaita Mono",
        "Liberation Mono",
    ]
};

/// The default monospace family, resolved once by `apply_theme` against the
/// installed fonts.
static DEFAULT_MONO: OnceLock<SharedString> = OnceLock::new();

/// The kit's default interface and monospace families.
static KIT_FAMILIES: OnceLock<(SharedString, SharedString)> = OnceLock::new();

/// The chosen code and terminal families, set by `apply_theme`; `None` is
/// the default. Render code has no `cx` to ask, so they live here.
static CODE_FONT: RwLock<Option<SharedString>> = RwLock::new(None);
static TERMINAL_FONT: RwLock<Option<SharedString>> = RwLock::new(None);

/// The code and terminal sizes in px at 100 % zoom (f32 bits), set by
/// `apply_theme`. Render code reads them without a `cx`.
static CODE_SIZE: AtomicU32 = AtomicU32::new(gentle_core::fonts::DEFAULT_CODE_SIZE.to_bits());
static TERMINAL_SIZE: AtomicU32 =
    AtomicU32::new(gentle_core::fonts::DEFAULT_TERMINAL_SIZE.to_bits());

/// Primary and secondary text sizes shared by the workspace's side panels,
/// at the default interface and code font sizes.
pub const SIDEBAR_TEXT_SIZE: f32 = 12.5;
pub const SIDEBAR_METADATA_SIZE: f32 = 10.5;

/// Code text of `px_at_100` px (at the default code size and 100 % zoom) as
/// rems: it follows the chosen code size and the zoom (the rem), and at the
/// default code size it is exactly `rems(px_at_100 / 16.)`. Every
/// `ui::mono()` text is sized through it.
pub fn code_rems(px_at_100: f32) -> Rems {
    let code = f32::from_bits(CODE_SIZE.load(Ordering::Relaxed));
    rems(px_at_100 * (code / gentle_core::fonts::DEFAULT_CODE_SIZE) / REM_AT_100)
}

/// Linear scale factor from the chosen code size to the default. Canvas/diagram
/// mono text sized directly in px uses this so it follows the code size while
/// keeping its own zoom factor; at the default code size it is exactly `1.0`.
pub fn code_scale() -> f32 {
    f32::from_bits(CODE_SIZE.load(Ordering::Relaxed)) / gentle_core::fonts::DEFAULT_CODE_SIZE
}

/// The rem at 100 % zoom: the interface text size, which only Interface size
/// (the zoom) changes.
const REM_AT_100: f32 = gentle_core::fonts::DEFAULT_INTERFACE_SIZE;

/// The terminal font size in px for a window whose rem size is `rem`: the
/// chosen terminal size times the interface zoom.
pub fn terminal_px(px_at_100: f32, rem: Pixels) -> Pixels {
    let terminal = f32::from_bits(TERMINAL_SIZE.load(Ordering::Relaxed));
    let zoom = f32::from(rem) / REM_AT_100;
    px(px_at_100 * (terminal / gentle_core::fonts::DEFAULT_TERMINAL_SIZE) * zoom)
}

fn chosen_or_default(slot: &RwLock<Option<SharedString>>) -> SharedString {
    slot.read()
        .ok()
        .and_then(|chosen| chosen.clone())
        .unwrap_or_else(default_mono)
}

/// The monospace family used when none is chosen (see `DEFAULT_MONO_CANDIDATES`).
pub(crate) fn default_mono() -> SharedString {
    DEFAULT_MONO
        .get()
        .cloned()
        .unwrap_or_else(|| SharedString::new_static(DEFAULT_MONO_CANDIDATES[0]))
}

/// The first installed default candidate; a single candidate needs no font
/// list (macOS and Windows always ship theirs).
fn resolve_default_mono(cx: &App) -> SharedString {
    match DEFAULT_MONO_CANDIDATES {
        [only] => SharedString::new_static(only),
        candidates => {
            let names = cx.text_system().all_font_names();
            SharedString::from(gentle_core::fonts::first_installed(candidates, &names).to_string())
        }
    }
}

/// The kit's interface family before any app font override.
pub(crate) fn default_interface(cx: &App) -> SharedString {
    KIT_FAMILIES.get().map_or_else(
        || cx.theme().font_family.clone(),
        |(family, _)| family.clone(),
    )
}

fn store_font(slot: &RwLock<Option<SharedString>>, family: Option<SharedString>) {
    if let Ok(mut chosen) = slot.write() {
        *chosen = family;
    }
}

/// The monospace family for code, paths and numbers in the interface.
pub fn mono() -> SharedString {
    chosen_or_default(&CODE_FONT)
}

/// The family of terminal panes: its own choice, else the code font.
pub fn terminal_mono() -> SharedString {
    chosen_or_default(&TERMINAL_FONT)
}

/// The caret blinks every half second and holds still, visible, after 10 s
/// without typing, moving it or focusing the field (GTK's
/// `gtk-cursor-blink-timeout`). The kit's default blinks forever, also while
/// the window is behind others, and every blink redraws the whole window:
/// two full frames a second with nothing else moving, which keeps an
/// integrated GPU busy under a large window.
const CARET_BLINK: gpui_kit::component::input::CursorBlink =
    gpui_kit::component::input::CursorBlink::blinking(Duration::from_millis(500))
        .with_idle_timeout(Duration::from_secs(10));

/// Map the gpui-component theme onto the active palette so stock components
/// match. Switches gpui-component's light/dark mode with the theme first.
/// The interface size sets the font size, which gpui-component's root makes
/// every window's rem size: everything sized in rems follows it. The chosen
/// fonts replace the kit's families; with none chosen they stay as they are.
pub fn apply_theme(cx: &mut App) {
    use gpui_kit::component::{Theme as KitTheme, ThemeMode};
    let p = themes::palette(|p| *p);
    let scale = f32::from(cx.global::<themes::Themes>().interface_size) / 100.;
    let fonts = cx.global::<themes::Themes>().fonts.clone();
    DEFAULT_MONO.get_or_init(|| resolve_default_mono(cx));
    store_font(&CODE_FONT, fonts.code.clone());
    store_font(&TERMINAL_FONT, fonts.terminal_family().cloned());
    use themes::FontSlot;
    let code_size = fonts.size(FontSlot::Code);
    CODE_SIZE.store(code_size.to_bits(), Ordering::Relaxed);
    TERMINAL_SIZE.store(fonts.size(FontSlot::Terminal).to_bits(), Ordering::Relaxed);
    let mode = if p.light {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    if KitTheme::global(cx).is_dark() == p.light {
        KitTheme::change(mode, None, cx);
    }
    let clear = color(0x000000, 0.);
    KitTheme::update(cx, |theme| {
        // The kit's own families, taken before the first override.
        let (family, mono_family) = KIT_FAMILIES
            .get_or_init(|| (theme.font_family.clone(), theme.mono_font_family.clone()));
        theme.font_family = fonts.interface.clone().unwrap_or_else(|| family.clone());
        theme.mono_font_family = fonts.code.clone().unwrap_or_else(|| mono_family.clone());
        let c = &mut theme.colors;
        c.background = p.window_bg;
        c.foreground = p.fg;
        c.border = p.border;
        c.input = p.input;
        c.ring = p.accent;
        c.caret = p.accent_active;
        c.selection = p.selection;
        c.muted = p.surface;
        c.muted_foreground = p.muted;
        // Markdown table headers read their own kit tokens, which would
        // otherwise stay at the kit's fixed dark gray and fail AA contrast
        // in dark themes; they follow the palette like the rest of the text.
        c.table_head = p.surface;
        c.table_head_foreground = p.muted;
        c.accent = p.surface_hover;
        c.accent_foreground = p.fg;
        c.popover = p.popover;
        c.popover_foreground = p.fg;
        c.list = clear;
        c.list_hover = p.surface_hover;
        c.list_active = p.selected;
        c.list_active_border = p.accent;
        c.primary = p.accent;
        c.primary_hover = p.accent_active;
        c.primary_active = p.accent_deep;
        c.primary_foreground = p.on_accent;
        // Buttons read their own tokens, not `primary`/`secondary`.
        c.button_primary = p.accent;
        c.button_primary_hover = p.accent_active;
        c.button_primary_active = p.accent_deep;
        c.button_primary_foreground = p.on_accent;
        c.button = p.surface;
        c.button_hover = p.surface_hover;
        c.button_active = p.selected;
        c.button_foreground = p.fg;
        c.button_secondary = p.surface;
        c.button_secondary_hover = p.surface_hover;
        c.button_secondary_active = p.selected;
        c.button_secondary_foreground = p.fg;
        c.button_danger = p.danger;
        c.button_danger_hover = p.danger_hover;
        c.button_danger_active = p.danger_active;
        c.button_danger_foreground = p.on_accent;
        c.secondary = p.surface;
        c.secondary_hover = p.surface_hover;
        c.secondary_active = p.selected;
        c.secondary_foreground = p.fg;
        c.danger = p.danger;
        c.danger_hover = p.danger_hover;
        c.danger_active = p.danger_active;
        c.danger_foreground = p.on_accent;
        c.success = p.success;
        c.warning = p.warning;
        c.info = p.info;
        c.link = p.accent;
        c.link_hover = p.accent_active;
        c.scrollbar = clear;
        c.scrollbar_thumb = p.border_strong;
        c.scrollbar_thumb_hover = p.scrollbar_hover;
        c.tab_bar = clear;
        c.tab = clear;
        c.tab_active = p.selected;
        c.tab_foreground = p.muted;
        c.tab_active_foreground = p.fg;
        c.title_bar = clear;
        // Tern has no rule under the title bar; panes start right below it.
        c.title_bar_border = clear;
        c.overlay = color(0x000000, if p.light { 0.3 } else { 0.48 });
        c.switch = p.border_strong;
        c.progress_bar = p.accent;
        c.slider_bar = p.accent;
        c.skeleton = p.surface_hover;
        c.window_border = p.border_strong;
        c.sidebar = p.panel;
        c.sidebar_border = p.border;
        c.sidebar_foreground = p.fg;
        c.sidebar_accent = p.surface_hover;
        c.sidebar_accent_foreground = p.fg;
        c.sidebar_primary = p.accent;
        c.sidebar_primary_foreground = p.on_accent;
        // 16 px at 100 %: the rem every `rems(px_at_100 / 16.)` is written for.
        theme.font_size = px(REM_AT_100 * scale);
        theme.mono_font_size = px(code_size * scale);
        theme.radius = px(8. * scale);
        theme.radius_lg = px(12. * scale);
        theme.cursor_blink = CARET_BLINK;
    });
    // Windows only: the acrylic blur comes and goes with what shows through
    // (`themes::window_background`). After this update, so a window being
    // updated now (Configuration's) is reached too.
    if cfg!(target_os = "windows") {
        let background = themes::window_background();
        cx.defer(move |cx| {
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, _| {
                    window.set_background_appearance(background)
                });
            }
        });
    }
}

// ── Building blocks ────────────────────────────────────────────────────────

/// The standard card: tool calls, rail sections, settings groups.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded_xl()
        .bg(surface())
        .border_1()
        .border_color(border())
}

/// A darker inset for code, command output and diffs.
pub fn well_box() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded_lg()
        .bg(well())
        .border_1()
        .border_color(border())
        .font_family(mono())
        .text_size(code_rems(12.))
}

/// Small pill: language, model, status.
pub fn chip(text: impl Into<SharedString>, color: Hsla) -> Div {
    chip_frame(color).child(text.into())
}

/// [`chip`] without its words.
pub fn chip_frame(color: Hsla) -> Div {
    div()
        .px_1p5()
        .py(px(1.))
        .rounded_md()
        .text_size(rems(10.5 / 16.))
        .text_color(color)
        .bg(color.opacity(0.12))
        .border_1()
        .border_color(color.opacity(0.22))
}

/// A checkbox drawn inside a row that takes the press and carries its
/// state: agent questions, the composer and workflow choices.
pub fn checkbox_box(checked: bool) -> Div {
    div()
        .size(rems(1.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .debug_selector(move || {
            let state = if checked { "on" } else { "off" };
            format!("checkbox-{state}")
        })
        .map(|this| {
            if checked {
                this.bg(accent())
                    .border_color(accent())
                    .child(Icon::new(IconName::Check).xsmall().text_color(well()))
            } else {
                this.border_color(border_strong()).bg(well())
            }
        })
}

/// [`checkbox_box`] for a choice made for some of the things it stands for.
pub fn checkbox_mixed() -> Div {
    div()
        .size(rems(1.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .debug_selector(|| "checkbox-mixed".into())
        .bg(accent())
        .border_color(accent())
        .child(Icon::new(IconName::Minus).xsmall().text_color(well()))
}

/// A notice in the flow: its severity's icon beside the words, edged in the
/// severity's color when it is a warning or an error.
pub fn notice_card(level: NoticeLevel, text: &str) -> Div {
    notice_of(level, text.to_string())
}

/// [`notice_card`] around words drawn by the caller.
pub fn notice_of(level: NoticeLevel, words: impl IntoElement) -> Div {
    let (icon, color) = match level {
        NoticeLevel::Info => (IconName::Info, muted()),
        NoticeLevel::Warning => (IconName::TriangleAlert, warning()),
        NoticeLevel::Error => (IconName::CircleX, danger()),
    };
    card()
        .flex_row()
        .w_full()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
        .when(level != NoticeLevel::Info, |this| {
            this.border_color(color.opacity(0.35))
        })
        .child(
            div()
                .pt(px(2.))
                .debug_selector(move || {
                    let level = match level {
                        NoticeLevel::Info => "info",
                        NoticeLevel::Warning => "warning",
                        NoticeLevel::Error => "error",
                    };
                    format!("notice-icon-{level}")
                })
                .child(Icon::new(icon).xsmall().text_color(color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(12. / 16.))
                .text_color(if level == NoticeLevel::Info {
                    muted()
                } else {
                    color
                })
                .whitespace_normal()
                .child(words),
        )
}

/// A fenced code block's header: its language, and Copy, which puts the
/// block's code on the clipboard and says so. Give it to a `TextView`'s
/// `code_block_actions`; [`prose_style`] leaves it room.
pub fn native_code_header(block: &gpui_kit::base::text::CodeBlock, cx: &App) -> Div {
    use gpui_kit::component::WindowExt as _;
    let code = block.code();
    h_flex()
        .gap_3()
        .px_1()
        .font_family(cx.theme().font_family.clone())
        .text_size(rems(12. / 16.))
        .text_color(muted())
        .children(block.lang().filter(|lang| !lang.is_empty()))
        .child(
            div()
                .id("copy")
                .debug_selector(|| "code-copy".into())
                .role(Role::Button)
                .aria_label(crate::shared::language::text(cx, "session.view.copy"))
                .cursor_pointer()
                .hover(|s| s.text_color(fg()))
                .child(crate::shared::language::text(cx, "session.view.copy"))
                .on_click(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                    window.push_notification(
                        gpui_kit::component::notification::Notification::success(
                            crate::shared::language::text(cx, "session.view.copied"),
                        ),
                        cx,
                    );
                })
                .test_support(),
        )
}

/// The scroll thumb's width: the conversation's rail and [`scrollbar`].
pub const SCROLL_THUMB_WIDTH: f32 = 10.;

/// The scroll thumb's `fg` opacity at rest, under the mouse and held.
pub const SCROLL_THUMB_REST: f32 = 0.08;
pub const SCROLL_THUMB_HOVER: f32 = 0.16;
pub const SCROLL_THUMB_HELD: f32 = 0.2;

/// A vertical scrollbar in the look of the conversation's thumb, shown
/// while the mouse is over the area it scrolls. Lay it over that area
/// (`absolute().inset_0()` in a `relative()` parent).
pub fn scrollbar(handle: &gpui_kit::ScrollHandle) -> gpui_kit::component::scroll::Scrollbar {
    use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode, ScrollbarThumbStyle};
    let thumb = |opacity: f32| {
        move |style: ScrollbarThumbStyle| {
            style
                .bg(fg().opacity(opacity))
                .width(px(SCROLL_THUMB_WIDTH))
                .inset(px(2.))
                .radius(px(SCROLL_THUMB_WIDTH / 2.))
        }
    };
    Scrollbar::vertical(handle)
        .mode(ScrollbarMode::Hover)
        .styles(|styles| {
            styles
                .thumb(thumb(SCROLL_THUMB_REST))
                .thumb_hover(thumb(SCROLL_THUMB_HOVER))
                .thumb_active(thumb(SCROLL_THUMB_HELD))
        })
}

/// A scroll area under the window's scrollbar, for an area that keeps no
/// scroll handle of its own: in place of `overflow_y_scroll()` /
/// `overflow_scroll()`. An area that keeps one (a picker that scrolls to its
/// cursor) tracks it and gets `.vertical_scrollbar(&handle)` on a
/// `relative()` parent instead, as Engram does.
///
/// The bar follows the theme's [`ScrollbarMode`](gpui_kit::component::scroll::ScrollbarMode)
/// like every other one. The edge bounce stays off: it would hold the wheel
/// at an inner area's edge (a form in the conversation) instead of letting
/// it scroll the area around it.
///
/// The area's size, flex and maximum height move to the wrapper the kit lays
/// around it; its padding, gap and background stay on the scrolled content.
/// One call site drawn several times under the same parent needs `.id(..)`.
pub trait ScrollArea: gpui_kit::component::scroll::ScrollableElement + Sized {
    #[track_caller]
    fn scroll_y(self) -> gpui_kit::component::scroll::Scrollable<Self> {
        self.overflow_y_scrollbar().scroll_bounce(false)
    }

    #[track_caller]
    fn scroll_xy(self) -> gpui_kit::component::scroll::Scrollable<Self> {
        self.overflow_scrollbar().scroll_bounce(false)
    }
}

impl<E: gpui_kit::component::scroll::ScrollableElement> ScrollArea for E {}

/// A double Ctrl+C's window ("Press ⌃C again to close"): [`press_again_hint`].
///
/// Its sentence is the interface's, not this helper's: [`close_hint_text`]
/// spells it for this platform and its two callers (`session`, `terminal`)
/// pass it in, the way they already do for [`press_again_hint`].
pub fn close_hint(id: u64, text: SharedString, font: SharedString) -> impl IntoElement {
    press_again_hint(id, text, font)
}

/// The close hint's sentence, spelled for this platform: `⌃C` on macOS,
/// `Ctrl+C` where the keyboard prints Ctrl.
pub fn close_hint_text(cx: &App) -> String {
    crate::shared::language::text(
        cx,
        if cfg!(target_os = "macos") {
            "ui.close_hint.mac"
        } else {
            "ui.close_hint.other"
        },
    )
}

/// A double press's `text` ("Press ⌃C again to close", "Press Esc again to
/// stop") for its window (`gentle_core::double_interrupt::WINDOW`), placed
/// by the pane that shows it: on the pane's own surface so it reads over its
/// content, in the interface's `font` (a terminal's draws ⌃ as ^), fading in
/// quickly and out as the window closes. `id`: a new one per hint, so each
/// runs its own fade.
pub fn press_again_hint(id: u64, text: SharedString, font: SharedString) -> impl IntoElement {
    div()
        .rounded_md()
        .bg(panel())
        .font_family(font)
        .child(chip(text, muted()))
        .with_animation(
            ElementId::NamedInteger("close-hint".into(), id),
            Animation::new(gentle_core::double_interrupt::WINDOW),
            |el, t| el.opacity((t / 0.15).min((1. - t) / 0.35).clamp(0., 1.)),
        )
}

/// A vertical resize handle for sidebar edges, as wide as the window body's
/// `gap_1p5` (6 px at 100 %) so it fills the gap beside a sidebar. It shows no
/// visible line until hover or an active resize, when a 2×40 px pill lights up.
pub fn resize_handle(id: impl Into<ElementId>, active: bool, hover: bool) -> Stateful<Div> {
    div()
        .id(id.into())
        .group("resize-handle")
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(rems(6. / 16.))
        .h_full()
        .cursor_col_resize()
        .child(
            div()
                .w(px(2.))
                .h(px(40.))
                .rounded_full()
                .bg(petal())
                .opacity(if active { 1. } else { 0. })
                .when(hover, |pill| {
                    pill.group_hover("resize-handle", |s| s.opacity(1.))
                }),
        )
}

/// A provider's dot color in model pickers: stable per provider name, from
/// the theme's tones.
pub fn provider_color(provider: &str) -> Hsla {
    let palette = [petal(), info(), success(), champagne(), warning()];
    let hash = provider
        .bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    palette[hash % palette.len()]
}

/// Prefix used by common Cmd shortcuts on macOS and Ctrl shortcuts elsewhere.
///
/// This matches the `key!()` bindings in `app/mod.rs`. Shortcuts that differ
/// beyond their primary modifier should use [`platform_shortcut`] instead.
pub const fn shortcut_prefix() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

/// Display a Cmd/Ctrl shortcut, such as `⌘K` or `Ctrl+K`.
pub fn shortcut(key: &str) -> String {
    format!("{}{key}", shortcut_prefix())
}

/// A shortcut with genuinely different bindings on each platform.
///
/// For example, tiled panes use `⌘D` but `Ctrl+Shift+D` off macOS.
/// Being `const` also allows static hints in other modules to use it.
pub const fn platform_shortcut(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

/// How the keys that run `action` read in a hint (`⌘K`, `Ctrl+Alt+K`, or a
/// sequence such as `⌃Space ⇧B`), read from the live keymap, so a binding
/// from the user's `keymap.json` shows as soon as it is bound. `context` is
/// the key context the action is bound in (`None`: only bindings that work
/// wherever focus is). A single chord shows before a sequence (the leader
/// keys), and the binding that wins over the others; `None` when nothing
/// runs it. Hand-written keys ([`shortcut`]) are only for keys no action
/// is bound to. Kept until the keymap changes: hints draw on every frame.
pub fn action_keys(
    action: &dyn gpui_kit::Action,
    context: Option<&str>,
    cx: &App,
) -> Option<SharedString> {
    type Known = Vec<(
        Box<dyn gpui_kit::Action>,
        Option<String>,
        Option<SharedString>,
    )>;
    thread_local! {
        static KNOWN: std::cell::RefCell<(Option<gpui_kit::KeymapVersion>, Known)> =
            Default::default();
    }
    let version = cx.key_bindings().borrow().version();
    KNOWN.with(|known| {
        let mut known = known.borrow_mut();
        if known.0 != Some(version) {
            *known = (Some(version), Vec::new());
        }
        if let Some((_, _, keys)) = known
            .1
            .iter()
            .find(|(a, c, _)| a.partial_eq(action) && c.as_deref() == context)
        {
            return keys.clone();
        }
        let keys = read_action_keys(action, context, cx);
        known.1.push((
            action.boxed_clone(),
            context.map(str::to_string),
            keys.clone(),
        ));
        keys
    })
}

/// [`action_keys`], read from the keymap.
fn read_action_keys(
    action: &dyn gpui_kit::Action,
    context: Option<&str>,
    cx: &App,
) -> Option<SharedString> {
    let stack: Vec<KeyContext> = context
        .and_then(|c| KeyContext::parse(c).ok())
        .into_iter()
        .collect();
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    // Only bindings that still run the action: not unbound, not taken by
    // a later binding of the same keys.
    let live: Vec<_> = keymap
        .bindings_for_action(action)
        .filter(|binding| {
            keymap
                .bindings_for_input(binding.keystrokes(), &stack)
                .0
                .first()
                .is_some_and(|winner| winner.action().partial_eq(action))
        })
        .collect();
    let shown = live
        .iter()
        .rev()
        .find(|binding| binding.keystrokes().len() == 1)
        .or(live.last())?;
    let keys: Vec<String> = shown
        .keystrokes()
        .iter()
        .map(|key| {
            let key = key.as_keystroke();
            let text = Kbd::format(key);
            // The Kit names the platform key `Win` off macOS; Linux calls it
            // Super (the command key setting can bind it).
            if cfg!(target_os = "linux") && key.modifiers.platform {
                text.replacen("Win", "Super", 1)
            } else {
                text
            }
        })
        .collect();
    Some(keys.join(" ").into())
}

/// `text (keys)` with the keys from [`action_keys`], or `text` alone when
/// nothing runs the action.
pub fn with_action_keys(
    text: &str,
    action: &dyn gpui_kit::Action,
    context: Option<&str>,
    cx: &App,
) -> SharedString {
    match action_keys(action, context, cx) {
        Some(keys) => format!("{text} ({keys})").into(),
        None => SharedString::from(text.to_string()),
    }
}

/// A key cap for shortcut hints (`esc`, `↵`, `⌘`). Use [`key_button`] when the
/// hint stands for one action the user could click.
pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .min_w(rems(20. / 16.))
        .h(rems(20. / 16.))
        .px_1p5()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(border_strong())
        .bg(surface())
        .font_family(mono())
        .text_size(code_rems(10.5))
        .text_color(muted())
        .child(text.into())
}

/// A clickable [`kbd`]: same cap, with a pointer and a hover; the caller adds
/// `.on_click(...)` doing what the key does, a better `.aria_label(..)` when
/// the cap alone ("↵", "esc") doesn't say it, and `.test_support()` last.
pub fn key_button(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    use gpui_kit::InteractiveElement as _;
    let text: SharedString = text.into();
    kbd(text.clone())
        .id(id)
        .role(Role::Button)
        .aria_label(text)
        .cursor_pointer()
        .hover(|d| d.text_color(fg()).border_color(petal().opacity(0.6)))
}

/// A footer legend entry: its key caps ([`kbd`] or [`key_button`]) and what
/// they do, in `text_xs` `muted`. `label` is drawn as given, so a translated
/// text fits: a static one passes as it is (`"close"`), a `String` from the
/// catalog as itself.
pub fn hint(
    keys: impl IntoIterator<Item = impl IntoElement>,
    label: impl Into<SharedString>,
) -> Div {
    let label: SharedString = label.into();
    h_flex()
        .flex_none()
        .gap_1()
        .children(keys)
        .child(div().pl_0p5().text_xs().text_color(muted()).child(label))
}

/// The flexible part of a footer legend: [`hint`]s in order of priority,
/// one key cap tall. When the row is too narrow the last ones wrap onto a
/// clipped second line, so a hint shows whole or not at all, and whatever
/// follows the row (the footer's `esc` close) keeps its place.
pub fn hint_row(hints: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .h(rems(20. / 16.))
        .flex_wrap()
        .gap_4()
        .overflow_hidden()
        .children(hints)
}

/// Uppercase micro heading for sections.
pub fn section_label(text: impl Into<SharedString>) -> Div {
    section_frame().child(text.into().to_uppercase())
}

/// [`section_label`] without its words.
pub fn section_frame() -> Div {
    div()
        .text_size(rems(10. / 16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(faint())
}

/// The full-window screen chrome every overlay shares: dimmed backdrop,
/// centered glass panel with a header (icon, title, subtitle, trailing).
/// `width` is in px at 100 % and grows with the interface size.
pub fn screen(width: Option<f32>) -> (Div, Div) {
    let (backdrop, panel) = workspace_screen(width);
    (backdrop.child(scrim("screen-scrim")), panel)
}

/// Workspace modals share one full-width scrim painted by the workspace.
/// Their content is inset independently to keep the activity rails usable.
/// Standalone and first-run screens use `screen` instead.
pub fn workspace_screen(width: Option<f32>) -> (Div, Div) {
    let backdrop = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(rems(32. / 16.));
    let panel = div()
        .flex()
        .flex_col()
        .max_h_full()
        .when_some(width, |d, w| d.w(rems(w / 16.)))
        .when(width.is_none(), |d| d.size_full().max_w(rems(1280. / 16.)))
        .rounded_2xl()
        .border_1()
        .border_color(border_strong())
        .bg(screen_bg())
        .shadow_2xl()
        .overflow_hidden();
    (backdrop, panel)
}

/// Header row for [`screen`] panels.
pub fn screen_header() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .px_5()
        .py_3()
        .gap_3()
        .border_b_1()
        .border_color(border())
}

/// A text field frame for `Input::new(..).appearance(false)`: same height,
/// radius and border everywhere.
pub fn field() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(rems(34. / 16.))
        .px_3()
        .rounded_lg()
        .bg(well())
        .border_1()
        .border_color(input())
}

/// The search field of the navigator and the Files panel: 30 px high. A
/// flush theme draws it as a thin outline with no fill.
pub fn search_field() -> Div {
    let field = field().h(rems(30. / 16.));
    if !flush_panels() {
        return field;
    }
    field
        .px(rems(10. / 16.))
        .rounded(rems(FLUSH_RADIUS / 16.))
        .bg(gpui_kit::transparent_black())
        .border_color(border())
}

/// The todo island's floating card: solid, a soft outline, a deep shadow and
/// round corners. Composer menus (model, permissions, chip cards) open in it
/// with `Popover::appearance(false)`, so they match the island instead of
/// the stock popover frame. It sets the UI font and text color itself, as
/// that frame did: a menu opened from a monospace bar must not inherit it.
/// Rows inside should round to [`ISLAND_ROW`].
pub fn island(cx: &App) -> Div {
    div()
        .font_family(cx.theme().font_family.clone())
        .text_color(fg())
        .bg(popover_bg())
        .rounded(rems(18. / 16.))
        .border_1()
        .border_color(border_strong().opacity(0.8))
        .overflow_hidden()
        .shadow(vec![BoxShadow {
            color: backdrop().opacity(0.34),
            offset: point(px(0.), px(10.)),
            blur_radius: px(30.),
            spread_radius: px(2.),
            inset: false,
        }])
}

/// The tooltip of a tab or a sidebar row: a name can be as long as a goal or
/// a path, so it wraps at a readable width.
pub fn title_tooltip(text: impl Into<SharedString>) -> Tooltip {
    Tooltip::new(text.into()).max_w(rems(420. / 16.))
}

/// A tooltip that stands off the UI behind it: the stock tooltip with the
/// island's outline and a small soft shadow, so a glass popover surface does
/// not blend into what it covers. Use it with `.tooltip(|window, cx|
/// ui::tooltip(text).build(window, cx))`.
pub fn tooltip(text: impl Into<SharedString>) -> Tooltip {
    Tooltip::new(text.into())
        .border_color(border_strong().opacity(0.8))
        .shadow(vec![BoxShadow {
            color: backdrop().opacity(0.3),
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
            inset: false,
        }])
}

/// Corner radius (px at 100 %) of a row inside an [`island`] with 6 px
/// padding, so the row's corners follow the card's:
/// `.rounded(rems(ISLAND_ROW / 16.))`.
pub const ISLAND_ROW: f32 = 12.;

/// The inset search field for an island picker. The caller owns input state and focus.
pub fn search_well(search: &gpui_kit::Entity<InputState>) -> Div {
    div().p(rems(6. / 16.)).child(
        h_flex()
            .items_center()
            .gap_2()
            .h(rems(36. / 16.))
            .px_3()
            .rounded(rems(ISLAND_ROW / 16.))
            .bg(well())
            .child(Icon::new(IconName::Search).xsmall().text_color(faint()))
            .child(div().flex_1().child(Input::new(search).appearance(false))),
    )
}

/// An island picker row. Highlight follows the cursor, while the check marks
/// the applied choice. The caller supplies the row content, its
/// `.aria_label(..)` and click handler, and adds `.test_support()` last.
pub fn picker_row(
    id: impl Into<ElementId>,
    highlighted: bool,
    chosen: bool,
    icon: Option<IconName>,
    content: impl IntoElement,
) -> Stateful<Div> {
    use gpui_kit::InteractiveElement as _;
    h_flex()
        .id(id)
        .role(Role::ListBoxOption)
        .aria_selected(chosen)
        .w_full()
        .gap_2()
        .px_3()
        .py_1p5()
        .rounded(rems(ISLAND_ROW / 16.))
        .cursor_pointer()
        .hover(|s| s.bg(surface_hover()))
        .when(highlighted, |d| d.bg(surface_hover()))
        .children(icon.map(|icon| Icon::new(icon).xsmall().text_color(muted())))
        .child(content)
        .when(chosen, |d| {
            d.child(
                Icon::new(IconName::Check)
                    .xsmall()
                    .text_color(accent_icon()),
            )
        })
}

/// The selected-row marker of lists and pickers.
pub fn accent_bar() -> Div {
    div()
        .absolute()
        .left_0()
        .top(rems(6. / 16.))
        .bottom(rems(6. / 16.))
        .w(rems(3. / 16.))
        .rounded_full()
        .bg(accent())
}

/// A full-width choice row of a dialog list (an extension's select, a
/// sign-in method): a hover surface, and the [`accent_bar`] on the keyboard
/// cursor. The caller adds the content, its `.aria_label(..)` and the click
/// handler, and `.test_support()` last.
pub fn option_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    use gpui_kit::InteractiveElement as _;
    h_flex()
        .id(id)
        .role(Role::ListBoxOption)
        .aria_selected(selected)
        .relative()
        .w_full()
        .gap_3()
        .px_3()
        .py_2()
        .rounded_lg()
        .cursor_pointer()
        .text_size(rems(13. / 16.))
        .text_color(fg())
        .hover(|s| s.bg(surface_hover()))
        .when(selected, |this| {
            this.bg(surface_hover()).child(accent_bar())
        })
}

/// What a key means inside a hand-made popover ([`PopoverKeys`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PopoverKey {
    Back,
    Forward,
    Pick,
}

/// The keyboard of a hand-made gpui-kit `Popover` (its `content` builder
/// makes one each time it draws): the content's root takes focus once the
/// popover opens, so arrows and Enter land there instead of the pane
/// behind. A list keeps a highlighted row that starts on `start` every time
/// the popover opens, and that the pointer moves too ([`Self::hover`]), so
/// one row is highlighted at a time. Esc stays gpui-kit's
/// (`PopoverContent`'s Cancel, deeper than any pane's Esc): it closes the
/// popover only, and focus goes back where it was.
pub struct PopoverKeys {
    state: gpui_kit::Entity<PopoverKeysState>,
    focus: gpui_kit::FocusHandle,
    popover: gpui_kit::WeakEntity<PopoverState>,
}

struct PopoverKeysState {
    focus: gpui_kit::FocusHandle,
    cursor: usize,
    scroll: gpui_kit::ScrollHandle,
}

impl PopoverKeys {
    pub fn new(
        id: impl Into<ElementId>,
        start: usize,
        window: &mut Window,
        cx: &mut gpui_kit::Context<PopoverState>,
    ) -> Self {
        let popover = cx.entity().downgrade();
        // Lives while the content draws: a closed popover drops it, so the
        // next opening starts on `start` again.
        let state = window.use_keyed_state(id, cx, |window, cx| {
            let focus = cx.focus_handle();
            // gpui-kit focused the popover's own surface while opening;
            // move it to this root, inside that surface, once it is drawn.
            let take = focus.clone();
            window.defer(cx, move |window, cx| take.focus(window, cx));
            PopoverKeysState {
                focus,
                cursor: start,
                scroll: gpui_kit::ScrollHandle::new(),
            }
        });
        let focus = state.read(cx).focus.clone();
        Self {
            state,
            focus,
            popover,
        }
    }

    /// The highlighted row.
    pub fn cursor(&self, cx: &App) -> usize {
        self.state.read(cx).cursor
    }

    /// For row `i`'s `on_hover` (the row needs an id): the pointer entering
    /// it moves the highlight there, so the rows draw the highlight alone and
    /// no hover style of their own. Leaving keeps it, and ↑/↓ go on from it.
    pub fn hover(&self, i: usize) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |hovered, _, cx| {
            if *hovered {
                state.update(cx, |state, cx| {
                    if state.cursor != i {
                        state.cursor = i;
                        cx.notify();
                    }
                });
            }
        }
    }

    /// For a list that scrolls: `track_scroll` it with this, and the
    /// highlighted row (one child per row) stays in view.
    pub fn scroll(&self, cx: &App) -> gpui_kit::ScrollHandle {
        self.state.read(cx).scroll.clone()
    }

    /// `el` takes the keys of a list of `len` rows: ↑/↓ move the highlight
    /// (wrapping, as the model pickers), Enter does what a click on the
    /// highlighted row does: `pick` gets it with the popover's state, as a
    /// row's `cx.listener` would, so it can dismiss the popover.
    pub fn list<E: gpui_kit::InteractiveElement>(
        &self,
        el: E,
        len: usize,
        pick: impl Fn(usize, &mut PopoverState, &mut Window, &mut gpui_kit::Context<PopoverState>)
        + 'static,
    ) -> E {
        let state = self.state.clone();
        let popover = self.popover.clone();
        self.take(el, false, move |key, window, cx| {
            if key == PopoverKey::Pick {
                let cursor = state.read(cx).cursor;
                if cursor < len {
                    let _ = popover.update(cx, |popover, cx| pick(cursor, popover, window, cx));
                }
                return;
            }
            state.update(cx, |state, cx| {
                state.cursor =
                    gentle_core::list_nav::cycle(state.cursor, len, key == PopoverKey::Forward);
                state.scroll.scroll_to_item(state.cursor);
                cx.notify();
            });
        })
    }

    /// `el` takes the keys of a slider: →/↑ call `step(true)`, ←/↓
    /// `step(false)`, and Enter closes the popover.
    pub fn slider<E: gpui_kit::InteractiveElement>(
        &self,
        el: E,
        step: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> E {
        let popover = self.popover.clone();
        self.take(el, true, move |key, window, cx| match key {
            PopoverKey::Pick => {
                let _ = popover.update(cx, |popover, cx| popover.dismiss(window, cx));
            }
            _ => step(key == PopoverKey::Forward, window, cx),
        })
    }

    fn take<E: gpui_kit::InteractiveElement>(
        &self,
        el: E,
        slider: bool,
        on: impl Fn(PopoverKey, &mut Window, &mut App) + 'static,
    ) -> E {
        el.track_focus(&self.focus).on_key_down(
            move |event: &gpui_kit::KeyDownEvent, window, cx| {
                let m = &event.keystroke.modifiers;
                if m.platform || m.control || m.alt || m.shift {
                    return;
                }
                let key = match (event.keystroke.key.as_str(), slider) {
                    ("up", false) | ("left" | "down", true) => PopoverKey::Back,
                    ("down", false) | ("right" | "up", true) => PopoverKey::Forward,
                    ("enter", _) => PopoverKey::Pick,
                    _ => return,
                };
                cx.stop_propagation();
                on(key, window, cx);
            },
        )
    }
}

/// Segmented toggle (tabs inside a well): one shared look for every
/// "This project / All", "Agents / Activity", "Pro / Max" switch. `labels`
/// are drawn as given, so a translated text fits: static ones pass as they
/// are (`&["Off", "On"]`), owned ones as a slice of the texts (`&[String]`,
/// `&Vec<String>`).
/// `label` names the group for screen readers ("Theme, tab 2 of 3").
pub fn segmented(
    id: &'static str,
    label: impl Into<SharedString>,
    labels: &[impl Into<SharedString> + Clone],
    selected: Option<usize>,
    on_select: impl Fn(&usize, &mut gpui_kit::Window, &mut App) + 'static,
) -> Stateful<Div> {
    segmented_options(
        id,
        label,
        labels.iter().map(|label| (None, label.clone().into())),
        selected,
        on_select,
        false,
    )
}

/// [`segmented`] for a choice the keyboard changes: Tab reaches it
/// ([`tab_stop`]), and ← / → choose the option before or after the chosen
/// one, as a click does. Each option has Copy on right-click.
pub fn segmented_keys(
    id: &'static str,
    label: impl Into<SharedString>,
    labels: &[impl Into<SharedString> + Clone],
    selected: Option<usize>,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    use gpui_kit::InteractiveElement as _;
    let on_select = std::rc::Rc::new(on_select);
    let clicked = on_select.clone();
    let chosen = selected.unwrap_or(0);
    let last = labels.len().saturating_sub(1);
    tab_stop(segmented_options(
        id,
        label,
        labels.iter().map(|label| (None, label.clone().into())),
        selected,
        move |i, window, cx| clicked(i, window, cx),
        true,
    ))
    .on_key_down(move |event: &gpui_kit::KeyDownEvent, window, cx| {
        let to = match event.keystroke.key.as_str() {
            "left" => chosen.saturating_sub(1),
            "right" => (chosen + 1).min(last),
            _ => return,
        };
        on_select(&to, window, cx);
        cx.stop_propagation();
    })
}

/// [`segmented`] with an icon before each label ("📁 This project",
/// "🌐 All").
/// `label` names the group for screen readers.
pub fn segmented_icons(
    id: &'static str,
    label: impl Into<SharedString>,
    options: &[(IconName, impl Into<SharedString> + Clone)],
    selected: Option<usize>,
    on_select: impl Fn(&usize, &mut gpui_kit::Window, &mut App) + 'static,
) -> Stateful<Div> {
    segmented_options(
        id,
        label,
        options
            .iter()
            .map(|(icon, label)| (Some(*icon), label.clone().into())),
        selected,
        on_select,
        false,
    )
}

fn segmented_options(
    id: &'static str,
    label: impl Into<SharedString>,
    options: impl Iterator<Item = (Option<IconName>, SharedString)>,
    selected: Option<usize>,
    on_select: impl Fn(&usize, &mut gpui_kit::Window, &mut App) + 'static,
    copyable: bool,
) -> Stateful<Div> {
    use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};
    let on_select = std::rc::Rc::new(on_select);
    div()
        .id(id)
        .role(Role::TabList)
        .aria_label(label)
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .p(px(3.))
        .gap(px(2.))
        .rounded_lg()
        .bg(well())
        .border_1()
        .border_color(border())
        .children(options.enumerate().map(|(i, (icon, label))| {
            let active = Some(i) == selected;
            let on_select = on_select.clone();
            let option = div()
                .id((id, i))
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(active)
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .px_3()
                .py(px(5.))
                .rounded_md()
                .border_1()
                .cursor_pointer()
                .text_xs()
                .whitespace_nowrap()
                // The chosen option stands on a raised chip edged with the
                // accent; the others light up under the mouse.
                .when(active, |d| {
                    d.bg(raised())
                        .border_color(accent().opacity(0.4))
                        .text_color(fg())
                        .font_weight(FontWeight::MEDIUM)
                        .shadow(vec![BoxShadow {
                            color: backdrop().opacity(0.18),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(2.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                })
                .when(!active, |d| {
                    d.border_color(gpui_kit::transparent_black())
                        .text_color(muted())
                        .hover(|d| d.bg(surface_hover()).text_color(fg()))
                })
                .on_click(move |_, window, cx| on_select(&i, window, cx))
                .when_some(icon, |d, icon| {
                    d.child(Icon::new(icon).xsmall().text_color(if active {
                        accent_icon()
                    } else {
                        faint()
                    }))
                })
                .child(label.clone())
                .test_support();
            match copyable {
                true => {
                    let own = copy::of(label);
                    copy::menu(option, own.clone(), own, None).into_any_element()
                }
                false => option.into_any_element(),
            }
        }))
}

/// A control Tab reaches, with the app's keyboard focus: its 1 px border in
/// [`petal`] while the keyboard is what brought it there. The element draws
/// a border of its own (an [`ActionButton`] or [`segmented`] does).
pub fn tab_stop<E: gpui_kit::InteractiveElement>(element: E) -> E {
    element
        .tab_index(0)
        .focus_visible(|style| style.border_color(petal()))
}

/// A fixed group of header actions. Flexible text and optional metadata
/// belong outside this group, so they cannot clip its buttons.
pub fn header_actions() -> Div {
    h_flex().flex_none().gap_1()
}

/// A full segmented selector when space permits, otherwise an icon-only
/// menu with the same options and current selection.
/// `label` names the group for screen readers and heads the menu button's
/// tooltip, which also names that button.
pub fn adaptive_segmented(
    id: &'static str,
    label: impl Into<SharedString>,
    labels: &'static [&'static str],
    selected: Option<usize>,
    compact: bool,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

    let label: SharedString = label.into();
    if compact {
        let on_select = std::rc::Rc::new(on_select);
        let tooltip = selected
            .and_then(|index| labels.get(index))
            .map_or_else(|| label.to_string(), |choice| format!("{label}: {choice}"));
        ActionButton::new(id)
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Ellipsis))
            .tooltip(tooltip)
            .dropdown_menu(move |menu, _, _| {
                labels
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, label)| {
                        let on_select = on_select.clone();
                        menu.item(
                            PopupMenuItem::new(*label)
                                .checked(selected == Some(index))
                                .on_click(move |_, window, cx| on_select(&index, window, cx)),
                        )
                    })
            })
            .into_any_element()
    } else {
        segmented(id, label, labels, selected, on_select).into_any_element()
    }
}

// ── Motion ─────────────────────────────────────────────────────────────────

/// A gentle spring with a ~3% overshoot, for anything that opens or unfolds.
pub fn spring(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let c1 = 0.7;
    let c3 = c1 + 1.;
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

/// Fade and rise into place once, when first rendered. It slides with
/// `relative().top()`, like [`pop_in`], so the rows around it don't move.
/// Takes a row with an id too: a row with a `hover` style needs one, since
/// GPUI redraws on the pointer entering or leaving only an element that keeps
/// state (an id); without it the highlight waits for an unrelated redraw.
pub fn appear<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    element: E,
) -> AnimationElement<E> {
    element.with_animation(
        id,
        Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
        |el, t| el.opacity(t).relative().top(px((1.0 - t) * 6.0)),
    )
}

/// [`appear`] after `delay`, rising `rise` px: staggered entrances (the
/// welcome screen's intro, then its steps one by one).
pub fn appear_after(
    id: impl Into<ElementId>,
    delay: Duration,
    rise: f32,
    element: Div,
) -> AnimationElement<Div> {
    const RUN: f32 = 420.;
    let wait = delay.as_millis() as f32;
    element.with_animation(
        id,
        Animation::new(Duration::from_millis((wait + RUN) as u64)),
        move |el, t| {
            let local = ((t * (wait + RUN) - wait) / RUN).clamp(0., 1.);
            // ease-out-quint, applied here so the wait stays linear.
            let eased = 1. - (1. - local).powi(5);
            el.opacity(eased).relative().top(px((1. - eased) * rise))
        },
    )
}

/// Screens, dialogs and menus open with the same soft spring: they rise a
/// little, settle with a gentle overshoot, and fade in without a hard pop.
pub fn pop_in(id: impl Into<ElementId>, element: Div) -> AnimationElement<Div> {
    element.with_animation(id, Animation::new(Duration::from_millis(340)), |el, t| {
        // The spring runs in the animator: GPUI's easing must stay in 0..=1.
        let s = spring(t);
        // `top` on a relative element slides visually without nudging the
        // siblings it shares a flex row or column with.
        el.opacity(s.min(1.)).relative().top(px((1. - s) * 12.))
    })
}

/// Fade a popover's content in just behind its surface, without changing the
/// surface's measured size (so the positioner never jumps).
pub fn popover_in(id: impl Into<ElementId>, element: Div) -> AnimationElement<Div> {
    element.with_animation(id, Animation::new(Duration::from_millis(300)), |el, t| {
        el.opacity(spring(t).min(1.))
    })
}

/// The dimmed sheet behind a screen. It fades in with the panel's spring.
pub fn scrim(id: impl Into<ElementId>) -> AnimationElement<Div> {
    div().absolute().inset_0().bg(backdrop()).with_animation(
        id,
        Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
        |el, t| el.opacity(t),
    )
}

/// The veil an agent tab wears while files are dragged over it: the tab's own
/// ground, [`popover_bg`] at 88 %, faded in with [`scrim`]'s curve and no
/// travel. Not `backdrop()` (the scrim's black): this one keeps the pane's colour
/// while it hides what is on it, and 88 % is as light as the words over it can
/// go and still clear AA over a bright backdrop.
pub fn veil(id: impl Into<ElementId>) -> AnimationElement<Div> {
    div()
        .absolute()
        .inset_0()
        .bg(popover_bg().opacity(0.88))
        .with_animation(
            id,
            Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
            |el, t| el.opacity(t),
        )
}

// ── Live indicators ────────────────────────────────────────────────────────
//
// Pulses, spinners and shimmers run for a whole agent turn. A `with_animation`
// asks for a frame at the display's rate (120 Hz on ProMotion), and every frame
// re-renders the view it sits in and its ancestors, the whole conversation
// included. These draw from one app clock instead and ask their view for the
// next frame `SLOW_FRAME` after it last drew: ~30 fps, smooth for slow motion,
// a quarter of the work. A view that draws for another reason meanwhile (a
// streamed answer, a sidebar pulse) has already moved its indicators along, so
// the frame waits again rather than drawing on top: indicators and streaming
// share frames instead of adding up. The conversation's own indicators go
// further: they draw on a live overlay ([`crate::shared::overlay`]), so their
// frames redraw the overlay and not the conversation under it.

/// How often live indicators redraw.
const SLOW_FRAME: Duration = Duration::from_millis(33);

/// Seconds since the first live indicator drew; every indicator shares it.
pub(crate) fn live_clock() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f32()
}

/// Where a loop of `period` seconds is now, 0..1.
fn live_phase(period: f32) -> f32 {
    (live_clock() / period).fract()
}

/// Least time between two repaints a stream asks for (an agent's events, a
/// terminal's output): ~30 a second, as smooth as live indicators. Output
/// arriving faster (a build log, a token stream at 50+ events a second)
/// gathers into one repaint instead of redrawing the whole window for each
/// piece; the first piece after a pause shows at once.
const STREAM_FRAME: Duration = SLOW_FRAME;

/// When a view's stream last repainted, and whether a repaint is owed.
#[derive(Default)]
pub(crate) struct StreamPace {
    painted: Option<std::time::Instant>,
    owed: bool,
}

/// Repaint `view` for what its stream just applied: at once, or, within
/// [`STREAM_FRAME`] of the last one, once that much time has passed (one
/// repaint owed however much more arrives meanwhile). What arrived is
/// applied already; only the drawing waits, so nothing that reacts to it
/// (an exit, a reply) is held back.
pub(crate) fn repaint_stream<T: 'static>(
    view: &mut T,
    pace: fn(&mut T) -> &mut StreamPace,
    cx: &mut gpui_kit::Context<T>,
) {
    let state = pace(view);
    if state.owed {
        return;
    }
    let wait = state.painted.map_or(Duration::ZERO, |at| {
        STREAM_FRAME.saturating_sub(at.elapsed())
    });
    if wait.is_zero() {
        state.painted = Some(std::time::Instant::now());
        cx.notify();
        return;
    }
    state.owed = true;
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(wait).await;
        let _ = this.update(cx, |view, cx| {
            let state = pace(view);
            state.owed = false;
            state.painted = Some(std::time::Instant::now());
            cx.notify();
        });
    })
    .detach();
}

/// `window.request_animation_frame()`, counted by the resource diagnostics
/// under the caller's line. Views call this rather than GPUI's directly.
#[track_caller]
pub(crate) fn request_animation_frame(window: &Window) {
    crate::shared::diagnostics::frame_at(std::panic::Location::caller());
    window.request_animation_frame();
}

/// Redraw the view being drawn after [`SLOW_FRAME`], once however many
/// indicators it holds. Nothing with reduced motion.
#[track_caller]
pub(crate) fn request_slow_frame(window: &mut Window, cx: &mut App) {
    request_frame_from(std::panic::Location::caller(), SLOW_FRAME, window, cx);
}

/// Redraw the view being drawn after `delay`, once however many elements
/// ask. Nothing with reduced motion.
#[track_caller]
pub(crate) fn request_frame_in(delay: Duration, window: &mut Window, cx: &mut App) {
    request_frame_from(std::panic::Location::caller(), delay, window, cx);
}

/// [`request_frame_in`], counted under `at`. Every draw of the view moves its
/// pending frame to `delay` after that draw. Each delay keeps its own frame,
/// so a clock's second doesn't hold back a spinner's step.
fn request_frame_from(
    at: &'static std::panic::Location<'static>,
    delay: Duration,
    window: &mut Window,
    cx: &mut App,
) {
    type Pending = std::collections::HashMap<(EntityId, Duration), std::time::Instant>;
    thread_local! {
        /// Frames on the way, by view and delay, with when the view last
        /// asked (drew).
        static PENDING: std::cell::RefCell<Pending> = Default::default();
    }
    if cx.reduce_motion() {
        return;
    }
    crate::shared::diagnostics::frame_at(at);
    let key = (window.current_view(), delay);
    let now = std::time::Instant::now();
    if PENDING.with(|pending| pending.borrow_mut().insert(key, now).is_some()) {
        return;
    }
    cx.spawn(async move |cx| {
        let mut wait = delay;
        loop {
            cx.background_executor().timer(wait).await;
            let since = PENDING.with(|pending| pending.borrow().get(&key).map(|at| at.elapsed()));
            match since {
                Some(since) if since < delay => wait = delay - since,
                _ => break,
            }
        }
        PENDING.with(|pending| pending.borrow_mut().remove(&key));
        cx.update(|cx| cx.notify(key.0));
    })
    .detach();
}

thread_local! {
    /// Set while [`still`] builds: indicators built then ask for no frames.
    static STILL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Builds with `build` indicators that ask for no frames: a still copy
/// that only holds an indicator's place (see [`crate::shared::overlay`]).
pub(crate) fn still<R>(build: impl FnOnce() -> R) -> R {
    let was = STILL.with(|still| still.replace(true));
    let built = build();
    STILL.with(|still| still.set(was));
    built
}

/// A zero-size element that keeps its view redrawing every `delay` while
/// it's on screen, counted under the line that placed the indicator.
/// Nothing when built [`still`].
#[track_caller]
fn frames_every(delay: Duration) -> impl IntoElement {
    let at = std::panic::Location::caller();
    let still = STILL.with(std::cell::Cell::get);
    canvas(
        move |_, window, cx| {
            if !still {
                request_frame_from(at, delay, window, cx)
            }
        },
        |_, _, _, _| {},
    )
    .size_0()
}

/// Keeps a clock counting whole seconds current: one redraw a second,
/// for rows where nothing else moves.
#[track_caller]
pub(crate) fn each_second() -> impl IntoElement {
    frames_every(Duration::from_secs(1))
}

/// A soft breathing pulse for live indicators.
#[track_caller]
pub fn pulse(element: Div) -> Div {
    let breath = gpui_kit::pulsating_between(0.35, 1.0)(live_phase(1.4));
    element.opacity(breath).child(frames_every(SLOW_FRAME))
}

/// A loading spinner (the Loader icon turning), for rows that stay on screen
/// while work runs.
#[track_caller]
pub fn spinner(size: impl Into<gpui_kit::component::Size>, color: Hsla) -> Div {
    div()
        .flex_none()
        .child(
            gpui_kit::component::Icon::new(gpui_kit::component::IconName::Loader)
                .with_size(size)
                .text_color(color)
                .transform(gpui_kit::Transformation::rotate(gpui_kit::percentage(
                    live_phase(0.8),
                ))),
        )
        .child(frames_every(SLOW_FRAME))
}

/// An arc turning on a faint track, `size` across: work under way on a row
/// that names it (the task at work, a running step, a busy helper).
#[track_caller]
pub fn ring_spinner(color: Hsla, size: Rems) -> Div {
    let start = live_phase(0.9) * std::f32::consts::TAU;
    div()
        .flex_none()
        .size(size)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let radius = bounds.size.width.min(bounds.size.height) / 2. - px(1.);
                    let arc = |window: &mut Window, from: f32, span: f32, color: Hsla| {
                        let segments = (48. * span / std::f32::consts::TAU).ceil() as usize;
                        let mut path = gpui_kit::PathBuilder::stroke(px(1.5));
                        for i in 0..=segments {
                            let angle = from + span * i as f32 / segments as f32;
                            let at = point(
                                center.x + radius * angle.cos(),
                                center.y + radius * angle.sin(),
                            );
                            if i == 0 {
                                path.move_to(at);
                            } else {
                                path.line_to(at);
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    };
                    arc(window, 0., std::f32::consts::TAU, color.opacity(0.22));
                    arc(window, start, std::f32::consts::TAU * 0.3, color);
                },
            )
            .size_full(),
        )
        .child(frames_every(SLOW_FRAME))
}

/// A provider's or model maker's mark, `size` across: in its own colors
/// where it has them, in the text color otherwise.
pub fn brand_mark(brand: gentle_core::provider_brand::Brand, size: Rems) -> gpui_kit::AnyElement {
    let (path, color) = crate::shared::assets::provider_icon(brand);
    if color {
        gpui_kit::img(path)
            .flex_none()
            .size(size)
            .into_any_element()
    } else {
        gpui_kit::svg()
            .path(path)
            .flex_none()
            .size(size)
            .text_color(fg())
            .into_any_element()
    }
}

/// Markdown the agent writes, after Tern's: more air between blocks than
/// the reader's default, so a glance finds where each part starts, and
/// code spans (paths, commands, names) in their own tint, so they stand
/// out of the prose as landmarks. The tint darkens on a light theme, where
/// the theme's teal is too pale to read. Their backing is solid (the
/// popover color with a touch of the tint): the panes are glass, and a
/// translucent wash over a busy theme backdrop lets the code get lost.
/// It goes through the highlight every code span takes, table cells
/// included.
pub fn prose_style() -> gpui_kit::component::text::TextViewStyle {
    gpui_kit::component::text::TextViewStyle::default()
        // A flush theme's transcript sets its paragraphs 12 px apart.
        .paragraph_gap(rems(if flush_panels() { 0.75 } else { 1. }))
        .inline_code(inline_code())
        .code_block(prose_code_block())
        .table_cell(prose_table_cell())
}

/// A table cell in Markdown: the reader's own side padding at 100 %, set
/// in pixels. The reader sizes a column for 12 px a side whatever the
/// interface size but pads its cells in rems, so past 100 % the padding
/// takes room from the text and the widest cell of each column wraps.
/// 12 px is also whole device pixels at every quarter step of display
/// scale, so rounding takes none either.
pub fn prose_table_cell() -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default().px(px(12.))
}

/// How a code span looks in a text, wherever it is.
pub fn inline_code() -> gpui_kit::HighlightStyle {
    gpui_kit::HighlightStyle {
        // Neutral on a flush theme: heading ink on the thin line's gray.
        color: Some(if flush_panels() {
            champagne()
        } else {
            code_tint()
        }),
        background_color: Some(code_backing()),
        ..Default::default()
    }
}

/// The solid backing of the agent's code spans (see [`prose_style`]),
/// path spans included.
pub fn code_backing() -> Hsla {
    if flush_panels() {
        return border();
    }
    solid_mix(popover_bg(), code_tint(), 0.14)
}

/// A fenced block in the agent's Markdown, after Tern's: rounded on a
/// hairline, its language and Copy along the top (the block's actions,
/// see `SessionView::markdown_view`), lines with room to read plain text.
fn prose_code_block() -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default()
        .pt(rems(36. / 16.))
        .rounded_lg()
        .border_color(border())
        .line_height(gpui_kit::relative(1.7))
}

/// The code spans' tint: the theme's teal, darker on a light theme.
fn code_tint() -> Hsla {
    let teal = teal();
    if popover_bg().l > 0.5 {
        Hsla {
            l: teal.l * 0.55,
            s: (teal.s * 1.2).min(1.),
            ..teal
        }
    } else {
        teal
    }
}

/// List markers (bullets, numbers) in the agent's Markdown: tinted, so a
/// list's items are found at a glance down its edge.
pub fn prose_list_style() -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default().text_color(info())
}

/// `base` moved `t` of the way to `tint`, fully opaque.
fn solid_mix(base: Hsla, tint: Hsla, t: f32) -> Hsla {
    let (a, b) = (gpui_kit::Rgba::from(base), gpui_kit::Rgba::from(tint));
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    gpui_kit::Rgba {
        r: lerp(a.r, b.r),
        g: lerp(a.g, b.g),
        b: lerp(a.b, b.b),
        a: 1.,
    }
    .into()
}

/// `text` with a soft highlight sweeping across it, from `base` to
/// `highlight` and back.
#[track_caller]
pub fn shimmer(text: impl Into<SharedString>, base: Hsla, highlight: Hsla) -> Div {
    const SPREAD: f32 = 0.3;
    let text: SharedString = text.into();
    let count = text.chars().count().max(1) as f32;
    // The band enters from the left edge and leaves past the right one.
    let center = -SPREAD + live_phase(2.0) * (1. + 2. * SPREAD);
    let mut runs = Vec::new();
    for (i, (at, ch)) in text.char_indices().enumerate() {
        let x = (i as f32 + 0.5) / count;
        let glow = (1. - ((x - center) / SPREAD).abs()).max(0.);
        let glow = glow * glow * (3. - 2. * glow);
        let color = Hsla {
            h: if glow > 0.5 { highlight.h } else { base.h },
            s: base.s + (highlight.s - base.s) * glow,
            l: base.l + (highlight.l - base.l) * glow,
            a: base.a + (highlight.a - base.a) * glow,
        };
        runs.push((
            at..at + ch.len_utf8(),
            gpui_kit::HighlightStyle {
                color: Some(color),
                ..Default::default()
            },
        ));
    }
    div()
        .min_w_0()
        .text_color(base)
        .child(gpui_kit::StyledText::new(text).with_highlights(runs))
        .child(frames_every(SLOW_FRAME))
}

/// A live one-line title that changes in place: for a moment after `before`
/// gave way to `title`, the old one leaves upward (160 ms) while the new one
/// rises into its place (240 ms). Both [`shimmer`]; what doesn't fit ends in
/// an ellipsis. Pass no `before` with reduced motion.
#[track_caller]
pub fn relay(
    title: SharedString,
    before: Option<(SharedString, std::time::Instant)>,
    base: Hsla,
    highlight: Hsla,
) -> Div {
    const LEAVE: f32 = 0.16;
    const ENTER: f32 = 0.24;
    const FRAME: Duration = Duration::from_millis(16);
    let line = |text| {
        shimmer(text, base, highlight)
            .w_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
    };
    let box_ = div().relative().min_w_0().overflow_hidden();
    let Some((before, since)) = before
        .map(|(before, at)| (before, at.elapsed().as_secs_f32()))
        .filter(|(_, since)| *since < ENTER)
    else {
        return box_.child(line(title));
    };
    let entered = ease_out_quint()(since / ENTER);
    box_.child(
        line(title)
            .relative()
            .top(px((1. - entered) * 12.))
            .opacity(entered),
    )
    .when(since < LEAVE, |d| {
        let left = ease_out_quint()(since / LEAVE);
        d.child(
            line(before)
                .absolute()
                .left_0()
                .top(px(left * -10.))
                .opacity(1. - left),
        )
    })
    .child(frames_every(FRAME))
}

/// A short bright streak orbiting a rounded box clockwise, its tail fading
/// out, for work in progress (round the composer's action button while the
/// agent works). It fills its bounds; `radius` is their corner radius,
/// clamped to half the shorter side, so a large one runs a circle.
#[track_caller]
pub fn orbit(color: Hsla, radius: Rems) -> Div {
    let phase = live_phase(2.4);
    div()
        .size_full()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let radius = radius.to_pixels(window.rem_size());
                    paint_orbit(bounds, radius, phase, color, window);
                },
            )
            .size_full(),
        )
        .child(frames_every(SLOW_FRAME))
}

/// A sidebar section tab: inactive sections are icons, the active one has a
/// label. The caller adds the click handler and `.test_support()` last.
pub(crate) fn sidebar_section_tab(
    icon: IconName,
    label: impl Into<SharedString>,
    count: usize,
    active: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let flush = flush_panels();
    h_flex()
        .id(label.clone())
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(active)
        .h(rems(26. / 16.))
        .min_w(rems(32. / 16.))
        .px_2()
        .gap_1()
        .justify_center()
        .rounded_md()
        .when(flush, |d| {
            d.h(rems(28. / 16.))
                .px(rems(10. / 16.))
                .rounded(rems(FLUSH_RADIUS / 16.))
        })
        .cursor_pointer()
        .when(active, |d| {
            d.bg(if flush { raised() } else { surface_hover() })
        })
        .when(!active, |d| d.hover(|s| s.bg(surface_hover().opacity(0.6))))
        .child(
            Icon::new(icon)
                .small()
                .text_color(if active { fg() } else { faint() }),
        )
        // The open tab says what it is; the others keep to their icons.
        .when(active, |d| {
            d.child(
                div()
                    .text_size(rems(12.5 / 16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg())
                    .child(label.clone()),
            )
        })
        .when(count > 0, |d| {
            d.child(
                div()
                    .font_family(mono())
                    .text_size(code_rems(10.5))
                    .text_color(warning())
                    .child(count.to_string()),
            )
        })
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
}

/// The running tab's loading streak. Its absolute overlay never changes row
/// measurements or adds an interactive surface. Reduced motion uses a
/// stationary outline rather than a moving streak.
#[track_caller]
pub(crate) fn tab_work_orbit(radius: Rems, reduce_motion: bool) -> Div {
    let overlay = div().absolute().inset_0().rounded(radius);
    if reduce_motion {
        overlay.border_1().border_color(accent().opacity(0.65))
    } else {
        overlay.child(orbit(accent(), radius))
    }
}

/// A five-second orbit with a pause on each side, for compaction in progress.
#[track_caller]
pub(crate) fn paused_orbit(color: Hsla, radius: Rems) -> Div {
    let t = live_phase(5.);
    let ease = |x: f32| x * x * (3. - 2. * x);
    let phase = if t < 0.2 {
        0.
    } else if t < 0.55 {
        0.5 * ease((t - 0.2) / 0.35)
    } else if t < 0.75 {
        0.5
    } else {
        0.5 + 0.5 * ease((t - 0.75) / 0.25)
    };
    div()
        .size_full()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let radius = radius.to_pixels(window.rem_size());
                    paint_orbit(
                        bounds,
                        radius,
                        if cx.reduce_motion() { 0. } else { phase },
                        color,
                        window,
                    );
                },
            )
            .size_full(),
        )
        .child(frames_every(SLOW_FRAME))
}

/// [`orbit`]'s streak: its head `phase` of the way round the border, the
/// tail drawn as pieces of rising opacity.
fn paint_orbit(
    bounds: gpui_kit::Bounds<Pixels>,
    radius: Pixels,
    phase: f32,
    color: Hsla,
    window: &mut Window,
) {
    use std::f32::consts::{FRAC_PI_2, PI};
    const STROKE: f32 = 1.5;
    const PIECES: usize = 16;
    // On the border's own line.
    let inset = STROKE / 2.;
    let w = f32::from(bounds.size.width) - 2. * inset;
    let h = f32::from(bounds.size.height) - 2. * inset;
    if w <= 0. || h <= 0. {
        return;
    }
    let r = (f32::from(radius) - inset).clamp(0., w.min(h) / 2.);
    let (ox, oy) = (
        f32::from(bounds.origin.x) + inset,
        f32::from(bounds.origin.y) + inset,
    );
    // The perimeter, clockwise from the top edge's start: edge, corner, ...
    let (a, b, q) = (w - 2. * r, h - 2. * r, FRAC_PI_2 * r);
    let total = 2. * a + 2. * b + 4. * q;
    let arc = |cx: f32, cy: f32, start: f32, s: f32| {
        let t = start + if q > 0. { s / q * FRAC_PI_2 } else { 0. };
        point(px(ox + cx + r * t.cos()), px(oy + cy + r * t.sin()))
    };
    let at = |s: f32| {
        let mut s = s.rem_euclid(total);
        if s < a {
            return point(px(ox + r + s), px(oy));
        }
        s -= a;
        if s < q {
            return arc(w - r, r, -FRAC_PI_2, s);
        }
        s -= q;
        if s < b {
            return point(px(ox + w), px(oy + r + s));
        }
        s -= b;
        if s < q {
            return arc(w - r, h - r, 0., s);
        }
        s -= q;
        if s < a {
            return point(px(ox + w - r - s), px(oy + h));
        }
        s -= a;
        if s < q {
            return arc(r, h - r, FRAC_PI_2, s);
        }
        s -= q;
        if s < b {
            return point(px(ox), px(oy + h - r - s));
        }
        s -= b;
        arc(r, r, PI, s.min(q))
    };
    let length = (total * 0.2).min(180.);
    let head = phase * total;
    let piece = length / PIECES as f32;
    for i in 0..PIECES {
        let from = head - length + i as f32 * piece;
        let mut path = gpui_kit::PathBuilder::stroke(px(STROKE));
        path.move_to(at(from));
        for k in 1..=4 {
            path.line_to(at(from + piece * k as f32 / 4.));
        }
        if let Ok(path) = path.build() {
            let fade = (i + 1) as f32 / PIECES as f32;
            window.paint_path(path, color.opacity(fade * fade));
        }
    }
}

/// `~/a/b/leaf` split into a muted prefix and the leaf, for path labels.
pub fn split_path(path: &std::path::Path) -> (String, String) {
    let display = match dirs::home_dir() {
        Some(home) if path.starts_with(&home) => {
            let rest = path.strip_prefix(&home).unwrap_or(path);
            if rest.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
            }
        }
        _ => path.display().to_string(),
    };
    match display.rfind(['/', '\\']) {
        Some(i) if i + 1 < display.len() => {
            (display[..=i].to_string(), display[i + 1..].to_string())
        }
        _ => (String::new(), display),
    }
}

/// The last `max` lines of `text`, plus how many were hidden.
pub fn tail(text: &str, max: usize) -> (String, usize) {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let hidden = lines.len().saturating_sub(max);
    (lines[hidden..].join("\n"), hidden)
}

pub fn format_duration(ms: u64) -> String {
    if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m{}s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// A thin progress ring (a `size` box, its track in `border_strong`) filled
/// clockwise from the top to `fraction` (0 to 1) in `color`, on a soft
/// disc while `hovered`: the context meter and task progress.
pub fn progress_ring(fraction: f32, color: Hsla, hovered: bool, size: Rems) -> impl IntoElement {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let center = bounds.center();
            let radius = bounds.size.width.min(bounds.size.height) * (17. / 25.) / 2. - px(1.5);
            if hovered {
                window.paint_quad(
                    gpui_kit::fill(bounds, surface_hover().opacity(0.6))
                        .corner_radii(bounds.size.width.min(bounds.size.height) / 2.),
                );
            }
            let outer_radius = radius + px(1.);
            let track_bounds = gpui_kit::Bounds::new(
                point(center.x - outer_radius, center.y - outer_radius),
                gpui_kit::size(outer_radius * 2., outer_radius * 2.),
            );
            window.paint_quad(
                gpui_kit::outline(track_bounds, border_strong(), gpui_kit::BorderStyle::Solid)
                    .border_widths(px(2.))
                    .corner_radii(outer_radius),
            );
            let draw = |window: &mut Window, fraction: f32, color: Hsla| {
                if fraction <= 0. {
                    return;
                }
                let segments = (64. * fraction).ceil() as usize;
                let mut path = gpui_kit::PathBuilder::stroke(px(2.));
                for i in 0..=segments {
                    let angle = -std::f32::consts::FRAC_PI_2
                        + std::f32::consts::TAU * fraction * i as f32 / segments as f32;
                    let point = point(
                        center.x + radius * angle.cos(),
                        center.y + radius * angle.sin(),
                    );
                    if i == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            draw(window, fraction, color);
        },
    )
    .size(size)
}

#[cfg(test)]
mod tests {

    /// S10, S11: secondary text on the selected row of a flush theme's left
    /// side reads at 4.5:1; elsewhere, and in the other themes, the theme's
    /// own inks stay.
    #[test]
    fn selected_sidebar_text_reads_in_flush_themes_only() {
        use crate::shared::themes;
        use gentle_core::contrast::{AA_TEXT, Rgb, ratio};

        let rgb = |c: Hsla| {
            let c = gpui_kit::Rgba::from(c);
            Rgb([c.r, c.g, c.b].map(f64::from))
        };
        for name in ["Paper Dark", "Paper Light", themes::DEFAULT_THEME] {
            let flush = name != themes::DEFAULT_THEME;
            let _theme = themes::palette_for_test(themes::builtin_palette_for_test(name));
            let inks = [muted(), faint(), warning()];
            let plain = [
                sidebar_muted(false),
                sidebar_faint(false),
                sidebar_warning(false),
            ];
            assert_eq!(plain, inks, "{name}");
            let selected = [
                sidebar_muted(true),
                sidebar_faint(true),
                sidebar_warning(true),
            ];
            if !flush {
                assert_eq!(selected, inks, "{name}");
                continue;
            }
            for ink in selected {
                let found = ratio(rgb(ink), rgb(sidebar_selected()));
                // A hex round trip costs a hair.
                assert!(found >= AA_TEXT - 0.01, "{name}: {found:.2}");
            }
        }
    }
    use super::*;

    #[test]
    fn chosen_fonts_win_over_the_default_mono() {
        let chosen = RwLock::new(Some(SharedString::from("Fira Code")));
        assert_eq!(chosen_or_default(&chosen), "Fira Code");
        let unset = RwLock::new(None);
        assert_eq!(chosen_or_default(&unset), default_mono());
        assert!(DEFAULT_MONO_CANDIDATES.contains(&default_mono().as_ref()));
    }

    /// A table with room to spare keeps every cell on one line, at every
    /// interface size and on displays of any usual scale.
    #[gpui_kit::test]
    fn a_table_cell_that_fits_stays_on_one_line(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::text::TextView;
        use gpui_kit::{Context, IntoElement, Render, Window};

        struct Tables;
        impl Render for Tables {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let table = |name: &'static str, text: &'static str| {
                    div()
                        .debug_selector(move || name.into())
                        .w(px(900.))
                        .text_size(rems(14. / 16.))
                        .child(TextView::markdown(name, text).style(prose_style()))
                };
                div()
                    .child(table("short", "|a|b|c|\n|-|-|-|\n|a|b|c|\n|a|b|c|"))
                    .child(table(
                        "words",
                        "|Origen|Prendidos|POST|\n|-|-|-|\n|WWWWWWWWW|angostas|2.3260|\n|123456789|anchas|12|",
                    ))
            }
        }

        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Tables);
        for percent in (gentle_core::interface_size::MIN..=gentle_core::interface_size::MAX)
            .step_by(gentle_core::interface_size::STEP.into())
        {
            for scale in [1., 1.25, 1.5, 1.75, 2., 2.25] {
                cx.simulate_scale_factor_change(scale);
                cx.update(|window, _| {
                    window.set_rem_size(px(REM_AT_100 * f32::from(percent) / 100.));
                    window.refresh();
                });
                cx.run_until_parked();
                let mut height = |name| cx.debug_bounds(name).expect(name).size.height;
                assert_eq!(
                    height("words"),
                    height("short"),
                    "a cell wrapped at {percent} % on a display at {scale}"
                );
            }
        }
    }

    /// A hand-made popover's keys, in a window: a list starting on row 1, a
    /// slider, and an Esc the host binds as the agent tab binds Abort.
    mod popover_keys {
        use std::cell::RefCell;
        use std::rc::Rc;

        use gpui_kit::component::button::Button;
        use gpui_kit::component::popover::Popover;
        use gpui_kit::{
            Context, InteractiveElement as _, IntoElement, KeyBinding, Modifiers,
            ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
            TestAppContext, VisualTestContext, Window, actions, div, px,
        };

        use super::super::PopoverKeys;

        actions!(popover_keys_test, [Abort]);

        #[derive(Default)]
        struct Host {
            picked: Rc<RefCell<Vec<usize>>>,
            steps: Rc<RefCell<Vec<bool>>>,
            aborted: usize,
        }

        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let picked = self.picked.clone();
                let steps = self.steps.clone();
                let list = Popover::new("list")
                    .trigger(
                        Button::new("list-trigger")
                            .label("List")
                            .debug_selector(|| "list-trigger".into()),
                    )
                    .w(px(200.))
                    .content(move |_, window, cx| {
                        let keys = PopoverKeys::new("list-keys", 1, window, cx);
                        let cursor = keys.cursor(cx);
                        let picked = picked.clone();
                        keys.list(
                            div().children((0..3).map(|i| {
                                let row = div()
                                    .id(("row", i))
                                    .h(px(20.))
                                    .debug_selector(move || format!("row-{i}"))
                                    .on_hover(keys.hover(i));
                                if i == cursor {
                                    row.child(
                                        div().size_full().debug_selector(|| "highlight".into()),
                                    )
                                } else {
                                    row
                                }
                            })),
                            3,
                            move |i, state, window, cx| {
                                state.dismiss(window, cx);
                                picked.borrow_mut().push(i);
                            },
                        )
                        .into_any_element()
                    });
                let slider = Popover::new("slider")
                    .trigger(
                        Button::new("slider-trigger")
                            .label("Slider")
                            .debug_selector(|| "slider-trigger".into()),
                    )
                    .w(px(200.))
                    .content(move |_, window, cx| {
                        let keys = PopoverKeys::new("slider-keys", 0, window, cx);
                        let steps = steps.clone();
                        keys.slider(
                            div().h(px(20.)).debug_selector(|| "track".into()),
                            move |up, _, _| steps.borrow_mut().push(up),
                        )
                        .into_any_element()
                    });
                div()
                    .size_full()
                    .key_context("Host")
                    .on_action(cx.listener(|this, _: &Abort, _, _| this.aborted += 1))
                    .child(list)
                    .child(slider)
            }
        }

        fn open(cx: &mut TestAppContext) -> (gpui_kit::Entity<Host>, &mut VisualTestContext) {
            cx.update(|cx| {
                gpui_kit::init(cx);
                cx.set_reduce_motion(true);
                cx.bind_keys([KeyBinding::new("escape", Abort, Some("Host"))]);
            });
            cx.add_window_view(|_, _| Host::default())
        }

        fn click(cx: &mut VisualTestContext, selector: &'static str) {
            cx.run_until_parked();
            let at = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("nothing drawn as {selector}"))
                .center();
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        }

        fn keys(cx: &mut VisualTestContext, keys: &str) {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        }

        /// The pointer moves over `selector`, no button down.
        fn hover(cx: &mut VisualTestContext, selector: &'static str) {
            let at = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("nothing drawn as {selector}"))
                .center();
            cx.simulate_mouse_move(at, None, Modifiers::none());
            cx.run_until_parked();
        }

        /// The row the highlight sits on, or `None` while the list is closed.
        fn highlighted(cx: &mut VisualTestContext) -> Option<usize> {
            let at = cx.debug_bounds("highlight")?.center();
            (0..3).find(|i| {
                let selector: &'static str = ["row-0", "row-1", "row-2"][*i];
                cx.debug_bounds(selector)
                    .is_some_and(|row| row.contains(&at))
            })
        }

        #[gpui::test]
        fn a_list_starts_on_its_current_row_wraps_and_enter_picks(cx: &mut TestAppContext) {
            let (host, cx) = open(cx);
            click(cx, "list-trigger");
            assert_eq!(highlighted(cx), Some(1), "starts on the current row");
            keys(cx, "down");
            assert_eq!(highlighted(cx), Some(2));
            keys(cx, "down");
            assert_eq!(highlighted(cx), Some(0), "down from the last wraps");
            keys(cx, "up");
            assert_eq!(highlighted(cx), Some(2), "up from the first wraps");
            // Modified arrows are someone else's.
            keys(cx, "shift-up");
            assert_eq!(highlighted(cx), Some(2));
            assert!(host.read_with(cx, |host, _| host.picked.borrow().is_empty()));
            keys(cx, "enter");
            assert_eq!(
                host.read_with(cx, |host, _| host.picked.borrow().clone()),
                [2]
            );
            assert!(cx.debug_bounds("row-0").is_none(), "Enter closed it");
            // Opened again, it starts on the current row, not where it was.
            click(cx, "list-trigger");
            assert_eq!(highlighted(cx), Some(1));
            assert_eq!(host.read_with(cx, |host, _| host.aborted), 0);
        }

        #[gpui::test]
        fn the_pointer_moves_the_one_highlight_and_the_keys_go_on_from_it(cx: &mut TestAppContext) {
            let (host, cx) = open(cx);
            click(cx, "list-trigger");
            assert_eq!(highlighted(cx), Some(1));
            hover(cx, "row-2");
            assert_eq!(highlighted(cx), Some(2), "the pointer took the highlight");
            keys(cx, "down");
            assert_eq!(highlighted(cx), Some(0), "↓ goes on from the hovered row");
            hover(cx, "row-1");
            assert_eq!(highlighted(cx), Some(1), "the pointer takes it back");
            keys(cx, "enter");
            assert_eq!(
                host.read_with(cx, |host, _| host.picked.borrow().clone()),
                [1]
            );
        }

        #[gpui::test]
        fn esc_closes_only_the_popover(cx: &mut TestAppContext) {
            let (host, cx) = open(cx);
            click(cx, "list-trigger");
            keys(cx, "down escape");
            assert!(cx.debug_bounds("row-0").is_none(), "Esc closed it");
            host.read_with(cx, |host, _| {
                assert_eq!(host.aborted, 0, "Esc never reached the host");
                assert!(host.picked.borrow().is_empty(), "Esc picked nothing");
            });
        }

        #[gpui::test]
        fn a_slider_steps_with_every_arrow_and_enter_closes(cx: &mut TestAppContext) {
            let (host, cx) = open(cx);
            click(cx, "slider-trigger");
            keys(cx, "right up left down");
            assert_eq!(
                host.read_with(cx, |host, _| host.steps.borrow().clone()),
                [true, true, false, false]
            );
            assert!(cx.debug_bounds("track").is_some());
            keys(cx, "enter");
            assert!(cx.debug_bounds("track").is_none(), "Enter closed it");
            assert_eq!(host.read_with(cx, |host, _| host.steps.borrow().len()), 4);
            assert_eq!(host.read_with(cx, |host, _| host.aborted), 0);
        }
    }

    #[test]
    fn spring_settles_with_a_soft_overshoot() {
        assert!(spring(0.).abs() < 1e-6);
        assert!((spring(1.) - 1.).abs() < 1e-6);
        let peak = (0..=100)
            .map(|i| spring(i as f32 / 100.))
            .fold(0., f32::max);
        assert!(peak > 1.0 && peak < 1.05, "peak was {peak}");
    }

    #[test]
    fn shortcuts_follow_the_platform_key_bindings() {
        let (simple, special, prefix) = if cfg!(target_os = "macos") {
            ("⌘K", "⌘D", "⌘")
        } else {
            ("Ctrl+K", "Ctrl+Shift+D", "Ctrl+")
        };
        assert_eq!(shortcut("K"), simple);
        assert_eq!(platform_shortcut("⌘D", "Ctrl+Shift+D"), special);
        assert_eq!(shortcut_prefix(), prefix);
    }

    mod action_keys {
        use gpui_kit::{KeyBinding, NoAction, TestAppContext};

        use super::super::{action_keys, with_action_keys};

        gpui_kit::actions!(ui_keys_test, [Chord, Sequence, InSession, Unbound]);

        fn keys(
            cx: &mut TestAppContext,
            action: &dyn gpui_kit::Action,
            context: Option<&str>,
        ) -> Option<String> {
            cx.update(|cx| action_keys(action, context, cx).map(|k| k.to_string()))
        }

        /// The chord shows rather than a later leader sequence for the same
        /// action; a sequence shows whole when it is the only binding; a
        /// binding in a context only for that context; nothing for an
        /// unbound action.
        #[gpui::test]
        fn hints_read_the_bound_keys(cx: &mut TestAppContext) {
            cx.update(|cx| {
                cx.bind_keys([
                    KeyBinding::new("ctrl-alt-k", Chord, None),
                    KeyBinding::new("ctrl-space k", Chord, None),
                    KeyBinding::new("ctrl-space shift-b", Sequence, None),
                    KeyBinding::new("ctrl-alt-.", InSession, Some("GentleSession")),
                ])
            });
            let (chord, sequence, session) = if cfg!(target_os = "macos") {
                ("⌃⌥K", "⌃Space ⇧B", "⌃⌥.")
            } else {
                ("Ctrl+Alt+K", "Ctrl+Space Shift+B", "Ctrl+Alt+.")
            };
            assert_eq!(keys(cx, &Chord, None).as_deref(), Some(chord));
            assert_eq!(keys(cx, &Sequence, None).as_deref(), Some(sequence));
            assert_eq!(
                keys(cx, &InSession, Some("GentleSession")).as_deref(),
                Some(session)
            );
            assert_eq!(keys(cx, &InSession, None), None);
            assert_eq!(keys(cx, &Unbound, None), None);
            let labeled = cx.update(|cx| {
                (
                    with_action_keys("Commands", &Chord, None, cx).to_string(),
                    with_action_keys("Nothing", &Unbound, None, cx).to_string(),
                )
            });
            assert_eq!(labeled, (format!("Commands ({chord})"), "Nothing".into()));
        }

        /// A later binding (the user's keymap) shows instead of the
        /// default; unbinding it brings the default back, and a chord taken
        /// by another action no longer counts for this one.
        #[gpui::test]
        fn hints_follow_rebinding(cx: &mut TestAppContext) {
            cx.update(|cx| {
                cx.bind_keys([
                    KeyBinding::new("ctrl-alt-k", Chord, None),
                    KeyBinding::new("ctrl-alt-p", Chord, None),
                ])
            });
            let (k, p) = if cfg!(target_os = "macos") {
                ("⌃⌥K", "⌃⌥P")
            } else {
                ("Ctrl+Alt+K", "Ctrl+Alt+P")
            };
            assert_eq!(keys(cx, &Chord, None).as_deref(), Some(p));
            cx.update(|cx| cx.bind_keys([KeyBinding::new("ctrl-alt-p", NoAction, None)]));
            assert_eq!(keys(cx, &Chord, None).as_deref(), Some(k));
            cx.update(|cx| cx.bind_keys([KeyBinding::new("ctrl-alt-k", Unbound, None)]));
            assert_eq!(keys(cx, &Chord, None), None);
            assert_eq!(keys(cx, &Unbound, None).as_deref(), Some(k));
        }
    }

    #[test]
    fn tail_keeps_last_lines() {
        assert_eq!(tail("a\nb\nc\n", 2), ("b\nc".to_string(), 1));
        assert_eq!(tail("a", 5), ("a".to_string(), 0));
    }

    /// The glass at `transparency`, Opacity 0 (the clearest it gets).
    fn clear_at(transparency: f32) -> Glass {
        Glass {
            transparency,
            blur: 0.,
            opacity: 0.,
        }
    }

    #[test]
    fn palette_follows_the_theme() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let find = |name: &str| catalog.iter().find(|t| t.name == name).unwrap();
        let cute = Palette::new(find("Gentleman-Cute"), clear_at(0.));
        assert!(!cute.light);
        assert_eq!(cute.fg, Hsla::from(rgb(0xf6eff3)));
        assert_eq!(cute.border_strong, Hsla::from(rgb(0x563040)));
        let latte = Palette::new(find("Catppuccin Latte"), clear_at(0.));
        assert!(latte.light);
        assert!(latte.fg.l < latte.window_bg.l);
    }

    #[test]
    fn transparency_fades_glass_but_not_text_or_modals() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let (solid, clear) = (
            Palette::new(cute, clear_at(0.)),
            Palette::new(cute, clear_at(1.)),
        );
        for (a, b) in [
            (solid.window_bg, clear.window_bg),
            (solid.panel, clear.panel),
            (solid.surface, clear.surface),
        ] {
            assert!(b.a < a.a, "{b:?} should be clearer than {a:?}");
        }
        assert_eq!(solid.fg, clear.fg);
        assert_eq!(solid.accent, clear.accent);
        // Menus, the palette and screens stay solid even at full transparency.
        assert_eq!(clear.popover.a, 1.);
        assert_eq!(clear.screen.a, 1.);
        // Out-of-range values clamp instead of going negative.
        assert_eq!(Palette::new(cute, clear_at(3.)), clear);
    }

    #[test]
    fn glass_follows_transparency_and_opacity_lifts_the_text_areas() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let fade = |solid: f32, floor: f32, clear: f32| solid - (solid - floor) * clear;
        // Out of the box (Opacity 0) every glass role is the transparency's
        // fade: the panes show as much of the blurred desktop as the chrome.
        let p = Palette::new(cute, clear_at(0.6));
        assert_eq!(Glass::DEFAULT.opacity, 0.);
        assert!(close(p.window_bg.a, fade(0.9, 0.3, 0.6)));
        assert!(close(p.border.a, 0.69));
        assert!(close(p.panel.a, fade(0.93, 0.16, 0.6)));
        assert!(close(p.surface.a, fade(0.94, 0.4, 0.6)));
        assert!(close(p.well.a, fade(0.92, 0.45, 0.6)));
        // More transparency, clearer panes.
        let clear = Palette::new(cute, clear_at(1.));
        assert!(clear.panel.a < p.panel.a, "{:?}", clear.panel);
        // Opacity lifts the text areas from the fade to opaque, step by step.
        let mut last = 0.;
        for opacity in [0., 0.25, 0.5, 0.75, 1.] {
            let p = Palette::new(
                cute,
                Glass {
                    opacity,
                    ..clear_at(1.)
                },
            );
            assert!(p.panel.a > last, "opacity {opacity}: {:?}", p.panel);
            last = p.panel.a;
            // The chrome doesn't follow Opacity.
            assert_eq!(p.window_bg, clear.window_bg);
        }
        assert_eq!(last, 1.);
        // Blur is the backdrop's business: the palette doesn't change.
        let blurred = Glass {
            blur: 1.,
            ..clear_at(0.6)
        };
        assert_eq!(Palette::new(cute, blurred), p);
    }

    /// Every text and UI color of `p` against every backing it sits on, as
    /// composited over `backdrop`: `(role, ratio, target)`.
    fn contrasts(p: &Palette, backdrop: u32, pictured: bool) -> Vec<(&'static str, f64, f64)> {
        use gentle_core::contrast::{AA_TEXT, AA_UI, Rgb, ratio};
        let split = |c: Hsla| {
            let c = gpui_kit::Rgba::from(c);
            (Rgb([c.r, c.g, c.b].map(f64::from)), f64::from(c.a))
        };
        let over = |c: Hsla, below: Rgb| {
            let (c, a) = split(c);
            c.over(a, below)
        };
        // Panes sit on the window's ground, or right on a theme's backdrop;
        // cards, wells and rows on a pane.
        let ground = if pictured {
            Rgb::hex(backdrop)
        } else {
            over(p.window_bg, Rgb::hex(backdrop))
        };
        let pane = over(p.panel, ground);
        let mut backings = vec![split(p.popover).0, split(p.screen).0];
        // The panes and both sides, with what sits on each.
        for base in [p.panel, p.sidebar, p.tools].map(|c| over(c, ground)) {
            backings.push(base);
            for role in [p.surface, p.surface_hover, p.raised, p.well] {
                backings.push(over(role, base));
            }
        }
        let roles = [
            ("fg", p.fg, AA_TEXT),
            ("muted", p.muted, AA_TEXT),
            ("accent", p.accent, AA_TEXT),
            ("accent_icon", p.accent_icon, AA_UI),
            ("faint", p.faint, AA_UI),
            ("info", p.info, AA_UI),
            ("success", p.success, AA_UI),
            ("danger", p.danger, AA_UI),
            ("warning", p.warning, AA_UI),
            ("input", p.input, AA_UI),
        ];
        let mut out: Vec<_> = roles
            .iter()
            .map(|&(name, c, target)| {
                let worst = backings
                    .iter()
                    .map(|&b| ratio(split(c).0, b))
                    .fold(f64::INFINITY, f64::min);
                (name, worst, target)
            })
            .collect();
        // Accent icons over a wash of the accent, on any backing.
        let icon_on = |icon: Hsla, washed: &[Rgb]| {
            washed
                .iter()
                .map(|&b| ratio(split(icon).0, b))
                .fold(f64::INFINITY, f64::min)
        };
        let washed: Vec<_> = [0., 0.08, 0.12, 0.14, ACCENT_WASH]
            .iter()
            .flat_map(|&wash| backings.iter().map(move |&b| (wash, b)))
            .map(|(wash, b)| over(p.accent.opacity(wash), b))
            .collect();
        out.push((
            "accent_icon_tinted",
            icon_on(p.accent_icon_tinted, &washed),
            AA_UI,
        ));
        // And on diagram cards: any tone over the surface or its hover, and
        // once more in a data model's header.
        let tones = [
            p.info,
            p.success,
            p.warning,
            p.danger,
            p.purple,
            p.teal,
            p.accent,
            p.champagne,
            p.muted,
            p.faint,
        ];
        let mut cards = Vec::new();
        for tone in tones.map(|tone| tone.opacity(CARD_WASH)) {
            for base in [p.surface, p.surface_hover] {
                let card = over(tone, over(base, pane));
                cards.extend([card, over(tone, card)]);
            }
        }
        out.push((
            "accent_icon_card",
            icon_on(p.accent_icon_card, &cards),
            AA_UI,
        ));
        // Labels on accent buttons.
        out.push((
            "on_accent",
            ratio(split(p.on_accent).0, split(p.accent).0),
            AA_TEXT,
        ));
        out
    }

    #[test]
    fn every_builtin_theme_meets_aa_with_opaque_text_areas() {
        // Text (fg, muted, links in the accent) at 4.5:1; faint hints,
        // status colors and input borders at 3:1; with Opacity at 100 %
        // (where the slider points anyone who finds the glass hard to
        // read), over a black and a white backdrop, at any Transparency.
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let mut failures = Vec::new();
        for theme in &catalog {
            for transparency in [0., 0.6, 1.] {
                let glass = Glass {
                    opacity: 1.,
                    ..clear_at(transparency)
                };
                let p = Palette::new(theme, glass);
                for backdrop in gentle_core::contrast::WORST_BACKDROPS {
                    let pictured = theme.background.is_some();
                    for (role, ratio, target) in contrasts(&p, backdrop, pictured) {
                        if ratio < target {
                            failures.push(format!(
                                "{} {role} {ratio:.2} < {target} over #{backdrop:06x} at {glass:?}",
                                theme.name
                            ));
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn paper_light_paints_its_own_panels_and_keeps_its_ink() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let paper = catalog.iter().find(|t| t.name == "Paper Light").unwrap();
        let hex = |c: u32| Hsla::from(rgb(c));
        for transparency in [0., 0.6, 1.] {
            let p = Palette::new(paper, clear_at(transparency));
            assert_eq!(p.panel, hex(0xffffff));
            assert_eq!(p.sidebar, hex(0xfbfbfa));
            assert_eq!(p.tools, hex(0xffffff));
            // The composer: white, with the theme's thin gray edge.
            assert_eq!(p.surface, hex(0xffffff));
            assert_eq!(p.border_strong, hex(0xdededc));
            assert_eq!(p.popover, hex(0xffffff));
            assert_eq!(p.border, hex(0xeaeae8));
            assert_eq!(p.surface_hover, hex(0xf1f1ef));
            assert_eq!(p.raised, hex(0xe9e9e7));
            // Authored colors already read on every backing: no nudge.
            assert_eq!(p.fg, hex(0x1b1b19));
            assert_eq!(p.muted, hex(0x60605d));
            assert_eq!(p.faint, hex(0x73736e));
            assert_eq!(p.accent, hex(0x1459b8));
            // No wash of color on any broad surface or line.
            for (name, surface) in [
                ("window", p.window_bg),
                ("panel", p.panel),
                ("sidebar", p.sidebar),
                ("tools", p.tools),
                ("surface", p.surface),
                ("hover", p.surface_hover),
                ("raised", p.raised),
                ("well", p.well),
                ("popover", p.popover),
                ("screen", p.screen),
                ("border", p.border),
                ("border_strong", p.border_strong),
            ] {
                let c = gpui_kit::Rgba::from(surface);
                let (low, high) = (c.r.min(c.g).min(c.b), c.r.max(c.g).max(c.b));
                assert!((high - low) * 255. <= 3., "{name} is tinted: {c:?}");
            }
            // A selected row stands out more than a hovered one.
            for base in [p.panel, p.sidebar, p.tools, p.popover, p.screen] {
                assert!(base.l - p.surface_hover.l > 0.01, "hover on {base:?}");
                assert!(base.l - p.raised.l > (base.l - p.surface_hover.l) * 1.5);
            }
        }
    }

    #[test]
    fn paper_dark_resolves_its_flat_roles() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let paper = catalog.iter().find(|t| t.name == "Paper Dark").unwrap();
        let hex = |c: u32| Hsla::from(rgb(c));
        for transparency in [0., 0.6, 1.] {
            let p = Palette::new(paper, clear_at(transparency));
            assert!(!p.light);
            assert!(p.flush);
            for (name, found, expected) in [
                ("window", p.window_bg, 0x131313),
                ("panel", p.panel, 0x131313),
                ("tools", p.tools, 0x131313),
                ("sidebar", p.sidebar, 0x383838),
                ("surface", p.surface, 0x1f1f1f),
                ("popover", p.popover, 0x1f1f1f),
                ("raised", p.raised, 0x1f1f1f),
                ("hover", p.surface_hover, 0x292929),
                ("border", p.border, 0x323232),
                ("border_strong", p.border_strong, 0x3d3d3d),
                // Authored colors already read on every backing: no nudge.
                ("fg", p.fg, 0xececea),
                ("muted", p.muted, 0xb3b3af),
                ("faint", p.faint, 0x969692),
                ("accent", p.accent, 0x52adff),
            ] {
                assert_eq!(found, hex(expected), "{name} at {transparency}");
            }
        }
    }

    /// Only a theme that names them, or whose sidebar swallows the thin line,
    /// gets a left side unlike the rest.
    #[test]
    fn only_paper_dark_paints_its_left_side_its_own_way() {
        let hex = |c: u32| Hsla::from(rgb(c));
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        for theme in &catalog {
            for transparency in [0., 0.6, 1.] {
                let p = Palette::new(theme, clear_at(transparency));
                let found = (p.sidebar_selected, p.sidebar_hover, p.sidebar_edge);
                let name = &theme.name;
                if name == "Paper Dark" {
                    // The edge: the thin line's step, taken from the sidebar.
                    let expected = (hex(0x505050), hex(0x454545), hex(0x4f4f4f));
                    assert_eq!(found, expected, "{name}");
                } else {
                    assert_eq!(found, (p.selected, p.surface_hover, p.border), "{name}");
                }
            }
        }
    }

    /// Menus, the palette and the composer's idle send sit on cards: their
    /// fill must not be the card's own.
    #[test]
    fn a_selected_fill_stands_out_from_its_card_and_menu() {
        let rgb = |c: Hsla| {
            let c = gpui_kit::Rgba::from(c);
            [c.r, c.g, c.b]
        };
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        for theme in &catalog {
            for transparency in [0., 0.6, 1.] {
                let p = Palette::new(theme, clear_at(transparency));
                let _theme = themes::palette_for_test(p);
                let name = &theme.name;
                assert_ne!(rgb(raised()), rgb(surface()), "{name}");
                assert_ne!(rgb(raised()), rgb(popover_bg()), "{name}");
                assert_eq!(message_bg(), p.raised, "{name}");
                // Only where the authored fill would vanish does it change.
                if name == "Paper Dark" {
                    assert_eq!(rgb(raised()), rgb(p.surface_hover));
                } else {
                    assert_eq!(raised(), p.raised, "{name}");
                }
            }
        }
    }

    /// The kit's menus, lists and tabs take the same selected fill.
    #[gpui::test]
    fn the_kits_selected_rows_show_on_paper_dark_menus(cx: &mut gpui_kit::TestAppContext) {
        let _theme = themes::palette_for_test(themes::builtin_palette_for_test("Paper Dark"));
        cx.update(|cx| {
            gpui_kit::init(cx);
            themes::init(cx);
            apply_theme(cx);
            let colors = &gpui_kit::component::Theme::global(cx).colors;
            for (name, fill) in [
                ("list", colors.list_active),
                ("button", colors.button_active),
                ("secondary", colors.secondary_active),
                ("tab", colors.tab_active),
            ] {
                assert_eq!(fill, surface_hover(), "{name}");
                assert_ne!(fill, colors.popover, "{name}");
            }
        });
    }

    #[test]
    fn only_a_flush_theme_grounds_the_window_in_its_panes_color() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let paper = catalog.iter().find(|t| t.name == "Paper Light").unwrap();
        let hex = |c: u32| Hsla::from(rgb(c));
        for transparency in [0., 0.6, 1.] {
            let flat = Palette::new(paper, clear_at(transparency));
            assert!(flat.flush);
            assert_eq!(flat.window_bg, flat.panel);
            let mut framed = paper.clone();
            framed.flush = false;
            let framed = Palette::new(&framed, clear_at(transparency));
            assert!(!framed.flush);
            assert_eq!(framed.window_bg, hex(0xf8f8f8));
            assert_eq!(framed.panel, flat.panel);
        }
    }

    #[test]
    fn flush_inline_code_is_neutral() {
        let framed = {
            let _flush = flush_for_test(false);
            (inline_code(), code_backing())
        };
        let _flush = flush_for_test(true);
        let flat = inline_code();
        assert_eq!(flat.color, Some(champagne()));
        assert_eq!(flat.background_color, Some(border()));
        assert_eq!(code_backing(), border());
        assert_ne!(framed.0.color, flat.color);
        assert_ne!(framed.1, border());
    }

    #[test]
    fn themes_without_panel_roles_paint_both_sides_like_the_panes() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let unnamed = |t: &&Theme| t.sidebar_bg.is_none() && t.tools_bg.is_none();
        for theme in catalog.iter().filter(unnamed) {
            for transparency in [0., 0.6, 1.] {
                let p = Palette::new(theme, clear_at(transparency));
                assert_eq!(p.sidebar, p.panel, "{}", theme.name);
                assert_eq!(p.tools, p.panel, "{}", theme.name);
            }
        }
    }

    #[test]
    fn panel_roles_are_glass_like_the_panes_and_their_text_stays_readable() {
        // Each role alone is darker than the theme's own backings, so text
        // has to be made to read on it too.
        for role in [
            "desktopPanelBg",
            "desktopSidebarBg",
            "desktopToolsBg",
            "desktopSurfaceBg",
            "desktopHoverBg",
        ] {
            let text = format!(
                r##"{{"name": "Sides", "vars": {{"bg": "#ffffff", "{role}": "#b8c0c4"}},
                    "colors": {{"text": "#555555", "muted": "#666666", "accent": "#2563c9"}}}}"##
            );
            let theme = crate::shared::themes::parse_pi_theme(
                &text,
                crate::shared::themes::Source::Pi,
                None,
            )
            .unwrap();
            let p = Palette::new(&theme, clear_at(1.));
            let own = match role {
                "desktopPanelBg" => p.panel,
                "desktopSidebarBg" => p.sidebar,
                "desktopToolsBg" => p.tools,
                "desktopSurfaceBg" => p.surface,
                _ => p.surface_hover,
            };
            let mut expected = Hsla::from(rgb(0xb8c0c4));
            expected.a = own.a;
            assert_eq!(own, expected, "{role}");
            assert!(own.a < 1., "{role} fades with the glass");
            assert_eq!((p.sidebar.a, p.tools.a), (p.panel.a, p.panel.a));
            let p = Palette::new(
                &theme,
                Glass {
                    opacity: 1.,
                    ..clear_at(1.)
                },
            );
            for backdrop in gentle_core::contrast::WORST_BACKDROPS {
                for (name, ratio, target) in contrasts(&p, backdrop, false) {
                    assert!(ratio >= target, "{role}: {name} {ratio:.2} < {target}");
                }
            }
        }
    }

    #[test]
    fn each_surface_role_changes_only_what_it_names() {
        let palette = |vars: &str| {
            let text = format!(
                r##"{{"name": "Solid", "solid": true, "vars": {{"bg": "#ffffff"{vars}}},
                    "colors": {{"text": "#111111", "accent": "#1459b8"}}}}"##
            );
            let theme = crate::shared::themes::parse_pi_theme(
                &text,
                crate::shared::themes::Source::Pi,
                None,
            )
            .unwrap();
            Palette::new(&theme, clear_at(0.6))
        };
        let plain = palette("");
        let hex = |c: u32| Hsla::from(rgb(c));
        assert_eq!(
            palette(r#", "desktopSurfaceBg": "x", "desktopHoverBg": 999, "desktopTint": """#),
            plain
        );
        // Surfaces and lines only: the ink follows whatever backs it.
        let surfaces = |p: Palette| {
            [
                p.window_bg,
                p.panel,
                p.sidebar,
                p.tools,
                p.surface,
                p.surface_hover,
                p.raised,
                p.well,
                p.popover,
                p.screen,
                p.border,
                p.border_strong,
            ]
        };
        assert_eq!(
            surfaces(palette(r##", "desktopSurfaceBg": "#fefefe""##)),
            surfaces(Palette {
                surface: hex(0xfefefe),
                popover: hex(0xfefefe),
                ..plain
            })
        );
        assert_eq!(
            surfaces(palette(r##", "desktopHoverBg": "#f1f1ef""##)),
            surfaces(Palette {
                surface_hover: hex(0xf1f1ef),
                ..plain
            })
        );
        // The tint replaces the text and accent mix wherever it was used.
        let tinted = |amount| hex(mix(0xffffff, 0x96968c, amount));
        let p = palette(r##", "desktopTint": "#96968c""##);
        assert_eq!(
            (p.panel, p.surface, p.surface_hover),
            (tinted(0.045), tinted(0.09), tinted(0.15))
        );
        assert_eq!(
            (p.border, p.popover, p.screen),
            (tinted(0.2), tinted(0.065), tinted(0.055))
        );
        assert_eq!(
            (p.window_bg, p.raised, p.well, p.border_strong, p.fg),
            (
                plain.window_bg,
                plain.raised,
                plain.well,
                plain.border_strong,
                plain.fg
            )
        );
    }

    #[test]
    fn ink_that_already_reads_is_left_alone() {
        // Gentleman-Cute's own text colors read on their glass: no nudge.
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let p = Palette::new(cute, Glass::DEFAULT);
        assert_eq!(p.fg, Hsla::from(rgb(cute.fg)));
    }

    #[test]
    fn a_deep_accent_keeps_its_color_on_icons_but_not_on_text() {
        // #ff0036 reads at 3:1 on dark glass but not at 4.5:1: icons take
        // it as it is, links are lightened.
        use gentle_core::contrast::{AA_UI, WORST_BACKDROPS};
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let mut theme = catalog
            .iter()
            .find(|t| t.name == "Gentleman-Cute")
            .unwrap()
            .clone();
        (theme.bg, theme.accent) = (0x0a0a0a, 0xff0036);
        theme.raised = 0x1a1a1a;
        let p = Palette::new(&theme, Glass::DEFAULT);
        assert_eq!(p.accent_icon, Hsla::from(rgb(0xff0036)));
        assert_ne!(p.accent, p.accent_icon);

        // An accent too dark for an icon is still lifted to 3:1.
        theme.accent = 0x400010;
        let p = Palette::new(
            &theme,
            Glass {
                opacity: 1.,
                ..clear_at(0.6)
            },
        );
        assert_ne!(p.accent_icon, Hsla::from(rgb(0x400010)));
        for backdrop in WORST_BACKDROPS {
            // On plain backings, accent washes and diagram cards alike.
            for icon in contrasts(&p, backdrop, false)
                .into_iter()
                .filter(|(role, ..)| role.starts_with("accent_icon"))
            {
                assert!(icon.1 >= AA_UI, "{icon:?} over #{backdrop:06x}");
            }
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn linux_default_keeps_glass_readable_without_desktop_blur() {
        // Linux compositors rarely blur behind a window (X11 never does), so
        // until the user moves the slider the desktop must not read through.
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let cute = catalog.iter().find(|t| t.name == "Gentleman-Cute").unwrap();
        let p = Palette::new(cute, Glass::DEFAULT);
        for surface in [p.window_bg, p.panel, p.surface] {
            assert!(
                surface.a >= 0.8,
                "{surface:?} lets the desktop show through"
            );
        }
    }

    #[test]
    fn solid_surfaces_stay_opaque_at_any_transparency() {
        // A theme asking for solid surfaces (the way Studio does) keeps every
        // glass role alpha 1.0 whatever the transparency, in its own colors.
        let text = r##"{
            "name": "Solid Check",
            "solid": true,
            "vars": {"bg": "#1b1b1d"},
            "colors": {"text": "#ececec", "userMessageBg": "#2a2a2e"}
        }"##;
        let theme = crate::shared::themes::parse_pi_theme(
            text,
            crate::shared::themes::Source::Gentle,
            None,
        )
        .unwrap();
        assert!(theme.solid);
        let raised = Hsla::from(rgb(0x2a2a2e));
        for clear in [0., 0.6, 1.] {
            let p = Palette::new(&theme, clear_at(clear));
            for surface in [p.window_bg, p.panel, p.surface, p.well, p.screen, p.popover] {
                assert_eq!(surface.a, 1., "at transparency {clear}");
            }
            // The theme's own colors, not OLED's black.
            assert_eq!(p.raised, raised, "at transparency {clear}");
            assert!(p.panel != Hsla::from(rgb(0x000000)));
        }
        // Nothing left fades: the whole palette is the same at any setting.
        let all = Glass {
            transparency: 1.,
            blur: 1.,
            opacity: 1.,
        };
        assert_eq!(
            Palette::new(&theme, clear_at(0.)),
            Palette::new(&theme, all)
        );
    }

    #[test]
    fn oled_surfaces_stay_true_black_at_any_transparency() {
        let catalog = crate::shared::themes::load_catalog(Vec::new(), Vec::new());
        let oled = catalog
            .iter()
            .find(|t| t.name == crate::shared::themes::OLED_THEME)
            .unwrap();
        let black = Hsla::from(rgb(0x000000));
        for clear in [0., 0.6, 1.] {
            let p = Palette::new(oled, clear_at(clear));
            for surface in [p.window_bg, p.panel, p.well, p.screen] {
                assert_eq!(surface, black, "at transparency {clear}");
            }
            // Layers above black stay opaque too, so nothing behind them glows.
            assert_eq!((p.surface.a, p.popover.a, p.raised.a), (1., 1., 1.));
        }
    }

    #[test]
    fn code_rems_scales_with_the_chosen_code_size() {
        use std::sync::atomic::Ordering;

        struct Guard(u32);
        impl Drop for Guard {
            fn drop(&mut self) {
                CODE_SIZE.store(self.0, Ordering::Relaxed);
            }
        }

        let guard = Guard(CODE_SIZE.load(Ordering::Relaxed));
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;

        CODE_SIZE.store(
            gentle_core::fonts::DEFAULT_CODE_SIZE.to_bits(),
            Ordering::Relaxed,
        );
        assert!(close(code_scale(), 1.0));
        assert_eq!(code_rems(12.), rems(12. / 16.));
        assert_eq!(code_rems(16.), rems(1.0));

        CODE_SIZE.store(26_f32.to_bits(), Ordering::Relaxed);
        assert!(close(
            code_scale(),
            26. / gentle_core::fonts::DEFAULT_CODE_SIZE
        ));
        assert_eq!(code_rems(12.), rems(24. / 16.));

        drop(guard);
    }
}
