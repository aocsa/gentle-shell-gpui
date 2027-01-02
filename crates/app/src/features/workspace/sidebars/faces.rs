//! A flush theme's agent faces in the left navigator, in place of the kind
//! icon of an agent session.

use std::path::{Path, PathBuf};

use gentle_core::agent_face::AgentFace;

use super::*;
use crate::shared::assets::face_asset;

impl Workspace {
    /// The face of pane `leaf` of tab `id` in workspace `space`, for an agent
    /// session in a flush theme; `None` keeps the kind's icon.
    pub(super) fn agent_face(
        &self,
        space: usize,
        id: usize,
        leaf: usize,
        kind: PaneKind,
        cx: &App,
    ) -> Option<AgentFace> {
        if !ui::flush_panels() || kind != PaneKind::Agent {
            return None;
        }
        // Every tab is stamped before it is drawn; only one saved before
        // stamps existed has none and goes by its session file.
        let opened = self.tab_stamps(id).opened;
        let session = (opened == 0)
            .then(|| self.leaf_session(space, id, leaf, cx))
            .flatten();
        Some(AgentFace::for_tab(opened, session.as_deref(), leaf))
    }

    fn leaf_session(&self, space: usize, id: usize, leaf: usize, cx: &App) -> Option<PathBuf> {
        let tab = self.spaces.get(space)?.tabs.iter().find(|t| t.id == id)?;
        match &tab.state {
            TabState::Built { tree, .. } => {
                let pane = self.panes.get(tree.leaves().get(leaf)?)?;
                pane.session.as_ref()?.read(cx).session_file()
            }
            TabState::Unbuilt(saved) => saved.layout.leaf(leaf)?.session.clone(),
        }
    }

    /// The place, among the tab's panes, of the one its row speaks for: the
    /// focused one.
    pub(super) fn focused_leaf(&self, tab: &TabEntry) -> usize {
        match &self.spaces[tab.space].tabs[tab.index].state {
            TabState::Built { tree, focused, .. } => {
                let mut leaves = tree.leaves().into_iter();
                leaves.position(|pane| pane == *focused).unwrap_or(0)
            }
            TabState::Unbuilt(saved) => saved.focused.min(saved.layout.len().saturating_sub(1)),
        }
    }
}

/// The face of a session with no tab of its own, another machine's, in a
/// flush theme: by its id, as a tab saved before stamps goes by its file.
pub(super) fn session_face(session: &str) -> Option<AgentFace> {
    ui::flush_panels().then(|| AgentFace::for_tab(0, Some(Path::new(session)), 0))
}

/// `face` in its own colors: an image, as an icon's one-color mask would lose
/// the eyes. Decorative; the row's title names the session.
pub(super) fn face_image(face: AgentFace, selector: String) -> AnyElement {
    img(face_asset(face))
        .flex_none()
        .size(rems(1.))
        .debug_selector(move || format!("{selector}-{face:?}"))
        .into_any_element()
}

/// What only the kind icon's red and faint tones said on a rail tile, once a
/// face takes its place: a failure's outline, a sleeping session's moon.
pub(super) fn rail_signals(
    stem: &str,
    failed: bool,
    asleep: bool,
    selected: bool,
) -> impl Iterator<Item = Div> {
    let failed = failed.then(|| {
        let selector = format!("compact-failed-{stem}");
        div()
            .absolute()
            .inset_0()
            .rounded(rems(6. / 16.))
            .border_1()
            .border_color(ui::danger())
            .debug_selector(move || selector)
    });
    let asleep = asleep.then(|| {
        let selector = format!("compact-asleep-{stem}");
        div()
            .absolute()
            .bottom(px(-1.))
            .right(px(-1.))
            .debug_selector(move || selector)
            .child(
                Icon::new(IconName::Moon)
                    .size(rems(9. / 16.))
                    .text_color(ui::sidebar_faint(selected)),
            )
    });
    failed.into_iter().chain(asleep)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gentle_core::agent_face::AgentFace;
    use gentle_core::workspaces::TabStamps;
    use gpui_kit::{Entity, TestAppContext, VisualTestContext, px};

    use super::super::super::command_center::tests::{act, change_saved, saved_agent};
    use super::super::super::render::tests::drawn_workspace;
    use super::super::super::{PaneKind, Space, Tab, TabLayout, TabState, Workspace};
    use crate::shared::pane::{PaneTree, SplitAxis};
    use crate::shared::ui;

    fn sel(selector: String) -> &'static str {
        Box::leak(selector.into_boxed_str())
    }

    /// The faces drawn under `stem`.
    fn faces(cx: &mut VisualTestContext, stem: &str) -> Vec<AgentFace> {
        AgentFace::ALL
            .into_iter()
            .filter(|face| cx.debug_bounds(sel(format!("{stem}-{face:?}"))).is_some())
            .collect()
    }

    fn terminal(id: usize) -> Tab {
        let mut tab = saved_agent(id);
        if let TabState::Unbuilt(saved) = &mut tab.state
            && let PaneTree::Leaf(pane) = &mut saved.layout
        {
            pane.kind = PaneKind::Terminal;
        }
        tab
    }

    /// A split tab: an agent, a terminal and another agent.
    fn split(id: usize) -> Tab {
        let mut tab = saved_agent(id);
        if let TabState::Unbuilt(saved) = &mut tab.state {
            let agent = saved.layout.clone();
            let TabState::Unbuilt(other) = terminal(0).state else {
                unreachable!()
            };
            saved.layout = PaneTree::Split {
                axis: SplitAxis::Horizontal,
                ratio: 0.5,
                first: Box::new(agent.clone()),
                second: Box::new(PaneTree::Split {
                    axis: SplitAxis::Vertical,
                    ratio: 0.5,
                    first: Box::new(other.layout),
                    second: Box::new(agent),
                }),
            };
        }
        tab
    }

    /// The vertical navigator over one workspace holding `tabs`, opened at
    /// `stamps`.
    fn navigator(
        cx: &mut TestAppContext,
        tabs: Vec<Tab>,
        stamps: &[(usize, u64)],
        scale: f32,
    ) -> (Entity<Workspace>, VisualTestContext) {
        let mut space = Space::new("pomodoro".into(), std::env::temp_dir());
        space.sidebar_expanded = true;
        space.tabs = tabs;
        let (workspace, mut cx) = drawn_workspace(cx, space, 1280., scale);
        // The interface size, as the person's choice sets it.
        cx.update(|_, cx| gpui_kit::component::Theme::global_mut(cx).font_size = px(16. * scale));
        act(&workspace, &mut cx, |ws, _, cx| {
            ws.set_tab_layout(TabLayout::Vertical, cx);
            for &(id, opened) in stamps {
                ws.restore_tab_stamps(id, TabStamps { opened, active: 0 });
            }
        });
        (workspace, cx)
    }

    fn compact(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        act(workspace, cx, |ws, _, cx| ws.toggle_sidebar_compact(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        act(workspace, cx, |_, _, cx| cx.notify());
    }

    /// S9: a flush theme names each agent session with its face, in the rows,
    /// the panes of a split tab and the rail; terminals keep their icon, and
    /// the other themes draw no face at all.
    #[gpui_kit::test]
    fn only_a_flush_theme_draws_faces_and_only_for_agents(cx: &mut TestAppContext) {
        for (flush, scale) in [(true, 1.), (true, 1.5), (false, 1.)] {
            let _flush = ui::flush_for_test(flush);
            let what = format!("flush {flush} at {scale}");
            let tabs = vec![saved_agent(11), terminal(12), split(13)];
            let stamps = [(11, 100), (12, 200), (13, 300)];
            let (workspace, mut cx) = navigator(cx, tabs, &stamps, scale);
            let expected = |opened, pane| {
                if flush {
                    vec![AgentFace::for_tab(opened, None, pane)]
                } else {
                    Vec::new()
                }
            };
            for rail in [false, true] {
                if rail {
                    compact(&workspace, &mut cx);
                }
                let what = format!("{what}, rail {rail}");
                assert_eq!(faces(&mut cx, "agent-face-11"), expected(100, 0), "{what}");
                assert_eq!(faces(&mut cx, "agent-face-12"), [], "{what}");
                assert_eq!(
                    faces(&mut cx, "agent-face-13-pane-0"),
                    expected(300, 0),
                    "{what}"
                );
                assert_eq!(faces(&mut cx, "agent-face-13-pane-1"), [], "{what}");
                assert_eq!(
                    faces(&mut cx, "agent-face-13-pane-2"),
                    expected(300, 2),
                    "{what}"
                );
                if flush {
                    let face = AgentFace::for_tab(100, None, 0);
                    let found = cx
                        .debug_bounds(sel(format!("agent-face-11-{face:?}")))
                        .unwrap();
                    for side in [found.size.width, found.size.height] {
                        assert!((side - px(16. * scale)).abs() < px(1.), "{what}: {found:?}");
                    }
                }
            }
        }
    }

    /// S9: renaming, reordering, pinning and restarting keep each face; a
    /// new tab is stamped before it is drawn; one saved before stamps goes by
    /// its session file.
    #[gpui_kit::test]
    fn a_face_survives_rename_reorder_and_restart(app: &mut TestAppContext) {
        let _flush = ui::flush_for_test(true);
        let session = PathBuf::from("/s/2026-08-01_abc.jsonl");
        let (workspace, mut cx) = navigator(
            app,
            vec![saved_agent(11), saved_agent(12), saved_agent(13)],
            &[(11, 100), (12, 103), (13, 0)],
            1.,
        );
        act(&workspace, &mut cx, |ws, _, cx| {
            change_saved(ws, 13, |pane| pane.session = Some(session.clone()));
            cx.notify();
        });
        let all = |cx: &mut VisualTestContext, ids: [usize; 3]| {
            ids.map(|id| faces(cx, &format!("agent-face-{id}")))
        };
        let before = all(&mut cx, [11, 12, 13]);
        assert_eq!(before[2], [AgentFace::for_tab(0, Some(&session), 0)]);
        assert!(before.iter().all(|face| face.len() == 1), "{before:?}");

        act(&workspace, &mut cx, |ws, _, cx| {
            change_saved(ws, 11, |pane| pane.title = Some("Renamed".into()));
            ws.spaces[0].tabs.reverse();
            ws.spaces[0].tabs[0].pinned = true;
            cx.notify();
        });
        assert_eq!(all(&mut cx, [11, 12, 13]), before);

        // A restart: the same saved tabs and stamps under new ids.
        let saved = workspace.read_with(&cx, |ws, cx| ws.snapshot(cx));
        let tabs = saved.workspaces[0].tabs.clone();
        assert_eq!(tabs.len(), 3);
        let restored = tabs
            .iter()
            .zip([23, 22, 21])
            .map(|(saved, id)| Tab {
                id,
                pinned: saved.pinned,
                state: TabState::Unbuilt(saved.clone()),
            })
            .collect();
        let stamps: Vec<_> = tabs
            .iter()
            .zip([23, 22, 21])
            .map(|(saved, id)| (id, saved.stamps.opened))
            .collect();
        let (restarted, mut cx) = navigator(app, restored, &stamps, 1.);
        assert_eq!(all(&mut cx, [21, 22, 23]), before);

        act(&restarted, &mut cx, |ws, _, cx| {
            ws.spaces[0].tabs.push(saved_agent(99));
            cx.notify();
        });
        let opened = restarted.read_with(&cx, |ws, _| ws.tab_stamps(99).opened);
        assert_ne!(opened, 0);
        assert_eq!(
            faces(&mut cx, "agent-face-99"),
            [AgentFace::for_tab(opened, None, 0)]
        );
    }

    /// S9: the kind icon's red and faint tones have a signal of their own in
    /// the rail once a face takes the icon's place.
    #[cfg(unix)]
    #[gpui_kit::test]
    fn the_rail_keeps_failed_and_asleep_signals_beside_faces(cx: &mut TestAppContext) {
        use super::super::super::all_sessions::tests::{listed, serve};
        use pi_rpc::remote::relay::{Activity, SessionInfo};

        for flush in [true, false] {
            let _flush = ui::flush_for_test(flush);
            let tabs = vec![saved_agent(11), saved_agent(12), saved_agent(13)];
            let (workspace, mut cx) = navigator(cx, tabs, &[(11, 100), (12, 101), (13, 102)], 1.);
            let sessions = vec![
                listed("bad", Activity::Error, None),
                SessionInfo {
                    hibernated: true,
                    ..listed("zz", Activity::Idle, None)
                },
                listed("ok", Activity::Idle, None),
            ];
            let _served = serve(sessions, Vec::new(), &mut cx);
            act(&workspace, &mut cx, |ws, _, cx| {
                for (id, served) in [(11, "bad"), (12, "zz"), (13, "ok")] {
                    change_saved(ws, id, |pane| pane.served = Some(served.into()));
                }
                cx.notify();
            });
            compact(&workspace, &mut cx);
            let entries = workspace.read_with(&cx, |ws, cx| {
                let entries = ws.sidebar_tabs(0, cx);
                entries
                    .iter()
                    .map(|tab| (tab.failed, tab.asleep))
                    .collect::<Vec<_>>()
            });
            assert!(entries.contains(&(true, false)), "{entries:?}");
            assert!(entries.contains(&(false, true)), "{entries:?}");
            for (id, failed, asleep) in [(11, true, false), (12, false, true), (13, false, false)] {
                let mut drawn = |selector: String| cx.debug_bounds(sel(selector)).is_some();
                assert_eq!(
                    drawn(format!("compact-failed-{id}")),
                    flush && failed,
                    "{id}, flush {flush}"
                );
                assert_eq!(
                    drawn(format!("compact-asleep-{id}")),
                    flush && asleep,
                    "{id}, flush {flush}"
                );
            }
        }
    }

    /// S9: a failed pane of a split tab is marked in the rail too.
    #[cfg(unix)]
    #[gpui_kit::test]
    fn a_failed_pane_of_a_split_tab_is_marked_in_the_rail(cx: &mut TestAppContext) {
        use super::super::super::all_sessions::tests::{listed, serve};
        use super::super::super::command_center::tests::launched;
        use pi_rpc::remote::relay::Activity;

        let _flush = ui::flush_for_test(true);
        let (workspace, mut cx, _) = launched(cx);
        let _served = serve(
            vec![listed("bad", Activity::Error, None)],
            Vec::new(),
            &mut cx,
        );
        let failed = act(&workspace, &mut cx, |ws, window, cx| {
            ws.set_tab_layout(TabLayout::Vertical, cx);
            let mut tab = saved_agent(11);
            if let TabState::Unbuilt(saved) = &mut tab.state {
                let agent = saved.layout.clone();
                let mut bad = agent.clone();
                if let PaneTree::Leaf(pane) = &mut bad {
                    pane.served = Some("bad".into());
                }
                saved.layout = PaneTree::Split {
                    axis: SplitAxis::Horizontal,
                    ratio: 0.5,
                    first: Box::new(agent),
                    second: Box::new(bad),
                };
            }
            ws.spaces[0].tabs = vec![tab];
            ws.spaces[0].active = 0;
            ws.switch_workspace(0, window, cx);
            *ws.spaces[0].tabs[0].leaves().last().unwrap()
        });
        assert!(workspace.read_with(&cx, |ws, cx| ws.pane_failed(failed, cx)));
        compact(&workspace, &mut cx);
        for (leaf, marked) in [(0, false), (1, true)] {
            let selector = sel(format!("compact-failed-11-pane-{leaf}"));
            assert_eq!(cx.debug_bounds(selector).is_some(), marked, "{leaf}");
        }
    }

    /// S9: a flush sidebar names a workspace with two letters and draws its
    /// line icons at one 16 px size; the other themes keep theirs.
    #[gpui_kit::test]
    fn a_flush_sidebar_has_two_letter_marks_and_one_icon_size(cx: &mut TestAppContext) {
        for (flush, scale) in [(true, 1.), (true, 1.5), (false, 1.)] {
            let _flush = ui::flush_for_test(flush);
            let what = format!("flush {flush} at {scale}");
            let (_workspace, mut cx) = navigator(cx, vec![saved_agent(11)], &[(11, 100)], scale);
            assert_eq!(
                cx.debug_bounds("sidebar-mark-Po").is_some(),
                flush,
                "{what}"
            );
            for icon in [
                "nav-icon-search",
                "nav-icon-compact",
                "nav-icon-command-center",
            ] {
                let found = cx.debug_bounds(icon);
                assert_eq!(found.is_some(), flush, "{what}: {icon}");
                if let Some(found) = found {
                    for side in [found.size.width, found.size.height] {
                        let off = (side - px(16. * scale)).abs();
                        assert!(off < px(1.), "{what}: {icon} {found:?}");
                    }
                }
            }
        }
    }
}
