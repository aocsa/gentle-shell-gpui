//! Local review: the pinned branch, and the comments as `review.md`. It shares
//! the draft screens with pull requests and has nothing to post.
use super::*;
use crate::platform::workflows::{Target, call_on};
use std::path::PathBuf;

/// What became of the last copy or save.
pub(in crate::features::workflows) enum Export {
    Copied,
    Saved,
    SaveFailed,
    Failed(Error),
}

/// What `gw save` reads: the active comments and the latest coverage.
fn read_report(target: &Target, id: &str) -> Result<(Value, Value), Error> {
    Ok((
        call_on(target, "comments.list", json!({"id":id}))?,
        call_on(target, "review.coverage", json!({"id":id}))?,
    ))
}

pub(super) fn header(s: &Snapshot, cx: &Cx) -> Div {
    let r = &s.local_review;
    let note = div().text_color(ui::muted()).child(copy::text(
        "local-note-text",
        text(cx, "workflows.localNote"),
    ));
    let card = v_flex()
        .gap_1()
        .min_w_0()
        .debug_selector(|| "local-header".into());
    if !r.is_object() {
        return card.child(note);
    }
    let count = |key: &str, one: &'static str, many: &'static str| {
        let n = r[key].as_u64().unwrap_or_default();
        text(cx, if n == 1 { one } else { many }).replace("{n}", &n.to_string())
    };
    let base = field(r, "baseRef");
    let against = text(cx, "workflows.localAgainst")
        .replace("{branch}", &line(r, "branch"))
        .replace(
            "{base}",
            &literal(base.strip_prefix("refs/heads/").unwrap_or(base)),
        );
    let changed = text(cx, "workflows.localLines")
        .replace(
            "{a}",
            &r["additions"].as_u64().unwrap_or_default().to_string(),
        )
        .replace(
            "{d}",
            &r["deletions"].as_u64().unwrap_or_default().to_string(),
        );
    let card = card
        .child(
            div()
                .min_w_0()
                .debug_selector(|| "local-branch".into())
                .font_weight(FontWeight::SEMIBOLD)
                .child(copy::text("local-against", against)),
        )
        .child(
            div()
                .min_w_0()
                .debug_selector(|| "local-counts".into())
                .child(copy::text(
                    "local-counts-text",
                    format!(
                        "{} · {} · {changed}",
                        count("commits", "workflows.localCommit", "workflows.localCommits"),
                        count("files", "workflows.localFile", "workflows.localFiles"),
                    ),
                )),
        )
        .child(note);
    let withheld = list(&r["withheld"]);
    if withheld.is_empty() {
        return card;
    }
    let warning = v_flex()
        .gap_1()
        .min_w_0()
        .p_2()
        .rounded_md()
        .bg(ui::warning().opacity(0.12))
        .text_color(ui::warning())
        .debug_selector(|| "local-withheld".into())
        .child(div().font_weight(FontWeight::SEMIBOLD).child(copy::text(
            "local-withheld-title",
            text(cx, "workflows.localWithheld").replace("{n}", &withheld.len().to_string()),
        )));
    // Many files scroll here, so that they do not push the next step away.
    let mut files = v_flex()
        .id("local-withheld-files")
        .debug_selector(|| "local-withheld-files".into())
        .gap_1()
        .min_w_0()
        .max_h(rems(12.))
        .overflow_y_scroll();
    for (n, file) in withheld.iter().enumerate() {
        let mut row = line(file, "path");
        if !field(file, "oldPath").is_empty() {
            let was = text(cx, "workflows.localWas").replace("{path}", &line(file, "oldPath"));
            row.push_str(&format!(" ({was})"));
        }
        let said = format!("{row} · {}", line(file, "reason"));
        files = files.child(copy::text(format!("local-withheld-{n}"), said));
    }
    card.child(warning.child(files))
}

impl WorkflowsView {
    pub(super) fn local_result(&self, cx: &Cx) -> Div {
        let row = h_flex()
            .flex_wrap()
            .gap_2()
            .debug_selector(|| "local-result".into())
            .child(button(
                cx,
                "local-copy",
                text(cx, "workflows.localCopy"),
                |v, _, cx| v.copy_report(cx),
            ))
            .child(button(
                cx,
                "local-save",
                text(cx, "workflows.save"),
                |v, _, cx| v.save_report(cx),
            ));
        let status = self.pr.export.as_ref().map(|export| {
            let (selector, content, color) = match export {
                Export::Copied => (
                    "local-copied",
                    text(cx, "workflows.localCopied"),
                    ui::success(),
                ),
                Export::Saved => (
                    "local-saved",
                    text(cx, "workflows.localSaved"),
                    ui::success(),
                ),
                Export::SaveFailed => (
                    "local-save-failed",
                    text(cx, "workflows.localSaveFailed"),
                    ui::danger(),
                ),
                Export::Failed(error) => ("local-failed", view::message(error, cx), ui::danger()),
            };
            let words = copy::text(format!("{selector}-text"), content);
            div()
                .min_w_0()
                .debug_selector(move || selector.into())
                .text_color(color)
                .child(words)
        });
        v_flex().gap_1().min_w_0().child(row).children(status)
    }

    /// The report of the run `id`, if it is still the one on screen.
    fn report(
        &self,
        id: &str,
        data: Result<(Value, Value), Error>,
    ) -> Option<Result<String, Error>> {
        let (s, _) = self.page.as_ref()?.detail.as_ref()?;
        if s.id != id || self.selected.as_deref() != Some(id) {
            return None;
        }
        Some(data.and_then(|(comments, coverage)| {
            s.local_report(&comments, &coverage).ok_or(Error::Invalid)
        }))
    }

    fn exported(&mut self, id: &str, export: Export, cx: &mut Cx) {
        if self.pr.key.0 == id {
            self.pr.export = Some(export);
            cx.notify();
        }
    }

    fn copy_report(&mut self, cx: &mut Cx) {
        let id = self.pr.key.0.clone();
        self.pr.export = None;
        cx.spawn(async move |this, cx| {
            let run = id.clone();
            let target = super::super::place::target(&this, cx);
            let data = cx
                .background_executor()
                .spawn(async move { read_report(&target?, &run) })
                .await;
            _ = this.update(cx, |v, cx| {
                let export = match v.report(&id, data) {
                    Some(Ok(report)) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(report));
                        Export::Copied
                    }
                    Some(Err(error)) => Export::Failed(error),
                    None => return,
                };
                v.exported(&id, export, cx);
            });
        })
        .detach();
    }

    /// `review.md` in a folder the user chooses, never over an existing one.
    fn save_report(&mut self, cx: &mut Cx) {
        let id = self.pr.key.0.clone();
        self.pr.export = None;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else {
                return;
            };
            let Some(folder): Option<PathBuf> = paths.pop() else {
                return;
            };
            let run = id.clone();
            let target = super::super::place::target(&this, cx);
            let data = cx
                .background_executor()
                .spawn(async move { read_report(&target?, &run) })
                .await;
            let report = this.update(cx, |v, _| v.report(&id, data));
            let export = match report {
                Ok(Some(Ok(report))) => {
                    let files = BTreeMap::from([("review.md".to_string(), report)]);
                    let saved = cx
                        .background_executor()
                        .spawn(
                            async move { crate::platform::workflows::save(&folder, files).is_ok() },
                        )
                        .await;
                    if saved {
                        Export::Saved
                    } else {
                        Export::SaveFailed
                    }
                }
                Ok(Some(Err(error))) => Export::Failed(error),
                _ => return,
            };
            _ = this.update(cx, |v, cx| v.exported(&id, export, cx));
        })
        .detach();
    }
}
