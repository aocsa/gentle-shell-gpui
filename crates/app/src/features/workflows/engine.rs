//! The workflow engine of this computer, said where a run is started: that it
//! is ready, or what is in the way and the button for it.
use super::view::fill;
use super::*;
use crate::platform::workflows::{Engine, asleep, engine};
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::transcript::NoticeLevel;
use gentle_core::workflows::literal;
use gpui_kit::component::{h_flex, v_flex};
use std::time::{Duration, Instant};

/// How long an answer holds: one that is well, and one a person is fixing.
const WELL: Duration = Duration::from_secs(60);
const AILING: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Shown {
    state: Option<Engine>,
    at: Option<Instant>,
    asking: bool,
}

impl WorkflowsView {
    /// Only who can start a run here needs to know.
    fn shows_engine(&self) -> bool {
        self.session.is_some() && self.selected.is_none() && !self.host.remote()
    }

    #[cfg(test)]
    pub(super) fn engine_state(&self) -> Option<Engine> {
        self.engine.state.clone()
    }

    pub(super) fn check_engine(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let holds = match &self.engine.state {
            Some(Engine::Ready(_)) => WELL,
            _ => AILING,
        };
        let fresh = |at: Instant| now.saturating_duration_since(at) < holds;
        if !self.shows_engine() || self.engine.asking || self.engine.at.is_some_and(fresh) {
            return;
        }
        self.engine.asking = true;
        cx.spawn(async move |this, cx| {
            if cx.background_spawn(async { asleep() }).await {
                _ = this.update(cx, |view, cx| {
                    view.engine.state = Some(Engine::Starting);
                    cx.notify();
                });
            }
            let state = cx.background_spawn(async { engine() }).await;
            _ = this.update(cx, |view, cx| {
                view.engine = Shown {
                    state: Some(state),
                    at: Some(cx.background_executor().now()),
                    asking: false,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn engine_line(&self, cx: &Context<Self>) -> Option<Div> {
        // A request that failed says why itself.
        if !self.shows_engine() || self.poll_error.is_some() {
            return None;
        }
        let again = || {
            self.engine_button("engine-again", "workflows.engine.again", cx)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.engine.at = None;
                    view.check_engine(cx);
                }))
        };
        let warning = |said: String| {
            copy::notice("engine-state", NoticeLevel::Warning, &said, cx)
                .debug_selector(|| "engine-trouble".into())
        };
        let line = v_flex().gap_2().min_w_0();
        Some(match self.engine.state.as_ref()? {
            Engine::Away => return None,
            Engine::Starting => line.child(
                self.waiting("engine-state", text(cx, "workflows.engine.starting"))
                    .debug_selector(|| "engine-starting".into()),
            ),
            Engine::Ready(build) => {
                let version = fill(cx, "workflows.engine.build", &[("{build}", literal(build))]);
                let words = h_flex()
                    .debug_selector(|| "engine-ready".into())
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(
                        div()
                            .flex_none()
                            .size_1p5()
                            .rounded_full()
                            .bg(ui::success()),
                    )
                    .child(copy::text(
                        "engine-state",
                        text(cx, "workflows.engine.ready"),
                    ));
                line.child(copy::hover("engine-build", words, copy::of(version), cx))
            }
            Engine::Older => line
                .child(warning(text(cx, "workflows.engine.older")))
                .child(h_flex().child(again())),
            Engine::SignedOut(why) => {
                let said = match why.is_empty() {
                    true => text(cx, "workflows.engine.signedOut"),
                    false => fill(cx, "workflows.engine.noModels", &[("{why}", literal(why))]),
                };
                let sign_in = self
                    .engine_button("engine-sign-in", "workflows.engine.signIn", cx)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(
                            Box::new(crate::features::workspace::OpenProviders),
                            cx,
                        );
                    });
                line.child(warning(said))
                    .child(h_flex().gap_2().child(sign_in).child(again()))
            }
        })
    }

    fn engine_button(&self, id: &'static str, label: &'static str, cx: &App) -> ActionButton {
        ActionButton::new(id)
            .copyable()
            .small()
            .debug_selector(move || id.into())
            .label(text(cx, label))
    }
}
