use super::session::{Look, Reader};
use super::*;
use crate::shared::{button::ActionButton, language::text, ui};
use gentle_core::workflows::{complete, field, list, literal, valid_topics};
use gpui_kit::component::{Selectable as _, h_flex, input::Textarea, v_flex};
use std::collections::BTreeMap;

// The workspace drops the overlay on close. Keep only pending answer text in memory,
// never window-bound input entities. A new question batch has a new history length.
#[derive(Default)]
struct Answers(BTreeMap<(String, usize, usize, String), String>);
impl Global for Answers {}

#[derive(Default)]
pub(super) struct Planning {
    key: (String, u64, String),
    pub fields: Vec<(Entity<TextareaState>, bool)>,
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
    pub fn prepare(&mut self, s: &Snapshot, window: &mut Window, cx: &mut Context<WorkflowsView>) {
        let kind = s.current().map_or("", |n| n.r#type.as_str());
        let key = (s.id.clone(), s.seq, kind.to_string());
        if key == self.key {
            return;
        }
        if key.0 != self.key.0 {
            *self = Self::default();
        }
        self.key = key;
        self.fields.clear();
        cx.default_global::<Answers>()
            .0
            .retain(|(id, n, _, _), _| id != &s.id || *n >= s.history.len());
        if s.run.status != "waiting_approval" {
            return;
        }
        for (i, q) in s.questions.iter().enumerate() {
            let k = (s.id.clone(), s.history.len(), i, q.clone());
            let value = cx
                .global::<Answers>()
                .0
                .get(&k)
                .cloned()
                .unwrap_or_default();
            let answer = input(value, window, cx);
            cx.subscribe(&answer, move |_, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    cx.global_mut::<Answers>().0.insert(k.clone(), value);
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
        } else if s.requires_note() && s.actions().contains(&"rework") {
            self.fields.push((input(String::new(), window, cx), false));
        }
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
                let names = values();
                if !valid_topics(&names, s.current()?.max.as_u64()? as usize) {
                    return None;
                }
                let items = names.iter().zip(&self.fields).map(|(name, (_, complex))| {
                    let complexity = if *complex { "complex" } else { "simple" };
                    json!({"name":name,"complexity":complexity})
                });
                params["items"] = Value::Array(items.collect());
            }
            "rework" if s.requires_note() => {
                let note = values();
                if !complete(&note, 1) {
                    return None;
                }
                params["note"] = json!(note[0]);
            }
            _ => {}
        }
        Some(params)
    }

    /// `reader` renders a session's questions; the Workflows screen has none.
    pub fn form(&self, s: &Snapshot, reader: Option<&Reader>, cx: &Context<WorkflowsView>) -> Div {
        let max = s.current().and_then(|n| n.max.as_u64()).unwrap_or(0) as usize;
        let topics = s.actions().contains(&"confirmed");
        let mut card = v_flex().gap_2().min_w_0();
        if topics {
            card = card.child(text(cx, "workflows.models"));
            if let Some(gate) = s.current() {
                for (level, key) in [
                    ("simple", "workflows.simple"),
                    ("complex", "workflows.complex"),
                ] {
                    if let Some(model) = s.run.template.topic_model(gate, level) {
                        card = card.child(div().text_xs().text_color(ui::muted()).child(format!(
                            "{}: {}",
                            text(cx, key),
                            literal(model)
                        )));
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
            } else {
                ("workflow-note", text(cx, "workflows.note"))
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
                let rendered = reader.zip(s.questions.get(i)).and_then(|(reader, q)| {
                    reader.show(("question", i.to_string()), "", q, Look::Prose, cx)
                });
                card = match rendered {
                    Some(question) => card.child(question),
                    None => card.child(label),
                }
                .child(entry);
            }
        }
        if topics {
            card = card.child(
                h_flex().child(
                    ActionButton::new("add-topic")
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
                card =
                    card.child(div().text_color(ui::warning()).child(
                        text(cx, "workflows.invalidTopics").replace("{n}", &max.to_string()),
                    ));
            }
        }
        card
    }
}
