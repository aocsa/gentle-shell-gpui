//! What a workflow session's sidebar says of a run, as catalog keys and the
//! snapshot's own names. It only reads: nothing here asks the service.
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
#[derive(Debug, PartialEq)]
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

    /// What the run asks of the person now, as catalog keys: what it waits
    /// for, then what to do about it in the conversation.
    pub fn expected(&self) -> Vec<&'static str> {
        const NOTHING: &str = "workflows.session.nothing";
        if self.ended() {
            return vec![NOTHING];
        }
        if self.builds_change() {
            return vec!["workflows.optChild"];
        }
        let can = |action: &str| self.actions().contains(&action);
        match self.run.status.as_str() {
            "paused" => {
                let how = if can("runs.resume") {
                    "workflows.session.doResume"
                } else if can("runs.publish") || can("review.reconcile") {
                    "workflows.session.doReconcile"
                } else if can("runs.retry") {
                    "workflows.session.doRetry"
                } else {
                    "workflows.session.doSee"
                };
                vec!["workflows.paused", how]
            }
            "running" if can("runs.step") || can("runs.continue") => {
                vec!["workflows.session.doStep"]
            }
            "running" => vec![NOTHING],
            "waiting_approval" => vec![self.waiting_label(), self.decision()],
            _ => vec!["workflows.session.unreported"],
        }
    }

    /// How to answer a run that waits.
    fn decision(&self) -> &'static str {
        const SEE: &str = "workflows.session.doSee";
        if !self.optimization.is_null() {
            return if self.opt_question().is_some() {
                "workflows.session.doRetry"
            } else if self.pick_list().is_some() {
                "workflows.session.doPick"
            } else if self.opt_offer().is_some() {
                "workflows.session.doOptOffer"
            } else {
                SEE
            };
        }
        if !self.implementation.is_null() {
            return if self.question().is_some() {
                "workflows.session.doRetry"
            } else if self.offer().is_some() {
                "workflows.session.doOffer"
            } else {
                SEE
            };
        }
        let kind = self.current().map_or("", |n| n.r#type.as_str());
        if !self.questions.is_empty() {
            "workflows.session.doQuestions"
        } else if self.gate("choose") {
            "workflows.session.doChoose"
        } else if self.gate("review") && self.local() {
            "workflows.session.doDrafts"
        } else if self.gate("review") {
            "workflows.session.doComments"
        } else if kind == "items" {
            "workflows.session.doTopics"
        } else if kind == "loop" {
            "workflows.session.doRounds"
        } else if self.ticket().is_some() {
            "workflows.session.doPublish"
        } else if self
            .actions()
            .iter()
            .any(|a| matches!(*a, "approved" | "rejected" | "rework" | "cancel"))
        {
            "workflows.session.doDecide"
        } else {
            SEE
        }
    }

    pub fn upcoming(&self) -> Upcoming {
        let only = |lead| Upcoming {
            lead,
            ..Default::default()
        };
        const UNREPORTED: &str = "workflows.session.nextUnreported";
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
            return only(UNREPORTED);
        }
        if !self.optimization.is_null() {
            let stage = field(&self.optimization, "stage");
            let Some(mut at) = OPTIMIZATION.iter().position(|s| *s == stage) else {
                return only(UNREPORTED);
            };
            // A change under review, still building, was measured already.
            if stage == "build" && self.optimization["current"]["measured"].is_object() {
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
            return self.upcoming_stages().unwrap_or_else(|| only(UNREPORTED));
        }
        let Some(node) = self.current() else {
            return only(UNREPORTED);
        };
        let template = &self.run.template;
        let steps: Vec<_> = template
            .path_from(&node.id)
            .into_iter()
            .skip(1)
            .filter(|n| !self.skipped(&n.id))
            .map(|n| Label::Name(literal(n.name())))
            .collect();
        let ahead = node.ahead();
        let routes: Vec<_> = node
            .next
            .iter()
            .filter(|(_, to)| Some(*to) != ahead)
            .map(|(on, to)| {
                let step = template.phases().find(|n| n.id == *to);
                (on.clone(), step.map(|n| literal(n.name())))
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
                Some(next) => Label::Name(literal(field(next, "title"))),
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

    /// Approvals the run branch was really moved to.
    fn moved_approvals(&self) -> &[Value] {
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
