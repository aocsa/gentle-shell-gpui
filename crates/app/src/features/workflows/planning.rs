use super::drafts;
use super::session::{Choice, choice_card, choose_all, frame, tick};
use super::view::fill;
use super::*;
use crate::shared::{button::ActionButton, copy, language::text, ui};
use gentle_core::workflows::options::asked;
use gentle_core::workflows::{complete, field, list, literal, valid_topics};
use gpui_kit::component::{Selectable as _, h_flex, input::Textarea, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Planning {
    key: (String, u64, String),
    pub fields: Vec<(Entity<TextareaState>, bool)>,
    /// Topics a session unticked: they are not confirmed.
    left_out: BTreeSet<EntityId>,
    /// The step and the list of topics a session's fields were made from.
    proposed: Option<(String, Vec<Value>)>,
    pub section: usize,
    pub saved: Option<bool>,
}

fn input(
    value: String,
    window: &mut Window,
    cx: &mut Context<WorkflowsView>,
) -> Entity<TextareaState> {
    let field = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(1, 5)
            .default_value(value)
    });
    cx.subscribe(&field, |_, _, _: &InputEvent, cx| cx.notify())
        .detach();
    field
}

impl Planning {
    /// `keeps` for a session, whose picks outlast a new reading of the same list.
    pub fn prepare(
        &mut self,
        s: &Snapshot,
        machine: &str,
        keeps: bool,
        window: &mut Window,
        cx: &mut Context<WorkflowsView>,
    ) {
        let kind = s.current().map_or("", |n| n.r#type.as_str());
        let key = (s.id.clone(), s.seq, kind.to_string());
        if key == self.key {
            return;
        }
        if key.0 != self.key.0 {
            *self = Self::default();
        }
        self.key = key;
        // A question that is gone takes its draft along.
        let asked = |what: &str| {
            what.strip_prefix("q:")
                .is_some_and(|q| !s.questions.iter().any(|asked| asked == q))
        };
        drafts::forget(machine, &s.id, asked, cx);
        let proposed = (kind == "items" && keeps).then(|| {
            let name = s.current().and_then(|n| n.input.as_ref());
            let items = name.map_or(&[][..], |name| list(&s.structured[name]["items"]));
            (s.run.node.clone(), items.to_vec())
        });
        // While the proposed list is the same, the ticks, levels, names and
        // added topics stay.
        if proposed.is_some() && proposed == self.proposed {
            return;
        }
        self.proposed = None;
        self.fields.clear();
        self.left_out.clear();
        if s.run.status != "waiting_approval" {
            return;
        }
        for q in &s.questions {
            let key = [machine.to_owned(), s.id.clone(), format!("q:{q}")];
            let value = drafts::get(&key, cx).unwrap_or_default();
            let answer = input(value, window, cx);
            cx.subscribe(&answer, move |_, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value();
                    drafts::set(key.clone(), &value, cx);
                }
            })
            .detach();
            self.fields.push((answer, false));
        }
        if kind == "items"
            && let Some(name) = s.current().and_then(|n| n.input.as_ref())
        {
            for item in list(&s.structured[name]["items"]) {
                self.fields.push((
                    input(literal(field(item, "name")), window, cx),
                    item["complexity"] == "complex",
                ));
            }
        } else if s.takes_note() && s.actions().contains(&"rework") {
            self.fields.push((input(String::new(), window, cx), false));
        }
        self.proposed = proposed;
    }

    /// `topics` in place of the ones on screen, all ticked.
    pub(super) fn set_topics(
        &mut self,
        topics: &[(String, bool)],
        window: &mut Window,
        cx: &mut Context<WorkflowsView>,
    ) {
        self.left_out.clear();
        let topics = topics.iter();
        let fields = topics.map(|(name, complex)| (input(literal(name), window, cx), *complex));
        self.fields = fields.collect();
    }

    /// Each ticked topic's name and whether it is complex.
    pub fn ticked<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = (String, bool)> + 'a {
        self.fields
            .iter()
            .filter(|(field, _)| !self.left_out.contains(&field.entity_id()))
            .map(|(field, complex)| (field.read(cx).value().to_string(), *complex))
    }

    pub fn params(&self, s: &Snapshot, action: &str, cx: &App) -> Option<Value> {
        let mut params = json!({"id":s.id,"seq":s.seq});
        let values = || {
            self.fields
                .iter()
                .map(|(f, _)| f.read(cx).value().to_string())
                .collect::<Vec<_>>()
        };
        match action {
            "answers.submit" => {
                let answers = values();
                if !complete(&answers, s.questions.len()) {
                    return None;
                }
                params["answers"] = json!(answers);
            }
            "confirmed" => {
                let ticked: Vec<_> = self.ticked(cx).collect();
                let names: Vec<_> = ticked.iter().map(|(name, _)| name.clone()).collect();
                if !valid_topics(&names, s.current()?.max.as_u64()? as usize) {
                    return None;
                }
                let items = ticked.into_iter().map(|(name, complex)| {
                    let complexity = if complex { "complex" } else { "simple" };
                    json!({"name":name,"complexity":complexity})
                });
                params["items"] = Value::Array(items.collect());
            }
            "rework" if s.takes_note() => {
                let note = values();
                let empty = note.iter().all(|note| note.trim().is_empty());
                if complete(&note, 1) {
                    params["note"] = json!(note[0]);
                } else if s.requires_note() || !empty {
                    return None;
                }
            }
            _ => {}
        }
        Some(params)
    }

    /// `view` renders a session's questions; the Workflows screen's stay as sent.
    pub fn form(&self, s: &Snapshot, view: &WorkflowsView, cx: &Context<WorkflowsView>) -> Div {
        let max = s.current().and_then(|n| n.max.as_u64()).unwrap_or(0) as usize;
        let topics = s.actions().contains(&"confirmed");
        let mut card = v_flex().gap_2().min_w_0();
        if topics {
            card = card.child(copy::text("topic-models", text(cx, "workflows.models")));
            if let Some(gate) = s.current() {
                for (level, key) in [
                    ("simple", "workflows.simple"),
                    ("complex", "workflows.complex"),
                ] {
                    if let Some(model) = s.run.template.topic_model(gate, level) {
                        let said = format!("{}: {}", text(cx, key), literal(model));
                        let said = copy::text(format!("topic-model-{level}"), said);
                        card = card.child(div().text_xs().text_color(ui::muted()).child(said));
                    }
                }
            }
        }
        for (i, (state, complex)) in self.fields.iter().enumerate() {
            let (selector, label) = if topics {
                (
                    "workflow-topic",
                    format!("{} {}", text(cx, "workflows.topic"), i + 1),
                )
            } else if let Some(q) = s.questions.get(i) {
                ("workflow-answer", literal(q))
            } else if s.requires_note() {
                ("workflow-note", text(cx, "workflows.note"))
            } else {
                ("workflow-note", text(cx, "workflows.session.whatChanges"))
            };
            let entry = div()
                .id((selector, i))
                .debug_selector(move || selector.into())
                .aria_label(label.clone())
                .min_w_0()
                .child(Textarea::new(state).w_full());
            if topics {
                let mut choice = h_flex().gap_1();
                for (value, key) in [(false, "workflows.simple"), (true, "workflows.complex")] {
                    choice = choice.child(
                        ActionButton::new((key, i))
                            .copyable()
                            .debug_selector(move || {
                                if value {
                                    "workflow-complex"
                                } else {
                                    "workflow-simple"
                                }
                                .into()
                            })
                            .small()
                            .label(text(cx, key))
                            .selected(*complex == value)
                            .aria_label(format!("{label}: {}", text(cx, key)))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some((_, complex)) = v.planning.fields.get_mut(i) {
                                    *complex = value;
                                }
                                cx.notify();
                            })),
                    );
                }
                card = card.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .w_full()
                        .child(entry.flex_1().min_w(rems(10.)))
                        .child(choice)
                        .child(
                            ActionButton::new(("remove-topic", i))
                                .copyable()
                                .small()
                                .label(text(cx, "workflows.remove"))
                                .disabled(self.fields.len() <= 1)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if v.planning.fields.len() > 1 && i < v.planning.fields.len() {
                                        v.planning.fields.remove(i);
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            } else {
                let rendered = s.questions.get(i).and_then(|q| {
                    view.offered(i, q, state, cx)
                        .map(IntoElement::into_any_element)
                        .or_else(|| view.prose("question", i, q, cx))
                });
                let entry = entry.when(view.seek == Some(state.entity_id()), |entry| {
                    entry.relative().child(view.sought(cx))
                });
                card = match rendered {
                    Some(question) => card.child(question),
                    None => {
                        let words = copy::text(format!("asked-label-{i}"), label.clone());
                        let block = div().child(words);
                        let id = format!("asked-block-{i}");
                        card.child(copy::hover(id, block, copy::of(label), cx))
                    }
                }
                .child(entry);
            }
        }
        if topics {
            card = card.child(
                h_flex().child(
                    ActionButton::new("add-topic")
                        .copyable()
                        .small()
                        .label(text(cx, "workflows.add"))
                        .disabled(self.fields.len() >= max)
                        .on_click(cx.listener(move |v, _, window, cx| {
                            if v.planning.fields.len() < max {
                                v.planning
                                    .fields
                                    .push((input(String::new(), window, cx), false));
                            }
                            cx.notify();
                        })),
                ),
            );
            if self.params(s, "confirmed", cx).is_none() {
                let said = text(cx, "workflows.invalidTopics").replace("{n}", &max.to_string());
                let said = copy::text("invalid-topics", said);
                card = card.child(div().text_color(ui::warning()).child(said));
            }
        }
        card
    }
}

impl WorkflowsView {
    /// A session's question that offers options: what is asked, a card for
    /// each option, and all of it behind a fold. Picking one only writes it in
    /// the answer's field, which stays the person's and is what gets sent.
    fn offered(
        &self,
        i: usize,
        question: &str,
        answer: &Entity<TextareaState>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        self.reader()?;
        let question = literal(question);
        let asked = asked(&question)?;
        let written = answer.read(cx).value().to_string();
        let cards = asked.options.into_iter().enumerate().map(|(n, offer)| {
            let id = format!("ask-{i}-option-{n}");
            let mut choice = Choice::new(
                id.clone(),
                format!("{id}-picked"),
                offer.text.clone(),
                written == offer.text,
            );
            choice.letter = char::from_digit(n as u32 + 10, 36);
            choice.what = offer.recommended.then(|| {
                let said = text(cx, "workflows.session.recommended");
                choice.written.push(said.clone());
                let said = copy::text(format!("{id}-recommended-text"), said).pressed();
                h_flex()
                    .child(
                        copy::chip(said, ui::success())
                            .debug_selector(move || format!("{id}-recommended")),
                    )
                    .into_any_element()
            });
            let answer = answer.clone();
            let pick = move |_: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                // Undoable, for what the person had written.
                answer.update(cx, |field, cx| {
                    field.replace_all(offer.text.clone(), window, cx)
                });
            };
            choice_card(choice, pick, cx)
        });
        let first = self.prose_or("asked-first", i, &asked.question, cx);
        let cards: Vec<_> = cards.collect();
        let whole = self.detail_fold(
            format!("ask:{i}"),
            text(cx, "workflows.session.fullQuestion"),
            || {
                div()
                    .min_w_0()
                    .child(self.prose_or("question", i, &question, cx))
            },
            cx,
        );
        Some(
            v_flex()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .debug_selector(move || format!("ask-{i}-question"))
                        .min_w_0()
                        .child(first),
                )
                .children(cards)
                .child(whole),
        )
    }

    fn set_level(&mut self, i: usize, complex: bool, cx: &mut Context<Self>) {
        if let Some((_, level)) = self.planning.fields.get_mut(i) {
            *level = complex;
        }
        cx.notify();
    }

    /// A session's topics: a row each, confirmed while ticked.
    pub(super) fn topic_cards(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let max = s.current().and_then(|n| n.max.as_u64()).unwrap_or(0) as usize;
        let fields = &self.planning.fields;
        let ids: Vec<EntityId> = fields.iter().map(|(f, _)| f.entity_id()).collect();
        let all = ids.iter().all(|id| !self.planning.left_out.contains(id));
        // All together only while the step takes that many.
        let every = (fields.len() <= max && !fields.is_empty()).then(|| {
            let ids = ids.clone();
            choose_all(
                all,
                move |view, _, _| {
                    view.planning.left_out = if all {
                        ids.iter().copied().collect()
                    } else {
                        Default::default()
                    };
                },
                cx,
            )
        });
        // Which model each level means, said once for every topic.
        let models = [
            ("simple", "workflows.simple"),
            ("complex", "workflows.complex"),
        ]
        .into_iter()
        .filter_map(|(level, key)| {
            let model = s.run.template.topic_model(s.current()?, level)?;
            Some(format!("{}: {}", text(cx, key), literal(model)))
        })
        .collect::<Vec<_>>()
        .join(" · ");
        let mut list = v_flex().gap_2().min_w_0().child(
            h_flex()
                .debug_selector(|| "topic-head".into())
                .items_start()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .text_color(ui::muted())
                        .child(copy::text("topic-models", text(cx, "workflows.models")))
                        .when(!models.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_xs()
                                    .child(copy::text("topic-model-names", models)),
                            )
                        }),
                )
                .children(every),
        );
        for (i, (state, complex)) in fields.iter().enumerate() {
            let id = state.entity_id();
            let n = [("{n}", (i + 1).to_string())];
            let number = format!("{} {}", text(cx, "workflows.topic"), i + 1);
            let name = literal(&state.read(cx).value());
            let checked = !self.planning.left_out.contains(&id);
            // The checkbox goes by the topic's text, or its number while empty.
            let ticked = tick(
                format!("topic-{i}"),
                format!("topic-{i}-picked"),
                if name.trim().is_empty() { number } else { name },
                checked,
                move |view, _, _| {
                    if !view.planning.left_out.remove(&id) {
                        view.planning.left_out.insert(id);
                    }
                },
                cx,
            );
            let field = div()
                .debug_selector(move || format!("topic-{i}-name"))
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div().debug_selector(|| "workflow-topic".into()).child(
                        Textarea::new(state)
                            .aria_label(fill(cx, "workflows.session.topicNameOf", &n))
                            .w_full(),
                    ),
                );
            let level = ui::segmented_keys(
                "topic-level",
                fill(cx, "workflows.session.levelOf", &n),
                &[text(cx, "workflows.simple"), text(cx, "workflows.complex")],
                Some(usize::from(*complex)),
                {
                    let weak = cx.entity().downgrade();
                    move |ix: &usize, _, cx| {
                        let complex = *ix == 1;
                        _ = weak.update(cx, |view, cx| view.set_level(i, complex, cx));
                    }
                },
            );
            // One row; in a narrow pane the level goes under the name.
            let row = h_flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_2()
                .px_3()
                .py_1p5()
                .child(
                    h_flex()
                        .flex_grow(1.)
                        .flex_basis(rems(16.))
                        .min_w_0()
                        .gap_2()
                        .child(ticked)
                        .child(field),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("topic-{i}-level")))
                        .debug_selector(move || format!("topic-{i}-level"))
                        .flex_none()
                        .child(level),
                );
            list = list.child(
                frame(checked)
                    .debug_selector(move || format!("topic-{i}-card"))
                    .child(row),
            );
        }
        list.child(
            h_flex().child(
                ui::tab_stop(ActionButton::new("add-topic").copyable())
                    .small()
                    .debug_selector(|| "add-topic".into())
                    .label(text(cx, "workflows.add"))
                    .disabled(fields.len() >= max)
                    .on_click(cx.listener(move |v, _, window, cx| {
                        if v.planning.fields.len() < max {
                            v.planning
                                .fields
                                .push((input(String::new(), window, cx), false));
                        }
                        cx.notify();
                    })),
            ),
        )
    }
}
