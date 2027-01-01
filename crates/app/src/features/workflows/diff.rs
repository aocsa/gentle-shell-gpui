//! Diffs as the Workflows screen shows them: wrapped, colored by sign, and
//! paged when a run offers a whole commit.
use super::{Error, WorkflowsView, view};
use crate::platform::workflows::{Target, call_on};
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::literal;
use gentle_core::workflows::patch::{self, FOLDED, File, What};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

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
    /// The files the person folded or unfolded, by their place.
    toggled: BTreeSet<usize>,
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
                let files = patch::files(diff);
                // The whole diff, as the patch it is.
                let patch = copy::of(diff.clone());
                let folded = |n: usize, file: &File| {
                    !file.path.is_empty()
                        && (file.added + file.removed > FOLDED) != self.toggled.contains(&n)
                };
                // What the pages hold: a line of a file, or a file that shows none.
                let each: Vec<(usize, Option<usize>)> = files
                    .iter()
                    .enumerate()
                    .flat_map(|(n, file)| {
                        let lines = match folded(n, file) {
                            true => 0,
                            false => file.rows.len(),
                        };
                        let none = (lines == 0).then_some((n, None));
                        none.into_iter()
                            .chain((0..lines).map(move |line| (n, Some(line))))
                    })
                    .collect();
                let pages = each.len().div_ceil(LINES).max(1);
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
                let shown: Vec<_> = each.into_iter().skip(page * LINES).take(LINES).collect();
                let blocks = shown.chunk_by(|a, b| a.0 == b.0).map(|chunk| {
                    let n = chunk[0].0;
                    let file = &files[n];
                    let head = (!file.path.is_empty())
                        .then(|| file_head(source, n, file, folded(n, file), patch.clone(), cx));
                    let lines = chunk
                        .iter()
                        .filter_map(|(_, line)| Some(file.rows[(*line)?]));
                    let lines: Vec<_> = lines.collect();
                    let lines = (!lines.is_empty()).then(|| {
                        let id = format!("{diff_id}-{n}");
                        diff_rows(&id, lines, false, patch.clone())
                            .debug_selector(move || format!("{diff_id}-lines-{n}"))
                    });
                    v_flex().gap_1().min_w_0().children(head).children(lines)
                });
                let change = v_flex()
                    .gap_2()
                    .min_w_0()
                    .debug_selector(move || diff_id.into())
                    .children(blocks);
                card.child(copy::hover(diff_id, change, patch.clone(), cx))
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
                        let said =
                            copy::text(format!("{diff_id}-cut"), text(cx, "workflows.implDiffCut"));
                        card.child(
                            div()
                                .debug_selector(move || format!("{diff_id}-cut"))
                                .text_color(ui::warning())
                                .child(said),
                        )
                    })
            }
        }
    }
}

/// A file of the change: what happened to it, how many lines, and the way to
/// fold them.
fn file_head(
    source: &'static Source,
    n: usize,
    file: &File,
    folded: bool,
    patch: copy::Source,
    cx: &Context<WorkflowsView>,
) -> Div {
    let diff_id = source.ids[0];
    let part = |part: &str, shown: String| {
        let id = format!("{diff_id}-{part}-{n}");
        let selector = id.clone();
        let words = copy::text(id, literal(&shown)).all(Some(patch.clone()));
        div()
            .min_w_0()
            .debug_selector(move || selector)
            .child(words)
    };
    let said =
        |key: &'static str, name: &'static str, value: &str| text(cx, key).replace(name, value);
    let what = file.what.iter().map(|what| match what {
        What::New(mode) => (text(cx, "workflows.read.newFile"), *mode),
        What::Deleted(mode) => (text(cx, "workflows.read.deletedFile"), *mode),
        What::RenamedFrom(from) => (said("workflows.read.renamedFrom", "{path}", from), None),
        What::CopiedFrom(from) => (said("workflows.read.copiedFrom", "{path}", from), None),
    });
    let what: Vec<_> = what
        .map(|(what, mode)| match mode {
            Some(mode) => format!("{what} · {}", said("workflows.read.mode", "{mode}", mode)),
            None => what,
        })
        .collect();
    let toggle = (!file.rows.is_empty()).then(|| {
        let selector = format!("{diff_id}-fold-{n}");
        let (icon, tip) = match folded {
            true => (IconName::ChevronRight, "workflows.read.showFile"),
            false => (IconName::ChevronDown, "workflows.read.hideFile"),
        };
        ActionButton::new(SharedString::from(selector.clone()))
            .ghost()
            .xsmall()
            .icon(Icon::new(icon))
            .tooltip(text(cx, tip))
            .debug_selector(move || selector)
            .on_click(cx.listener(move |view, _, _, cx| {
                let toggled = &mut (source.slot)(view).toggled;
                if !toggled.remove(&n) {
                    toggled.insert(n);
                }
                cx.notify();
            }))
    });
    let count = |name: &str, sign: &str, lines: usize, color: Hsla| {
        part(name, format!("{sign}{lines}"))
            .flex_none()
            .text_color(color)
    };
    let counted = file.added + file.removed > 0;
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_w_0()
        .children(toggle)
        .child(
            part("path", file.path.to_owned())
                .flex_1()
                .min_w(rems(8.))
                .font_family(ui::mono())
                .text_size(ui::code_rems(12.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children(
            (!what.is_empty()).then(|| part("what", what.join(" · ")).text_color(ui::muted())),
        )
        .children(counted.then(|| count("added", "+", file.added, ui::success())))
        .children(counted.then(|| count("removed", "−", file.removed, ui::danger())))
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
