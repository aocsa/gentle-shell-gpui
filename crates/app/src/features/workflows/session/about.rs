//! Run details, at the end of the sidebar: the run's facts in words and what
//! happened to it. It opens, and copies; nothing is sent.
use super::super::view::{activity_line, drives_itself, fill, job_title};
use super::*;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::{list, literal, sidebar::result_key};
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
}

/// The conversation's copy control: an icon, and it says it copied.
pub(super) fn copy_button(id: &'static str, label: String, copied: String) -> ActionButton {
    ui::tab_stop(ActionButton::new(id))
        .small()
        .ghost()
        .icon(Icon::new(IconName::Copy))
        .debug_selector(move || id.into())
        .label(label)
        .on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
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
                facts.push(Fact { id, label, lines });
            }
        };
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
        if let Some(repo) = &s.run.repository {
            fact(
                "about-folder",
                "workflows.session.aboutFolder",
                vec![literal(&repo.root)],
            );
            let at = [
                ("{branch}", literal(&repo.branch)),
                ("{commit}", format!("{:.12}", literal(&repo.head))),
            ];
            let mut started = vec![fill(cx, "workflows.session.aboutAt", &at)];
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
            fact("about-started", "workflows.session.aboutStarted", started);
            fact("about-base", "workflows.session.aboutBase", base);
            let common = repo.other_common_dir().map(literal);
            fact(
                "about-common",
                "workflows.common",
                common.into_iter().collect(),
            );
        }
        let workflow = self.workflow_name(s, cx);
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
            .map(|fact| match fact.lines.as_slice() {
                [line] => format!("{}: {line}", fact.label),
                lines => format!("{}:\n  {}", fact.label, lines.join("\n  ")),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut blocks: Vec<Div> = facts
            .into_iter()
            .map(|fact| {
                let id = fact.id;
                v_flex()
                    .debug_selector(move || id.into())
                    .min_w_0()
                    .child(div().text_color(ui::muted()).child(fact.label))
                    .children(
                        fact.lines
                            .into_iter()
                            .map(|line| div().min_w_0().child(line)),
                    )
            })
            .collect();
        let label = text(cx, "workflows.session.aboutCopy");
        blocks.push(div().child(copy_button("about-copy", label, copied)));
        blocks
    }
}
