//! The page a new workflow starts from: a card for each workflow, what will
//! happen, then the goal, the folder, what only that workflow needs and Start.
//! What it says of each one is gentle-core's `kinds` table.
use super::session::frame;
use super::view::{fill, import_hint};
use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::paths::folder_name;
use gentle_core::workflows::{kinds, literal, step_words};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, h_flex,
    input::{IndentInline, OutdentInline, Textarea},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;

/// What choosing a card asks for.
#[derive(Clone)]
enum Pick {
    Revision(Revision),
    /// The built-in graphs, while no imported one stands for them.
    Implementation,
    Benchmark,
}

struct Card {
    /// Its element and test name, and the name of its mark when chosen.
    id: String,
    mark: String,
    slug: String,
    version: u64,
    kind: Option<&'static kinds::Kind>,
    /// What an unknown one calls itself.
    own: String,
    pick: Pick,
}

/// The most lines the goal shows before it scrolls, as in the chat's input.
pub(super) const GOAL_ROWS: usize = 10;

fn icon(name: &str) -> IconName {
    match name {
        "ListTodo" => IconName::ListTodo,
        "Hammer" => IconName::Hammer,
        "GitBranch" => IconName::GitBranch,
        "GitPullRequest" => IconName::GitPullRequest,
        "Upload" => IconName::Upload,
        "Gauge" => IconName::Gauge,
        "FileText" => IconName::FileText,
        "Sparkles" => IconName::Sparkles,
        _ => IconName::Workflow,
    }
}

impl WorkflowsView {
    /// The known workflow the form shows, if it is one.
    fn shown_kind(&self, page: &Page) -> Option<&'static kinds::Kind> {
        if self.builtin_chosen(page) {
            kinds::of("implementation")
        } else if self.bench_chosen(page) {
            kinds::of("benchmark-optimization")
        } else {
            let path = page.template.path_ids();
            kinds::known(&page.revision.slug, Some(&path))
        }
    }

    /// The empty goal shows an example of what the chosen workflow takes, in a
    /// box of its size: a link needs one line, words some. Longer text makes
    /// it grow to what the chat's input takes, and then scrolls.
    pub(super) fn show_example(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.page else {
            return;
        };
        let key = self
            .shown_kind(page)
            .map_or(kinds::ANY_EXAMPLE, |kind| kind.example);
        let said = text(cx, key);
        if self.goal.read(cx).presentation().placeholder().as_ref() != said {
            let built_in = self.builtin_chosen(page) || self.bench_chosen(page);
            let link = !built_in && page.template.repository == "pull-request";
            let rows = if link { 1 } else { 3 };
            self.goal.update(cx, |field, cx| {
                field.set_placeholder(said, window, cx);
                field.set_auto_grow(rows, GOAL_ROWS, cx);
            });
        }
    }

    fn cards(&self, page: &Page) -> Vec<Card> {
        let mut cards: Vec<Card> = page
            .catalog
            .iter()
            .map(|revision| {
                let slug = revision.slug.clone();
                // Read for the one shown, learned for the others.
                let (name, path) = if *revision == page.revision {
                    let path = page.template.path_ids();
                    (page.template.name.clone(), Some(path))
                } else {
                    match page.service.shape(revision) {
                        Some((name, path)) => (name.clone(), Some(path.clone())),
                        None => (None, None),
                    }
                };
                Card {
                    id: format!("template-{slug}"),
                    mark: format!("template-picked-{slug}"),
                    version: revision.version,
                    kind: kinds::known(&slug, path.as_deref()),
                    own: name.unwrap_or_else(|| step_words(&slug)),
                    pick: Pick::Revision(revision.clone()),
                    slug,
                }
            })
            .collect();
        let graph = |slug: &str, what: &str, pick| Card {
            id: format!("workflow-{what}"),
            mark: format!("workflow-picked-{what}"),
            slug: slug.into(),
            version: 0,
            kind: kinds::of(slug),
            own: String::new(),
            pick,
        };
        if page.service.builtin(&page.catalog) {
            cards.push(graph(
                "implementation",
                "implementation",
                Pick::Implementation,
            ));
        }
        if page.service.builtin_optimization(&page.catalog) {
            let slug = "benchmark-optimization";
            cards.push(graph(slug, "optimization", Pick::Benchmark));
        }
        cards.sort_by_key(|card| (kinds::place(&card.slug), card.version));
        cards
    }

    fn picked(&self, page: &Page, card: &Card) -> bool {
        match &card.pick {
            // Marked at once, though its page is still to be read.
            Pick::Revision(revision) => {
                revision == self.choice.as_ref().unwrap_or(&page.revision)
                    && !self.builtin_chosen(page)
                    && !self.bench_chosen(page)
            }
            Pick::Implementation => self.builtin_chosen(page),
            Pick::Benchmark => self.bench_chosen(page),
        }
    }

    /// What is typed stays; the cursor goes to it.
    fn choose(&mut self, pick: &Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.goal.focus_handle(cx).focus(window, cx);
        self.implementation.chosen = matches!(pick, Pick::Implementation);
        self.optimization.chosen = matches!(pick, Pick::Benchmark);
        if let Pick::Revision(revision) = pick {
            self.choice = Some(revision.clone());
            self.generation += 1;
            self.refresh(cx);
        }
        cx.notify();
    }

    /// How many cards go side by side here.
    fn columns(&self, cx: &App) -> u16 {
        let rem = f32::from(cx.theme().font_size);
        let width = self.session.as_ref().map_or(self.screen_width, |s| s.width);
        // The page's own padding is a rem on each side. Not measured yet: wide.
        let room = width.map_or(50., |width| f32::from(width) / rem - 2.);
        kinds::columns(room) as u16
    }

    fn card(&self, card: Card, picked: bool, twice: bool, cx: &Context<Self>) -> Div {
        let Card {
            id,
            mark,
            slug,
            version,
            kind,
            own,
            pick,
        } = card;
        let name = kind.map_or_else(|| literal(&own), |kind| text(cx, kind.name));
        let about = kind.map(|kind| text(cx, kind.about));
        let quiet = kind.is_some_and(|kind| kind.text_only);
        let glyph = icon(kind.map_or("", |kind| kind.icon));
        let words = |part: &str, said: String| copy::text(format!("{id}-{part}"), said).pressed();
        // A built-in graph has none.
        let version = (twice && version > 0).then(|| {
            let selector = format!("workflow-version-{slug}-{version}");
            let n = [("{n}", version.to_string())];
            div()
                .debug_selector(move || selector)
                .text_xs()
                .text_color(ui::muted())
                .child(words("version", fill(cx, "workflows.start.version", &n)))
        });
        let selector = id.clone();
        let title = h_flex()
            .min_w_0()
            .items_start()
            .gap_2()
            .child(div().flex_none().pt(px(2.)).child(
                Icon::new(glyph).small().text_color(if picked {
                    ui::accent()
                } else {
                    ui::muted()
                }),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!quiet, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(quiet, |d| d.text_color(ui::muted()))
                    .child(words("name", name.clone())),
            );
        let head = ui::tab_stop(v_flex().id(SharedString::from(id.clone())))
            .debug_selector(move || selector)
            .role(Role::RadioButton)
            .aria_label(name)
            .when_some(about.clone(), |head, about| head.aria_description(about))
            .aria_toggled(if picked {
                Toggled::True
            } else {
                Toggled::False
            })
            .size_full()
            .min_w_0()
            .px_2()
            .py_1()
            .rounded_xl()
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .child(title)
            .children(about.map(|about| {
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(words("about", about))
            }))
            .children(version)
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                if event.click_count() <= 1 {
                    view.choose(&pick, window, cx);
                }
            }))
            .test_support();
        frame(picked)
            .when(picked, |card| card.debug_selector(move || mark))
            .child(head)
    }

    /// What will happen, those steps that wait for the person marked.
    fn happens(&self, page: &Page, cx: &App) -> Div {
        let steps: Vec<(String, bool)> = match self.shown_kind(page) {
            Some(kind) => kind
                .steps
                .iter()
                .map(|step| (text(cx, step.key), step.you))
                .collect(),
            None => page
                .template
                .path_nodes()
                .into_iter()
                .map(|node| (literal(&node.name()), node.waits()))
                .collect(),
        };
        let you = text(cx, "workflows.start.you");
        let chips = steps.into_iter().enumerate().map(|(n, (word, yours))| {
            let id = format!("workflow-step-{n}");
            let said = match yours {
                true => format!("{word} · {you}"),
                false => word,
            };
            let color = if yours { ui::warning() } else { ui::muted() };
            let selector = id.clone();
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || selector)
                .role(Role::ListItem)
                .aria_label(said.clone())
                .min_w_0()
                .child(ui::chip_frame(color).child(copy::text(format!("{id}-text"), said)))
        });
        v_flex()
            .gap_1()
            .min_w_0()
            .debug_selector(|| "workflow-happens".into())
            .child(
                div()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(copy::text("happens", text(cx, "workflows.start.happens"))),
            )
            .child(h_flex().flex_wrap().gap_1().min_w_0().children(chips))
    }

    /// The question, the cards and what the chosen one will do.
    pub(super) fn chooser(&self, page: &Page, cx: &Context<Self>) -> Div {
        let columns = self.columns(cx);
        let cards = self.cards(page);
        let slugs: Vec<String> = cards.iter().map(|card| card.slug.clone()).collect();
        let (mut main, mut texts) = (vec![], vec![]);
        for card in cards {
            let picked = self.picked(page, &card);
            let twice = slugs.iter().filter(|slug| **slug == card.slug).count() > 1;
            let quiet = card.kind.is_some_and(|kind| kind.text_only);
            let drawn = self.card(card, picked, twice, cx);
            match quiet {
                true => texts.push(drawn),
                false => main.push(drawn),
            }
        }
        let grid = |cards: Vec<Div>| div().grid().grid_cols(columns).gap_2().children(cards);
        let question = text(cx, "workflows.start.question");
        let mut chooser = v_flex()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .debug_selector(|| "workflow-question".into())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(copy::text("question", question.clone())),
            )
            .child(
                v_flex()
                    .id("workflow-cards")
                    .role(Role::RadioGroup)
                    .aria_label(question)
                    .gap_2()
                    .min_w_0()
                    .child(grid(main))
                    .when(!texts.is_empty(), |cards| {
                        cards
                            .child(
                                div()
                                    .debug_selector(|| "workflow-text-only".into())
                                    .text_xs()
                                    .text_color(ui::muted())
                                    .child(copy::text(
                                        "text-only",
                                        text(cx, "workflows.start.textOnly"),
                                    )),
                            )
                            .child(grid(texts))
                    }),
            )
            .children(import_hint(page, self.host.name(cx), cx));
        // What shows below is still the last one's; Start waits.
        if self.choice.as_ref().unwrap_or(&page.revision) != &page.revision
            && self.poll_error.is_none()
        {
            let said = text(cx, "workflows.start.loading");
            chooser = chooser.child(
                self.waiting("loading-template", said)
                    .debug_selector(|| "template-loading".into()),
            );
        }
        // A session has no editor: closing its tab would drop a draft unasked.
        // The built-in graphs are not templates of the catalog.
        if self.session.is_none() && !self.builtin_chosen(page) && !self.bench_chosen(page) {
            chooser = chooser.child(h_flex().child(self.edit_button(page, cx)));
        }
        chooser.child(self.happens(page, cx))
    }

    fn edit_button(&self, page: &Page, cx: &Context<Self>) -> ActionButton {
        // A run may still be pinned to an older revision. Edit the latest.
        let latest = page
            .catalog
            .iter()
            .filter(|r| r.slug == page.revision.slug)
            .max_by_key(|r| r.version)
            .unwrap_or(&page.revision)
            .clone();
        ActionButton::new("workflow-edit")
            .copyable()
            .small()
            .debug_selector(|| "workflow-edit".into())
            .label(text(cx, "workflows.edit"))
            .disabled(
                self.sending
                    || self.failure.is_some()
                    || self.choice.as_ref() != Some(&page.revision),
            )
            .on_click(cx.listener(move |v, _, window, cx| {
                let request = Request {
                    method: "templates.get".into(),
                    params: json!(latest),
                };
                v.send(Some(request), window, cx);
            }))
    }

    /// The goal and what it is called.
    pub(super) fn goal_field(&self, key: &'static str, cx: &App) -> Div {
        let label = text(cx, key);
        v_flex()
            .gap_1()
            .min_w_0()
            .child(copy::label("launcher-goal", label.clone()))
            .child(
                div()
                    .debug_selector(|| "workflow-goal".into())
                    .child(Textarea::new(&self.goal).aria_label(label).w_full()),
            )
    }

    /// The folder as one quiet row; "Change" brings its field and picker. A
    /// folder that cannot be used shows them by itself. A session that starts
    /// workflows only in this folder offers no other one.
    pub(super) fn folder_row(&self, cx: &Context<Self>) -> Div {
        let remote = self.host.remote();
        let path = self.folder.read(cx).value().to_string();
        let usable = match remote {
            true => path.starts_with('/'),
            false => std::path::Path::new(&path).is_absolute(),
        };
        let only = self.session.as_ref().is_some_and(|s| s.only_in(&path));
        let open = (self.folder_open && !only) || !usable;
        let change = ActionButton::new("workflow-folder-change")
            .copyable()
            .ghost()
            .small()
            .debug_selector(|| "workflow-folder-change".into())
            .selected(open)
            .label(text(cx, "workflows.start.change"))
            .on_click(cx.listener(|view, _, _, cx| {
                view.folder_open = !view.folder_open;
                cx.notify();
            }));
        let shown = literal(&path);
        let row = h_flex()
            .gap_2()
            .min_w_0()
            .items_center()
            .debug_selector(|| "workflow-folder".into())
            .child(Icon::new(IconName::Folder).small().text_color(ui::muted()))
            .child(
                div()
                    .debug_selector(|| "workflow-folder-name".into())
                    .max_w(relative(0.4))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(copy::text("folder-name", literal(folder_name(&path)))),
            )
            .child(
                div()
                    .debug_selector(|| "workflow-folder-path".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .text_color(ui::muted())
                    .child(copy::text("folder-path", shown).copies(copy::of(path))),
            )
            .when(!only, |row| row.child(change));
        v_flex().gap_2().min_w_0().child(row).when(open, |folder| {
            folder.child(form::repository_field(&self.folder, remote, cx))
        })
    }
}

/// What is filled in under the cards. Tab leaves its boxes for the next
/// control, so that the keyboard reaches everything.
pub(super) fn details_card() -> Div {
    ui::card()
        .gap_3()
        .p_3()
        .capture_action(|_: &IndentInline, window, cx| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &OutdentInline, window, cx| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
}

/// Start, one sentence on what it does, and the rest of it quietly. Each
/// sentence is (test name, catalog key).
pub(super) fn start_row(
    start: ActionButton,
    said: (&'static str, &'static str),
    mark: Option<&'static str>,
    quiet: &[(&'static str, &'static str)],
    cx: &App,
) -> Div {
    let sentence = |(name, key): (&'static str, &'static str)| {
        div()
            .debug_selector(move || name.into())
            .min_w_0()
            .child(copy::text(name, text(cx, key)))
    };
    v_flex()
        .gap_1()
        .min_w_0()
        .debug_selector(|| "workflow-start-row".into())
        .child(
            h_flex().flex_wrap().gap_2().child(start).child(
                div()
                    .flex_1()
                    .min_w(rems(12.))
                    .when_some(mark, |d, mark| d.debug_selector(move || mark.into()))
                    .child(sentence(said)),
            ),
        )
        .when(!quiet.is_empty(), |row| {
            row.child(
                v_flex()
                    .min_w_0()
                    .text_xs()
                    .text_color(ui::muted())
                    .children(quiet.iter().copied().map(sentence)),
            )
        })
}

impl WorkflowsView {
    /// The form of the chosen workflow, and apart from it the row with
    /// Start, which a session keeps in sight.
    pub(super) fn launcher(&self, page: &Page, cx: &Context<Self>) -> (Div, Div) {
        let chooser = self.chooser(page, cx);
        if self.implementing(page) {
            return self.implementation_launcher(page, chooser, cx);
        }
        if self.optimizing(page) {
            return self.optimization_launcher(page, chooser, cx);
        }
        // The built-in template of this name measures nothing: say so where
        // measured optimization could be meant.
        let drafts_only = page.service.optimization
            && page.revision.builtin
            && page.revision.slug == "optimization";
        let form = &self.forms[&page.form_key()];
        let pull = page.template.repository == "pull-request";
        let local = page.template.local_review();
        let valid = form.params(page, cx).is_some()
            && (!pull
                || gentle_core::workflows::review::valid_pull(self.goal.read(cx).value().as_ref()));
        let disabled = !valid
            || self.poll_error.is_some()
            || self.sending
            || self.failure.is_some()
            || self.choice.as_ref() != Some(&page.revision)
            || self.goal.read(cx).value().to_string().trim().is_empty();
        // Where the first step is an agent's, Start goes on by itself until
        // it needs the person. A loop is entered at once.
        let starts = page.template.nodes.iter().any(|node| {
            node.id == page.template.entry
                && matches!(node.r#type.as_str(), "agent" | "fanout" | "items" | "loop")
        });
        let text_only = !local
            && !pull
            && page.template.repository != "read"
            && !page.template.needs_repository();
        let link = gentle_core::workflows::review::pull_link(self.goal.read(cx).value().as_ref())
            .filter(|_| text_only);
        let revision = page.revision.clone();
        let start = self.start_button(disabled, cx).on_click(cx.listener(
            move |view, event: &ClickEvent, window, cx| {
                let goal = view.goal.read(cx).value().to_string();
                if event.click_count() <= 1
                    && !goal.trim().is_empty()
                    && let Some(page) = &view.page
                    && page.revision == revision
                    && let Some(request) = view.forms[&page.form_key()].create(page, goal, cx)
                {
                    view.send(Some(request), window, cx);
                }
            },
        ));
        let then = match starts {
            true => ("note-runs", "workflows.start.note.runs"),
            false => ("note-creates", "workflows.start.note.creates"),
        };
        let (said, quiet) = if local {
            (
                ("note-nothingPosted", "workflows.start.note.nothingPosted"),
                vec![("note-committed", "workflows.start.note.committed")],
            )
        } else if pull {
            (("note-readsPull", "workflows.start.note.readsPull"), vec![])
        } else if page.template.repository == "read" {
            (then, vec![("note-noBuild", "workflows.start.note.noBuild")])
        } else if page.template.needs_repository() {
            (
                then,
                vec![("note-lastCommit", "workflows.start.note.lastCommit")],
            )
        } else {
            (
                then,
                vec![("note-textOnly", "workflows.start.note.textOnly")],
            )
        };
        let mark = if local {
            Some("local-note")
        } else {
            (starts && !pull).then_some("launch-note-starts")
        };
        let details = details_card()
            .when(drafts_only, |card| {
                card.child(
                    div()
                        .debug_selector(|| "opt-draft-note".into())
                        .text_color(ui::warning())
                        .child(copy::text(
                            "launcher-draft-note",
                            text(cx, "workflows.start.draftsOnly"),
                        )),
                )
            })
            .child(self.goal_field(
                if pull {
                    "workflows.prRef"
                } else {
                    "workflows.goal"
                },
                cx,
            ))
            .when(pull && !valid, |c| {
                c.child(div().text_color(ui::warning()).child(copy::text(
                    "launcher-example",
                    text(cx, "workflows.example"),
                )))
            })
            .when_some(link, |card, link| {
                card.child(self.pull_hint(page, link, cx))
            })
            .when(page.template.needs_repository(), |card| {
                card.child(self.folder_row(cx))
            })
            .when(local || page.template.params.is_some(), |card| {
                card.child(form.render(&page.template, page.service.fixes, cx))
            });
        (
            v_flex().flex_none().gap_3().child(chooser).child(details),
            start_row(start, said, mark, &quiet, cx),
        )
    }

    /// The one primary button of the page.
    pub(super) fn start_button(&self, disabled: bool, cx: &App) -> ActionButton {
        ActionButton::new("workflow-start")
            .copyable()
            .primary()
            .small()
            .label(text(
                cx,
                if self.creating {
                    "workflows.creating"
                } else {
                    "workflows.start"
                },
            ))
            .disabled(disabled)
            .debug_selector(move || {
                if disabled {
                    "start-disabled"
                } else {
                    "start-ready"
                }
                .into()
            })
    }

    /// A text-only workflow cannot open a pull request: offer the one that can.
    fn pull_hint(&self, page: &Page, link: String, cx: &Context<Self>) -> Div {
        let review = page
            .catalog
            .iter()
            .filter(|r| r.slug == "pr-review")
            .max_by_key(|r| r.version)
            .cloned();
        v_flex()
            .gap_2()
            .min_w_0()
            .debug_selector(|| "pull-hint".into())
            .child(
                div()
                    .text_color(ui::warning())
                    .child(copy::text("pull-hint-text", text(cx, "workflows.pullHint"))),
            )
            .when_some(review, |hint, review| {
                hint.child(
                    h_flex().child(
                        ActionButton::new("pull-hint-use")
                            .copyable()
                            .small()
                            .debug_selector(|| "pull-hint-use".into())
                            .label(text(cx, "workflows.pullHintUse"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.choice = Some(review.clone());
                                let link = link.clone();
                                view.goal.update(cx, |s, cx| s.set_value(link, window, cx));
                                view.generation += 1;
                                view.refresh(cx);
                                cx.notify();
                            })),
                    ),
                )
            })
    }
}
