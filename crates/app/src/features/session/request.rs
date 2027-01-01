//! A chat that something else in the app opens beside itself: a request from
//! outside the composer, sent the way the chat sends what is typed, what goes
//! with the next message, and who answers for a reply's proposal.
use super::state::BackendStatus;
use super::*;
use gentle_core::transcript::{Block, Item};
use gentle_core::workflows::next::{as_words, as_written};
use gentle_core::workflows::step::{FENCE, Proposal, proposed};
use std::borrow::Cow;
use std::rc::Rc;

/// What goes with the next message, after the person's words.
#[derive(Clone, PartialEq)]
pub struct Added {
    /// Its name on the tile above the composer.
    pub label: String,
    pub text: String,
    /// What it tells of, to know what the chat was already told.
    pub of: String,
    /// The step it is of, whatever changes about it: taken off, it stays off.
    pub step: String,
}

/// Draws the card of a proposal; the newest one of the chat can be used.
pub type DrawProposal = Rc<dyn Fn(&Proposal, bool, &mut App) -> Option<AnyElement>>;

#[derive(Default)]
pub(super) struct Beside {
    added: Option<Added>,
    /// What the last message that carried something told of.
    told: Option<String>,
    /// Taken off the composer by the person: not offered again.
    declined: Option<String>,
    /// Who draws the cards, the newest last: each for as long as it lives.
    draw: Vec<(AnyWeakEntity, DrawProposal)>,
}

impl Beside {
    fn drawer(&self) -> Option<&DrawProposal> {
        let mut drawers = self.draw.iter().rev();
        let found = drawers.find(|(owner, _)| owner.is_upgradable());
        found.map(|(_, draw)| draw)
    }
}

impl SessionView {
    /// Send `added` with the next message, unless the chat was told of that
    /// already or the person took it off.
    pub fn add_to_next(&mut self, added: Added, cx: &mut Context<Self>) {
        let beside = &mut self.beside;
        let known = beside.told.as_ref() == Some(&added.of)
            || beside.declined.as_ref() == Some(&added.step);
        if known || beside.added.as_ref() == Some(&added) {
            return;
        }
        beside.added = Some(added);
        cx.notify();
    }

    /// Whether the chat was told of `of`, or the person took `step` off: else
    /// what goes with its next message is still to be kept current.
    pub fn settled(&self, of: &str, step: &str) -> bool {
        self.beside.told.as_deref() == Some(of) || self.beside.declined.as_deref() == Some(step)
    }

    /// Whether something goes with its next message.
    pub fn holds_added(&self) -> bool {
        self.beside.added.is_some()
    }

    /// Whether the chat was told anything since the app started.
    pub fn told_something(&self) -> bool {
        self.beside.told.is_some()
    }

    pub(super) fn added(&self) -> Option<&Added> {
        self.beside.added.as_ref()
    }

    pub(super) fn decline_added(&mut self, cx: &mut Context<Self>) {
        self.beside.declined = self.beside.added.take().map(|added| added.step);
        cx.notify();
    }

    /// `text` as it is sent, with what goes with it. A command goes alone.
    pub(super) fn with_added(&mut self, text: &str) -> (String, Option<Added>) {
        if text.trim_start().starts_with('/') {
            return (text.to_owned(), None);
        }
        let Some(added) = self.beside.added.take() else {
            return (text.to_owned(), None);
        };
        self.beside.told = Some(added.of.clone());
        (format!("{}{}", as_words(text), added.text), Some(added))
    }

    /// The message was not taken: what went with it goes with the next one.
    pub(super) fn not_told(&mut self, added: Option<Added>) {
        if let Some(added) = added {
            self.beside.told = None;
            self.beside.added.get_or_insert(added);
        }
    }

    /// `message` left the agent's queue: what the app had added to it is told
    /// again.
    pub(super) fn untold(&mut self, message: &str) {
        if as_written(message).len() != message.len() {
            self.beside.told = None;
        }
    }

    /// `owner` draws, and answers for, the proposals in this chat's replies.
    pub fn draw_proposals<T: 'static>(
        &mut self,
        owner: &Entity<T>,
        draw: DrawProposal,
        cx: &mut Context<Self>,
    ) {
        let owner_id = owner.entity_id();
        let drawers = &mut self.beside.draw;
        let known = drawers.iter().any(|(at, _)| at.entity_id() == owner_id);
        drawers.retain(|(at, _)| at.entity_id() != owner_id && at.is_upgradable());
        drawers.push((owner.downgrade().into(), draw));
        if !known {
            cx.observe_release(owner, |chat, _, cx| chat.drawers_changed(cx))
                .detach();
        }
        self.drawers_changed(cx);
    }

    /// A reply is cut of its proposal only where a card is drawn: what is on
    /// screen may have changed.
    fn drawers_changed(&mut self, cx: &mut Context<Self>) {
        self.sync_markdown(0, cx);
        self.proposals_changed(cx);
    }

    /// Who draws them changed: its cards may be higher or lower now.
    pub fn proposals_changed(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.transcript.items.len() {
            if proposes(&self.transcript.items[ix]) {
                self.list.remeasure_items(ix..ix + 1);
            }
        }
        cx.notify();
    }

    /// A reply's text without its proposal, which has a card of its own.
    pub(super) fn reply_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match self.beside.drawer().and_then(|_| proposed(text)) {
            Some((rest, _)) => rest.into(),
            None => text.into(),
        }
    }

    /// The card under reply `ix`, where it proposes something.
    pub(super) fn proposal_card(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let draw = self.beside.drawer()?.clone();
        let Some(Item::Assistant { blocks, .. }) = self.transcript.items.get(ix) else {
            return None;
        };
        let found = blocks.iter().rev().find_map(|block| match block {
            Block::Text(text) => proposed(text),
            _ => None,
        });
        let (_, found) = found?;
        let newest = !self.transcript.items[ix + 1..].iter().any(proposes);
        draw(&found, newest, cx)
    }

    /// The first message, sent once the agent is up.
    pub fn set_first_request(&mut self, text: String) {
        self.backend.pending_prompt = Some(text.into());
        self.backend.prompt_for = self.conversation();
    }

    /// The request this chat has not sent yet.
    pub fn pending_request(&self) -> Option<&str> {
        let held = self.backend.pending_prompt.as_ref();
        held.map(|held| held.text.as_str())
    }

    /// Whether a request not sent yet is another one than `message`: a second
    /// one waits until the first is sent.
    pub fn holds_another(&self, message: &str) -> bool {
        self.pending_request().is_some_and(|held| held != message)
    }

    /// Whether its agent stopped or could not start.
    pub fn cannot_start(&self) -> bool {
        matches!(
            self.backend.status,
            BackendStatus::Failed(_) | BackendStatus::Exited(_) | BackendStatus::FolderMissing
        )
    }

    /// Say `text` as if typed here and sent: now, by the chat's own sending,
    /// or once the agent is up, which is started again when it stopped. False
    /// while it can take nothing or holds another one: `text` is not kept.
    pub fn take_request(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.fork_pending || self.holds_another(&text) {
            return false;
        }
        // Left out of a reconnect, it attaches now and gets the words then.
        if self.reconnecting && !self.attach_deferred(false, cx) {
            return false;
        }
        let ready =
            self.link().is_some() && !self.awaiting_workspace_snapshot && !self.reconnecting;
        if ready && self.backend.pending_prompt.is_none() {
            self.run_text(text, cx);
            return true;
        }
        self.backend
            .pending_prompt
            .get_or_insert_with(|| text.into());
        self.backend.prompt_for = self.conversation();
        if matches!(self.backend.status, BackendStatus::FolderMissing) {
            self.retry_start(window, cx);
        } else if self.cannot_start() {
            self.restart_stopped(window, cx);
        }
        cx.notify();
        true
    }

    /// Put `text` in the composer, after what is written there. Nothing is
    /// sent.
    pub fn add_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| {
            let written = composer.value();
            let draft = match written.trim_end() {
                "" => text.to_owned(),
                written => format!("{written}\n\n{}", text.trim_start()),
            };
            composer.set_value(draft, window, cx);
        });
        cx.notify();
    }

    /// The agent took the first message, as it does once it is up.
    #[cfg(test)]
    pub fn took_request(&mut self, cx: &mut Context<Self>) -> Option<String> {
        cx.notify();
        let request = self.backend.pending_prompt.take()?;
        Some(self.with_added(&request.text).0)
    }
}

/// Whether a reply may propose something: cheap, for every item on screen.
fn proposes(item: &Item) -> bool {
    let Item::Assistant { blocks, .. } = item else {
        return false;
    };
    let mut texts = blocks.iter();
    texts.any(|block| matches!(block, Block::Text(text) if text.contains(FENCE)))
}
