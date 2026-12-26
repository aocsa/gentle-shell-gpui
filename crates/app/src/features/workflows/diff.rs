//! Diffs as the Workflows screen shows them: wrapped, colored by sign, and
//! paged when a run offers a whole commit.
use super::{Error, WorkflowsView, view};
use crate::platform::workflows::{Target, call_on};
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::literal;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

pub(super) fn mono() -> Div {
    div()
        .min_w_0()
        .font_family(ui::mono())
        .text_size(ui::code_rems(12.))
}

pub(super) fn diff_rows<'a>(rows: impl IntoIterator<Item = &'a str>) -> Div {
    let mut code = v_flex().min_w_0().p_2().rounded_md().bg(ui::surface());
    for row in rows {
        let color = match row.as_bytes().first() {
            Some(b'+') => ui::success(),
            Some(b'-') => ui::danger(),
            _ => ui::muted(),
        };
        code = code.child(mono().text_color(color).child(literal(row)));
    }
    code
}

/// Diff lines drawn at once.
const LINES: usize = 300;

/// Where a run's offered diff is read from and kept.
pub(super) struct Source {
    pub method: &'static str,
    /// Whether the method takes the commit asked for.
    pub names_commit: bool,
    pub slot: fn(&mut WorkflowsView) -> &mut Merged,
    /// Selectors: the diff, previous and next page, error and retry.
    pub ids: [&'static str; 5],
}

/// The merged diff of one offered commit.
#[derive(Default)]
pub(super) struct Merged {
    pub key: (String, String),
    /// The text and whether the service cut it.
    pub text: Option<Result<(String, bool), Error>>,
    page: usize,
    task: Option<Task<()>>,
}

fn read(target: &Target, source: &Source, id: &str, commit: &str) -> Result<(String, bool), Error> {
    let (mut text, mut offset) = (String::new(), 0);
    loop {
        let mut params = json!({"id":id,"offset":offset,"limit":524288});
        if source.names_commit {
            params["commit"] = commit.into();
        }
        let page: Value = call_on(target, source.method, params)?;
        if page["commit"] != commit {
            return Err(Error::Invalid);
        }
        text.push_str(page["text"].as_str().ok_or(Error::Invalid)?);
        if page["next"].is_null() {
            return Ok((text, page["truncated"] == true));
        }
        // The service cuts at 2 MiB; anything far beyond is not its answer.
        offset = page["next"]
            .as_u64()
            .filter(|next| *next > offset && text.len() <= 16 << 20)
            .ok_or(Error::Invalid)?;
    }
}

impl Merged {
    /// The diff of that run and commit has been read.
    pub fn has(&self, id: &str, commit: &str) -> bool {
        self.key.0 == id && self.key.1 == commit && matches!(self.text, Some(Ok(_)))
    }

    pub fn load(
        &mut self,
        source: &'static Source,
        key: (String, String),
        cx: &mut Context<WorkflowsView>,
    ) {
        let (id, commit) = key.clone();
        *self = Merged {
            key: key.clone(),
            ..Default::default()
        };
        self.task = Some(cx.spawn(async move |this, cx| {
            let target = super::place::target(&this, cx);
            let result = cx
                .background_executor()
                .spawn(async move { read(&target?, source, &id, &commit) })
                .await;
            _ = this.update(cx, |view, cx| {
                let slot = (source.slot)(view);
                if slot.key == key {
                    slot.text = Some(result);
                    cx.notify();
                }
            });
        }));
    }

    /// Append the diff, its pages and a way to read it again to `card`.
    pub fn show(&self, card: Div, source: &'static Source, cx: &Context<WorkflowsView>) -> Div {
        let [diff_id, prev_id, next_id, error_id, retry_id] = source.ids;
        match &self.text {
            None => card.child(text(cx, "workflows.implDiffLoading")),
            Some(Err(error)) => card
                .child(
                    div()
                        .min_w_0()
                        .debug_selector(move || error_id.into())
                        .text_color(ui::danger())
                        .child(view::message(error, cx)),
                )
                .child(
                    h_flex().child(
                        ActionButton::new(retry_id)
                            .small()
                            .debug_selector(move || retry_id.into())
                            .label(text(cx, "workflows.again"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                // What was read anew has to be reviewed anew.
                                view.queue_preview(None);
                                let slot = (source.slot)(view);
                                let key = slot.key.clone();
                                slot.load(source, key, cx);
                                cx.notify();
                            })),
                    ),
                ),
            Some(Ok((diff, truncated))) => {
                let pages = diff.lines().count().div_ceil(LINES).max(1);
                let page = self.page.min(pages - 1);
                let turn = |id: &'static str, key, to: usize, disabled| {
                    ActionButton::new(id)
                        .small()
                        .debug_selector(move || id.into())
                        .label(text(cx, key))
                        .disabled(disabled)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            (source.slot)(view).page = to;
                            cx.notify();
                        }))
                };
                card.child(
                    diff_rows(diff.lines().skip(page * LINES).take(LINES))
                        .debug_selector(move || diff_id.into()),
                )
                .when(pages > 1, |card| {
                    card.child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(turn(
                                prev_id,
                                "workflows.prevPage",
                                page.saturating_sub(1),
                                page == 0,
                            ))
                            .child(format!("{} / {pages}", page + 1))
                            .child(turn(
                                next_id,
                                "workflows.nextPage",
                                page + 1,
                                page + 1 >= pages,
                            )),
                    )
                })
                .when(*truncated, |card| {
                    card.child(
                        div()
                            .text_color(ui::warning())
                            .child(text(cx, "workflows.implDiffCut")),
                    )
                })
            }
        }
    }
}
