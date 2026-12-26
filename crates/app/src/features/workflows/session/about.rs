//! Run details, at the end of the sidebar: the run's facts in words and what
//! happened to it. It opens, and copies; nothing is sent.
use super::super::view::{activity_line, drives_itself, fill, job_title};
use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::{list, literal, read::is_pr_store, sidebar::result_key};
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;

/// One labelled fact of a run.
pub(in crate::features::workflows) struct Fact {
    /// Its test name.
    pub id: &'static str,
    pub label: String,
    pub lines: Vec<String>,
    /// The lines as written, where what is drawn is cut short.
    pub written: Option<Vec<String>>,
}

/// The conversation's copy control: an icon, and it says it copied.
pub(in crate::features::workflows) fn copy_button(
    id: &'static str,
    label: String,
    copied: String,
) -> ActionButton {
    ui::tab_stop(ActionButton::new(id).copyable())
        .small()
        .ghost()
        .icon(Icon::new(IconName::Copy))
        .debug_selector(move || id.into())
        .label(label)
        .on_click(move |_, window, cx| {
            copy::write(&copied, cx);
            window.push_notification(Notification::success(text(cx, "session.view.copied")), cx);
        })
}

impl WorkflowsView {
    pub(in crate::features::workflows) fn about(
        &self,
        s: &Snapshot,
        events: &[Event],
        cx: &App,
    ) -> Vec<Fact> {
        let mut facts = vec![];
        let mut fact = |id, label: &'static str, lines: Vec<String>| {
            if !lines.is_empty() {
                let label = text(cx, label);
                facts.push(Fact {
                    id,
                    label,
                    lines,
                    written: None,
                });
            }
        };
        let mut started_written = None;
        // The pane's title says a one-line goal; here it is in full.
        if !self.says_goal(s, events) {
            fact("about-goal", "workflows.goal", vec![literal(&s.run.goal)]);
        }
        if let (Some(name), Some(id)) = (self.host.name(cx), self.host.machine_id()) {
            fact(
                "about-machine",
                "workflows.session.aboutMachine",
                vec![name, literal(id)],
            );
        }
        let pull = s.pull_repository();
        if let Some(repository) = &pull {
            let number = s.pull_request["number"].as_u64();
            let number = number.map(|n| format!(" #{n}")).unwrap_or_default();
            fact(
                "about-pull",
                "workflows.read.pullRequest",
                vec![format!("{repository}{number}")],
            );
            if let Some(commit) = s.pull_request["mergeBase"].as_str() {
                let confirmed = match s.pull_request["mergeBaseConfirmed"] == true {
                    true => "workflows.yes",
                    false => "workflows.no",
                };
                let said = format!("{} · {}", text(cx, confirmed), literal(commit));
                fact("about-merge-base", "workflows.baseConfirmed", vec![said]);
            }
        }
        if let Some(repo) = &s.run.repository {
            // The engine's copy of a pull request is no folder of the person's.
            if pull.is_none() && !is_pr_store(&repo.root) {
                fact(
                    "about-folder",
                    "workflows.session.aboutFolder",
                    vec![literal(&repo.root)],
                );
            }
            let at = |commit: String| {
                let at = [("{branch}", literal(&repo.branch)), ("{commit}", commit)];
                fill(cx, "workflows.session.aboutAt", &at)
            };
            let mut started = vec![at(format!("{:.12}", literal(&repo.head)))];
            let mut base = vec![];
            if drives_itself(s) {
                started.push(text(cx, "workflows.implPinned"));
            } else if s.local() {
                started.push(text(cx, "workflows.localNote"));
            } else if s.run.template.repository == "read" {
                started.push(text(cx, "workflows.readOnly"));
            } else {
                let against = repo.base_ref.as_ref().unwrap_or(&repo.base);
                if !against.is_empty() {
                    base.push(literal(against));
                }
            }
            let mut written = started.clone();
            written[0] = at(literal(&repo.head));
            started_written = Some(written);
            fact("about-started", "workflows.session.aboutStarted", started);
            fact("about-base", "workflows.session.aboutBase", base);
            let common = repo.other_common_dir().map(literal);
            fact(
                "about-common",
                "workflows.common",
                common.into_iter().collect(),
            );
        }
        let skipped = list(&s.review["skipped"]).len();
        if skipped > 0 {
            let key = if skipped == 1 {
                "workflows.prSkippedOne"
            } else {
                "workflows.prSkipped"
            };
            let said = text(cx, key).replace("{n}", &skipped.to_string());
            fact("about-skipped", "workflows.read.followUp", vec![said]);
        }
        // The details say which template it is, by its own name.
        let workflow = self.template_name(s, cx);
        let workflow = match s.run.template.version.as_u64() {
            Some(n) => fill(
                cx,
                "workflows.session.aboutVersion",
                &[("{workflow}", workflow), ("{n}", n.to_string())],
            ),
            None => workflow,
        };
        fact(
            "about-workflow",
            "workflows.session.aboutWorkflow",
            vec![workflow],
        );
        fact(
            "about-run",
            "workflows.session.aboutRun",
            vec![literal(&s.id)],
        );
        let attempts = s.run.template.phases().filter_map(|node| {
            let count = s.attempts.get(&node.id).copied().unwrap_or(0);
            let mut said = vec![];
            if count > 0 {
                said.push(count.to_string());
            }
            if let Some(round) = s.run.rounds.get(&node.id) {
                let limit = node.max_rounds.unwrap_or(1).max(1);
                let total = round.div_ceil(limit).saturating_mul(limit);
                said.push(format!(
                    "{} {round} {} {total}",
                    text(cx, "workflows.round"),
                    text(cx, "workflows.of")
                ));
            }
            (!said.is_empty()).then(|| format!("{}: {}", literal(&node.name()), said.join(" · ")))
        });
        fact("about-attempts", "workflows.attempts", attempts.collect());
        let jobs = s.fanouts.values().flat_map(|group| list(&group["items"]));
        let jobs = jobs.flat_map(|job| {
            let reason = job["reason"].as_str().or(job["retryReason"].as_str());
            [Some(job_title(job, true, cx)), reason.map(literal)]
                .into_iter()
                .chain([activity_line(&job["activity"], cx)])
                .flatten()
        });
        fact("about-jobs", "workflows.session.aboutTasks", jobs.collect());
        let history = s.history_lines(events).into_iter().map(|(step, kind)| {
            let said = result_key(kind).map_or_else(|| literal(kind), |key| text(cx, key));
            match step {
                Some(step) => format!("{step}: {said}"),
                None => literal(kind),
            }
        });
        fact(
            "about-history",
            "workflows.session.aboutHistory",
            history.collect(),
        );
        if let Some(started) = facts.iter_mut().find(|fact| fact.id == "about-started") {
            started.written = started_written;
        }
        facts
    }

    /// The closed fold that ends the sidebar.
    pub(in crate::features::workflows) fn about_section(
        &self,
        s: &Snapshot,
        events: &[Event],
        cx: &Context<Self>,
    ) -> Div {
        let open = self
            .session
            .as_ref()
            .is_some_and(|session| session.thread.open("about", false));
        let title = text(cx, "workflows.session.about");
        let fold = self.fold_line("about-fold".into(), "about".into(), title, open, cx);
        v_flex()
            .flex_none()
            .min_w_0()
            .pt_2()
            .gap_2()
            .child(fold)
            .when(open, |section| {
                section.children(self.about_facts(s, events, cx))
            })
    }

    fn about_facts(&self, s: &Snapshot, events: &[Event], cx: &Context<Self>) -> Vec<Div> {
        let facts = self.about(s, events, cx);
        let copied = facts
            .iter()
            .map(
                |fact| match fact.written.as_ref().unwrap_or(&fact.lines).as_slice() {
                    [line] => format!("{}: {line}", fact.label),
                    lines => format!("{}:\n  {}", fact.label, lines.join("\n  ")),
                },
            )
            .collect::<Vec<_>>()
            .join("\n");
        let whole = copy::of(copied.clone());
        let mut blocks: Vec<Div> = facts
            .into_iter()
            .map(|fact| {
                let id = fact.id;
                let label = copy::text(format!("{id}-label"), fact.label).all(Some(whole.clone()));
                let written = fact.written.unwrap_or_else(|| fact.lines.clone());
                v_flex()
                    .debug_selector(move || id.into())
                    .min_w_0()
                    .child(div().text_color(ui::muted()).child(label))
                    .children(fact.lines.into_iter().zip(written).enumerate().map(
                        |(n, (line, written))| {
                            let line = copy::text(format!("{id}-{n}"), line)
                                .copies(copy::of(written))
                                .all(Some(whole.clone()));
                            div().min_w_0().child(line)
                        },
                    ))
            })
            .collect();
        let label = text(cx, "workflows.session.aboutCopy");
        blocks.push(div().child(copy_button("about-copy", label, copied)));
        blocks
    }
}
