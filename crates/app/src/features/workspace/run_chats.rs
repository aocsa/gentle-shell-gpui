//! What a workflow tab asks of the window: its run's chat, which is a chat
//! like any other, split beside it, and the forms of its next steps.

use super::*;
use crate::features::remote::SessionRef;
use crate::features::workflows::{Next, Open, Prefill, RunChat, RunChats, WorkflowsView};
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
        let held = cx
            .try_global::<RunChats>()
            .and_then(|chats| chats.0.get(&open.run))
            .and_then(|chat| Some((chat.session.upgrade()?, chat.first.clone())));
        // Its chat only while a pane still shows it.
        let shown = held.and_then(|(chat, first)| {
            let pane = self.panes.iter();
            let mut pane = pane.filter(|(_, pane)| pane.session.as_ref() == Some(&chat));
            pane.next().map(|(id, _)| (*id, chat, first))
        });
        if let Some((pane, chat, mut first)) = shown {
            self.reveal_pane(pane, window, cx);
            if let Some((words, message)) = open.say {
                // One that never got its first message gets this one instead:
                // the run's facts go once.
                let unsent = first.is_some() && chat.read(cx).pending_request() == first.as_deref();
                let said = match unsent {
                    true => message,
                    false => opening_message(&words, &[]),
                };
                first = unsent.then(|| said.clone());
                if !chat.update(cx, |chat, cx| chat.take_request(said, window, cx)) {
                    let why = language::text(cx, "workflows.next.busy");
                    view.update(cx, |view, cx| view.chat_failed(why, cx));
                    return;
                }
            }
            self.keep_chat(Some(view), open.run, &chat, first, open.draft, window, cx);
            return;
        }
        // Nothing to go to: its input comes back.
        if open.say.is_none() && open.draft.is_none() {
            cx.default_global::<RunChats>().0.remove(&open.run);
            view.update(cx, |_, cx| cx.notify());
            return;
        }
        let first = open.say.map(|(_, message)| message);
        let machine = open.run.0.clone();
        if machine.is_empty() {
            let folder = PathBuf::from(&open.folder);
            if !folder.is_dir() {
                let why = language::text(cx, "workflows.next.missingFolder");
                view.update(cx, |view, cx| view.chat_failed(why, cx));
                return;
            }
            let pane = self.new_agent_pane(folder, first.clone(), None, true, window, cx);
            let Some(chat) = self.panes.get(&pane).and_then(|p| p.session.clone()) else {
                return;
            };
            self.put_beside(beside, pane, window, cx);
            self.keep_chat(Some(view), open.run, &chat, first, open.draft, window, cx);
            return;
        }
        let started = match crate::features::remote::open_chat(&machine, &open.folder, cx) {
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
                if let Some(first) = first.clone() {
                    chat.update(cx, |chat, _| chat.set_first_request(first));
                }
                let pane = this.agent_pane(chat.clone(), root, None, window, cx);
                this.put_beside(beside, pane, window, cx);
                chat.update(cx, |chat, cx| chat.ensure_started(window, cx));
                let view = view.upgrade();
                this.keep_chat(
                    view.as_ref(),
                    open.run,
                    &chat,
                    first,
                    open.draft,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    /// Remember `chat` as the run's, and tell its tab.
    #[allow(clippy::too_many_arguments)]
    fn keep_chat(
        &mut self,
        view: Option<&Entity<WorkflowsView>>,
        run: (String, String),
        chat: &Entity<SessionView>,
        first: Option<String>,
        draft: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = draft {
            chat.update(cx, |chat, cx| chat.add_draft(&draft, window, cx));
        }
        let held = RunChat {
            session: chat.downgrade(),
            first,
        };
        cx.default_global::<RunChats>().0.insert(run, held);
        // Its tab may have been closed while the chat opened.
        if let Some(view) = view {
            view.update(cx, |view, cx| view.chat_opened(chat, window, cx));
        }
    }

    /// Split the new pane beside `beside` in its tab, wherever that is; a tab
    /// of its own when there is no room or `beside` was closed.
    fn put_beside(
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
