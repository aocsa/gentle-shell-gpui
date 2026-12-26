//! Diffs as the Workflows screen shows them: wrapped, colored by sign, and
//! paged when a run offers a whole commit.
use super::{Error, WorkflowsView, view};
use crate::platform::workflows::{Target, call_on};
use crate::shared::{button::ActionButton, copy, language::text, ui};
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

/// A row of a diff as its sign and what it says, without the sign. A row of
/// an excerpt also has its line number, which is no part of the text. Outside
/// a hunk, "---" and "+++" name the files; inside, they are changed lines.
fn parts(row: &str, numbered: bool, hunk: bool) -> (&str, &str) {
    let header = ["+++ ", "--- "].iter().any(|start| row.starts_with(start));
    if header && !hunk && !numbered || !row.starts_with(['+', '-', ' ']) {
        return ("", row);
    }
    let (sign, rest) = row.split_at(1);
    if !numbered {
        return (sign, rest);
    }
    let rest = rest
        .trim_start()
        .trim_start_matches(|c: char| c.is_ascii_digit());
    (sign, rest.strip_prefix(' ').unwrap_or(rest))
}

/// Whether `row` is a diff's line for the file before or after it.
fn names_a_file(row: &str) -> bool {
    [
        "--- a/",
        "--- \"a/",
        "--- /dev/null",
        "+++ b/",
        "+++ \"b/",
        "+++ /dev/null",
    ]
    .iter()
    .any(|start| row.starts_with(start))
}

/// One row of a diff: its sign stands apart, so that neither a selection nor
/// Copy takes it. Copy all takes `whole`, signs included.
pub(super) fn diff_row(id: String, sign: &str, content: &str, whole: copy::Source) -> Div {
    let color = match sign {
        "+" => ui::success(),
        "-" => ui::danger(),
        _ => ui::muted(),
    };
    let row = mono().text_color(color).flex().items_start();
    // A sign's column, kept for every row of a hunk.
    let row = row.when(!sign.is_empty(), |row| {
        row.child(div().flex_none().w(rems(1.)).child(literal(sign)))
    });
    row.child(
        copy::text(id, literal(content))
            .all(Some(whole))
            .flex_1()
            .min_w_0(),
    )
}

/// `numbered` for an excerpt, whose rows have a line number after the sign.
pub(super) fn diff_rows<'a>(
    id: &str,
    rows: impl IntoIterator<Item = &'a str>,
    numbered: bool,
    whole: copy::Source,
) -> Div {
    let mut code = v_flex().min_w_0().p_2().rounded_md().bg(ui::surface());
    let mut hunk = false;
    for (n, row) in rows.into_iter().enumerate() {
        // A page of a long diff can start inside a hunk.
        hunk = match row {
            _ if row.starts_with("@@") => true,
            _ if row.starts_with("diff ") => false,
            _ => hunk || n == 0 && row.starts_with(['+', '-', ' ']) && !names_a_file(row),
        };
        let (sign, content) = parts(row, numbered, hunk);
        code = code.child(diff_row(format!("{id}-{n}"), sign, content, whole.clone()));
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
    pub text: Option<Result<(SharedString, bool), Error>>,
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
                .await
                .map(|(text, cut)| (SharedString::from(text), cut));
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
            None => card.child(copy::text(
                format!("{diff_id}-loading"),
                text(cx, "workflows.implDiffLoading"),
            )),
            Some(Err(error)) => card
                .child({
                    let said = view::message(error, cx);
                    let block = div()
                        .min_w_0()
                        .debug_selector(move || error_id.into())
                        .text_color(ui::danger())
                        .child(copy::text(format!("{error_id}-text"), said.clone()));
                    copy::hover(error_id, block, copy::of(said), cx)
                })
                .child(
                    h_flex().child(
                        ActionButton::new(retry_id)
                            .copyable()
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
                        .copyable()
                        .small()
                        .debug_selector(move || id.into())
                        .label(text(cx, key))
                        .disabled(disabled)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            (source.slot)(view).page = to;
                            cx.notify();
                        }))
                };
                // The whole diff, as the patch it is.
                let patch = copy::of(diff.clone());
                let rows = diff.lines().skip(page * LINES).take(LINES);
                let rows = diff_rows(diff_id, rows, false, patch.clone())
                    .debug_selector(move || diff_id.into());
                card.child(copy::hover(diff_id, rows, patch, cx))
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
                                .child(copy::text(
                                    format!("{diff_id}-page"),
                                    format!("{} / {pages}", page + 1),
                                ))
                                .child(turn(
                                    next_id,
                                    "workflows.nextPage",
                                    page + 1,
                                    page + 1 >= pages,
                                )),
                        )
                    })
                    .when(*truncated, |card| {
                        card.child(div().text_color(ui::warning()).child(copy::text(
                            format!("{diff_id}-cut"),
                            text(cx, "workflows.implDiffCut"),
                        )))
                    })
            }
        }
    }
}

#[cfg(test)]
mod row_tests {
    use super::{names_a_file, parts};

    #[test]
    fn a_changed_line_that_looks_like_a_file_name_keeps_its_sign() {
        assert_eq!(parts("--- old note", false, true), ("-", "-- old note"));
        assert_eq!(parts("+++ new note", false, true), ("+", "++ new note"));
        assert_eq!(parts("--- a/x.sql", false, false), ("", "--- a/x.sql"));
        assert!(names_a_file("+++ /dev/null") && !names_a_file("--- old note"));
    }
}
