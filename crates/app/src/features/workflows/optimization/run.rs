//! One benchmark optimization run: progress, the proposed changes, what was
//! measured and how it ended. No number is worded as more than it showed.
use super::super::diff::mono;
use super::super::session::{Look, Note, Reader};
use super::super::view::{fill, left_behind, line};
use super::*;
use gentle_core::workflows::document::is_markdown;
use gentle_core::workflows::optimization::{
    Direction, Machine, Standing, Verdict, current_standing, difference, measured_on, number,
    timed, unknown_fields, verdict,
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
        let found =
            block()
                .debug_selector(move || selector)
                .child(div().text_color(ui::muted()).child(format!(
                    "{} · {}",
                    literal(field(finding, "reviewer")),
                    literal(field(finding, "where"))
                )));
        match document {
            Some(document) => found.child(document),
            None => found.child(literal(problem)).child(fixed(literal(mend))),
        }
    });
    Some(block().gap_2().children(each))
}

fn heading(cx: &App, key: &'static str) -> Div {
    ui::section_label(text(cx, key))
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
fn target(cx: &App, o: &Value) -> (&'static str, String) {
    match measured_on(o) {
        Machine::Here => ("here", here(cx)),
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

/// A table column that keeps its width, and wraps to a new line when narrow.
fn cell(cx: &App, key: &'static str, width: f32) -> Div {
    v_flex()
        .flex_none()
        .w(rems(width))
        .max_w_full()
        .min_w_0()
        .child(div().text_xs().text_color(ui::muted()).child(text(cx, key)))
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
                card.child(line("opt-branch", fill(cx, key, &[("{branch}", branch)])))
                    .child(fill(
                        cx,
                        "workflows.optCommitKept",
                        &[("{commit}", literal(field(o, "kept")))],
                    ))
                    .child(text(cx, "workflows.implLook"))
                    .child(mono().child(command.clone()))
                    .child(
                        h_flex().child(
                            ActionButton::new("opt-copy")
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
            "" if cancelled => card.child(text(cx, "workflows.optCancelled")),
            other => card.child(literal(other)),
        }
    }

    fn opt_progress(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let over = matches!(s.run.status.as_str(), "completed" | "cancelled");
        // A session leaves out a line whose facts the run does not have.
        let told = |known: bool| self.session.is_none() || known;
        let placed = measured_on(o) != Machine::Unknown;
        let mut card = block();
        if !over {
            let current = field(&o["current"], "id");
            let place = target(cx, o).1;
            let measuring = match field(o, "stage") {
                "baseline" => Some(fill(
                    cx,
                    "workflows.optMeasuringBaseline",
                    &[
                        ("{commit}", format!("{:.12}", literal(field(o, "kept")))),
                        ("{where}", place.clone()),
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
                    &[("{change}", title(o, current)), ("{where}", place.clone())],
                )),
                _ => None,
            };
            let sent = field(o, "stage");
            let now = told(!sent.is_empty()).then(|| {
                line(
                    "opt-stage",
                    format!("{}: {}", text(cx, "workflows.implStage"), stage(cx, sent)),
                )
                .font_weight(FontWeight::SEMIBOLD)
            });
            // Only building says nothing of where it happens.
            let measuring = measuring.filter(|_| told(placed || sent == "build"));
            card = card
                .children(now)
                .children(measuring.map(|what| line("opt-measuring", what)));
            // What is measured.
            let command = command_text(&o["benchmark"]);
            if !command.is_empty() {
                let said = fill(
                    cx,
                    "workflows.optBenchCommand",
                    &[("{command}", literal(&command))],
                );
                card = card.child(line("opt-benchmark", said));
            }
        }
        if o["round"].is_u64() && o["maxRounds"].is_u64() {
            card = card.child(line(
                "opt-round",
                fill(
                    cx,
                    "workflows.optRound",
                    &[
                        ("{x}", o["round"].to_string()),
                        ("{y}", o["maxRounds"].to_string()),
                    ],
                ),
            ));
        }
        let better = match field(&o["metric"], "better") {
            "lower" => text(cx, "workflows.optBetterLower"),
            "higher" => text(cx, "workflows.optBetterHigher"),
            other => literal(other),
        };
        let metric = &o["metric"];
        let measure = told(
            !field(metric, "unit").is_empty()
                && !field(metric, "better").is_empty()
                && o["runs"].is_number()
                && o["maxNoisePct"].is_number(),
        );
        let place = told(placed).then(|| {
            let (kind, place) = target(cx, o);
            div()
                .min_w_0()
                .debug_selector(move || format!("opt-target-{kind}"))
                .child(line(
                    "opt-target",
                    fill(cx, "workflows.optTarget", &[("{where}", place)]),
                ))
        });
        card = card.children(place).children(measure.then(|| {
            line(
                "opt-metric",
                fill(
                    cx,
                    "workflows.optMetric",
                    &[
                        ("{unit}", literal(field(metric, "unit"))),
                        ("{better}", better),
                        ("{runs}", shown(&o["runs"])),
                        ("{noise}", shown(&o["maxNoisePct"])),
                    ],
                ),
            )
        }));
        if !over {
            card = card.child(
                line("opt-access", text(cx, "workflows.optAccess"))
                    .text_xs()
                    .text_color(ui::warning()),
            );
        }
        let protect = names(&o["protect"]);
        if !protect.is_empty() {
            card = card.child(line(
                "opt-protected",
                fill(cx, "workflows.optProtected", &[("{paths}", protect)]),
            ));
        }
        let same = command_text(&o["sameOutput"]);
        if !same.is_empty() {
            card = card.child(line(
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
            card = card.child(line(
                "opt-checks-local",
                fill(
                    cx,
                    "workflows.optChecksLocal",
                    &[("{where}", here(cx)), ("{names}", kept_here)],
                ),
            ));
        }
        let turns = self.page.as_ref().and_then(|p| p.service.agent_turns);
        let used = match turns {
            Some(n) => fill(cx, "workflows.implTurns", &[("{n}", n.to_string())]),
            None => text(cx, "workflows.implTurnsUnknown"),
        };
        card = card.child(line("opt-turns", used).map(|turns| {
            if self.session.is_some() {
                turns.text_xs().text_color(ui::muted())
            } else {
                turns.text_size(rems(1.15)).font_weight(FontWeight::BOLD)
            }
        }));
        // The run building a change can be watched; it is driven from here.
        let building = field(&o["current"], "run");
        if !over && !building.is_empty() {
            let run = building.to_owned();
            card = card.child(
                h_flex().child(
                    ActionButton::new("opt-open-build")
                        .small()
                        .debug_selector(|| "opt-open-build".into())
                        .label(text(cx, "workflows.optOpenBuild"))
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.open_run(run.clone(), cx)),
                        ),
                ),
            );
        }
        card
    }

    fn opt_baseline(&self, s: &Snapshot, cx: &Context<Self>) -> Option<Div> {
        let o = &s.optimization;
        let units = list(&o["baseline"]["units"]);
        if units.is_empty() {
            return None;
        }
        let mut card = block().child(heading(cx, "workflows.optBaseline"));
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
            for unit in units {
                raw = raw.child(format!(
                    "{}: {}",
                    literal(field(unit, "name")),
                    samples(&unit["runs"])
                ));
            }
            card = card.child(raw);
        }
        Some(card)
    }

    /// The proposed changes to choose from, and those not offered.
    fn opt_proposals(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let mut card = block().gap_2();
        if s.pick_list().is_some() {
            card = card.child(heading(cx, "workflows.optProposals"));
            if list(&o["proposals"]).is_empty() {
                card = card.child(text(cx, "workflows.optNoProposals"));
            }
            for proposal in list(&o["proposals"]) {
                card = card.child(self.opt_proposal(proposal, cx));
            }
        }
        let rejected = list(&o["rejected"]);
        if !rejected.is_empty() {
            card = card.child(heading(cx, "workflows.optRejected"));
            for (i, item) in rejected.iter().enumerate() {
                let selector = format!("opt-rejected-{i}");
                let (title, reason) = (field(item, "title"), field(item, "reason"));
                card = card.child(match self.prose("opt-rejected", i, reason, cx) {
                    Some(document) => block()
                        .debug_selector(move || selector)
                        .text_color(ui::muted())
                        .child(literal(title))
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
        let part = |key: &'static str, content: String| {
            div()
                .min_w_0()
                .child(format!("{}: {content}", text(cx, key)))
        };
        // A session renders what reads as prose; a press still picks the row.
        let said = |key: &'static str, kind: &'static str, source: &str, plain: String| {
            let place = (kind, id.clone());
            let document = self
                .reader()
                .and_then(|r| r.show(place, "", source, Look::Row, cx));
            match document {
                Some(document) => block().child(format!("{}:", text(cx, key))).child(document),
                None => part(key, plain),
            }
        };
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
        let claims = list(&proposal["findings"]);
        let why = claims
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
        let listed = claims.iter().map(|f| {
            format!(
                "- {} — `{}`",
                field(f, "claim"),
                field(f, "citation").replace('`', "")
            )
        });
        // Empty keeps the joined line: no claim has a mark.
        let claimed = if claims.iter().any(|f| is_markdown("", field(f, "claim"))) {
            listed.collect::<Vec<_>>().join("\n")
        } else {
            String::new()
        };
        let selector = format!("opt-proposal-{id}");
        let mark = format!("opt-picked-{id}");
        let element = SharedString::from(selector.clone());
        ui::option_row(element, selected)
            .debug_selector(move || selector)
            .items_start()
            .aria_label(name.clone())
            .child(
                div()
                    .flex_none()
                    .when(selected, |d| d.debug_selector(move || mark))
                    .child(super::super::review::pick_box(selected)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_weight(FontWeight::BOLD).child(name))
                    .child(said(
                        "workflows.optWhat",
                        "opt-mechanism",
                        field(proposal, "mechanism"),
                        literal(field(proposal, "mechanism")),
                    ))
                    .child(said("workflows.optWhy", "opt-why", &claimed, why))
                    .child(part(
                        "workflows.optGain",
                        literal(field(proposal, "predictedGain")),
                    ))
                    .child(part("workflows.optFiles", names(&proposal["files"])))
                    .child(said(
                        "workflows.optFail",
                        "opt-fail",
                        field(criteria, "text"),
                        fails,
                    )),
            )
            .on_click(cx.listener(move |view, event: &ClickEvent, _, cx| {
                if event.click_count() <= 1 && !view.sending {
                    if !view.optimization.picked.remove(&id) {
                        view.optimization.picked.insert(id.clone());
                    }
                    view.optimization.confirm_none = false;
                    cx.notify();
                }
            }))
            .test_support()
    }

    pub(in crate::features::workflows) fn opt_comment(
        &self,
        key: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let label = text(cx, key);
        block().child(label.clone()).when_some(
            self.optimization.comment.as_ref(),
            |column, state| {
                column.child(
                    div()
                        .id("opt-comment")
                        .aria_label(label)
                        .debug_selector(|| "opt-comment".into())
                        .min_w_0()
                        .child(Textarea::new(state).w_full()),
                )
            },
        )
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
                        .child(
                            div()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(text(cx, "workflows.optColChange")),
                        )
                        .child(div().min_w_0().child(what)),
                )
                .child(
                    cell(cx, "workflows.optColChecks", 4.)
                        .child(checks(cx, field(change, "checks"))),
                )
                .when_some(measured, |row, unit| {
                    let value = |key: &str, selector: String| {
                        let value = shown(&unit[key]);
                        div().debug_selector(move || selector).child(value)
                    };
                    let before = value("before", format!("{prefix}-before-{n}"));
                    let after = value("after", format!("{prefix}-after-{n}"));
                    row.child(cell(cx, "workflows.optColBefore", 4.5).child(before))
                        .child(cell(cx, "workflows.optColAfter", 4.5).child(after))
                        .child(
                            cell(cx, "workflows.optColDiff", 6.).child(
                                div()
                                    .min_w_0()
                                    .debug_selector(move || said)
                                    .child(difference),
                            ),
                        )
                })
                .when(measured.is_none() && numbers, |row| {
                    row.child(gap(4.5)).child(gap(4.5)).child(gap(6.))
                })
                .when_some(noise, |row, pct| {
                    row.child(
                        cell(cx, "workflows.optColNoise", 3.).child(
                            div()
                                .debug_selector(move || format!("{prefix}-noise-{n}"))
                                .child(format!("{pct:.1}%")),
                        ),
                    )
                })
                .when(noise.is_none() && spreads, |row| row.child(gap(3.)))
                .child(
                    cell(cx, "workflows.optColDecision", 6.)
                        // Takes what is left, so it stays on the row.
                        .flex_1()
                        .min_w(rems(6.))
                        .child(
                            div()
                                .min_w_0()
                                .debug_selector(move || selector)
                                .text_color(color)
                                .child(word),
                        ),
                );
            card = card.child(row);
            *rows_above += 1;
        }
        let reason = field(change, "reason");
        if !reason.is_empty() {
            let selector = format!("{prefix}-reason-{i}");
            let said = self.prose("opt-reason", format!("{prefix}-{i}"), reason, cx);
            card = card.child(match said {
                Some(document) => div()
                    .min_w_0()
                    .debug_selector(move || selector)
                    .child(document),
                None => line(selector, literal(reason)),
            });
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
            card =
                card.child(notes(&change["touchesChecksNotes"]).fold(warned, ParentElement::child));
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
            for unit in units {
                raw = raw.child(mono().child(fill(
                    cx,
                    "workflows.optRunsLine",
                    &[
                        ("{name}", literal(field(unit, "name"))),
                        ("{before}", samples(&unit["control"])),
                        ("{after}", samples(&unit["candidate"])),
                    ],
                )));
            }
            card = card.child(raw);
        }
        card
    }

    /// One card for every change tried.
    fn opt_results(&self, s: &Snapshot, cx: &Context<Self>) -> Div {
        let o = &s.optimization;
        let mut table = block().gap_2().child(heading(cx, "workflows.optResults"));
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
        let commit = format!("{:.12}", literal(field(&current["measured"], "commit")));
        let mut card = block()
            .gap_2()
            .debug_selector(|| "opt-now".into())
            .child(
                line(format!("opt-now-title-{tag}"), text(cx, title))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(self.opt_change(o, &change, (0, &mut 0), "opt-now", said, cx))
            .child(line(
                "opt-now-commit",
                fill(cx, "workflows.optMeasuredCommit", &[("{commit}", commit)]),
            ));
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
            .child(heading(cx, "workflows.implOffer"))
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
            .child(fill(
                cx,
                "workflows.optKeeps",
                &[("{ids}", names(&o["offer"]["changes"]))],
            ));
        if s.opt_approvable().is_none() {
            card = card.child(
                line("opt-cannot-approve", text(cx, "workflows.optCannotApprove"))
                    .text_color(ui::danger()),
            );
        }
        card = card
            .child(self.opt_results(s, cx))
            .child(heading(cx, "workflows.optDiff"));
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
        card = card
            .child(self.opt_progress(s, cx))
            .children(self.opt_current(s, cx))
            .children(self.opt_baseline(s, cx));
        let comments = list(&o["feedback"]);
        if !comments.is_empty() {
            card = card.child(heading(cx, "workflows.implComments"));
            for comment in comments.iter().filter_map(Value::as_str) {
                card = card.child(literal(comment));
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
                .child(
                    div()
                        .text_color(ui::warning())
                        .child(text(cx, "workflows.implQuestion")),
                )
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
        cx: &Context<Self>,
    ) -> Div {
        let mut bar = block();
        let mut row = h_flex().flex_wrap().gap_2();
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
                let label = fill(cx, "workflows.optPickSelected", &[("{n}", "0".to_owned())]);
                row = row.child(plain("opt-pick-disabled", label).primary().disabled(true));
            }
            row = if picked > 0 {
                let label = fill(
                    cx,
                    "workflows.optPickSelected",
                    &[("{n}", picked.to_string())],
                );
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
                        let said = notes(noted)
                            .enumerate()
                            .map(|(i, note)| line(format!("opt-look-{i}"), note));
                        bar = bar.child(
                            div()
                                .id("opt-look")
                                .debug_selector(|| "opt-look".into())
                                .min_w_0()
                                .max_h(rems(8.))
                                .overflow_y_scroll()
                                .text_color(ui::warning())
                                .child(title)
                                .children(said),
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
            bar = bar.child(
                div()
                    .id("opt-asked")
                    .debug_selector(|| "opt-asked".into())
                    .max_h(rems(4.))
                    .overflow_y_scroll()
                    .child(asked),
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
        bar.when(asks, |bar| bar.child(row))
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
