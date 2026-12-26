//! One benchmark optimization run: progress, the proposed changes, what was
//! measured and how it ended. No number is worded as more than it showed.
use super::super::diff::mono;
use super::super::session::{
    Choice, Look, Note, Reader, baselined, choice_card, choose_all, code, dragged,
};
use super::super::view::{fill, left_behind, line};
use super::*;
use crate::shared::copy;
use gentle_core::transcript::NoticeLevel;
use gentle_core::workflows::document::is_markdown;
use gentle_core::workflows::optimization::{
    Direction, Machine, Standing, Verdict, bar_key, current_standing, difference, measured_on,
    number, timed, unknown_fields, verdict,
};
use gentle_core::workflows::sidebar::optimization_stage;

/// Snapshot fields this screen has a place for.
const KNOWN: [&str; 28] = [
    "status",
    "stage",
    "round",
    "maxRounds",
    "feedback",
    "target",
    "host",
    "metric",
    "runs",
    "maxNoisePct",
    "benchmark",
    "commands",
    "protect",
    "branch",
    "base",
    "kept",
    "baseline",
    "list",
    "proposals",
    "rejected",
    "queue",
    "current",
    "changes",
    "offer",
    "question",
    "outcome",
    "leftovers",
    "sameOutput",
];
const KNOWN_CHANGE: [&str; 17] = [
    "id",
    "title",
    "mechanismKey",
    "round",
    "files",
    "run",
    "commit",
    "changed",
    "checks",
    "decision",
    "reason",
    "kept",
    "output",
    "touchesChecks",
    "touchesChecksCount",
    "touchesChecksNotes",
    "findings",
];

/// The service's sentences about edited files that the run's commands name.
fn notes(value: &Value) -> impl Iterator<Item = String> + '_ {
    list(value).iter().filter_map(Value::as_str).map(literal)
}

/// Why the run ended with nothing: one short line for each change tried.
fn why_nothing(card: Div, o: &Value, cx: &App) -> Div {
    let metric = &o["metric"];
    let time = timed(field(metric, "unit"), field(metric, "better"));
    let changes = list(&o["changes"]).iter().enumerate();
    changes.fold(card, |card, (i, change)| {
        let (tag, word, _) = decision(cx, change, None, time);
        let mut said = format!(
            "{} {}: {word}",
            literal(field(change, "id")),
            literal(field(change, "title"))
        );
        let reason = field(change, "reason");
        if !reason.is_empty() {
            said = format!("{said} · {}", literal(reason));
        }
        card.child(line(format!("opt-why-{i}-{tag}"), said))
    })
}

/// What reviewers still object to, one block each.
fn findings(
    prefix: &str,
    i: usize,
    value: &Value,
    reader: Option<&Reader>,
    cx: &Context<WorkflowsView>,
) -> Option<Div> {
    let found = list(value);
    if found.is_empty() {
        return None;
    }
    let each = found.iter().enumerate().map(|(j, finding)| {
        let selector = format!("{prefix}-finding-{i}-{j}");
        let (problem, mend) = (field(finding, "problem"), field(finding, "fix"));
        let fixed = |fix: String| fill(cx, "workflows.optFix", &[("{fix}", fix)]);
        let marked = is_markdown("", problem) || is_markdown("", mend);
        let body = format!("{problem}\n\n{}", fixed(mend.to_owned()));
        let place = ("opt-finding", format!("{prefix}-{i}-{j}"));
        let document = reader
            .filter(|_| marked)
            .and_then(|r| r.show(place, "finding.md", &body, Look::Prose, cx));
        let by = format!(
            "{} · {}",
            literal(field(finding, "reviewer")),
            literal(field(finding, "where"))
        );
        let found = block().debug_selector(move || selector);
        let key = format!("{prefix}-finding-{i}-{j}");
        let title = copy::text(format!("{key}-by"), by.clone());
        let found = found.child(div().text_color(ui::muted()).child(title));
        match document {
            Some(document) => found.child(document),
            None => {
                let (problem, mend) = (literal(problem), fixed(literal(mend)));
                let whole = copy::of(format!("{by}\n{problem}\n{mend}"));
                let words = |part: &str, shown: String| {
                    copy::text(format!("{key}-{part}"), shown).all(Some(whole.clone()))
                };
                let said = div()
                    .min_w_0()
                    .child(words("problem", problem))
                    .child(words("fix", mend));
                found.child(copy::hover(key, said, whole, cx))
            }
        }
    });
    Some(block().gap_2().children(each))
}

/// `id` is for a heading drawn more than once.
fn heading(id: &str, cx: &App, key: &'static str) -> Div {
    copy::label(format!("{key}-{id}"), text(cx, key))
}

/// A command in a box of its own, with its Copy button.
fn command_block(id: &'static str, command: String, cx: &App) -> Div {
    let words = copy::text(format!("{id}-text"), command.clone());
    copy::hover(id, mono().child(words), copy::of(command), cx)
}

fn block() -> Div {
    v_flex().gap_1().min_w_0()
}

fn boxed() -> Div {
    block().p_2().rounded_md().bg(ui::surface())
}

fn shown(value: &Value) -> String {
    value.as_f64().map_or_else(|| "–".into(), number)
}

fn samples(values: &Value) -> String {
    list(values).iter().map(shown).collect::<Vec<_>>().join(" ")
}

fn names(values: &Value) -> String {
    list(values)
        .iter()
        .filter_map(Value::as_str)
        .map(literal)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A command as the service keeps it: a shell line, or its arguments.
fn command_text(command: &Value) -> String {
    command["command"].as_str().map_or_else(
        || {
            list(&command["argv"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        },
        str::to_owned,
    )
}

/// Where the run measures, in words, and the selector's word for it.
fn target(cx: &App, o: &Value, here: String) -> (&'static str, String) {
    match measured_on(o) {
        Machine::Here => ("here", here),
        Machine::Ssh(host) => {
            let host = literal(host);
            ("ssh", fill(cx, "workflows.optSsh", &[("{host}", host)]))
        }
        Machine::Unknown => ("unknown", text(cx, "workflows.implUnknown")),
    }
}

fn stage(cx: &App, stage: &str) -> String {
    optimization_stage(stage).map_or_else(|| literal(stage), |key| text(cx, key))
}

/// "id title" of a change, from the proposals or the results.
fn title(o: &Value, id: &str) -> String {
    let found = list(&o["proposals"])
        .iter()
        .chain(list(&o["changes"]))
        .find(|change| change["id"] == id)
        .map_or("", |change| field(change, "title"));
    format!("{} {}", literal(id), literal(found))
        .trim()
        .to_owned()
}

fn checks(cx: &App, state: &str) -> String {
    let key = match state {
        "passed" => "workflows.optChecksPassed",
        "failed" => "workflows.optChecksFailed",
        "not run" => "workflows.optChecksNotRun",
        other => return literal(other),
    };
    text(cx, key)
}

/// The decision in words, its selector and its colour. Only a measured win of
/// a kept change is coloured as a gain. A metric that is not a duration is
/// better or worse, not faster or slower.
fn decision(
    cx: &App,
    change: &Value,
    unit: Option<&Value>,
    timed: bool,
) -> (&'static str, String, Hsla) {
    let kept = change["decision"] == "won" && change["kept"] == true;
    let (tag, key, color) = match verdict(change, unit) {
        Verdict::Faster if !timed && kept => {
            ("better", "workflows.optVerdictBetter", ui::success())
        }
        Verdict::Faster if !timed => ("better", "workflows.optVerdictBetterNotKept", ui::muted()),
        Verdict::Faster if kept => ("faster", "workflows.optFaster", ui::success()),
        Verdict::Faster => ("faster", "workflows.optFasterNotKept", ui::muted()),
        Verdict::Slower if !timed => ("worse", "workflows.optVerdictWorse", ui::danger()),
        Verdict::Slower => ("slower", "workflows.optSlower", ui::danger()),
        Verdict::BelowBar => ("below", "workflows.optBelowBar", ui::warning()),
        Verdict::TooClose => ("close", "workflows.optClose", ui::muted()),
        Verdict::TooNoisy => ("noisy", "workflows.optNoisy", ui::muted()),
        Verdict::FailedChecks => ("checks", "workflows.optFailedChecks", ui::danger()),
        Verdict::NotBuilt => ("unbuilt", "workflows.optNotBuilt", ui::warning()),
        Verdict::NotClean if !timed => ("notclean", "workflows.optNotCleanBetter", ui::muted()),
        Verdict::NotClean => ("notclean", "workflows.optNotClean", ui::muted()),
        Verdict::Uncounted if !timed => ("uncounted", "workflows.optBetterUncounted", ui::muted()),
        Verdict::Uncounted => ("uncounted", "workflows.optFasterUncounted", ui::muted()),
        Verdict::OutputDiffers => ("output", "workflows.optOutputDiffers", ui::danger()),
        Verdict::NoNumber => ("nonumber", "workflows.optNoNumber", ui::muted()),
        Verdict::Other(word) => return ("other", literal(&word), ui::muted()),
    };
    (tag, text(cx, key), color)
}

/// A unit's difference with the word for it, and the word's selector.
fn worded(cx: &App, o: &Value, change: &Value, unit: Option<&Value>) -> (&'static str, String) {
    let metric = &o["metric"];
    let said = unit
        .and_then(|unit| difference(field(metric, "unit"), field(metric, "better"), change, unit));
    let Some((size, direction)) = said else {
        return ("none", "–".into());
    };
    let (tag, key) = match direction {
        Direction::Faster => ("faster", "workflows.optDiffFaster"),
        Direction::Slower => ("slower", "workflows.optDiffSlower"),
        Direction::Better => ("better", "workflows.optDiffBetter"),
        Direction::Worse => ("worse", "workflows.optDiffWorse"),
        Direction::Noise => ("noise", "workflows.optDiffNoise"),
        Direction::TooNoisy => ("noisy", "workflows.optDiffNoisy"),
        Direction::Unjudged => return ("unjudged", size),
    };
    (tag, text(cx, key).replace("{n}", &size))
}

/// A column's name over its value. `row` tells the rows apart.
fn column(cx: &App, row: &str, key: &'static str) -> Div {
    let name = copy::text(format!("{row}-{key}"), text(cx, key));
    div().text_xs().text_color(ui::muted()).child(name)
}

/// A table column that keeps its width, and wraps to a new line when narrow.
fn cell(cx: &App, row: &str, key: &'static str, width: f32) -> Div {
    v_flex()
        .flex_none()
        .w(rems(width))
        .max_w_full()
        .min_w_0()
        .child(column(cx, row, key))
}

impl WorkflowsView {
    fn opt_toggle(&self, selector: String, key: String, cx: &Context<Self>) -> Div {
        let open = self.optimization.open.contains(&key);
        let label = text(
            cx,
            if open {
                "workflows.optHideRuns"
            } else {
                "workflows.optShowRuns"
            },
        );
        h_flex().child(
            ActionButton::new(SharedString::from(selector.clone()))
                .copyable()
                .small()
                .ghost()
                .debug_selector(move || selector)
                .label(label)
                .on_click(cx.listener(move |view, _, _, cx| {
                    let open = &mut view.optimization.open;
                    if !open.remove(&key) {
                        open.insert(key.clone());
                    }
                    cx.notify();
                })),
        )
    }

    /// How a run ended: the branch, or plainly that there is none.
    fn opt_outcome(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let branch = literal(field(o, "branch"));
        let cancelled = s.run.status == "cancelled";
        let card = boxed().debug_selector(|| "opt-outcome".into());
        match field(o, "outcome") {
            "delivered" if !branch.is_empty() => {
                let command = format!("git log -p {branch}");
                let key = if cancelled {
                    "workflows.optCancelledDelivered"
                } else {
                    "workflows.optDelivered"
                };
                let commit = [("{commit}", literal(field(o, "kept")))];
                let commit = fill(cx, "workflows.optCommitKept", &commit);
                card.child(line("opt-branch", fill(cx, key, &[("{branch}", branch)])))
                    .child(copy::text("opt-commit-kept", commit))
                    .child(copy::text("opt-look", text(cx, "workflows.implLook")))
                    .child(command_block("opt-look-command", command.clone(), cx))
                    .child(
                        h_flex().child(
                            ActionButton::new("opt-copy")
                                .copyable()
                                .small()
                                .debug_selector(|| "opt-copy".into())
                                .label(text(cx, "workflows.implCopy"))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        command.clone(),
                                    ))
                                }),
                        ),
                    )
            }
            "nothing_won" => why_nothing(
                card.child(line("opt-nothing", text(cx, "workflows.optNothing"))),
                o,
                cx,
            ),
            "" if cancelled => card.child(copy::text(
                "opt-cancelled",
                text(cx, "workflows.optCancelled"),
            )),
            other => card.child(copy::text("opt-outcome-word", literal(other))),
        }
    }

    /// What runs now, in words.
    fn opt_measuring(&self, s: &Snapshot, cx: &Context<Self>) -> Option<String> {
        let o = &s.optimization;
        let current = field(&o["current"], "id");
        let place = target(cx, o, self.here(cx)).1;
        match field(o, "stage") {
            "baseline" => Some(fill(
                cx,
                "workflows.optMeasuringBaseline",
                &[
                    ("{commit}", format!("{:.12}", literal(field(o, "kept")))),
                    ("{where}", place),
                ],
            )),
            "build" if !current.is_empty() => Some(fill(
                cx,
                "workflows.optBuildingChange",
                &[("{change}", title(o, current))],
            )),
            "measure" if !current.is_empty() => Some(fill(
                cx,
                "workflows.optMeasuringChange",
                &[("{change}", title(o, current)), ("{where}", place)],
            )),
            _ => None,
        }
    }

    fn opt_command(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let command = command_text(&s.optimization["benchmark"]);
        (!command.is_empty()).then(|| {
            let said = fill(
                cx,
                "workflows.optBenchCommand",
                &[("{command}", literal(&command))],
            );
            line("opt-benchmark", said)
        })
    }

    fn opt_round(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let o = &s.optimization;
        (o["round"].is_u64() && o["maxRounds"].is_u64()).then(|| {
            line(
                "opt-round",
                fill(
                    cx,
                    "workflows.optRound",
                    &[
                        ("{x}", o["round"].to_string()),
                        ("{y}", o["maxRounds"].to_string()),
                    ],
                ),
            )
        })
    }

    fn opt_place(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let (kind, place) = target(cx, &s.optimization, self.here(cx));
        div()
            .min_w_0()
            .debug_selector(move || format!("opt-target-{kind}"))
            .child(line(
                "opt-target",
                fill(cx, "workflows.optTarget", &[("{where}", place)]),
            ))
    }

    fn opt_metric(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let better = match field(&o["metric"], "better") {
            "lower" => text(cx, "workflows.optBetterLower"),
            "higher" => text(cx, "workflows.optBetterHigher"),
            other => literal(other),
        };
        line(
            "opt-metric",
            fill(
                cx,
                "workflows.optMetric",
                &[
                    ("{unit}", literal(field(&o["metric"], "unit"))),
                    ("{better}", better),
                    ("{runs}", shown(&o["runs"])),
                    ("{noise}", shown(&o["maxNoisePct"])),
                ],
            ),
        )
    }

    /// What the changes may not touch, and where their checks run.
    fn opt_guards(&self, s: &Snapshot, cx: &Context<Self>) -> Vec<Div> {
        let o = &s.optimization;
        let mut lines = vec![];
        let protect = names(&o["protect"]);
        if !protect.is_empty() {
            lines.push(line(
                "opt-protected",
                fill(cx, "workflows.optProtected", &[("{paths}", protect)]),
            ));
        }
        let same = command_text(&o["sameOutput"]);
        if !same.is_empty() {
            lines.push(line(
                "opt-same-command",
                fill(
                    cx,
                    "workflows.optSameCommand",
                    &[("{command}", literal(&same))],
                ),
            ));
        }
        let kept_here = list(&o["commands"])
            .iter()
            .filter(|command| command["local"] == true)
            .map(|command| literal(field(command, "name")))
            .collect::<Vec<_>>()
            .join(", ");
        if measured_on(o) != Machine::Here && !kept_here.is_empty() {
            lines.push(line(
                "opt-checks-local",
                fill(
                    cx,
                    "workflows.optChecksLocal",
                    &[("{where}", self.here(cx)), ("{names}", kept_here)],
                ),
            ));
        }
        lines
    }

    fn opt_turns(&self, cx: &Context<Self>) -> Div {
        let turns = self.page.as_ref().and_then(|p| p.service.agent_turns);
        let used = match turns {
            Some(n) => fill(cx, "workflows.implTurns", &[("{n}", n.to_string())]),
            None => text(cx, "workflows.implTurnsUnknown"),
        };
        line("opt-turns", used)
    }

    /// The run building a change can be watched; it is driven from here.
    fn opt_building(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let building = field(&s.optimization["current"], "run");
        let over = matches!(s.run.status.as_str(), "completed" | "cancelled");
        if over || building.is_empty() {
            return None;
        }
        let run = building.to_owned();
        Some(
            h_flex().child(
                ActionButton::new("opt-open-build")
                    .copyable()
                    .small()
                    .debug_selector(|| "opt-open-build".into())
                    .label(text(cx, "workflows.optOpenBuild"))
                    .on_click(cx.listener(move |view, _, _, cx| view.open_run(run.clone(), cx))),
            ),
        )
    }

    fn opt_progress(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        if self.session.is_some() {
            return self.opt_top(s, cx);
        }
        let o = &s.optimization;
        let over = matches!(s.run.status.as_str(), "completed" | "cancelled");
        let mut card = block();
        if !over {
            let now = line(
                "opt-stage",
                format!(
                    "{}: {}",
                    text(cx, "workflows.implStage"),
                    stage(cx, field(o, "stage"))
                ),
            )
            .font_weight(FontWeight::SEMIBOLD);
            card = card
                .child(now)
                .children(
                    self.opt_measuring(s, cx)
                        .map(|what| line("opt-measuring", what)),
                )
                // What is measured.
                .children(self.opt_command(s, cx));
        }
        card = card
            .children(self.opt_round(s, cx))
            .child(self.opt_place(s, cx))
            .child(self.opt_metric(s, cx));
        if !over {
            card = card.child(
                line("opt-access", text(cx, "workflows.optAccess"))
                    .text_xs()
                    .text_color(ui::warning()),
            );
        }
        card.children(self.opt_guards(s, cx))
            .child(
                self.opt_turns(cx)
                    .text_size(rems(1.15))
                    .font_weight(FontWeight::BOLD),
            )
            .children(self.opt_building(s, cx))
    }

    /// A session's top of the step: the stage as its heading with the round
    /// beside it, then only what is happening. The notice about commands is in
    /// the dock.
    fn opt_top(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let over = matches!(s.run.status.as_str(), "completed" | "cancelled");
        let sent = field(o, "stage");
        let heading = (!over && !sent.is_empty()).then(|| {
            line("opt-stage", stage(cx, sent))
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
        });
        let beside = |line: Div| line.text_xs().text_color(ui::muted());
        let all = s.pick_list().is_some() && !list(&o["proposals"]).is_empty();
        // Only building says nothing of where it happens.
        let placed = measured_on(o) != Machine::Unknown || sent == "build";
        let measuring = self.opt_measuring(s, cx).filter(|_| !over && placed);
        // A count that could not be read is left out, label and all.
        let turns = self
            .page
            .as_ref()
            .and_then(|p| p.service.agent_turns)
            .map(|_| beside(self.opt_turns(cx)));
        // Select all keeps the right of the row, however the words wrap.
        let mut card = block().child(
            h_flex()
                .debug_selector(|| "opt-head".into())
                .items_start()
                .gap_3()
                .min_w_0()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x_3()
                        .children(heading)
                        .children(self.opt_round(s, cx).map(beside))
                        .children(turns),
                )
                .children(all.then(|| self.choose_all_proposals(s, cx))),
        );
        card = card
            .children(measuring.map(|what| line("opt-measuring", what)))
            .children(self.opt_building(s, cx));
        // Once the baseline is behind the run, what was measured is with it.
        if !baselined(s) {
            card = card.children(self.opt_measurement(s, cx));
        }
        card
    }

    /// What is measured, where and under which conditions, leaving out what the
    /// run does not say.
    pub(in crate::features::workflows) fn opt_measurement(
        &self,
        s: &Snapshot,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let o = &s.optimization;
        let metric = &o["metric"];
        let measure = !field(metric, "unit").is_empty()
            && !field(metric, "better").is_empty()
            && o["runs"].is_number()
            && o["maxNoisePct"].is_number();
        let placed = measured_on(o) != Machine::Unknown;
        self.opt_command(s, cx)
            .into_iter()
            .chain(placed.then(|| self.opt_place(s, cx)))
            .chain(measure.then(|| self.opt_metric(s, cx)))
            .chain(self.opt_guards(s, cx))
            .collect()
    }

    pub(in crate::features::workflows) fn opt_baseline(
        &self,
        s: &Snapshot,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let o = &s.optimization;
        let units = list(&o["baseline"]["units"]);
        if units.is_empty() {
            return None;
        }
        let mut card = block().child(heading("", cx, "workflows.optBaseline"));
        for (i, unit) in units.iter().enumerate() {
            let mut row = fill(
                cx,
                "workflows.optUnitLine",
                &[
                    ("{name}", literal(field(unit, "name"))),
                    ("{median}", shown(&unit["median"])),
                    ("{unit}", literal(field(&o["metric"], "unit"))),
                    (
                        "{spread}",
                        format!("{:.1}", unit["noisePct"].as_f64().unwrap_or_default()),
                    ),
                ],
            );
            if unit["noisy"] == true {
                row.push_str(&format!(" · {}", text(cx, "workflows.optTooNoisy")));
            }
            card = card.child(line(format!("opt-unit-{i}"), row));
        }
        card = card.child(self.opt_toggle("opt-baseline-runs".into(), "baseline".into(), cx));
        if self.optimization.open.contains("baseline") {
            let mut raw = mono()
                .flex()
                .flex_col()
                .debug_selector(|| "opt-baseline-raw".into());
            for (n, unit) in units.iter().enumerate() {
                let said = format!(
                    "{}: {}",
                    literal(field(unit, "name")),
                    samples(&unit["runs"])
                );
                raw = raw.child(copy::text(format!("opt-baseline-raw-{n}"), said));
            }
            card = card.child(raw);
        }
        Some(card)
    }

    /// What a decision rests on, outside the fold that keeps the baseline:
    /// the units it could not measure or judge, and each one's result on a
    /// line.
    fn opt_basis(&self, s: &Snapshot, cx: &Context<Self>) -> Vec<Div> {
        let o = &s.optimization;
        let units = list(&o["baseline"]["units"]);
        let deciding =
            s.pick_list().is_some() || s.opt_offer().is_some() || s.opt_question().is_some();
        if !baselined(s) && !(deciding && units.is_empty()) {
            return vec![];
        }
        let named = |which: &dyn Fn(&Value) -> bool| {
            let found = units.iter().filter(|unit| which(unit));
            let names: Vec<_> = found.map(|unit| literal(field(unit, "name"))).collect();
            (!names.is_empty()).then(|| names.join(", "))
        };
        let said = |id: &'static str, said: String, shown: Div| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Label)
                .aria_label(said)
                .min_w_0()
                .child(shown)
        };
        let warning = |id: &'static str, words: String| {
            let card = copy::notice(format!("{id}-notice"), NoticeLevel::Warning, &words, cx);
            div().child(said(id, words, card))
        };
        let mut basis = vec![];
        if let Some(names) = named(&|unit| unit["noisy"] == true) {
            let words = fill(cx, "workflows.session.baselineNoisy", &[("{names}", names)]);
            basis.push(warning("opt-baseline-noisy", words));
        }
        if units.is_empty() {
            let words = text(cx, "workflows.session.noBaseline");
            basis.push(warning("opt-baseline-missing", words));
        } else if let Some(names) = named(&|unit| !unit["median"].is_number()) {
            let words = fill(
                cx,
                "workflows.session.baselineMissing",
                &[("{names}", names)],
            );
            basis.push(warning("opt-baseline-missing", words));
        }
        let unit = literal(field(&o["metric"], "unit"));
        let results: Vec<_> = units
            .iter()
            .filter(|measured| measured["median"].is_number())
            .map(|measured| {
                let name = literal(field(measured, "name"));
                format!("{name} {} {unit}", shown(&measured["median"]))
            })
            .collect();
        if !results.is_empty() {
            let results = [("{units}", results.join(" · "))];
            let words = fill(cx, "workflows.session.baselineLine", &results);
            let line = div().child(copy::text("opt-baseline-line-text", words.clone()));
            basis.push(div().child(said("opt-baseline-line", words, line)));
        }
        basis
    }

    /// The proposed changes to choose from, and those not offered.
    fn opt_proposals(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let mut card = block().gap_2();
        if s.pick_list().is_some() {
            // A session's heading already says what to choose.
            if self.session.is_none() {
                card = card.child(heading("", cx, "workflows.optProposals"));
            }
            let proposals = list(&o["proposals"]);
            if proposals.is_empty() {
                card = card.child(copy::text(
                    "opt-no-proposals",
                    text(cx, "workflows.optNoProposals"),
                ));
            }
            for proposal in proposals {
                card = if self.session.is_some() {
                    card.child(self.opt_choice(proposal, proposals, &o["metric"], cx))
                } else {
                    card.child(self.opt_proposal(proposal, cx))
                };
            }
        }
        let rejected = list(&o["rejected"]);
        if !rejected.is_empty() {
            card = card.child(heading("", cx, "workflows.optRejected"));
            for (i, item) in rejected.iter().enumerate() {
                let selector = format!("opt-rejected-{i}");
                let (title, reason) = (field(item, "title"), field(item, "reason"));
                card = card.child(match self.prose("opt-rejected", i, reason, cx) {
                    Some(document) => block()
                        .debug_selector(move || selector)
                        .text_color(ui::muted())
                        .child(copy::text(
                            format!("opt-rejected-title-{i}"),
                            literal(title),
                        ))
                        .child(document),
                    None => line(
                        selector,
                        format!("{} · {}", literal(title), literal(reason)),
                    )
                    .text_color(ui::muted()),
                });
            }
        }
        if s.pick_list().is_some() && self.session.is_none() {
            card = card.child(self.opt_comment("workflows.optListHint", cx));
        }
        card
    }

    fn opt_proposal(&self, proposal: &Value, cx: &Context<Self>) -> impl IntoElement {
        let id = field(proposal, "id").to_owned();
        let selected = self.optimization.picked.contains(&id);
        let name = format!("{} {}", literal(&id), literal(field(proposal, "title")));
        let part = |key: &'static str, content: String| (key, content);
        let criteria = &proposal["killCriteria"];
        let mut fails = literal(field(criteria, "text"));
        if criteria["minSpeedupPct"].is_number() {
            let bar = fill(
                cx,
                "workflows.optBar",
                &[("{n}", shown(&criteria["minSpeedupPct"]))],
            );
            fails.push_str(&format!(" ({bar})"));
        }
        let why = list(&proposal["findings"])
            .iter()
            .map(|finding| {
                format!(
                    "{} — {}",
                    literal(field(finding, "claim")),
                    literal(field(finding, "citation"))
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let selector = format!("opt-proposal-{id}");
        let mark = format!("opt-picked-{id}");
        let element = SharedString::from(selector.clone());
        let parts: Vec<_> = [
            part("workflows.optWhat", literal(field(proposal, "mechanism"))),
            part("workflows.optWhy", why),
            part(
                "workflows.optGain",
                literal(field(proposal, "predictedGain")),
            ),
            part("workflows.optFiles", names(&proposal["files"])),
            part("workflows.optFail", fails),
        ]
        .into_iter()
        .map(|(key, content)| format!("{}: {content}", text(cx, key)))
        .collect();
        let whole = copy::of(format!("{name}\n{}", parts.join("\n")));
        let words = |part: &str, shown: String| {
            copy::text(format!("{selector}-{part}"), shown)
                .all(Some(whole.clone()))
                .pressed()
        };
        let title = words("name", name.clone());
        let parts: Vec<_> = parts
            .into_iter()
            .enumerate()
            .map(|(n, said)| div().min_w_0().child(words(&n.to_string(), said)))
            .collect();
        let selector = selector.clone();
        ui::option_row(element, selected)
            .debug_selector(move || selector)
            .items_start()
            .aria_label(name.clone())
            .child(
                div()
                    .flex_none()
                    .when(selected, |d| d.debug_selector(move || mark))
                    .child(ui::checkbox_box(selected)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_weight(FontWeight::BOLD).child(title))
                    .children(parts),
            )
            .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                if event.click_count() <= 1 && !dragged(event) {
                    view.tick_proposal(&id);
                    cx.notify();
                }
            }))
            .test_support()
    }

    fn tick_proposal(&mut self, id: &str) {
        if !self.sending {
            if !self.optimization.picked.remove(id) {
                self.optimization.picked.insert(id.to_owned());
            }
            self.optimization.confirm_none = false;
        }
    }

    /// Every proposal of the list may be tried together.
    fn choose_all_proposals(&self, s: &Snapshot, cx: &Context<Self>) -> ActionButton {
        let ids: Vec<String> = list(&s.optimization["proposals"])
            .iter()
            .map(|p| field(p, "id").to_owned())
            .collect();
        let all = ids.iter().all(|id| self.optimization.picked.contains(id));
        choose_all(
            all,
            move |view, _, _| {
                if !view.sending {
                    view.optimization.picked = if all {
                        Default::default()
                    } else {
                        ids.iter().cloned().collect()
                    };
                    view.optimization.confirm_none = false;
                }
            },
            cx,
        )
    }

    /// One proposed change as a session's card.
    fn opt_choice(
        &self,
        proposal: &Value,
        all: &[Value],
        metric: &Value,
        cx: &Context<Self>,
    ) -> Div {
        let id = field(proposal, "id").to_owned();
        let title = field(proposal, "title");
        // The id only where the title does not tell the options apart.
        let repeated = all.iter().filter(|p| p["title"] == title).count() > 1;
        let name = match (title.is_empty(), repeated) {
            (true, _) => literal(&id),
            (false, true) => literal(&format!("{id} {title}")),
            (false, false) => literal(title),
        };
        let selected = self.optimization.picked.contains(&id);
        let mut choice = Choice::new(
            format!("opt-proposal-{id}"),
            format!("opt-picked-{id}"),
            name,
            selected,
        );
        let mechanism = field(proposal, "mechanism");
        choice.what = (!mechanism.is_empty()).then(|| {
            choice.written.push(literal(mechanism));
            let place = ("opt-mechanism", id.clone());
            self.reader()
                .and_then(|r| r.show(place, "", mechanism, Look::Row, cx))
                .unwrap_or_else(|| {
                    let said = format!("opt-mechanism-said-{id}");
                    let said = copy::text(said, literal(mechanism)).pressed();
                    said.into_any_element()
                })
        });
        let gain = field(proposal, "predictedGain");
        choice.value = (!gain.is_empty()).then(|| {
            let said = text(cx, "workflows.session.predicted");
            (literal(gain), said, ui::success())
        });
        let criteria = &proposal["killCriteria"];
        // The bar, worded as faster only where the metric is a duration.
        let bar = criteria["minSpeedupPct"].is_number().then(|| {
            let key = bar_key(field(metric, "unit"), field(metric, "better"));
            fill(cx, key, &[("{n}", shown(&criteria["minSpeedupPct"]))])
        });
        let fails = field(criteria, "text");
        let dropped = (!fails.is_empty()).then(|| self.prose_or("opt-fail", id.clone(), fails, cx));
        if dropped.is_some() || bar.is_some() {
            // With only a bar, it says what is kept rather than what is not.
            let label = if dropped.is_some() {
                "workflows.session.droppedIf"
            } else {
                "workflows.session.toBeKept"
            };
            let label = text(cx, label);
            let written = [literal(fails), bar.clone().unwrap_or_default()];
            let written = written.join(" ");
            choice.written.push(format!("{label}: {}", written.trim()));
            let bar = bar.map(|bar| copy::text(format!("opt-bar-{id}"), bar));
            let value = v_flex().min_w_0().children(dropped).children(bar);
            choice.facts.push((label, value.into_any_element()));
        }
        let files: Vec<_> = list(&proposal["files"])
            .iter()
            .filter_map(Value::as_str)
            .collect();
        if !files.is_empty() {
            let label = text(cx, "workflows.optFiles");
            let written = literal(&files.join(", "));
            choice.written.push(format!("{label}: {written}"));
            let files = code(&format!("opt-files-{id}"), files);
            choice.facts.push((label, files.into_any_element()));
        }
        // What the evidence does not confirm is not left in the fold.
        let (doubted, findings): (Vec<&Value>, Vec<&Value>) = list(&proposal["findings"])
            .iter()
            .partition(|finding| !matches!(field(finding, "verdict"), "" | "confirmed"));
        if !doubted.is_empty() {
            let n = [("{n}", doubted.len().to_string())];
            let words = fill(cx, "workflows.session.unconfirmed", &n);
            let selector = format!("opt-doubted-{id}");
            let block = block()
                .debug_selector(move || selector)
                .child(copy::notice(
                    format!("opt-unconfirmed-{id}"),
                    NoticeLevel::Warning,
                    &words,
                    cx,
                ))
                .child(self.findings_list(&format!("doubt-{id}"), &doubted, cx));
            choice.extra.push(block.into_any_element());
        }
        if !findings.is_empty() {
            let n = [("{n}", findings.len().to_string())];
            let fold = self.detail_fold(
                format!("evidence:{id}"),
                fill(cx, "workflows.session.evidence", &n),
                || self.findings_list(&id, &findings, cx),
                cx,
            );
            choice.extra.push(fold.into_any_element());
        }
        choice_card(choice, move |view, _, _| view.tick_proposal(&id), cx)
    }

    pub(in crate::features::workflows) fn opt_comment(
        &self,
        key: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let label = text(cx, key);
        let said = copy::text(format!("{key}-comment"), label.clone());
        block()
            .child(said)
            .when_some(self.optimization.comment.as_ref(), |column, state| {
                column.child(
                    div()
                        .id("opt-comment")
                        .aria_label(label)
                        .debug_selector(|| "opt-comment".into())
                        .min_w_0()
                        .child(Textarea::new(state).w_full()),
                )
            })
    }

    /// One row per measured unit of one change, and what is said about it.
    /// `said_instead` stands for the decision while there is none.
    fn opt_change(
        &self,
        o: &Value,
        change: &Value,
        (i, rows_above): (usize, &mut usize),
        prefix: &'static str,
        said_instead: Option<(&'static str, String)>,
        cx: &Context<Self>,
    ) -> Div {
        let metric = &o["metric"];
        let time = timed(field(metric, "unit"), field(metric, "better"));
        let units = list(&change["units"]);
        // Nothing is compared once the output differs: its reason stands
        // where numbers would.
        let differs = verdict(change, None) == Verdict::OutputDiffers;
        let measured_units = if differs { &[] } else { units };
        let rows: Vec<Option<&Value>> = if measured_units.is_empty() {
            vec![None]
        } else {
            measured_units.iter().map(Some).collect()
        };
        let name = format!(
            "{} {}",
            literal(field(change, "id")),
            literal(field(change, "title"))
        );
        // A unit without numbers keeps the others' columns, empty, so that
        // the rows of one change stay aligned.
        let numbers = rows
            .iter()
            .any(|u| u.is_some_and(|u| u["diffPct"].is_number()));
        let spreads = rows
            .iter()
            .any(|u| u.is_some_and(|u| u["noisePct"].is_number()));
        let gap = |width: f32| div().flex_none().w(rems(width)).max_w_full();
        // Rows stand further apart than a wrapped line of one row does.
        let mut card = boxed().gap_3();
        for unit in rows {
            let n = *rows_above;
            // A column with nothing to show is left out, not dashed.
            let measured = unit.filter(|u| u["diffPct"].is_number());
            let (said, difference) = worded(cx, o, change, unit);
            let said = format!("{prefix}-difference-{n}-{said}");
            let noise = unit.and_then(|u| u["noisePct"].as_f64());
            let what = match unit {
                Some(unit) => format!("{name} · {}", literal(field(unit, "name"))),
                None => name.clone(),
            };
            // The current change is not decided yet, whatever its numbers say.
            let (tag, word, color) = match &said_instead {
                Some((tag, word)) => (*tag, word.clone(), ui::muted()),
                None => decision(cx, change, unit, time),
            };
            let selector = format!("{prefix}-verdict-{n}-{tag}");
            let at = format!("{prefix}-{n}");
            let words = |part: &str, shown: String| copy::text(format!("{at}-{part}"), shown);
            let row = h_flex()
                .flex_wrap()
                .items_start()
                .gap_x_2()
                .gap_y_1()
                .w_full()
                .debug_selector(move || format!("{prefix}-result-{n}"))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(rems(5.))
                        .child(column(cx, &at, "workflows.optColChange"))
                        .child(div().min_w_0().child(words("what", what))),
                )
                .child(
                    cell(cx, &at, "workflows.optColChecks", 4.)
                        .child(words("checks", checks(cx, field(change, "checks")))),
                )
                .when_some(measured, |row, unit| {
                    let value = |key: &str, selector: String| {
                        let value = words(key, shown(&unit[key]));
                        div().debug_selector(move || selector).child(value)
                    };
                    let before = value("before", format!("{prefix}-before-{n}"));
                    let after = value("after", format!("{prefix}-after-{n}"));
                    row.child(cell(cx, &at, "workflows.optColBefore", 4.5).child(before))
                        .child(cell(cx, &at, "workflows.optColAfter", 4.5).child(after))
                        .child(
                            cell(cx, &at, "workflows.optColDiff", 6.).child(
                                div()
                                    .min_w_0()
                                    .debug_selector(move || said)
                                    .child(words("difference", difference)),
                            ),
                        )
                })
                .when(measured.is_none() && numbers, |row| {
                    row.child(gap(4.5)).child(gap(4.5)).child(gap(6.))
                })
                .when_some(noise, |row, pct| {
                    row.child(
                        cell(cx, &at, "workflows.optColNoise", 3.).child(
                            div()
                                .debug_selector(move || format!("{prefix}-noise-{n}"))
                                .child(words("noise", format!("{pct:.1}%"))),
                        ),
                    )
                })
                .when(noise.is_none() && spreads, |row| row.child(gap(3.)))
                .child(
                    cell(cx, &at, "workflows.optColDecision", 6.)
                        // Takes what is left, so it stays on the row.
                        .flex_1()
                        .min_w(rems(6.))
                        .child(
                            div()
                                .min_w_0()
                                .debug_selector(move || selector)
                                .text_color(color)
                                .child(words("verdict", word)),
                        ),
                );
            card = card.child(row);
            *rows_above += 1;
        }
        let reason = field(change, "reason");
        if !reason.is_empty() {
            let selector = format!("{prefix}-reason-{i}");
            let said = self.prose_or("opt-reason", format!("{prefix}-{i}"), reason, cx);
            let block = div().min_w_0().debug_selector(move || selector);
            card = card.child(block.child(said));
        }
        if !list(&change["changed"]).is_empty() {
            let files = format!(
                "{}: {}",
                text(cx, "workflows.optChanged"),
                names(&change["changed"])
            );
            card = card.child(line(format!("{prefix}-changed-{i}"), files));
        }
        if let Some(output) = change["output"].as_str() {
            let said = match output {
                "identical" => text(cx, "workflows.optOutputSame"),
                "different" => text(cx, "workflows.optOutputOther"),
                other => literal(other),
            };
            card = card.child(line(format!("{prefix}-output-{i}"), said));
        }
        if notes(&change["touchesChecksNotes"]).next().is_some() {
            let warned = block()
                .text_color(ui::warning())
                .debug_selector(move || format!("{prefix}-touches-{i}"));
            let each = notes(&change["touchesChecksNotes"])
                .enumerate()
                .map(|(n, note)| copy::text(format!("{prefix}-touches-{i}-{n}"), note));
            card = card.child(warned.children(each));
        }
        card = card.children(findings(prefix, i, &change["findings"], self.reader(), cx));
        // A newer service may say more about a change.
        for (key, value) in unknown_fields(change, &[&KNOWN_CHANGE[..], &["units"]].concat()) {
            let said = format!("{}: {}", literal(&key), literal(&value));
            let selector = format!("{prefix}-change-other-{i}-{key}");
            card = card.child(line(selector, said).text_color(ui::muted()));
        }
        // Runs that never happened are not offered.
        let ran = !differs
            && units
                .iter()
                .any(|u| !list(&u["control"]).is_empty() || !list(&u["candidate"]).is_empty());
        let key = format!("change:{}", field(change, "id"));
        if ran {
            card = card.child(self.opt_toggle(format!("{prefix}-raw-toggle-{i}"), key.clone(), cx));
        }
        if ran && self.optimization.open.contains(&key) {
            let mut raw = block().debug_selector(move || format!("{prefix}-raw-{i}"));
            for (n, unit) in units.iter().enumerate() {
                let said = fill(
                    cx,
                    "workflows.optRunsLine",
                    &[
                        ("{name}", literal(field(unit, "name"))),
                        ("{before}", samples(&unit["control"])),
                        ("{after}", samples(&unit["candidate"])),
                    ],
                );
                let id = format!("{prefix}-raw-{i}-{n}");
                raw = raw.child(mono().child(copy::text(id, said)));
            }
            card = card.child(raw);
        }
        card
    }

    /// One card for every change tried.
    fn opt_results(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let mut table = block()
            .gap_2()
            .child(heading("", cx, "workflows.optResults"));
        let mut n = 0;
        for (i, change) in list(&o["changes"]).iter().enumerate() {
            table = table.child(self.opt_change(o, change, (i, &mut n), "opt", None, cx));
        }
        table
    }

    /// The change being decided, once its win was measured. Nothing here is
    /// kept yet.
    fn opt_current(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let o = &s.optimization;
        let standing = current_standing(&s.run.status, o)?;
        let current = &o["current"];
        let id = field(current, "id");
        let proposed = list(&o["proposals"]).iter().find(|p| p["id"] == id);
        let mut change = current["measured"].clone();
        change["id"] = id.into();
        change["title"] = proposed.map_or("", |p| field(p, "title")).into();
        change["kept"] = false.into();
        let metric = &o["metric"];
        let time = timed(field(metric, "unit"), field(metric, "better"));
        let (tag, title, word) = match standing {
            Standing::Reviewing => (
                "reviewing",
                "workflows.optNowReviewing",
                ("review", "workflows.optUnderReview"),
            ),
            Standing::Objected => (
                "objected",
                if time {
                    "workflows.optNowObjected"
                } else {
                    "workflows.optNowObjectedBetter"
                },
                ("objects", "workflows.optObjects"),
            ),
            Standing::Skipped => (
                "skipped",
                "workflows.optNowSkipped",
                ("notkept", "workflows.optNotKept"),
            ),
            Standing::NotKept => (
                "ended",
                "workflows.optNowNotKept",
                ("notkept", "workflows.optNotKept"),
            ),
        };
        let said = Some((word.0, text(cx, word.1)));
        let commit = literal(field(&current["measured"], "commit"));
        let measured =
            |commit: String| fill(cx, "workflows.optMeasuredCommit", &[("{commit}", commit)]);
        let shown = copy::text("opt-now-commit-text", measured(format!("{commit:.12}")))
            .copies(copy::of(measured(commit)));
        let mut card = block()
            .gap_2()
            .debug_selector(|| "opt-now".into())
            .child(
                line(format!("opt-now-title-{tag}"), text(cx, title))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(self.opt_change(o, &change, (0, &mut 0), "opt-now", said, cx))
            .child(
                div()
                    .min_w_0()
                    .debug_selector(|| "opt-now-commit".into())
                    .child(shown),
            );
        if standing == Standing::Objected {
            let objected = &current["unclean"]["findings"];
            card = card.children(findings("opt-now", 0, objected, self.reader(), cx));
        }
        let comment = field(current, "comment");
        if !comment.is_empty() && standing != Standing::Skipped {
            let comment = literal(comment);
            card = card.child(line(
                "opt-now-comment",
                fill(cx, "workflows.optYourComment", &[("{comment}", comment)]),
            ));
        }
        Some(card)
    }

    /// The offered commit with its results and diff.
    fn opt_offer_card(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let ticket = s.opt_offer();
        let mut card = ui::card()
            .relative()
            .debug_selector(|| "opt-offer".into())
            .p_3()
            .gap_2()
            .min_w_0()
            .child(heading("offer", cx, "workflows.implOffer"))
            .when(ticket.is_some() && self.review == ticket, |card| {
                card.child(self.reveal(ticket.clone(), cx))
            })
            .child(line(
                "opt-commit",
                format!(
                    "{}: {}",
                    text(cx, "workflows.implCommit"),
                    literal(field(&o["offer"], "commit"))
                ),
            ))
            .child(copy::text(
                "opt-keeps",
                fill(
                    cx,
                    "workflows.optKeeps",
                    &[("{ids}", names(&o["offer"]["changes"]))],
                ),
            ));
        if s.opt_approvable().is_none() {
            card = card.child(
                line("opt-cannot-approve", text(cx, "workflows.optCannotApprove"))
                    .text_color(ui::danger()),
            );
        }
        card = card
            .child(self.opt_results(s, cx))
            .child(heading("offer", cx, "workflows.optDiff"));
        card = self.optimization.diff.show(card, &DIFF, cx);
        if more_rounds(o) && self.session.is_none() {
            card = card.child(self.opt_comment("workflows.optAnotherHint", cx));
        }
        card
    }

    pub(in crate::features::workflows) fn optimization_card(
        &self,
        s: &Snapshot,
        cx: &Context<Self>,
    ) -> Div {
        let o = &s.optimization;
        let mut card = block().gap_2().debug_selector(|| "opt-card".into());
        card = card.children(left_behind("opt", &o["leftovers"], cx));
        if matches!(s.run.status.as_str(), "completed" | "cancelled") {
            card = card.child(self.opt_outcome(s, cx));
        }
        card = card.child(self.opt_progress(s, cx));
        if self.session.is_some() {
            card = card.children(self.opt_basis(s, cx));
        }
        card = card
            .children(self.opt_current(s, cx))
            // A session keeps a measured baseline with what came before.
            .children(
                self.opt_baseline(s, cx)
                    .filter(|_| self.session.is_none() || !baselined(s)),
            );
        let comments = list(&o["feedback"]);
        if !comments.is_empty() {
            card = card.child(heading("", cx, "workflows.implComments"));
            for (n, comment) in comments.iter().filter_map(Value::as_str).enumerate() {
                let comment = literal(comment);
                let id = format!("opt-comment-{n}");
                let words = copy::text(format!("{id}-text"), comment.clone());
                let block = div().child(words);
                card = card.child(copy::hover(id, block, copy::of(comment), cx));
            }
        }
        card = card.child(self.opt_proposals(s, cx));
        if s.opt_offer().is_some() {
            card = card.child(self.opt_offer_card(s, cx));
        } else if !list(&o["changes"]).is_empty() {
            card = card.child(self.opt_results(s, cx));
        }
        if let Some(question) = s.opt_question() {
            let mut asked = block()
                .debug_selector(|| "opt-question".into())
                .child(div().text_color(ui::warning()).child(copy::text(
                    "opt-question-title",
                    text(cx, "workflows.implQuestion"),
                )))
                .child(self.prose_or("opt-question", 0, &question.reason, cx));
            if question.kind == "unclean" && self.session.is_none() {
                asked = asked.child(self.opt_comment("workflows.optRetryHint", cx));
            }
            card = card.child(asked);
        }
        // Room for what a newer service adds: where checks run, what a queue
        // waits for, and whatever else.
        for (key, value) in unknown_fields(o, &KNOWN) {
            let selector = format!("opt-other-{key}");
            card = card.child(
                line(selector, format!("{}: {}", literal(&key), literal(&value)))
                    .text_color(ui::muted()),
            );
        }
        card
    }

    /// The decisions the run is waiting for, kept in the footer or the dock.
    pub(in crate::features::workflows) fn optimization_bar(
        &self,
        s: &Snapshot,
        note: Note,
        said: &mut Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let mut row = h_flex().flex_wrap().gap_2();
        // A session's dock scrolls all it says as one.
        let bounded = note == Note::Inline;
        let idle = !self.sending && self.failure.is_none() && self.poll_error.is_none();
        let asked = |s: &Snapshot| {
            (
                s.pick_list().map(str::to_owned),
                s.opt_offer(),
                s.opt_question(),
            )
        };
        let send = |id: &'static str, label: String, method: &'static str| {
            let ready = idle && self.optimization_decision(method, cx).is_some();
            let rendered = asked(s);
            ActionButton::new(id)
                .copyable()
                .small()
                .debug_selector(move || {
                    if ready {
                        id.into()
                    } else {
                        format!("{id}-disabled")
                    }
                })
                .label(label)
                .disabled(!ready)
                .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                    let current = view.page.as_ref().and_then(|p| p.detail.as_ref());
                    // Never decide something other than what this button showed.
                    if event.click_count() > 1 || current.is_none_or(|(s, _)| asked(s) != rendered)
                    {
                        return;
                    }
                    if let Some(request) = view.optimization_decision(method, cx) {
                        view.send(Some(request), window, cx);
                    }
                }))
        };
        let plain = |id: &'static str, label: String| {
            ActionButton::new(id)
                .copyable()
                .small()
                .debug_selector(move || id.into())
                .label(label)
        };
        if s.pick_list().is_some() {
            let picked = list(&s.optimization["proposals"])
                .iter()
                .filter(|p| self.optimization.picked.contains(field(p, "id")))
                .count();
            // With nothing ticked, the main button shows what it waits for.
            if note != Note::Inline && picked == 0 && !list(&s.optimization["proposals"]).is_empty()
            {
                let label = text(cx, "workflows.session.tryNone");
                row = row.child(plain("opt-pick-disabled", label).primary().disabled(true));
            }
            row = if picked > 0 {
                // A session counts the changes it will try.
                let key = match (note, picked) {
                    (Note::Inline, _) => "workflows.optPickSelected",
                    (_, 1) => "workflows.session.tryOne",
                    _ => "workflows.session.tryMany",
                };
                let label = fill(cx, key, &[("{n}", picked.to_string())]);
                row.child(
                    send("opt-pick", label, "optimization.pick")
                        .when(note != Note::Open, |b| b.primary()),
                )
            } else if self.optimization.confirm_none {
                let label = text(cx, "workflows.optConfirmNone");
                row.child(send("opt-pick-none", label, "optimization.pick"))
            } else {
                // Trying nothing ends the round, so it is asked twice.
                row.child(
                    plain("opt-pick-none", text(cx, "workflows.optPickNone"))
                        .disabled(!idle)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.optimization.confirm_none = true;
                            cx.notify();
                        })),
                )
            };
            row = row.child(match note {
                Note::Closed => self.note_opener(s, "workflows.implSendBack", cx),
                _ => send(
                    "opt-send-back",
                    text(cx, "workflows.implSendBack"),
                    "optimization.send_back",
                )
                .when(note == Note::Open, |b| b.primary()),
            });
        }
        if let Some(ticket) = s.opt_offer() {
            let noted = &s.optimization["offer"]["touchesChecksNotes"];
            if self.pending.as_ref() == Some(&ticket) && self.poll_error.is_none() {
                let commit = field(&s.optimization["offer"], "commit");
                if s.opt_approvable().is_some() && self.optimization.diff.has(&s.id, commit) {
                    let label = fill(
                        cx,
                        "workflows.implApprove",
                        &[("{commit}", format!("{commit:.12}"))],
                    );
                    row = row.child(
                        send("opt-approve", label, "optimization.approve")
                            .when(note != Note::Open, |b| b.primary()),
                    );
                    // A warning to read, not a block on approval.
                    if notes(noted).next().is_some() {
                        let title = line("opt-look-title", text(cx, "workflows.optLookBefore"))
                            .font_weight(FontWeight::SEMIBOLD);
                        let each = notes(noted)
                            .enumerate()
                            .map(|(i, note)| line(format!("opt-look-{i}"), note));
                        said.push(
                            div()
                                .id("opt-look")
                                .debug_selector(|| "opt-look".into())
                                .min_w_0()
                                .when(bounded, |d| d.max_h(rems(8.)).overflow_y_scroll())
                                .text_color(ui::warning())
                                .child(title)
                                .children(each)
                                .into_any_element(),
                        );
                    }
                }
                if more_rounds(&s.optimization) {
                    row = row.child(match note {
                        Note::Closed => self.note_opener(s, "workflows.optAnother", cx),
                        _ => send(
                            "opt-another",
                            text(cx, "workflows.optAnother"),
                            "optimization.round",
                        )
                        .when(note == Note::Open, |b| b.primary()),
                    });
                }
                row = row.child(plain("opt-back", text(cx, "workflows.back")).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.close_note();
                        view.queue_preview(None);
                        cx.notify();
                    }),
                ));
            } else {
                let reading = self.optimization.diff.text.is_none();
                row = row.child(
                    plain("opt-review-offer", text(cx, "workflows.implReviewOffer"))
                        .primary()
                        .disabled(!idle || reading)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let current = view.page.as_ref().and_then(|p| p.detail.as_ref());
                            if current.and_then(|(s, _)| s.opt_offer()).as_ref() == Some(&ticket) {
                                view.queue_preview(Some(ticket.clone()));
                                cx.notify();
                            }
                        })),
                );
            }
        }
        if let Some(question) = s.opt_question() {
            // The whole reason is in the run; the footer keeps a bounded copy.
            // Objections are laid out above, one by one: the footer only says
            // what each choice does.
            let current = &s.optimization["current"];
            let objections = list(&current["unclean"]["findings"]).len();
            let asked = if question.kind == "unclean" && objections > 0 {
                let said = fill(
                    cx,
                    "workflows.optAskObjections",
                    &[
                        ("{id}", literal(field(current, "id"))),
                        ("{n}", objections.to_string()),
                    ],
                );
                line("opt-asked-objections", said)
            } else {
                div().child(self.prose_or("opt-asked", 0, &question.reason, cx))
            };
            said.push(
                div()
                    .id("opt-asked")
                    .debug_selector(|| "opt-asked".into())
                    .when(bounded, |d| d.max_h(rems(4.)).overflow_y_scroll())
                    .child(asked)
                    .into_any_element(),
            );
            // Objections take another round, or are left behind; never kept.
            if question.kind == "unclean" {
                let again = text(cx, "workflows.optRetryRound");
                row = row.child(send("opt-retry", again, "optimization.retry").primary());
                row = if self.optimization.confirm_skip {
                    let label = text(cx, "workflows.optConfirmSkip");
                    row.child(send("opt-skip-confirm", label, "optimization.skip"))
                } else {
                    row.child(
                        plain("opt-skip", text(cx, "workflows.optSkip"))
                            .disabled(!idle)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.optimization.confirm_skip = true;
                                cx.notify();
                            })),
                    )
                };
            } else {
                let label = text(cx, "workflows.implRetry");
                row = row.child(send("opt-retry", label, "optimization.retry").primary());
            }
        }
        let asks = s.pick_list().is_some() || s.opt_offer().is_some() || s.opt_question().is_some();
        asks.then_some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::{decision, ui};

    #[gpui_kit::test]
    fn only_a_kept_win_is_coloured_as_a_gain(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let unit = |decision: &str| serde_json::json!({"decision":decision,"diffPct":30});
            let change = |decision: &str| {
                serde_json::json!({"decision":decision,"kept":decision == "won","units":[]})
            };
            for (of_change, of_unit, timed, tag, said, gain) in [
                ("unresolved", "won", true, "uncounted", "Faster, not counted", false),
                ("unresolved", "won", false, "uncounted", "Better, not counted", false),
                ("unresolved", "high_variance", true, "noisy", "Too noisy to judge", false),
                ("unresolved", "unresolved", true, "close", "Too close to call", false),
                ("won", "won", true, "faster", "Faster", true),
                ("won", "unresolved", true, "close", "Too close to call", false),
                ("lost", "won", true, "faster", "Faster · not kept", false),
                ("won_not_clean", "high_variance", true, "noisy", "Too noisy to judge", false),
            ] {
                let got = decision(cx, &change(of_change), Some(&unit(of_unit)), timed);
                let colour = if gain { ui::success() } else { ui::muted() };
                assert_eq!(
                    (got.0, got.1.as_str(), got.2),
                    (tag, said, colour),
                    "{of_change} {of_unit}"
                );
            }
        });
    }

    #[gpui_kit::test]
    fn a_win_that_is_not_clean_is_worded_so_and_coloured_neutrally(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let change = serde_json::json!({"decision":"won_not_clean","kept":false,"units":[]});
            for (timed, said) in [(true, "Faster"), (false, "Better")] {
                let (tag, word, color) = decision(cx, &change, None, timed);
                let expected = format!("{said}, but not kept: reviewers still objected");
                assert_eq!((tag, word), ("notclean", expected));
                assert_eq!(color, ui::muted());
            }
        });
    }
}

#[cfg(test)]
mod stage_label_tests {
    #[gpui_kit::test]
    fn a_stage_keeps_its_label(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| {
            for (sent, shown) in [
                ("pick", "Choose the changes to try"),
                ("approval", "Waiting for your approval"),
                ("", "Unknown"),
                ("later\u{202e}", "later\u{fffd}"),
            ] {
                assert_eq!(super::stage(cx, sent), shown, "{sent}");
            }
        });
    }
}
