//! A request from outside the composer, for a chat that something else in the
//! app opens beside itself. It is sent the way the chat sends what is typed.
use super::state::BackendStatus;
use super::*;

impl SessionView {
    /// The first message, sent once the agent is up.
    pub fn set_first_request(&mut self, text: String) {
        self.backend.pending_prompt = Some(text);
    }

    /// The request this chat has not sent yet.
    pub fn pending_request(&self) -> Option<&str> {
        self.backend.pending_prompt.as_deref()
    }

    /// The request not sent yet when it is not `message`, with or without the
    /// facts below it: a second one waits until the first is sent.
    pub fn holds_another(&self, message: &str) -> bool {
        let facts = format!("{message}\n\n---\n");
        self.pending_request()
            .is_some_and(|held| held != message && !held.starts_with(&facts))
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
        if self.fork_pending || self.reconnecting || self.holds_another(&text) {
            return false;
        }
        let ready = self.link().is_some() && !self.awaiting_workspace_snapshot;
        if ready && self.backend.pending_prompt.is_none() {
            self.run_text(text, cx);
            return true;
        }
        self.backend.pending_prompt.get_or_insert(text);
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
        self.backend.pending_prompt.take()
    }
}
