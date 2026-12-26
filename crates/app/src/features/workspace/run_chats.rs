//! What a workflow tab asks of the window: its run's chat, which is a chat
//! like any other, split beside it, and the forms of its next steps.

use super::*;
use crate::features::remote::SessionRef;
use crate::features::workflows::{Next, Open, Prefill, RunChats, WorkflowsView, drafts};
use crate::shared::language;
use gentle_core::workflows::next::opening_message;
use panes::WorkflowAt;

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
        }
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
        } else if let Some(session) = &link
            && let Some(pane) = self.remote_session_pane(&open.run.0, session, cx)
            && let Some(chat) = &self.panes[&pane].session
        {
            let chats = cx.default_global::<RunChats>();
            let held = (chat.downgrade(), false);
            chats.0.insert(open.run.clone(), held);
        }
        let held = cx.default_global::<RunChats>().0.get(&open.run).cloned();
        let told = held.as_ref().is_some_and(|(_, told)| *told);
        // Its chat only while a pane still shows it.
        let shown = held.and_then(|(chat, _)| chat.upgrade()).and_then(|chat| {
            let pane = self.panes.iter();
            let mut pane = pane.filter(|(_, pane)| pane.session.as_ref() == Some(&chat));
            pane.next().map(|(id, _)| (*id, chat))
        });
        if let Some((pane, chat)) = shown {
            self.reveal_pane(pane, window, cx);
            if let Some((words, message)) = open.say {
                let said = match told {
                    true => opening_message(&words, &[]),
                    false => message,
                };
                if !chat.update(cx, |chat, cx| chat.take_request(said, window, cx)) {
                    let why = language::text(cx, "workflows.next.busy");
                    view.update(cx, |view, cx| view.chat_failed(why, cx));
                    return;
                }
                if let Some(held) = cx.default_global::<RunChats>().0.get_mut(&open.run) {
                    held.1 = true;
                }
            }
            self.keep_chat(Some(view), open.run, &chat, open.draft, window, cx);
            return;
        }
        // Nothing to go to: its input comes back.
        if open.say.is_none() && open.draft.is_none() {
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
        let first = open.say.map(|(_, message)| message);
        if machine.is_empty() {
            let folder = PathBuf::from(&open.folder);
            if !folder.is_dir() {
                let why = language::text(cx, "workflows.next.missingFolder");
                view.update(cx, |view, cx| view.chat_failed(why, cx));
                return;
            }
            let pane = self.new_agent_pane(folder, first, None, true, window, cx);
            let Some(chat) = self.panes.get(&pane).and_then(|p| p.session.clone()) else {
                return;
            };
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
                        _ = view.update(cx, |view, cx| view.chat_failed(why, cx));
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
                if let Some(first) = first {
                    chat.update(cx, |chat, _| chat.set_first_request(first));
                }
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
        let chats = cx.default_global::<RunChats>();
        let held = chats.0.entry(run).or_insert((chat.downgrade(), true));
        held.0 = chat.downgrade();
        // Its tab may have been closed while the chat opened.
        if let Some(view) = view {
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
