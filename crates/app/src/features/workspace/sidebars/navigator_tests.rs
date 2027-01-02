//! The rows of the left navigator beyond a workspace's tabs, on a theme with
//! its own selected and hovered fills for that side.

use gentle_core::agent_face::AgentFace;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use pi_rpc::remote::relay::Activity;

use super::super::all_sessions::tests::{Served, listed, serve};
use super::super::command_center::tests::act;
use super::super::render::tests::drawn_workspace;
use super::super::{Space, TabLayout, Workspace};
use crate::shared::themes;
use crate::shared::ui::{self, painted};

fn sel(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

/// A vertical navigator on Paper Dark beside the machine `box`, which runs
/// one session.
fn navigator(cx: &mut TestAppContext) -> (Entity<Workspace>, VisualTestContext, Served) {
    let space = Space::new("app".into(), std::env::temp_dir());
    let (workspace, mut cx) = drawn_workspace(cx, space, 1280., 1.);
    let there = vec![listed("there", Activity::Idle, None)];
    let served = serve(Vec::new(), there, &mut cx);
    act(&workspace, &mut cx, |ws, _, cx| {
        ws.set_tab_layout(TabLayout::Vertical, cx)
    });
    (workspace, cx, served)
}

fn fills(cx: &mut VisualTestContext, selector: &'static str) -> Vec<gpui_kit::Hsla> {
    painted(selector, cx).fill
}

fn hover(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    act(workspace, cx, |_, _, cx| cx.notify());
}

fn away(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(900.), px(300.)), None, Modifiers::none());
    act(workspace, cx, |_, _, cx| cx.notify());
}

/// S10, S11: a machine, one of its sessions, a project group and the Command
/// center take the sidebar's fills, not the panes' darker ones.
#[gpui_kit::test]
fn the_other_navigator_rows_take_the_sidebar_fills(cx: &mut TestAppContext) {
    let _theme = themes::palette_for_test(themes::builtin_palette_for_test("Paper Dark"));
    let (workspace, mut cx, _served) = navigator(cx);
    act(&workspace, &mut cx, |ws, _, cx| {
        ws.assign_workspace_to_group(0, "P", cx)
    });
    let (selected, hovered) = (ui::sidebar_selected(), ui::sidebar_hover());
    assert_ne!(selected, ui::raised());
    for row in [
        "sidebar-machine-0",
        "sidebar-remote-session-0-loose-0",
        "sidebar-group-P",
        "command-center-entry",
    ] {
        hover(&workspace, &mut cx, row);
        assert_eq!(fills(&mut cx, row), [hovered], "{row} hovered");
    }
    away(&workspace, &mut cx);

    // The folded group stands for the current workspace inside it.
    act(&workspace, &mut cx, |ws, _, cx| {
        ws.toggle_sidebar_project("P", cx)
    });
    assert_eq!(fills(&mut cx, "sidebar-group-P"), [selected]);

    let machine = cx.debug_bounds("sidebar-machine-0").unwrap().center();
    cx.simulate_click(machine, Modifiers::none());
    away(&workspace, &mut cx);
    assert_eq!(fills(&mut cx, "sidebar-machine-0"), [selected]);

    act(&workspace, &mut cx, |ws, window, cx| {
        ws.show_command_center(window, cx)
    });
    away(&workspace, &mut cx);
    assert_eq!(fills(&mut cx, "command-center-entry"), [selected]);
}

/// S9: another machine's session wears a face too, by its id.
#[gpui_kit::test]
fn a_session_of_another_machine_has_a_face_in_a_flush_theme(cx: &mut TestAppContext) {
    for flush in [true, false] {
        let _flush = ui::flush_for_test(flush);
        let (_workspace, mut cx, _served) = navigator(cx);
        let found: Vec<_> = AgentFace::ALL
            .into_iter()
            .filter(|face| {
                let selector = sel(format!("agent-face-session-there-{face:?}"));
                cx.debug_bounds(selector).is_some()
            })
            .collect();
        let face = AgentFace::for_tab(0, Some(std::path::Path::new("there")), 0);
        let expected = if flush { vec![face] } else { Vec::new() };
        assert_eq!(found, expected, "flush {flush}");
    }
}
