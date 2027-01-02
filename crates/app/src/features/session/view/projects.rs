//! A project's conversation: its deliveries and the calls that hand work to
//! threads drawn as their threads' lines (`features::projects::chat`), the
//! threads at work above the composer, the ways to begin in an empty
//! orchestrator's chat, and under the composer the machine of a project on
//! another machine.

use std::rc::Rc;

use gentle_core::remote_machines::THIS_MACHINE;
use gentle_core::transcript::Item;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

use super::super::message::Message;
use super::SessionView;
use super::transcript_list::GroupRow;
use crate::features::projects::chat;
use crate::features::remote;
use crate::shared::{language, ui};

impl SessionView {
    /// Item `i` as a project draws it, when it does: a delivery anywhere, a
    /// question as its card anywhere, a call that hands work to a thread in
    /// an orchestrator's conversation. Calls in a row share one line, drawn
    /// at the first.
    pub(super) fn project_item(
        &self,
        i: usize,
        group: Option<GroupRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let items = &self.transcript.items;
        let item = items.get(i)?;
        let session = self.project_session(cx);
        // What the engine notes for the agent alone draws nothing, also
        // inside a run of steps.
        if chat::hides(item) {
            return Some(div().into_any_element());
        }
        // An answer its question's card shows draws nothing of its own.
        if chat::answered_in_card(items, i) {
            return Some(div().into_any_element());
        }
        if let Item::Custom {
            kind,
            text,
            details,
        } = item
            && kind == chat::DELIVERY
        {
            return Some(chat::delivery(
                i,
                text,
                details,
                session.as_deref(),
                window,
                cx,
            ));
        }
        let orchestrator = chat::is_orchestrator(session.as_deref(), cx);
        if group == Some(GroupRow::Summary) {
            // A folded run: its line, and under it the threads it handed
            // work to and the questions it asked, in their order.
            let end = (i + 1..items.len())
                .find(|j| self.list.group(*j) != Some(GroupRow::Hidden))
                .unwrap_or(items.len());
            let mut drawn: Vec<(usize, AnyElement)> = Vec::new();
            if orchestrator {
                // A line for each script (assistant message) of the run.
                for (at, names) in chat::scripts(&items[i..end]) {
                    let named = chat::resolve(session.as_deref(), &names, cx);
                    let line = chat::line(("calls", i + at), named, None, window, cx);
                    drawn.push((i + at, line));
                }
            }
            for at in i..end {
                if let Some(card) = chat::asked_card(at, items, session.as_deref(), window, cx) {
                    drawn.push((at, card));
                }
            }
            if drawn.is_empty() {
                return None;
            }
            drawn.sort_by_key(|(at, _)| *at);
            let drawn = v_flex()
                .w_full()
                .gap_1()
                .children(drawn.into_iter().map(|(_, element)| element))
                .into_any_element();
            // Only calls drawn this way: they stand for the whole run.
            if chat::only_drawn(&items[i..end], orchestrator) {
                return Some(drawn);
            }
            let run = self.run_line(i, false, cx).test_support();
            return Some(
                v_flex()
                    .w_full()
                    .gap_1()
                    .child(run)
                    .child(drawn)
                    .into_any_element(),
            );
        }
        // A question, where it was asked, in a thread as in an orchestrator.
        if let Some(card) = chat::asked_card(i, items, session.as_deref(), window, cx) {
            return Some(match group {
                Some(GroupRow::Open) => v_flex()
                    .w_full()
                    .gap_1()
                    .child(self.run_line(i, true, cx).test_support())
                    .child(card)
                    .into_any_element(),
                _ => card,
            });
        }
        if !orchestrator {
            return None;
        }
        chat::handed(item)?;
        if i > 0 && chat::handed(&items[i - 1]).is_some() && group != Some(GroupRow::Open) {
            return Some(div().into_any_element());
        }
        let block = items[i..]
            .iter()
            .take_while(|item| chat::handed(item).is_some());
        let names = chat::handed_in(block);
        let named = chat::resolve(session.as_deref(), &names, cx);
        let line = chat::line(("calls", i), named, None, window, cx);
        Some(match group {
            Some(GroupRow::Open) => v_flex()
                .w_full()
                .gap_1()
                .child(self.run_line(i, true, cx).test_support())
                .child(line)
                .into_any_element(),
            _ => line,
        })
    }

    /// The ways to begin, in an orchestrator's empty chat.
    pub(super) fn project_starters(&self, cx: &mut Context<Self>) -> Option<Div> {
        // Gone once anything was said in it.
        let said = self.transcript.items.iter().any(|item| {
            matches!(item, Item::User { .. } | Item::Assistant { .. }) && !chat::hides(item)
        });
        if said || self.live.pending.is_some() {
            return None;
        }
        let weak = cx.entity().downgrade();
        let pick: chat::Pick = Rc::new(move |text, window, cx| {
            let _ = weak.update(cx, |this, cx| this.begin_with(text, window, cx));
        });
        chat::starters(self.project_session(cx).as_deref(), pick, cx)
    }

    /// Puts `text` in the composer ahead of what the person had typed there,
    /// a blank line apart, for them to finish and send.
    pub(crate) fn begin_with(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.put_ahead(Message::only_words(&text), window, cx);
        self.composer
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// The machine a project's chat on another machine runs on, quiet under
    /// the message box.
    pub(super) fn project_machine(&self, cx: &App) -> Option<Stateful<Div>> {
        self.project_session(cx)?;
        let at = (self.remote.as_ref()).filter(|at| {
            at.machine != THIS_MACHINE && !remote::is_this_computer(&at.machine, cx)
        })?;
        Some(
            h_flex()
                .id("session-project-machine")
                .debug_selector(|| "session-project-machine".into())
                .role(Role::Label)
                .aria_label(
                    language::text(cx, "projects.chat.machine").replace("{}", &at.machine_name),
                )
                .justify_end()
                .gap_1()
                .text_xs()
                .text_color(ui::faint())
                .child(Icon::new(IconName::Server).xsmall())
                .child(at.machine_name.clone()),
        )
    }
}
