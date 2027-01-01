//! What a workflow tab asks of the window: its run's chat, which is a chat
//! like any other, split beside it, and the forms of its next steps.

use super::*;
use crate::features::remote::SessionRef;
use crate::features::workflows::{Next, Open, Prefill, RunChats, WorkflowsView, drafts};
use crate::shared::language;
use panes::WorkflowAt;

/// Whether the pane of `view` still shows the run `run`.
fn shows(view: &Entity<WorkflowsView>, run: &str, cx: &App) -> bool {
    view.read(cx).bound_run() == Some(run)
}

impl Workspace {
    /// The workflow in pane `beside` asks for something.
    pub(super) fn workflow_next(
        &mut self,
        beside: PaneId,
        view: &Entity<WorkflowsView>,
        next: &Next,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match next {
            Next::Chat(open) => self.run_chat(beside, view, open.clone(), window, cx),
            Next::Form(prefill) => self.open_prefilled(view, prefill.clone(), window, cx),
            Next::Find(run) => {
                self.find_run_chat(run, cx);
                if let Some(chat) = self.shown_run_chat(run, cx).map(|(_, chat)| chat) {
                    view.update(cx, |view, cx| view.chat_opened(&chat, window, cx));
                }
            }
            Next::Here => {
                self.reveal_pane(beside, window, cx);
                view.update(cx, |view, cx| view.edit_proposal(window, cx));
            }
        }
    }

    /// Link the chat of `run` from before the app started, when a pane that
    /// is built already has it.
    fn find_run_chat(&mut self, run: &(String, String), cx: &mut Context<Self>) {
        if cx.default_global::<RunChats>().0.contains_key(run) {
            return;
        }
        let link = [run.0.clone(), run.1.clone(), "chat".into()];
        if let Some(session) = drafts::get(&link, cx)
            && let Some(pane) = self.remote_session_pane(&run.0, &session, cx)
            && let Some(chat) = &self.panes[&pane].session
        {
            let held = chat.downgrade();
            cx.default_global::<RunChats>().0.insert(run.clone(), held);
        }
    }

    /// The chat of `run`, while a pane still shows it.
    fn shown_run_chat(
        &self,
        run: &(String, String),
        cx: &mut App,
    ) -> Option<(PaneId, Entity<SessionView>)> {
        let held = cx.default_global::<RunChats>().0.get(run).cloned();
        let chat = held?.upgrade()?;
        let mut panes = self.panes.iter();
        let (pane, _) = panes.find(|(_, pane)| pane.session.as_ref() == Some(&chat))?;
        Some((*pane, chat))
    }

    /// Go to the run's chat and give it what is asked, or open one.
    fn run_chat(
        &mut self,
        beside: PaneId,
        view: &Entity<WorkflowsView>,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Not known here: perhaps from before the app started.
        let before = !cx.default_global::<RunChats>().0.contains_key(&open.run);
        let link = [open.run.0.clone(), open.run.1.clone(), "chat".into()];
        let link = before.then(|| drafts::get(&link, cx)).flatten();
        if before && open.run.0.is_empty() {
            self.build_chat_tab(&open.run.1, window, cx);
        } else {
            self.find_run_chat(&open.run, cx);
        }
        if let Some((pane, chat)) = self.shown_run_chat(&open.run, cx) {
            self.reveal_pane(pane, window, cx);
            let taken = chat.update(cx, |chat, cx| {
                chat.add_to_next(open.added, cx);
                match open.say {
                    Some(words) => chat.take_request(words, window, cx),
                    None => true,
                }
            });
            if !taken {
                let why = language::text(cx, "workflows.next.busy");
                view.update(cx, |view, cx| view.chat_failed(why, cx));
                return;
            }
            self.keep_chat(Some(view), open.run, &chat, open.draft, window, cx);
            return;
        }
        // Nothing to go to: its input comes back.
        if open.say.is_none() && open.draft.is_none() && !open.start {
            cx.default_global::<RunChats>().0.remove(&open.run);
            view.update(cx, |_, cx| cx.notify());
            return;
        }
        let machine = open.run.0.clone();
        // A session its machine still lists goes on.
        let link = link.filter(|id| {
            let remote = crate::features::remote::get(cx);
            let mut there = remote.iter().flat_map(|remote| remote.machines());
            let there = there.find(|m| m.saved.fingerprint == machine);
            there.is_some_and(|m| m.sessions.iter().any(|s| s.id == *id))
        });
        // Told of the run, then what is asked, before the agent is up.
        let (first, added) = (open.say, open.added);
        let begin = move |chat: &Entity<SessionView>, cx: &mut Context<Self>| {
            chat.update(cx, |chat, cx| {
                chat.add_to_next(added, cx);
                if let Some(first) = first {
                    chat.set_first_request(first);
                }
            });
        };
        if machine.is_empty() {
            let folder = PathBuf::from(&open.folder);
            if !folder.is_dir() {
                let why = language::text(cx, "workflows.next.missingFolder");
                view.update(cx, |view, cx| view.chat_failed(why, cx));
                return;
            }
            let pane = self.new_agent_pane(folder, None, None, true, window, cx);
            let Some(chat) = self.panes.get(&pane).and_then(|p| p.session.clone()) else {
                return;
            };
            begin(&chat, cx);
            self.put_beside(beside, pane, window, cx);
            self.keep_chat(Some(view), open.run, &chat, open.draft, window, cx);
            return;
        }
        let started = match link {
            Some(session) => {
                let (answer, started) = async_channel::bounded(1);
                _ = answer.try_send(Ok(session));
                Ok(started)
            }
            None => crate::features::remote::open_chat(&machine, &open.folder, cx),
        };
        let started = match started {
            Ok(started) => started,
            Err(key) => {
                let why = language::text(cx, key);
                view.update(cx, |view, cx| view.chat_failed(why, cx));
                return;
            }
        };
        let view = view.downgrade();
        let run_id = open.run.1.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = started.recv().await;
            _ = this.update_in(cx, |this, window, cx| {
                let session = match answer {
                    Ok(Ok(session)) => session,
                    failed => {
                        let why = match failed {
                            Ok(Err(why)) => gentle_core::workflows::literal(&why),
                            _ => language::text(cx, "workflows.next.notConnected"),
                        };
                        _ = view.update(cx, |view, cx| {
                            if view.bound_run() == Some(run_id.as_str()) {
                                view.chat_failed(why, cx);
                            }
                        });
                        return;
                    }
                };
                let at = SessionRef {
                    machine_name: crate::features::remote::machine_name(&machine, cx),
                    machine,
                    title: session.clone(),
                    session,
                };
                let root = this.root();
                let chat = cx.new(|cx| SessionView::new_remote(root.clone(), at, window, cx));
                begin(&chat, cx);
                let pane = this.agent_pane(chat.clone(), root, None, window, cx);
                this.put_beside(beside, pane, window, cx);
                chat.update(cx, |chat, cx| chat.ensure_started(window, cx));
                let view = view.upgrade();
                this.keep_chat(view.as_ref(), open.run, &chat, open.draft, window, cx);
            });
        })
        .detach();
    }

    /// Build the saved tab that has the chat of this computer's `run`.
    fn build_chat_tab(&mut self, run: &str, window: &mut Window, cx: &mut Context<Self>) {
        let its = |tab: &Tab| {
            let leaves = tab.state.unbuilt().map(|tab| tab.layout.leaves());
            let mut leaves = leaves.unwrap_or_default().into_iter();
            leaves.any(|p| p.kind == PaneKind::Agent && p.run.as_deref() == Some(run))
        };
        let mut spaces = self.spaces.iter().enumerate();
        let found = spaces.find_map(|(i, space)| Some((i, space.tabs.iter().position(its)?)));
        if let Some((space, tab)) = found {
            self.ensure_tab_built(space, tab, window, cx);
        }
    }

    /// Remember `chat` as the run's, and tell its tab.
    fn keep_chat(
        &mut self,
        view: Option<&Entity<WorkflowsView>>,
        run: (String, String),
        chat: &Entity<SessionView>,
        draft: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = draft {
            chat.update(cx, |chat, cx| chat.add_draft(&draft, window, cx));
        }
        if let Some(at) = chat.read(cx).remote_session().cloned() {
            let link = [run.0.clone(), run.1.clone(), "chat".into()];
            drafts::set(link, &at.session, cx);
        }
        let run_id = run.1.clone();
        let chats = cx.default_global::<RunChats>();
        chats.0.insert(run, chat.downgrade());
        // Its tab may have been closed while the chat opened, or gone to
        // another run.
        if let Some(view) = view.filter(|view| shows(view, &run_id, cx)) {
            view.update(cx, |view, cx| view.chat_opened(chat, window, cx));
        }
    }

    /// Split the new pane beside `beside` in its tab, wherever that is; a tab
    /// of its own when there is no room or `beside` was closed.
    pub(super) fn put_beside(
        &mut self,
        beside: PaneId,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let axis = SplitAxis::Horizontal;
        let Some((space, tab)) = self.pane_location(beside) else {
            self.push_pane_tab(pane, window, cx);
            return;
        };
        if space == self.current && tab == self.spaces[space].active {
            let room = self
                .pane_sizes(window)
                .into_iter()
                .find(|(id, ..)| *id == beside)
                .is_none_or(|(_, w, h)| fits_split(axis, w, h));
            match room {
                true => self.split_built_pane(beside, pane, axis, false, window, cx),
                false => self.push_pane_tab(pane, window, cx),
            }
            return;
        }
        // The person went elsewhere while it opened: nothing takes the focus.
        if let Some(tree) = self.spaces[space].tabs[tab].state.built_tree_mut() {
            tree.insert(&beside, pane, axis, false);
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// The form of a next step, in its own tab on the run's machine. It starts
    /// nothing.
    fn open_prefilled(
        &mut self,
        from: &Entity<WorkflowsView>,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = match &prefill {
            Prefill::Review { folder, .. } | Prefill::Build { folder, .. } => folder.clone(),
        };
        let (at, root) = match from.read(cx).machine() {
            Some(machine) => (
                WorkflowAt::Machine {
                    id: machine.to_owned(),
                    repository: folder,
                },
                self.root(),
            ),
            None => (WorkflowAt::Here, PathBuf::from(folder)),
        };
        let pane = self.new_workflow_pane(root, at, None, None, false, window, cx);
        let view = self.panes.get(&pane).and_then(|p| p.workflow_view());
        if let Some(view) = view {
            view.update(cx, |view, cx| view.prefill(prefill, cx));
        }
        self.push_pane_tab(pane, window, cx);
        self.schedule_save(cx);
        cx.notify();
    }
}
