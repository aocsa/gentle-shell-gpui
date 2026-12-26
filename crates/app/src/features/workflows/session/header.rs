//! The session's header: the run, where it runs, its state, Progress and the
//! menu that holds the run's own controls.
use super::super::view::fill;
use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::paths::folder_name;
use gentle_core::workflows::literal;
use gentle_core::workflows::read::is_pr_store;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;

/// The run's controls the menu holds, with each one's test name and label.
const CONTROLS: [(&str, &str, &str); 4] = [
    ("runs.pause", "session-pause", "workflows.pause"),
    ("runs.resume", "session-resume", "workflows.resume"),
    (
        "runs.cancel",
        "session-cancel",
        "workflows.session.cancelMenu",
    ),
    // A gate's own answer of the same name.
    ("cancel", "session-cancel", "workflows.session.cancelMenu"),
];

impl WorkflowsView {
    pub(super) fn header(&self, run: Option<&Snapshot>, shown: bool, cx: &Context<Self>) -> Div {
        let context = self.context_line(run, cx);
        let state = run.map(|s| {
            // What the run was doing is not claimed once nothing answers.
            if self.poll_error.is_some() {
                div()
                    .debug_selector(|| "session-offline".into())
                    .child(copy::chip(
                        copy::text("offline", text(cx, "workflows.session.offline")),
                        ui::danger(),
                    ))
            } else {
                self.run_chip(s, cx)
            }
        });
        let name = v_flex()
            .flex_1()
            .min_w(rems(8.))
            .child(
                div()
                    .debug_selector(|| "session-title".into())
                    .truncate()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child({
                        // The goal it is named after, in full.
                        let title = self.session_title(cx);
                        let goal = self.shown_run().map(|s| match s.pull_title() {
                            // A review's goal is the address of its pull request.
                            Some(pull) => format!("{pull}\n{}", literal(&s.run.goal)),
                            None => literal(&s.run.goal),
                        });
                        let words = copy::text("title", title.clone());
                        words.copies(copy::of(goal.unwrap_or(title)))
                    }),
            )
            .children(context.map(|context| {
                div()
                    .debug_selector(|| "session-context".into())
                    .truncate()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(copy::text("context", context))
            }));
        // In a narrow pane the state and the actions take another row.
        h_flex()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_2()
            .text_color(ui::fg())
            .child(name)
            .children(state.map(|state| state.flex_none()))
            .children(run.map(|s| {
                // Reversed: the menu is drawn last, and Tab still goes from
                // Progress straight to the sidebar.
                ui::header_actions()
                    .flex_row_reverse()
                    .children(self.menu(s, cx))
                    .child(self.sidebar_toggle(shown, cx))
            }))
    }

    /// The workflow and where it runs: "Planning in sirius on zeno-01".
    pub(in crate::features::workflows) fn context_line(
        &self,
        run: Option<&Snapshot>,
        cx: &App,
    ) -> Option<String> {
        let repository = run.and_then(|s| s.run.repository.as_ref());
        let folder = match repository {
            Some(repository) => Some(repository.root.clone()),
            // Said before anything is read, where a machine is named.
            None if run.is_none() => self.repository(),
            None => None,
        };
        // A machine that can't be reached was never asked for a folder. A pull
        // request review is about its repository, never the engine's copy.
        let pull = run.and_then(Snapshot::pull_repository);
        let folder = folder
            .filter(|folder| !folder.is_empty() && !is_pr_store(folder))
            .map(|folder| literal(folder_name(&folder)));
        let folder = pull.or(folder).map(|folder| ("{folder}", folder));
        let workflow = run.map(|s| ("{workflow}", self.workflow_name(s, cx)));
        let machine = self.host.name(cx).map(|machine| ("{machine}", machine));
        let line = match (&workflow, &folder, &machine) {
            (Some(_), Some(_), None) => "workflows.session.context",
            (Some(_), Some(_), Some(_)) => "workflows.session.contextThere",
            (Some(_), None, Some(_)) => "workflows.session.workflowThere",
            (None, Some(_), Some(_)) => "workflows.session.folderThere",
            (Some((_, only)), None, None) | (None, None, Some((_, only))) => {
                return Some(only.clone());
            }
            (None, _, None) => return None,
        };
        let values: Vec<_> = [workflow, folder, machine].into_iter().flatten().collect();
        Some(fill(cx, line, &values))
    }

    /// Pause, resume and cancel, as far as the run offers them.
    fn menu(&self, s: &Snapshot, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let actions = s.actions();
        let entries: Vec<(&'static str, &'static str, String)> = CONTROLS
            .iter()
            .filter(|(action, ..)| actions.contains(action))
            .map(|(action, selector, label)| (*action, *selector, text(cx, label)))
            .collect();
        if entries.is_empty() {
            return None;
        }
        let disabled = self.sending || self.failure.is_some() || self.poll_error.is_some();
        let weak = cx.entity().downgrade();
        let trigger = ui::tab_stop(ActionButton::new("session-more").copyable())
            .small()
            .ghost()
            .icon(Icon::new(IconName::Ellipsis))
            .tooltip(text(cx, "workflows.session.more"))
            .debug_selector(|| "session-more".into());
        Some(
            trigger.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                entries
                    .iter()
                    .fold(menu, |menu, (action, selector, label)| {
                        let (action, selector) = (*action, *selector);
                        let (weak, label) = (weak.clone(), label.clone());
                        let item = PopupMenuItem::element(move |_, _| {
                            div()
                                .debug_selector(move || selector.into())
                                .when(action.ends_with("cancel"), |d| d.text_color(ui::danger()))
                                .child(label.clone())
                        });
                        menu.item(item.disabled(disabled).on_click(move |_, window, cx| {
                            _ = weak.update(cx, |view, cx| view.control(action, window, cx));
                        }))
                    })
            }),
        )
    }

    /// Press a control from the menu: the run as it stands now, and only while
    /// it still offers it. A cancel is only asked here; the dock confirms it.
    fn control(&mut self, action: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((s, _)) = self.page.as_ref().and_then(|p| p.detail.as_ref()) else {
            return;
        };
        if !s.actions().contains(&action) {
            return;
        }
        let mut shown = self.shown_action(s, action, cx);
        shown.ask_first();
        self.act(&shown, window, cx);
    }
}
