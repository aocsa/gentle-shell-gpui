//! The panels at the sides of the window: the sidebar of vertical tabs,
//! which its button shows and hides, and the tool rails. Both are away while
//! the Command center welcomes ([`Welcomes`]).

use std::time::Instant;

use super::view::title_button;
use super::welcomes::Welcomes;
use super::*;
use crate::features::workspaces::TabsSidebar;
use crate::shared::button::ActionButton;

/// The narrowest window, in rems, where the title bar has room for the name
/// of the palette and its keys in every language, with the window controls
/// Windows and Linux draw in it.
const NAMED_PALETTE: f32 = 44.;

impl Workspace {
    /// Whether the sidebar of vertical tabs shows.
    pub(super) fn navigation_visible(&self) -> bool {
        let profile = self.layout_profiles.current();
        profile.navigation_visible()
            && match profile.tabs_sidebar {
                TabsSidebar::Automatic => self.welcomed != Welcomes::Yes,
                TabsSidebar::Shown => true,
                TabsSidebar::Hidden => false,
            }
    }

    /// Whether the tool rail at `placement` shows. What is kept of it stays.
    pub(super) fn rail_shown(&self, placement: ToolPlacement) -> bool {
        self.welcomed != Welcomes::Yes && self.layout_profiles.current().has(placement)
    }

    /// How much of the rail at `placement` is there, 0 to 1: it slides as the
    /// Command center begins to welcome or ends.
    pub(super) fn rail(&self, placement: ToolPlacement, now: Instant) -> f32 {
        if !self.layout_profiles.current().has(placement) {
            return 0.;
        }
        let shown = self.welcomed != Welcomes::Yes;
        self.rails_motion.fraction(shown, now)
    }

    /// The rail in the row, or its room under a modal, as wide as `went` of
    /// it. It goes out by its own side of the window, with its gap.
    pub(super) fn render_rail(
        &self,
        placement: ToolPlacement,
        went: f32,
        modal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = right_sidebar::ACTIVITY_BAR_WIDTH / 16.;
        let rail = if modal {
            div().w(rems(width)).flex_none().into_any_element()
        } else {
            self.render_activity_bar(placement, cx).into_any_element()
        };
        if went >= 1. {
            return rail;
        }
        let gap = rems(-responsive::ROW_GAP * (1. - went) / 16.);
        let slot = div()
            .flex()
            .flex_none()
            .w(rems(width * went))
            .h_full()
            .overflow_hidden()
            .child(rail);
        match placement {
            ToolPlacement::Left => slot.justify_end().mr(gap),
            _ => slot.ml(gap),
        }
        .into_any_element()
    }

    /// The user shows or hides the sidebar, and it stays so. Horizontal tabs
    /// have none.
    pub(super) fn toggle_tabs_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_layout != TabLayout::Vertical {
            return;
        }
        let choice = if self.navigation_visible() {
            TabsSidebar::Hidden
        } else {
            TabsSidebar::Shown
        };
        self.set_tabs_sidebar(choice, cx.reduce_motion(), cx);
        // It takes its search away, which may have had the keyboard.
        let search = self.tab_search.read(cx).focus_handle(cx);
        if choice == TabsSidebar::Hidden && search.contains_focused(window, cx) {
            self.focus_active(window, cx);
        }
    }

    /// Something in the sidebar is asked for: it shows, whole from the next
    /// frame, so it can take the keyboard.
    pub(super) fn need_tabs_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.tab_layout == TabLayout::Vertical && !self.navigation_visible() {
            self.set_tabs_sidebar(TabsSidebar::Shown, true, cx);
        }
    }

    pub(super) fn set_tabs_sidebar(
        &mut self,
        choice: TabsSidebar,
        at_once: bool,
        cx: &mut Context<Self>,
    ) {
        let was_open = self.navigation_visible();
        self.layout_profiles.current_mut().tabs_sidebar = choice;
        if was_open != self.navigation_visible() {
            self.cancel_workspace_rename_state(cx);
            self.tabs_sidebar_motion.retarget(was_open, at_once);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// The title bar's button that shows and hides the sidebar.
    pub(super) fn tabs_sidebar_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = if self.navigation_visible() {
            "workspace.sidebar.hide"
        } else {
            "workspace.sidebar.show"
        };
        title_button("title-toggle-tabs-sidebar", IconName::PanelLeft)
            .tooltip(language::text(cx, name))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_tabs_sidebar(window, cx)))
            // Clicks here are not title-bar drags (see the workspace chip).
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .debug_selector(|| "title-toggle-tabs-sidebar".into())
    }

    /// The title bar's way to the commands: by name and with its keys in the
    /// welcome, which shows no other tool, and an icon with the rest of them
    /// or in a window with no room for its name.
    pub(super) fn palette_button(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let has_room = window.viewport_size().width >= window.rem_size() * NAMED_PALETTE;
        let button = if self.welcomed == Welcomes::Yes && has_room {
            let name = language::text(cx, "workspace.palette.all_tools");
            let label = match ui::action_keys(&OpenPalette, None, cx) {
                Some(keys) => format!("{name} {keys}"),
                None => name,
            };
            ActionButton::new("title-all-tools")
                .ghost()
                .xsmall()
                .label(label)
                .debug_selector(|| "title-all-tools".into())
        } else {
            title_button("open-palette", IconName::Command).action_tooltip(
                language::text(cx, "workspace.palette.commands"),
                &OpenPalette,
                None,
                cx,
            )
        };
        button.on_click(
            cx.listener(|this, _, window, cx| this.on_open_palette(&OpenPalette, window, cx)),
        )
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::{
        Entity, Focusable as _, Modifiers, TestAppContext, VisualTestContext, px, size,
    };

    use super::super::command_center::tests::{act, launched, nodes, saved_agent};
    use super::super::render::tests::drawn_workspace;
    use super::super::{
        OpenPalette, Overlay, PaletteAction, Side, TabLayout, ToolPlacement, Workspace,
    };
    use super::TabsSidebar;
    use crate::features::remote::{self, MachineState};
    use crate::features::workspaces::LayoutTool;
    use crate::shared::ui;
    use crate::shared::ui::{painted, painted_at};

    const SIDEBAR: &str = "tabs-slide-row";
    const TOGGLE: &str = "title-toggle-tabs-sidebar";
    const ALL_TOOLS: &str = "title-all-tools";

    /// The Command center over two workspaces, with saved tabs or `empty`.
    fn home(cx: &mut TestAppContext, empty: bool) -> (Entity<Workspace>, VisualTestContext) {
        let (workspace, mut cx, _) = launched(cx);
        if empty {
            close_all(&workspace, &mut cx);
        }
        (workspace, cx)
    }

    fn close_all(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        act(workspace, cx, |ws, _, cx| {
            ws.spaces.iter_mut().for_each(|space| space.tabs.clear());
            cx.notify();
        });
    }

    fn first_session(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        act(workspace, cx, |ws, _, cx| {
            ws.spaces[0].tabs.push(saved_agent(31));
            cx.notify();
        });
    }

    fn resize(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, width: f32, scale: f32) {
        cx.simulate_resize(size(px(width), px(600.)));
        cx.update(|_, cx| gpui_kit::component::Theme::global_mut(cx).font_size = px(16. * scale));
        act(workspace, cx, |_, _, cx| cx.notify());
    }

    /// Whether the sidebar and the right rail are drawn.
    fn sides(cx: &mut VisualTestContext) -> (bool, bool) {
        let rail = !nodes("right-sidebar-toggle", cx).is_empty();
        (cx.debug_bounds(SIDEBAR).is_some(), rail)
    }

    fn click(selector: &'static str, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, Modifiers::none());
        act(workspace, cx, |_, _, cx| cx.notify());
    }

    /// What is saved about the sidebar.
    fn kept(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> TabsSidebar {
        workspace.read_with(cx, |ws, cx| {
            let saved = ws.snapshot(cx).presentation.unwrap();
            saved.current().tabs_sidebar
        })
    }

    /// S1, S4, S6, S7, S9: the welcome has the window's whole width, and the
    /// panels come with the first session, at every width and interface size.
    #[gpui_kit::test]
    fn the_sides_are_away_in_the_welcome_and_come_with_a_session(cx: &mut TestAppContext) {
        for width in [720., 1280.] {
            for scale in [0.8, 1., 1.5] {
                let what = format!("{width} px at {scale}");
                let (workspace, mut cx) = home(cx, false);
                resize(&workspace, &mut cx, width, scale);
                assert_eq!(sides(&mut cx), (true, true), "{what}, with tabs");
                let before = cx.debug_bounds("sidebar-adjacent-body").unwrap();

                // A tool on the left rail is beside it too.
                act(&workspace, &mut cx, |ws, _, _| {
                    let profile = ws.layout_profiles.current_mut();
                    profile.place(LayoutTool::Git, ToolPlacement::Left);
                });
                close_all(&workspace, &mut cx);
                assert_eq!(sides(&mut cx), (false, false), "{what}, welcome");
                let body = cx.debug_bounds("sidebar-adjacent-body").unwrap();
                let gap = px(6. * scale);
                assert!((body.left() - gap).abs() <= px(1.), "{what}: {body:?}");
                let right = px(width) - gap;
                assert!((body.right() - right).abs() <= px(1.), "{what}: {body:?}");

                act(&workspace, &mut cx, |ws, _, _| {
                    let profile = ws.layout_profiles.current_mut();
                    profile.place(LayoutTool::Git, ToolPlacement::Right);
                });
                first_session(&workspace, &mut cx);
                assert_eq!(sides(&mut cx), (true, true), "{what}, first session");
                assert_eq!(cx.debug_bounds("sidebar-adjacent-body"), Some(before));
                assert_eq!(kept(&workspace, &mut cx), TabsSidebar::Automatic);
            }
        }
    }

    #[track_caller]
    fn close(found: gpui_kit::Pixels, expected: f32, what: &str) {
        assert!(
            (found - px(expected)).abs() <= px(1.),
            "{what}: {found:?} is not {expected}"
        );
    }

    /// S7, S8: a flush theme runs the sides to the window's edges, square,
    /// each with one line toward the panes; the others keep their inset cards.
    #[gpui_kit::test]
    fn flush_panels_run_to_the_window_edges(cx: &mut TestAppContext) {
        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            for width in [720., 1280.] {
                for scale in [0.8, 1., 1.5] {
                    let what = format!("flush {flush}, {width} px at {scale}");
                    let (workspace, mut cx) = home(cx, false);
                    resize(&workspace, &mut cx, width, scale);
                    let inset = if flush { 0. } else { 6. * scale };
                    let bottom = 600. - inset;

                    let side = cx.debug_bounds("tabs-slide-surface").expect(&what);
                    close(side.left(), inset, &what);
                    close(side.top(), 36. * scale, &what);
                    close(side.bottom(), bottom, &what);
                    let frame = painted("tabs-slide-surface", &mut cx);
                    assert_eq!(frame.radius > 0., !flush, "{what}: {frame:?}");
                    let widths = if flush { [0., 1., 0., 0.] } else { [1.; 4] };
                    assert_eq!(frame.widths, widths, "{what}");

                    let rail = cx.debug_bounds("layout-right-rail").expect(&what);
                    close(rail.right(), width - inset, &what);
                    close(rail.bottom(), bottom, &what);
                    let frame = painted("layout-right-rail", &mut cx);
                    assert_eq!(frame.radius > 0., !flush, "{what}: {frame:?}");
                    let widths = if flush { [0., 0., 0., 1.] } else { [1.; 4] };
                    assert_eq!(frame.widths, widths, "{what}");

                    // The title bar keeps its height, with a line when flush.
                    let bar = gpui_kit::Bounds::new(
                        gpui_kit::point(px(0.), px(0.)),
                        size(px(width), px(36. * scale)),
                    );
                    let below = painted_at(bar, &mut cx).widths[2];
                    assert_eq!(below, if flush { 1. } else { 0. }, "{what}");

                    close_all(&workspace, &mut cx);
                    let body = cx.debug_bounds("sidebar-adjacent-body").expect(&what);
                    close(body.left(), inset, &what);
                    close(body.right(), width - inset, &what);
                    close(body.bottom(), bottom, &what);
                }
            }
        }
    }

    /// S8, S11: with a tool on the left rail, a flush theme fills the gap
    /// between the rail and the tab sidebar; the others leave it open.
    #[gpui_kit::test]
    fn a_flush_left_rail_has_no_stripe_before_the_sidebar(cx: &mut TestAppContext) {
        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            for scale in [0.8, 1., 1.5] {
                let what = format!("flush {flush} at {scale}");
                let (workspace, mut cx) = home(cx, false);
                resize(&workspace, &mut cx, 1280., scale);
                act(&workspace, &mut cx, |ws, _, _| {
                    let profile = ws.layout_profiles.current_mut();
                    profile.place(LayoutTool::Git, ToolPlacement::Left);
                });
                let gap = cx.debug_bounds("flush-rail-gap");
                assert_eq!(gap.is_some(), flush, "{what}");
                let Some(gap) = gap else { continue };
                let rail = cx.debug_bounds("layout-left-rail").expect(&what);
                let side = cx.debug_bounds("tabs-slide-surface").expect(&what);
                close(gap.left(), f32::from(rail.right()), &what);
                close(gap.right(), f32::from(side.left()), &what);
            }
        }
    }

    /// S7, S8: the 6 px handle still sizes the tab sidebar, and its edge
    /// follows the pointer with or without the window inset.
    #[gpui_kit::test]
    fn the_sidebar_edge_follows_its_handle_flush_or_not(cx: &mut TestAppContext) {
        use gpui_kit::{MouseButton, point};

        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            let (workspace, mut cx) = home(cx, false);
            resize(&workspace, &mut cx, 1280., 1.);
            cx.update(|window, _| window.activate_window());
            let side = cx.debug_bounds("tabs-slide-surface").unwrap();
            let from = point(side.right() + px(3.), px(300.));
            let to = point(px(330.), px(300.));
            cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
            cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
            act(&workspace, &mut cx, |_, _, cx| cx.notify());
            let side = cx.debug_bounds("tabs-slide-surface").unwrap();
            close(side.right(), 330., &format!("flush {flush}"));
        }
    }

    /// S7, S8: the Files panel, docked or floating.
    #[gpui_kit::test]
    fn the_flush_files_panel_has_one_edge_docked_or_floating(cx: &mut TestAppContext) {
        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            for (width, scale) in [(1280., 1.), (1280., 1.5), (620., 1.)] {
                let what = format!("flush {flush}, {width} px at {scale}");
                let dir = crate::TestDir::new();
                let space = super::super::Space::new("app".into(), dir.0.clone());
                let (workspace, mut cx) = drawn_workspace(cx, space, width, scale);
                resize(&workspace, &mut cx, width, scale);
                cx.update(|window, cx| {
                    // The panel at its place, not sliding there: the slide
                    // runs on the real clock, and docks it while narrow.
                    cx.set_reduce_motion(true);
                    crate::features::files::init(cx);
                    crate::app::integration::attach_sidebar(&workspace, window, cx);
                    workspace.update(cx, |ws, cx| ws.toggle_sidebar(window, cx));
                });
                cx.run_until_parked();
                act(&workspace, &mut cx, |_, _, cx| cx.notify());
                let inset = if flush { 0. } else { 6. * scale };
                let floating = cx.debug_bounds("close-responsive-tool").is_some();
                assert_eq!(floating, width < 700., "{what}");
                let side = cx.debug_bounds("files-slide-surface").expect(&what);
                // Beside its rail, across the 6 px gap, when there is one.
                let beside = cx
                    .debug_bounds("layout-right-rail")
                    .map_or(width - inset, |rail| f32::from(rail.left()) - 6. * scale);
                close(side.right(), beside, &what);
                close(side.bottom(), 600. - inset, &what);
                let frame = painted("files-slide-surface", &mut cx);
                assert_eq!(frame.radius > 0., !flush, "{what}: {frame:?}");
                let widths = if flush { [0., 0., 0., 1.] } else { [1.; 4] };
                assert_eq!(frame.widths, widths, "{what}");
            }
        }
    }

    /// S7, S8: a flush theme's edge is its faint line; what the person chose
    /// for the panel borders still wins.
    #[gpui_kit::test]
    fn flush_keeps_the_chosen_panel_borders(cx: &mut TestAppContext) {
        use crate::shared::panel_borders::edge_of;
        use gentle_core::panel_borders::PanelBorders;

        let (_workspace, mut cx) = home(cx, false);
        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            cx.update(|_, cx| {
                let neutral = edge_of(PanelBorders::Neutral, cx);
                if flush {
                    assert_eq!(neutral, ui::border());
                } else {
                    assert_eq!(neutral.a, 0.14);
                }
                assert_eq!(edge_of(PanelBorders::Off, cx).a, 0.);
                assert_eq!(edge_of(PanelBorders::Theme, cx), ui::border_strong());
            });
        }
    }

    /// S7, S8: the shown tab and the current workspace are marked by their
    /// fill alone; the search shows a ring only with the keyboard.
    #[gpui_kit::test]
    fn flush_navigator_selection_is_neutral_and_focus_is_ringed(cx: &mut TestAppContext) {
        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            let space = super::super::Space::new("app".into(), std::env::temp_dir());
            let (workspace, mut cx) = drawn_workspace(cx, space, 1280., 1.);
            act(&workspace, &mut cx, |ws, window, cx| {
                ws.set_tab_layout(TabLayout::Vertical, cx);
                ws.open_workspace_tab(0, crate::shared::pane::PaneKind::Terminal, window, cx);
            });
            let petal = ui::petal();
            let marked = |cx: &mut VisualTestContext| {
                let side = cx.debug_bounds("tabs-slide-surface").unwrap();
                cx.update(|window, _| {
                    let scale = window.scale_factor();
                    window.painted_quads().into_iter().any(|quad| {
                        let width = quad.bounds.size.width.as_f32() / scale;
                        let left = quad.bounds.origin.x.as_f32() / scale;
                        left < f32::from(side.right())
                            && width <= 3.
                            && quad.background.as_solid() == Some(petal)
                    })
                })
            };
            assert_eq!(marked(&mut cx), !flush, "accent bar, flush {flush}");

            let ringed = |cx: &mut VisualTestContext| {
                cx.update(|window, _| {
                    let scale = window.scale_factor();
                    let quads = window.painted_quads();
                    quads.into_iter().any(|quad| {
                        quad.border_color == ui::accent()
                            && (quad.border_widths.top.as_f32() / scale - 2.).abs() < 0.1
                    })
                })
            };
            assert!(!ringed(&mut cx), "{flush}");
            act(&workspace, &mut cx, |ws, window, cx| {
                let search = ws.tab_search.read(cx).focus_handle(cx);
                search.focus(window, cx);
            });
            assert_eq!(ringed(&mut cx), flush, "{flush}");

            act(&workspace, &mut cx, |ws, _, cx| {
                ws.toggle_sidebar_compact(cx)
            });
            cx.executor().advance_clock(Duration::from_secs(1));
            act(&workspace, &mut cx, |_, _, cx| cx.notify());
            let tile = painted("compact-workspace-0", &mut cx);
            assert_eq!(
                tile.widths,
                if flush { [0.; 4] } else { [1.; 4] },
                "{flush}"
            );
        }
    }

    /// S10, S11: the charcoal navigator paints its own selected and hovered
    /// rows, and the lines drawn on it still show.
    #[gpui_kit::test]
    fn paper_dark_navigator_has_its_own_fills_and_edges(cx: &mut TestAppContext) {
        use crate::shared::themes;
        use gentle_core::contrast::{Rgb, ratio};

        let _theme = themes::palette_for_test(themes::builtin_palette_for_test("Paper Dark"));
        let hex = |c: u32| gpui_kit::Hsla::from(gpui_kit::rgb(c));
        let (selected, hovered) = (hex(0x505050), hex(0x454545));
        let space = super::super::Space::new("app".into(), std::env::temp_dir());
        let (workspace, mut cx) = drawn_workspace(cx, space, 1280., 1.);
        act(&workspace, &mut cx, |ws, window, cx| {
            ws.set_tab_layout(TabLayout::Vertical, cx);
            ws.open_workspace_tab(0, crate::shared::pane::PaneKind::Terminal, window, cx);
            ws.open_workspace_tab(0, crate::shared::pane::PaneKind::Terminal, window, cx);
        });
        let shows = |cx: &mut VisualTestContext, selector: &'static str| {
            let line = painted(selector, cx).line.expect(selector);
            let rgb = |c: gpui_kit::Hsla| {
                let c = gpui_kit::Rgba::from(c);
                Rgb([c.r, c.g, c.b].map(f64::from))
            };
            let found = ratio(rgb(line), rgb(hex(0x383838)));
            assert!(found > 1.3, "{selector}: {found:.2}");
        };
        assert_eq!(painted("sidebar-tab-0-1", &mut cx).fill, [selected]);
        assert_eq!(painted("sidebar-tab-0-0", &mut cx).fill, []);
        let idle = cx.debug_bounds("sidebar-tab-0-0").unwrap().center();
        cx.simulate_mouse_move(idle, None, Modifiers::none());
        act(&workspace, &mut cx, |_, _, cx| cx.notify());
        assert_eq!(painted("sidebar-tab-0-0", &mut cx).fill, [hovered]);
        shows(&mut cx, "sidebar-search");
        shows(&mut cx, "sidebar-add-agent");
        shows(&mut cx, "sidebar-add-terminal");

        act(&workspace, &mut cx, |ws, _, cx| {
            ws.toggle_sidebar_compact(cx)
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.simulate_mouse_move(gpui_kit::point(px(900.), px(300.)), None, Modifiers::none());
        act(&workspace, &mut cx, |_, _, cx| cx.notify());
        assert_eq!(painted("compact-workspace-0", &mut cx).fill, [selected]);
    }

    /// D1: until every machine says what it has, the sides are as saved.
    #[gpui_kit::test]
    fn the_sides_stay_while_it_is_not_known(cx: &mut TestAppContext) {
        let (workspace, mut cx) = home(cx, false);
        cx.update(|_, cx| {
            remote::load(None, None, false, cx);
            remote::set_this_machine(MachineState::Connecting, cx);
        });
        close_all(&workspace, &mut cx);
        assert_eq!(sides(&mut cx), (true, true));
        cx.update(|_, cx| remote::set_this_machine(MachineState::Refused("no".into()), cx));
        act(&workspace, &mut cx, |_, _, cx| cx.notify());
        assert_eq!(sides(&mut cx), (false, false));
    }

    /// S4, S9: the button shows and hides it, in the welcome and after, and
    /// what was chosen stays when the first session comes.
    #[gpui_kit::test]
    fn its_button_shows_and_hides_the_sidebar(cx: &mut TestAppContext) {
        for width in [720., 1280.] {
            for scale in [0.8, 1., 1.5] {
                let what = format!("{width} px at {scale}");
                let (workspace, mut cx) = home(cx, true);
                resize(&workspace, &mut cx, width, scale);
                for (shows, name, chosen) in [
                    (false, "Show the sidebar", TabsSidebar::Automatic),
                    (true, "Hide the sidebar", TabsSidebar::Shown),
                    (false, "Show the sidebar", TabsSidebar::Hidden),
                ] {
                    assert_eq!(sides(&mut cx), (shows, false), "{what}");
                    assert_eq!(nodes(TOGGLE, &mut cx)[0]["aria"]["label"], name, "{what}");
                    assert_eq!(kept(&workspace, &mut cx), chosen, "{what}");
                    let button = cx.debug_bounds(TOGGLE).expect(&what);
                    let actions = cx.debug_bounds("title-bar-actions").expect(&what);
                    assert!(button.left() >= px(0.), "{what}: {button:?}");
                    assert!(button.right() <= actions.left(), "{what}: {button:?}");
                    assert!(actions.right() <= px(width), "{what}: {actions:?}");
                    if chosen != TabsSidebar::Hidden {
                        click(TOGGLE, &workspace, &mut cx);
                    }
                }
                first_session(&workspace, &mut cx);
                assert_eq!(sides(&mut cx), (false, true), "{what}, hidden");
                click(TOGGLE, &workspace, &mut cx);
                assert_eq!(sides(&mut cx), (true, true), "{what}, shown");
                assert_eq!(kept(&workspace, &mut cx), TabsSidebar::Shown);
                close_all(&workspace, &mut cx);
                assert_eq!(sides(&mut cx), (true, false), "{what}, still shown");
            }
        }
    }

    /// D2: with horizontal tabs there is nothing to hide.
    #[gpui_kit::test]
    fn horizontal_tabs_have_no_button(cx: &mut TestAppContext) {
        let (workspace, mut cx) = home(cx, false);
        assert!(cx.debug_bounds(TOGGLE).is_some());
        act(&workspace, &mut cx, |ws, window, cx| {
            ws.set_tab_layout(TabLayout::Horizontal, cx);
            ws.toggle_tabs_sidebar(window, cx);
        });
        assert!(cx.debug_bounds(TOGGLE).is_none());
        assert!(!nodes("tab", &mut cx).is_empty(), "the strip stays");
        assert_eq!(kept(&workspace, &mut cx), TabsSidebar::Automatic);
    }

    /// The command of the palette does what the button does.
    #[gpui_kit::test]
    fn the_palette_shows_and_hides_it_too(cx: &mut TestAppContext) {
        let (workspace, mut cx) = home(cx, false);
        for chosen in [TabsSidebar::Hidden, TabsSidebar::Shown] {
            act(&workspace, &mut cx, |ws, window, cx| {
                ws.run_palette_action(PaletteAction::ToggleTabsSidebar, window, cx)
            });
            assert_eq!(kept(&workspace, &mut cx), chosen);
            assert_eq!(sides(&mut cx).0, chosen == TabsSidebar::Shown);
        }
    }

    /// It slides, by its button and by itself, and goes at once with reduced
    /// motion.
    #[gpui_kit::test]
    fn it_slides_unless_motion_is_reduced(cx: &mut TestAppContext) {
        for reduced in [false, true] {
            for by_itself in [false, true] {
                let (workspace, mut cx) = home(cx, false);
                let (now, later) = cx.update(|window, cx| {
                    cx.set_reduce_motion(reduced);
                    workspace.update(cx, |ws, cx| {
                        if by_itself {
                            ws.spaces.iter_mut().for_each(|space| space.tabs.clear());
                            ws.sync_welcomes(cx);
                        } else {
                            ws.toggle_tabs_sidebar(window, cx);
                        }
                        let now = Instant::now();
                        let shown = |at| ws.sidebar_geometry(Side::Tabs, 1280., at).1;
                        (shown(now), shown(now + Duration::from_secs(1)))
                    })
                });
                assert_eq!(now > 0., !reduced, "{now}, by itself {by_itself}");
                assert_eq!(later, 0., "by itself {by_itself}");
            }
        }
    }

    /// Choosing vertical tabs shows them, also when they were hidden before.
    #[gpui_kit::test]
    fn choosing_vertical_tabs_shows_them(cx: &mut TestAppContext) {
        let (workspace, mut cx) = home(cx, false);
        resize(&workspace, &mut cx, 1280., 1.);
        act(&workspace, &mut cx, |ws, window, cx| {
            ws.toggle_tabs_sidebar(window, cx);
            ws.set_tab_layout(TabLayout::Horizontal, cx);
            ws.set_tab_layout(TabLayout::Vertical, cx);
        });
        assert!(sides(&mut cx).0);
    }

    /// D2: what needs the sidebar shows it, wide open and at once.
    #[gpui_kit::test]
    fn what_needs_the_sidebar_shows_it(cx: &mut TestAppContext) {
        type Need = fn(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>);
        let needs: [(&str, Need); 2] = [
            ("bots", |ws, window, cx| {
                ws.reveal_bots("box".into(), window, cx)
            }),
            ("compact", |ws, _, cx| ws.toggle_sidebar_compact(cx)),
        ];
        for (what, need) in needs {
            let (workspace, mut cx) = home(cx, false);
            resize(&workspace, &mut cx, 1280., 1.);
            act(&workspace, &mut cx, |ws, window, cx| {
                ws.toggle_tabs_sidebar(window, cx)
            });
            assert!(!sides(&mut cx).0, "{what}");
            act(&workspace, &mut cx, need);
            assert!(sides(&mut cx).0, "{what}");
        }
    }

    /// S1, S9: the tools are one click away, by name and with the keys.
    #[gpui_kit::test]
    fn all_tools_opens_the_palette_from_the_welcome(cx: &mut TestAppContext) {
        for width in [720., 1280.] {
            for scale in [0.8, 1., 1.5] {
                let what = format!("{width} px at {scale}");
                let (workspace, mut cx) = home(cx, false);
                resize(&workspace, &mut cx, width, scale);
                assert!(cx.debug_bounds(ALL_TOOLS).is_none(), "{what}");
                assert_eq!(nodes("open-palette", &mut cx).len(), 1, "{what}");

                close_all(&workspace, &mut cx);
                if width / scale < 16. * super::NAMED_PALETTE {
                    // No room for the name: the icon stays.
                    assert_eq!(nodes("open-palette", &mut cx).len(), 1, "{what}");
                    assert!(nodes(ALL_TOOLS, &mut cx).is_empty(), "{what}");
                    continue;
                }
                assert!(nodes("open-palette", &mut cx).is_empty(), "{what}");
                let keys = cx.update(|_, cx| ui::action_keys(&OpenPalette, None, cx).unwrap());
                let name = nodes(ALL_TOOLS, &mut cx)[0]["aria"]["label"].clone();
                assert_eq!(name, format!("All tools {keys}"), "{what}");
                let button = cx.debug_bounds(ALL_TOOLS).unwrap();
                assert!(button.right() <= px(width), "{what}: {button:?}");
                click(ALL_TOOLS, &workspace, &mut cx);
                assert!(
                    workspace.read_with(&cx, |ws, _| {
                        matches!(ws.overlay, Some((Overlay::Palette(_), _)))
                    }),
                    "{what}"
                );
            }
        }
    }
}
