//! What a workflow session's sidebar says of a run, as catalog keys and the
//! snapshot's own names. It only reads: nothing here asks the service.
use super::implementation::TaskState;
use super::*;

/// What a template is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Implementation,
    LocalReview,
    Optimization,
    Planning,
    PullRequest,
    Publish,
    Other,
}

impl Kind {
    pub fn name_key(self) -> Option<&'static str> {
        Some(match self {
            Kind::Implementation => "workflows.implName",
            Kind::LocalReview => "workflows.importLocal",
            Kind::Optimization => "workflows.optName",
            Kind::Planning => "workflows.importPlanning",
            Kind::PullRequest => "workflows.importPr",
            Kind::Publish => "workflows.importPush",
            Kind::Other => return None,
        })
    }
}

impl Template {
    pub fn kind(&self) -> Kind {
        if self.implementation == true {
            Kind::Implementation
        } else if self.local_review() {
            Kind::LocalReview
        } else if self.optimization == true {
            Kind::Optimization
        } else if self.planning {
            Kind::Planning
        } else if self.repository == "pull-request" {
            Kind::PullRequest
        } else if self.nodes.iter().any(|n| n.r#type == "publish") {
            Kind::Publish
        } else {
            Kind::Other
        }
    }
}

/// The stages of one Implementation phase, in their usual order.
const IMPLEMENTATION: [&str; 7] = [
    "breakdown",
    "work",
    "merge",
    "check",
    "review",
    "approval",
    "advance",
];

/// The stages of a benchmark optimization run, in their usual order.
const OPTIMIZATION: [&str; 7] = [
    "baseline", "analysis", "pick", "build", "measure", "approval", "deliver",
];

/// A stage that is not happening now, worded so that it claims no work.
fn later_stage(stage: &str) -> Option<&'static str> {
    Some(match stage {
        "breakdown" => "workflows.session.stageBreakdown",
        "work" => "workflows.session.stageWork",
        "merge" => "workflows.session.stageMerge",
        "check" => "workflows.session.stageCheck",
        "review" => "workflows.session.stageReview",
        "approval" => "workflows.session.stageApproval",
        "advance" => "workflows.session.stageAdvance",
        "baseline" => "workflows.session.optBaseline",
        "analysis" => "workflows.session.optAnalysis",
        "pick" => "workflows.session.optPick",
        "build" => "workflows.session.optBuild",
        "measure" => "workflows.session.optMeasure",
        "deliver" => "workflows.session.optDeliver",
        _ => return None,
    })
}

/// Where a step of a run stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Done,
    Current,
    Upcoming,
    /// Passed over, or never run by a run that ended.
    Skipped,
}

#[derive(Debug, PartialEq)]
pub struct Step {
    pub label: Label,
    pub mark: Mark,
}

/// The stages of one order around the one at `at`: earlier ones done, later
/// ones to come. Only the stage at `at` keeps its present wording.
fn around(
    stages: &[&str],
    at: usize,
    now: fn(&str) -> Option<&'static str>,
) -> impl Iterator<Item = Step> {
    stages.iter().enumerate().filter_map(move |(i, stage)| {
        let mark = match i.cmp(&at) {
            std::cmp::Ordering::Less => Mark::Done,
            std::cmp::Ordering::Equal => Mark::Current,
            std::cmp::Ordering::Greater => Mark::Upcoming,
        };
        let key = if mark == Mark::Current {
            now(stage)
        } else {
            later_stage(stage)
        };
        Some(Step {
            label: Label::Key(key?),
            mark,
        })
    })
}

/// The catalog key of an Implementation stage; `None` for one this app does
/// not know, which is shown as sent.
pub fn implementation_stage(stage: &str) -> Option<&'static str> {
    Some(match stage {
        "breakdown" => "workflows.implStageBreakdown",
        "work" => "workflows.implStageWork",
        "merge" => "workflows.implStageMerge",
        "check" => "workflows.implStageCheck",
        "measure" => "workflows.implStageMeasure",
        "review" => "workflows.implStageReview",
        "approval" => "workflows.implStageApproval",
        "advance" => "workflows.implStageAdvance",
        "" => "workflows.implUnknown",
        _ => return None,
    })
}

/// The same for a benchmark optimization stage.
pub fn optimization_stage(stage: &str) -> Option<&'static str> {
    Some(match stage {
        "baseline" => "workflows.optStageBaseline",
        "analysis" => "workflows.optStageAnalysis",
        "pick" => "workflows.optStagePick",
        "build" => "workflows.optStageBuild",
        "measure" => "workflows.optStageMeasure",
        "approval" => "workflows.implStageApproval",
        "deliver" => "workflows.optStageDeliver",
        "" => "workflows.implUnknown",
        _ => return None,
    })
}

/// What an event of a run says happened, for the ones with words.
pub fn result_key(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "success" | "finish" => "workflows.session.didFinish",
        "approved" => "workflows.session.didApprove",
        "rejected" => "workflows.session.didReject",
        "rework" => "workflows.session.didRework",
        "confirmed" => "workflows.session.didConfirm",
        "skip" => "workflows.session.didSkip",
        "continue" => "workflows.session.didContinue",
        "publish" => "workflows.session.didAllow",
        "pr-created" => "workflows.session.didOpen",
        "joined" => "workflows.session.didJoin",
        "launch" => "workflows.session.didLaunch",
        "choose" => "workflows.session.didChoose",
        "clean" => "workflows.session.didPass",
        "findings" => "workflows.session.didFind",
        "cancel" => "workflows.session.didCancel",
        _ => return None,
    })
}

/// The catalog key of a route's answer, for the ones with a name.
pub fn route_key(on: &str) -> Option<&'static str> {
    Some(match on {
        "approved" => "workflows.approve",
        "confirmed" => "workflows.confirmTopics",
        "rejected" => "workflows.reject",
        "rework" => "workflows.rework",
        "cancel" => "workflows.cancel",
        "publish" => "workflows.github",
        "skip" => "workflows.skip",
        "continue" => "workflows.continue",
        "finish" => "workflows.localFinish",
        "choose" => "workflows.more",
        _ => return None,
    })
}

#[derive(Debug, PartialEq)]
pub enum Label {
    /// A catalog key.
    Key(&'static str),
    /// A name the snapshot gives.
    Name(String),
}

/// What may follow. Nothing here is certain: a run can stop or branch.
#[derive(Debug, Default, PartialEq)]
pub struct Upcoming {
    /// The catalog key that says how to read the rest.
    pub lead: &'static str,
    pub steps: Vec<Label>,
    /// Other ways out of the current step: the answer, and the step it leads
    /// to, `None` when it ends the run.
    pub routes: Vec<(String, Option<String>)>,
    /// Catalog keys of what can change the path.
    pub notes: Vec<&'static str>,
}

/// Something the snapshot says the run has made.
#[derive(Debug, PartialEq, Clone)]
pub enum Made {
    Artifact(String),
    /// Sections of a Planning proposal.
    Sections(usize),
    /// An approved Implementation phase and its commit.
    Approved(String, String),
    /// A change of a benchmark optimization run, and whether it is kept.
    Change(String, Option<bool>),
    /// The branch that holds the result.
    Branch(String),
    NothingWon,
    /// A commit waiting for approval.
    Offered(String),
    Pushed,
    PullRequest(u64),
    ReviewPosted,
    FixRounds(usize),
}

impl Snapshot {
    /// No step is left to run.
    pub fn ended(&self) -> bool {
        matches!(
            self.run.status.as_str(),
            "completed" | "cancelled" | "failed"
        )
    }

    /// The one thing the run waits for from the person, as a catalog key;
    /// `None` for a state this app does not know.
    pub fn awaited(&self) -> Option<&'static str> {
        const NOTHING: &str = "workflows.session.nothing";
        if self.ended() || self.builds_change() {
            return Some(NOTHING);
        }
        let can = |action: &str| self.actions().contains(&action);
        Some(match self.run.status.as_str() {
            "paused" => "workflows.paused",
            "running" if can("runs.step") || can("runs.continue") => "workflows.session.awaitStep",
            "running" => NOTHING,
            "waiting_approval" => self.waiting_label(),
            _ => return None,
        })
    }

    pub fn upcoming(&self) -> Upcoming {
        let only = |lead| Upcoming {
            lead,
            ..Default::default()
        };
        if self.ended() {
            return only("workflows.session.nextNone");
        }
        if self.builds_change() {
            return only("workflows.session.nextOwner");
        }
        if !matches!(
            self.run.status.as_str(),
            "running" | "waiting_approval" | "paused"
        ) {
            return Upcoming::default();
        }
        if !self.optimization.is_null() {
            let stage = field(&self.optimization, "stage");
            let Some(mut at) = OPTIMIZATION.iter().position(|s| *s == stage) else {
                return Upcoming::default();
            };
            if self.measured_while_building() {
                at += 1;
            }
            let steps = OPTIMIZATION[at + 1..]
                .iter()
                .filter_map(|s| optimization_stage(s).map(Label::Key));
            return Upcoming {
                steps: steps.collect(),
                notes: vec!["workflows.session.nextWins"],
                ..only("workflows.session.nextUsual")
            };
        }
        if !self.implementation.is_null() {
            return self.upcoming_stages().unwrap_or_default();
        }
        let Some(node) = self.current() else {
            return Upcoming::default();
        };
        let template = &self.run.template;
        let steps: Vec<_> = template
            .path_from(&node.id)
            .into_iter()
            .skip(1)
            .filter(|n| !self.skipped(&n.id))
            .map(|n| Label::Name(literal(&n.name())))
            .collect();
        let ahead = node.ahead();
        let routes: Vec<_> = node
            .next
            .iter()
            .filter(|(_, to)| Some(*to) != ahead)
            .map(|(on, to)| {
                let step = template.phases().find(|n| n.id == *to);
                (on.clone(), step.map(|n| literal(&n.name())))
            })
            .collect();
        let lead = if !steps.is_empty() {
            "workflows.session.nextIfAhead"
        } else if ahead.is_none() && !routes.is_empty() {
            "workflows.session.nextRoutes"
        } else {
            "workflows.session.nextEnd"
        };
        Upcoming {
            steps,
            routes,
            ..only(lead)
        }
    }

    /// A change under review, still building, was measured already.
    fn measured_while_building(&self) -> bool {
        field(&self.optimization, "stage") == "build"
            && self.optimization["current"]["measured"].is_object()
    }

    /// Every step of the run, each one once, with where it stands.
    pub fn steps(&self, events: &[Event]) -> Vec<Step> {
        if !self.optimization.is_null() {
            return self.optimization_steps();
        }
        if !self.implementation.is_null() {
            return self.implementation_steps();
        }
        let done = self.done(events);
        let ended = self.ended();
        let template = &self.run.template;
        // The way from the start, and from here: a step off it is listed only
        // once the run takes it, so that no branch reads as a step to come.
        let ahead: Vec<_> = template
            .path_from(&template.entry)
            .into_iter()
            .chain(template.path_from(&self.run.node))
            .map(|node| &node.id)
            .collect();
        let taken = template.phases().filter(|node| {
            ahead.contains(&&node.id)
                || self.current_phase(node)
                || done.contains(node.id.as_str())
                || self.skipped(&node.id)
        });
        let steps = taken.map(|node| {
            let mark = if !ended && self.current_phase(node) {
                Mark::Current
            } else if self.skipped(&node.id) {
                Mark::Skipped
            } else if done.contains(node.id.as_str()) {
                Mark::Done
            } else if ended {
                Mark::Skipped
            } else {
                Mark::Upcoming
            };
            Step {
                label: Label::Name(literal(&node.name())),
                mark,
            }
        });
        steps.collect()
    }

    /// The stage a driving run reports, when this app does not know it.
    fn only_stage(sent: &str, key: Option<&'static str>) -> Vec<Step> {
        vec![Step {
            label: key.map_or_else(|| Label::Name(literal(sent)), Label::Key),
            mark: Mark::Current,
        }]
    }

    fn optimization_steps(&self) -> Vec<Step> {
        if self.ended() {
            return vec![];
        }
        let stage = field(&self.optimization, "stage");
        let Some(at) = OPTIMIZATION.iter().position(|s| *s == stage) else {
            return Self::only_stage(stage, optimization_stage(stage));
        };
        let mut steps: Vec<_> = around(&OPTIMIZATION, at, optimization_stage).collect();
        if self.measured_while_building()
            && let Some(step) = steps.get_mut(at + 1)
        {
            step.mark = Mark::Done;
        }
        steps
    }

    /// Earlier phases, the stages of this one, then the phases to come.
    fn implementation_steps(&self) -> Vec<Step> {
        let i = &self.implementation;
        let phases = list(&i["phases"]);
        let at = i["phase"].as_u64().map(|at| at as usize);
        let phase = |n: usize, mark| Step {
            label: Label::Name(literal(&read::plain_title(field(&phases[n], "title")))),
            mark,
        };
        if self.ended() {
            let completed = self.run.status == "completed";
            return (0..phases.len())
                .map(|n| {
                    let done = completed || at.is_some_and(|at| n < at);
                    phase(n, if done { Mark::Done } else { Mark::Skipped })
                })
                .collect();
        }
        let stage = field(i, "stage");
        let Some(stage_at) = IMPLEMENTATION.iter().position(|s| *s == stage) else {
            return Self::only_stage(stage, implementation_stage(stage));
        };
        let current = at.unwrap_or_default().min(phases.len());
        let mut steps: Vec<_> = (0..current).map(|n| phase(n, Mark::Done)).collect();
        steps.extend(around(&IMPLEMENTATION, stage_at, implementation_stage));
        if let Some(at) = at
            && !phases.is_empty()
        {
            steps.extend((at + 1..phases.len()).map(|n| phase(n, Mark::Upcoming)));
            if at + 1 >= phases.len() {
                steps.push(Step {
                    label: Label::Key("workflows.session.nextBranch"),
                    mark: Mark::Upcoming,
                });
            }
        }
        steps
    }

    /// The step an output belongs to, only where the run itself names it: an
    /// output or file named after a step, or a Planning file of a group.
    pub fn output_step(&self, output: &str) -> Option<&str> {
        let owner = output.split(" · ").next().unwrap_or_default();
        let owner = if self.run.template.planning {
            match owner {
                "api.md" => "design",
                "architecture.md" => "architecture",
                _ if owner.starts_with("research/") => "research",
                _ => owner,
            }
        } else {
            owner
        };
        let step = self.run.template.phases().find(|n| n.id == owner)?;
        Some(&step.id)
    }

    /// `None` when the service reports no stage to continue from.
    fn upcoming_stages(&self) -> Option<Upcoming> {
        let i = &self.implementation;
        let at = IMPLEMENTATION
            .iter()
            .position(|s| *s == field(i, "stage"))?;
        let mut steps: Vec<_> = IMPLEMENTATION[at + 1..]
            .iter()
            .filter_map(|s| implementation_stage(s).map(Label::Key))
            .collect();
        let phases = list(&i["phases"]);
        if let Some(phase) = i["phase"].as_u64()
            && !phases.is_empty()
        {
            steps.push(match phases.get(phase as usize + 1) {
                Some(next) => Label::Name(literal(&read::plain_title(field(next, "title")))),
                None => Label::Key("workflows.session.nextBranch"),
            });
        }
        Some(Upcoming {
            lead: "workflows.session.nextUsual",
            steps,
            routes: vec![],
            notes: vec!["workflows.session.nextRework"],
        })
    }

    /// The tasks of this phase once every one of them is merged, and so behind
    /// the run; empty until then.
    pub fn merged_tasks(&self) -> &[Value] {
        let tasks = list(&self.implementation["tasks"]);
        let merged = tasks
            .iter()
            .all(|task| self.task_state(field(task, "id")) == TaskState::Merged);
        if merged { tasks } else { &[] }
    }

    /// Approvals the run branch was really moved to.
    pub fn moved_approvals(&self) -> &[Value] {
        let approvals = list(&self.implementation["approvals"]);
        // An approval is recorded before the branch moves to it: `approved`
        // names the commit it was really moved to, also after a cancel.
        let at = field(&self.implementation, "approved");
        match approvals.last() {
            Some(last) if !at.is_empty() && field(last, "commit") != at => {
                &approvals[..approvals.len() - 1]
            }
            _ => approvals,
        }
    }

    /// The branch that holds the result, once there is one.
    fn result_branch(&self) -> Option<&str> {
        let o = &self.optimization;
        if !o.is_null() {
            return Some(field(o, "branch"))
                .filter(|b| !b.is_empty() && o["outcome"] == "delivered");
        }
        let exists = self.run.status == "completed"
            || !self.moved_approvals().is_empty()
            || self.delivered().is_some();
        Some(field(&self.implementation, "branch")).filter(|b| !b.is_empty() && exists)
    }

    /// Artifacts, changes and results, only as the snapshot holds them.
    pub fn produced(&self) -> Vec<Made> {
        let mut made: Vec<_> = self
            .artifacts
            .keys()
            .map(|name| Made::Artifact(literal(name)))
            .collect();
        if self.run.template.planning && !self.sections().is_empty() {
            made.push(Made::Sections(self.sections().len()));
        }
        made.extend(self.moved_approvals().iter().map(|approval| {
            Made::Approved(
                literal(field(approval, "phase")),
                literal(field(approval, "commit")),
            )
        }));
        let o = &self.optimization;
        for change in list(&o["changes"]) {
            let id = field(change, "id");
            let title = list(&o["proposals"])
                .iter()
                .find(|p| p["id"] == id)
                .map_or("", |p| field(p, "title"));
            let name = literal(format!("{id} {title}").trim_end());
            made.push(Made::Change(name, change["kept"].as_bool()));
        }
        if o["outcome"] == "nothing_won" {
            made.push(Made::NothingWon);
        }
        made.extend(self.result_branch().map(|b| Made::Branch(literal(b))));
        let offer = if o.is_null() {
            self.offer().map(|_| &self.implementation["offer"])
        } else {
            self.opt_offer().map(|_| &o["offer"])
        };
        made.extend(offer.map(|offer| Made::Offered(literal(field(offer, "commit")))));
        if self.pushed {
            made.push(Made::Pushed);
        }
        made.extend(self.pull_request().map(|(n, _)| Made::PullRequest(n)));
        if self.posted() {
            made.push(Made::ReviewPosted);
        }
        let fixes = list(&self.fixes).len();
        if fixes > 0 {
            made.push(Made::FixRounds(fixes));
        }
        made
    }
}
