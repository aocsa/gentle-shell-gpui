# Gentle Shell design system

Synced from project sources. Values are copied, not invented.

## Colors

These are the web fallback palette (Gentleman-Cute). The host theme overrides them at run time.

| Token | Value | Source |
| --- | --- | --- |
| `--bg` | `#060407` | `crates/server/web/app.css :root` |
| `--fg` | `#F6EFF3` | `crates/server/web/app.css :root` |
| `--muted` | `#A78E9B` | `crates/server/web/app.css :root` |
| `--petal` | `#F095C8` | `crates/server/web/app.css :root` |
| `--raised` | `#2A1523` | `crates/server/web/app.css :root` |
| `--warning` | `#F2B86D` | `crates/server/web/app.css :root` |
| `--success` | `#B4E7C7` | `crates/server/web/app.css :root` |
| `--info` | `#A9C7EE` | `crates/server/web/app.css :root` |
| `--error` | `#FF718F` | `crates/server/web/app.css :root` |
| `--tint` | `color-mix(in srgb, var(--fg) 40%, var(--petal))` | `crates/server/web/app.css :root` |
| `--window` | `color-mix(in srgb, var(--bg) 97%, var(--fg))` | `crates/server/web/app.css :root` |
| `--panel` | `color-mix(in srgb, var(--bg) 95.5%, var(--tint))` | `crates/server/web/app.css :root` |
| `--surface` | `color-mix(in srgb, var(--bg) 91%, var(--tint))` | `crates/server/web/app.css :root` |
| `--hover` | `color-mix(in srgb, var(--bg) 85%, var(--tint))` | `crates/server/web/app.css :root` |
| `--well` | `color-mix(in srgb, var(--bg) 98%, var(--tint))` | `crates/server/web/app.css :root` |
| `--edge` | `color-mix(in srgb, var(--fg) 14%, transparent)` | `crates/server/web/app.css :root` |
| `--line` | `color-mix(in srgb, var(--fg) 40%, var(--surface))` | `crates/server/web/app.css :root` |

## Paper Light colors

Theme file vars. A solid theme: no glass transparency. desktop* vars set the panel, card, hover and tint roles (read by theme.rs in the current working tree).

| Token | Value | Source |
| --- | --- | --- |
| `bg` | `#FFFFFF` | `crates/core/themes/Paper-Light.json` |
| `desktopPanelBg` | `#FFFFFF` | `crates/core/themes/Paper-Light.json` |
| `desktopSidebarBg` | `#FBFBFA` | `crates/core/themes/Paper-Light.json` |
| `desktopToolsBg` | `#FFFFFF` | `crates/core/themes/Paper-Light.json` |
| `desktopSurfaceBg` | `#FFFFFF` | `crates/core/themes/Paper-Light.json` |
| `desktopHoverBg` | `#F1F1EF` | `crates/core/themes/Paper-Light.json` |
| `desktopTint` | `#96968C` | `crates/core/themes/Paper-Light.json` |
| `userMessageBg` | `#E9E9E7` | `crates/core/themes/Paper-Light.json` |
| `border` | `#DEDEDC` | `crates/core/themes/Paper-Light.json` |
| `borderSubtle` | `#EAEAE8` | `crates/core/themes/Paper-Light.json` |
| `text` | `#1B1B19` | `crates/core/themes/Paper-Light.json` |
| `muted` | `#60605D` | `crates/core/themes/Paper-Light.json` |
| `dim` | `#73736E` | `crates/core/themes/Paper-Light.json` |
| `accent` | `#1459B8` | `crates/core/themes/Paper-Light.json` |
| `accentActive` | `#104A99` | `crates/core/themes/Paper-Light.json` |
| `heading` | `#181816` | `crates/core/themes/Paper-Light.json` |
| `success` | `#1A7F45` | `crates/core/themes/Paper-Light.json` |
| `warning` | `#8F5B00` | `crates/core/themes/Paper-Light.json` |
| `error` | `#C0362C` | `crates/core/themes/Paper-Light.json` |
| `selection` | `#D6E4F7` | `crates/core/themes/Paper-Light.json` |
| `violet` | `#8A3FB8` | `crates/core/themes/Paper-Light.json` |
| `azure` | `#1F6F9F` | `crates/core/themes/Paper-Light.json` |
| `sage` | `#1A7F45` | `crates/core/themes/Paper-Light.json` |
| `sand` | `#8F5B00` | `crates/core/themes/Paper-Light.json` |
| `stone` | `#60605D` | `crates/core/themes/Paper-Light.json` |
| `teal` | `#0F766E` | `crates/core/themes/Paper-Light.json` |

## Paper Light derived colors

What ui.rs computes from those vars. Text colors read as authored.

| Token | Value | Source |
| --- | --- | --- |
| `window_bg` | `#FFFFFF` | `crates/app/src/shared/ui.rs flush: the panes' color` |
| `border` | `#EAEAE8` | `crates/app/src/shared/ui.rs mix(bg, desktopTint, 0.2)` |
| `border_strong` | `#DEDEDC` | `crates/app/src/shared/ui.rs theme border` |
| `input` | `border, adjusted to 3:1` | `crates/app/src/shared/ui.rs readable(border, AA_UI)` |
| `well` | `#F7F7F7` | `crates/app/src/shared/ui.rs mix(bg, text, 0.035)` |
| `popover` | `#FFFFFF` | `crates/app/src/shared/ui.rs desktopSurfaceBg` |
| `screen` | `#F9F9F9` | `crates/app/src/shared/ui.rs mix(bg, desktopTint, 0.055)` |
| `selection` | `rgb(141 175 223 / .6)` | `crates/app/src/shared/ui.rs mix(selection, accent_deep, 0.5)` |
| `code_tint` | `hsl(172 81% 20.5%)` | `crates/app/src/shared/ui.rs code_tint(), rounded` |
| `code_backing` | `#DDE8E7` | `crates/app/src/shared/ui.rs code_backing(), rounded` |
| `panel edge` | `rgb(0 0 0 / .14)` | `crates/app/src/shared/panel_borders.rs Neutral` |
| `backdrop` | `rgb(0 0 0 / .25)` | `crates/app/src/shared/ui.rs` |

## Paper Light Workspace (chosen artboard)

Measurements of design/paper-light/01-workspace.html, the approved spec for this screen. They are design values, not a record of what Rust does today; the general component and responsive rules below still apply elsewhere.

| Token | Value | Source |
| --- | --- | --- |
| `header` | `36px high, 1px borderSubtle below` | `design/paper-light/01-workspace.html` |
| `side panels` | `260px, flush: 0 gap, 0 radius, 1px borderSubtle inner edge` | `design/paper-light/01-workspace.html` |
| `backgrounds` | `chat and Files #FFFFFF, navigator #FBFBFA` | `design/paper-light/01-workspace.html` |
| `navigator row` | `28px high, 8px radius, 12.5px text` | `design/paper-light/01-workspace.html` |
| `files row` | `26px high` | `design/paper-light/01-workspace.html` |
| `selected row` | `#E9E9E7 fill, no outline or accent bar; line icons stay muted, agent faces keep their own colors` | `design/paper-light/01-workspace.html` |
| `row hover` | `color-mix(in srgb, #E9E9E7 55%, transparent)` | `design/paper-light/01-workspace.html` |
| `focus` | `2px solid #1459B8, 1px offset` | `design/paper-light/01-workspace.html` |
| `search field` | `30px high, 8px radius, 1px #EAEAE8, no fill, 10px side padding, 8px gap` | `design/paper-light/01-workspace.html` |
| `transcript` | `14.5px / 1.65, 720px column, padding 30px 32px 10px, paragraphs 12px apart` | `design/paper-light/01-workspace.html` |
| `user bubble` | `#E9E9E7, 14px radius, padding 8px 14px, max 78%` | `design/paper-light/01-workspace.html` |
| `file tile` | `226px wide, padding 8px 12px, 10px radius, 1px #EAEAE8` | `design/paper-light/01-workspace.html` |
| `composer` | `#FFFFFF, 1px #DEDEDC, 20px radius, padding 10px 10px 8px, textarea 44px at 14px` | `design/paper-light/01-workspace.html` |
| `composer focus` | `border #73736E` | `design/paper-light/01-workspace.html` |
| `send` | `30px circle, #E9E9E7; #1459B8 with white arrow when there is text` | `design/paper-light/01-workspace.html` |
| `composer dock` | `padding 0 32px 16px` | `design/paper-light/01-workspace.html` |
| `panel tabs` | `28px high, 8px radius, 10px side padding, 4px gap` | `design/paper-light/01-workspace.html` |
| `navigator tile` | `34px high, 8px radius, 1px #EAEAE8` | `design/paper-light/01-workspace.html` |
| `branch bar` | `38px high, 1px #EAEAE8 above` | `design/paper-light/01-workspace.html` |
| `narrow Files` | `at 1100px and below: overlay, shadow 0 10px 30px 2px rgb(0 0 0 / .085)` | `design/paper-light/01-workspace.html` |
| `narrow navigator` | `at 760px and below: 46px rail` | `design/paper-light/01-workspace.html` |
| `reduced motion` | `transitions off` | `design/paper-light/01-workspace.html` |

## Paper Dark colors

Theme file vars of the dark sibling of Paper Light: solid and flush, same role mapping. desktopSidebarSelectedBg and desktopSidebarHoverBg are optional roles the native theme parser must add; until then the navigator paints userMessageBg and desktopHoverBg.

| Token | Value | Source |
| --- | --- | --- |
| `bg` | `#131313` | `crates/core/themes/Paper-Dark.json` |
| `desktopPanelBg` | `#131313` | `crates/core/themes/Paper-Dark.json` |
| `desktopSidebarBg` | `#383838` | `crates/core/themes/Paper-Dark.json` |
| `desktopToolsBg` | `#131313` | `crates/core/themes/Paper-Dark.json` |
| `desktopSurfaceBg` | `#1F1F1F` | `crates/core/themes/Paper-Dark.json` |
| `desktopHoverBg` | `#292929` | `crates/core/themes/Paper-Dark.json` |
| `desktopTint` | `#ACACAC` | `crates/core/themes/Paper-Dark.json` |
| `desktopSidebarSelectedBg` | `#505050` | `crates/core/themes/Paper-Dark.json` |
| `desktopSidebarHoverBg` | `#454545` | `crates/core/themes/Paper-Dark.json` |
| `userMessageBg` | `#1F1F1F` | `crates/core/themes/Paper-Dark.json` |
| `border` | `#3D3D3D` | `crates/core/themes/Paper-Dark.json` |
| `borderSubtle` | `#323232` | `crates/core/themes/Paper-Dark.json` |
| `text` | `#ECECEA` | `crates/core/themes/Paper-Dark.json` |
| `muted` | `#B3B3AF` | `crates/core/themes/Paper-Dark.json` |
| `dim` | `#969692` | `crates/core/themes/Paper-Dark.json` |
| `accent` | `#52ADFF` | `crates/core/themes/Paper-Dark.json` |
| `accentActive` | `#7CC2FF` | `crates/core/themes/Paper-Dark.json` |
| `heading` | `#F5F5F3` | `crates/core/themes/Paper-Dark.json` |
| `success` | `#5CCB8A` | `crates/core/themes/Paper-Dark.json` |
| `warning` | `#E5B45C` | `crates/core/themes/Paper-Dark.json` |
| `error` | `#FF7B72` | `crates/core/themes/Paper-Dark.json` |
| `selection` | `#264A73` | `crates/core/themes/Paper-Dark.json` |
| `violet` | `#C7A0F4` | `crates/core/themes/Paper-Dark.json` |
| `azure` | `#6FBEE8` | `crates/core/themes/Paper-Dark.json` |
| `sage` | `#5CCB8A` | `crates/core/themes/Paper-Dark.json` |
| `sand` | `#E5B45C` | `crates/core/themes/Paper-Dark.json` |
| `stone` | `#B3B3AF` | `crates/core/themes/Paper-Dark.json` |
| `teal` | `#5ED0C0` | `crates/core/themes/Paper-Dark.json` |

## Paper Dark derived colors

What ui.rs computes from those vars. Authored text colors need no nudge on the current backings; adding desktopSidebarSelectedBg to those backings would lift muted and accent.

| Token | Value | Source |
| --- | --- | --- |
| `window_bg` | `#131313` | `crates/app/src/shared/ui.rs` flush: the panes' color |
| `border` | `#323232` | `crates/app/src/shared/ui.rs` mix(bg, desktopTint, 0.2) |
| `border_strong` | `#3D3D3D` | `crates/app/src/shared/ui.rs` theme border |
| `input` | `#818181` | `crates/app/src/shared/ui.rs` readable(border, AA_UI) |
| `well` | `#161616` | `crates/app/src/shared/ui.rs` mix(bg, desktopTint, 0.02) |
| `popover` | `#1F1F1F` | `crates/app/src/shared/ui.rs` desktopSurfaceBg |
| `screen` | `#1B1B1B` | `crates/app/src/shared/ui.rs` mix(bg, desktopTint, 0.055) |
| `on_accent` | `#181F26` | `crates/app/src/shared/ui.rs` mix(bg, accent, 0.08) |
| `selection` | `rgb(54 108 162 / .6)` | `crates/app/src/shared/ui.rs` mix(selection, accent_deep, 0.5) |
| `panel edge` | `#323232` | `crates/app/src/shared/ui.rs` border, the flush Neutral edge |
| `backdrop` | `rgb(0 0 0 / .44)` | `crates/app/src/shared/ui.rs` |

## Paper Dark Workspace (artboard)

Measurements of design/paper-dark/01-workspace.html. Design values, not a record of what Rust does today. Agent marks and navigator glyphs are the Paper Light ones, unchanged.

| Token | Value | Source |
| --- | --- | --- |
| `header` | `36px high, #131313, 1px borderSubtle below, across navigator and content` | `design/paper-dark/01-workspace.html` |
| `navigator` | `256px, desktopSidebarBg, 1px borderSubtle inner edge; native width stays the user's (260px default)` | `design/paper-dark/01-workspace.html` |
| `Files` | `closed at first load, title bar toggle restores it; 260px docked` | `design/paper-dark/01-workspace.html` |
| `selected navigator row` | `desktopSidebarSelectedBg fill with text color, no outline or accent bar; agent faces keep their own colors` | `design/paper-dark/01-workspace.html` |
| `navigator hover` | `desktopSidebarHoverBg` | `design/paper-dark/01-workspace.html` |
| `other hover` | `desktopHoverBg` | `design/paper-dark/01-workspace.html` |
| `transcript` | `14.5px / 1.65, 800px column (native COMPOSER_MAX is 720px)` | `design/paper-dark/01-workspace.html` |
| `user bubble` | `userMessageBg, 14px radius` | `design/paper-dark/01-workspace.html` |
| `code block` | `well fill, 1px borderSubtle, 12px radius, 12.5px mono` | `design/paper-dark/01-workspace.html` |
| `composer` | `desktopSurfaceBg, 1px border, 22px radius (native Soft is 20px), max 800px` | `design/paper-dark/01-workspace.html` |
| `composer focus` | `border dim` | `design/paper-dark/01-workspace.html` |
| `send` | `30px circle, desktopHoverBg; accent with on_accent arrow when there is text` | `design/paper-dark/01-workspace.html` |
| `narrow Files` | `at 1100px and below: overlay with a close button, shadow 0 10px 30px 2px rgb(0 0 0 / .34)` | `design/paper-dark/01-workspace.html` |
| `narrow navigator` | `at 760px and below: 46px rail` | `design/paper-dark/01-workspace.html` |
| `reduced motion` | `transitions off` | `design/paper-dark/01-workspace.html` |

## Paper Light agent marks and navigator glyphs

Original 16×16 SVG illustrations for the left navigator. Their fills are fixed asset values, not native theme color variables: the theme file does not set or recolor them.

| Token | Value | Source |
| --- | --- | --- |
| `agent-mark-blue` | `#087AE4` | `crates/app/assets/paper-light/blue.svg` |
| `agent-mark-orange` | `#D65E00` | `crates/app/assets/paper-light/orange.svg` |
| `agent-mark-teal` | `#008F9A` | `crates/app/assets/paper-light/teal.svg` |
| `agent-mark-coral` | `#E45041` | `crates/app/assets/paper-light/coral.svg` |
| `agent-mark-green` | `#009365` | `crates/app/assets/paper-light/green.svg` |
| `agent-mark-eye` | `#FFFFFF` | `crates/app/assets/paper-light/blue.svg, crates/app/assets/paper-light/orange.svg, crates/app/assets/paper-light/teal.svg, crates/app/assets/paper-light/coral.svg, crates/app/assets/paper-light/green.svg` |
| `agent-mark-size` | `16×16, viewBox 0 0 16 16, transparent background` | `crates/app/assets/paper-light/blue.svg, crates/app/assets/paper-light/orange.svg, crates/app/assets/paper-light/teal.svg, crates/app/assets/paper-light/coral.svg, crates/app/assets/paper-light/green.svg` |
| `agent-mark-eyes` | `two identical white capsules, 1.8×3.8, rx 0.9, vertical, 1.9 apart, centred on x 8` | `crates/app/assets/paper-light/blue.svg, crates/app/assets/paper-light/orange.svg, crates/app/assets/paper-light/teal.svg, crates/app/assets/paper-light/coral.svg, crates/app/assets/paper-light/green.svg` |
| `agent-mark-order` | `blue, orange, teal, coral, green by agent session row, then repeat` | `design/paper-light/01-workspace.html` |
| `navigator-line-icon` | `16px, 1.4 stroke, muted outline; chevrons stay 14px` | `design/paper-light/01-workspace.html` |
| `workspace-monogram` | `18px, 5px radius, 2 letters: text in the hue, an opaque mix of 10% hue into desktopSidebarBg behind (Po accent, DC violet, DS teal)` | `design/paper-light/01-workspace.html` |

Draw the marks as full-color images, never as single-color icon masks (the white eyes would be lost). Keep both eyes; do not resize, restroke or recolor them per state. Selected and compact rows keep the same mark, and status dots stay separate. Terminal rows keep the line icon. Marks are decorative: the row title names the session.

## Typography

| Token | Value | Source |
| --- | --- | --- |
| `--ui` | `system-ui, sans-serif` | `crates/server/web/app.css :root` |
| `--mono` | `ui-monospace, monospace` | `crates/server/web/app.css :root` |
| `--group-size` | `0.625rem` | `crates/server/web/app.css :root` |
| `--meta-size` | `0.65625rem` | `crates/server/web/app.css :root` |
| `--tab-size` | `0.78125rem` | `crates/server/web/app.css :root` |
| `--body-size` | `0.875rem` | `crates/server/web/app.css :root` |
| `--title-size` | `1rem` | `crates/server/web/app.css :root` |
| `SIDEBAR_TEXT_SIZE` | `12.5px` | `crates/app/src/shared/ui.rs` |
| `SIDEBAR_METADATA_SIZE` | `10.5px` | `crates/app/src/shared/ui.rs` |
| `REM_AT_100` | `16px` | `crates/app/src/shared/ui.rs (gentle_core::fonts::DEFAULT_INTERFACE_SIZE)` |

## Spacing and layout

| Token | Value | Source |
| --- | --- | --- |
| `--gutter` | `0.375rem` | `crates/server/web/app.css :root` |
| `--gap` | `0.5rem` | `crates/server/web/app.css :root` |
| `--inset` | `0.75rem` | `crates/server/web/app.css :root` |
| `--section` | `1rem` | `crates/server/web/app.css :root` |
| `--col` | `46rem` | `crates/server/web/app.css :root` |
| `TITLE_BAR_HEIGHT` | `36px` | `crates/app/src/features/workspace/render.rs` |
| `DIVIDER` | `6px` | `crates/app/src/shared/pane.rs` |
| `SIDEBAR_DEFAULT_WIDTH` | `260px` | `crates/core/src/workspaces.rs` |
| `SIDEBAR_MIN_WIDTH` | `200px` | `crates/core/src/workspaces.rs` |
| `SIDEBAR_MAX_WIDTH` | `480px` | `crates/core/src/workspaces.rs` |
| `ACTIVITY_BAR_WIDTH` | `42px` | `crates/app/src/features/workspace/right_sidebar.rs` |
| `COMPOSER_MAX` | `720px` | `crates/app/src/features/session/view.rs` |
| `files ROW_HEIGHT` | `26px` | `crates/app/src/features/files/tree.rs` |
| `field height` | `34px` | `crates/app/src/shared/ui.rs` |

## Radius

| Token | Value | Source |
| --- | --- | --- |
| `--small-radius` | `0.375rem` | `crates/server/web/app.css :root` |
| `--row-radius` | `0.5rem` | `crates/server/web/app.css :root` |
| `--panel-radius` | `0.75rem` | `crates/server/web/app.css :root` |
| `theme.radius` | `8px` | `crates/app/src/shared/ui.rs` |
| `theme.radius_lg` | `12px` | `crates/app/src/shared/ui.rs` |
| `ISLAND_ROW` | `12px` | `crates/app/src/shared/ui.rs` |
| `island radius` | `18px` | `crates/app/src/shared/ui.rs` |
| `composer Soft radius` | `20px` | `crates/app/src/features/session/view/composer.rs` |
| `composer Pill radius` | `22px` | `crates/app/src/features/session/view/composer.rs` |

## Shadows

Panels have no shadow; only floating pieces do.

| Token | Value | Source |
| --- | --- | --- |
| `--panel-shadow` | `none` | `crates/server/web/app.css :root` |
| `island shadow` | `0 10px 30px 2px, backdrop at 34%` | `crates/app/src/shared/ui.rs` |
| `tooltip shadow` | `0 4px 14px 0, backdrop at 30%` | `crates/app/src/shared/ui.rs` |
| `segment shadow` | `0 1px 2px 0, backdrop at 18%` | `crates/app/src/shared/ui.rs` |

## Motion

No stagger constant: staggering is the per-call delay of `appear_after`. Web honors `prefers-reduced-motion: reduce` (app.css media block). Native motion rules are in docs/design-system.md.

| Token | Value | Source |
| --- | --- | --- |
| `appear` | `220ms ease-out-quint, rises 6px` | `crates/app/src/shared/ui.rs` |
| `appear_after` | `420ms ease-out-quint after its delay` | `crates/app/src/shared/ui.rs` |
| `pop_in` | `340ms spring, rises 12px` | `crates/app/src/shared/ui.rs` |
| `popover_in` | `300ms spring fade` | `crates/app/src/shared/ui.rs` |
| `scrim and veil` | `220ms ease-out-quint` | `crates/app/src/shared/ui.rs` |
| `spring` | `c1 = 0.7, about 3% overshoot` | `crates/app/src/shared/ui.rs` |
| `web appear` | `.22s ease-out, translateY(4px)` | `crates/server/web/app.css` |
| `web twist` | `transform .15s ease-out` | `crates/server/web/app.css` |

## Component rules

| Component | Rule |
| --- | --- |
| Panels | 1px edge from Panel borders, 6px divider, no other chrome lines; surfaces separate zones. `docs/design-system.md` |
| Card | `card()`: radius xl, surface fill, 1px border. `crates/app/src/shared/ui.rs` |
| Code well | `well_box()`: radius lg, well fill, 1px border, mono 12px. `crates/app/src/shared/ui.rs` |
| Chip | `chip()`: 10.5px text, color at 12% fill and 22% border. `crates/app/src/shared/ui.rs` |
| Field | `field()`: 34px high, radius lg, well fill. `crates/app/src/shared/ui.rs` |
| Row | Hover uses `surface_hover`; the selected list row uses a 3px accent bar (`accent_bar()`). `crates/app/src/shared/ui.rs` |
| Composer | Max 720px; Soft is a 20px rounded box with text above round controls and a filled send. `crates/app/src/features/session/view/composer.rs` |
| Tab presentation | Exactly one of horizontal tabs or vertical sidebar. `docs/design-system.md#responsive-layout` |
