//! What the start page of a workflow says of each workflow it knows: its
//! group, its words, its icon and the steps that wait for the person. A slug
//! that is not here, or one whose steps differ, shows its own name and steps.
use super::{Node, Template};

/// A step as the page words it.
pub struct Step {
    pub key: &'static str,
    /// It waits for the person.
    pub you: bool,
}

pub struct Kind {
    pub slug: &'static str,
    /// The name the engine gives its template, which is what a run says.
    pub template: &'static str,
    /// It works with text only: shown quieter, after the others.
    pub text_only: bool,
    pub name: &'static str,
    /// One line on what comes out of it.
    pub about: &'static str,
    /// What the empty goal shows.
    pub example: &'static str,
    /// The name of one of the app's icons.
    pub icon: &'static str,
    /// The ids of the steps it is known by.
    pub path: &'static [&'static str],
    /// What the page says will happen.
    pub steps: &'static [Step],
}

/// The example of a workflow that is not here.
pub const ANY_EXAMPLE: &str = "workflows.start.example";

const fn step(key: &'static str) -> Step {
    Step { key, you: false }
}

const fn yours(key: &'static str) -> Step {
    Step { key, you: true }
}

macro_rules! kind {
    ($slug:literal, $template:literal, $text_only:literal, $key:literal, $icon:literal,
     $path:expr, $steps:expr) => {
        Kind {
            slug: $slug,
            template: $template,
            text_only: $text_only,
            name: concat!("workflows.start.", $key, ".name"),
            about: concat!("workflows.start.", $key, ".about"),
            example: concat!("workflows.start.", $key, ".example"),
            icon: $icon,
            path: $path,
            steps: $steps,
        }
    };
}

/// Both reviews, after what they read.
const REVIEW: [&str; 9] = [
    "choose",
    "reviewers",
    "consolidate",
    "critique",
    "defend",
    "critic-round",
    "defend-2",
    "critic-round-2",
    "review",
];

const PR_PATH: [&str; 10] = {
    let mut path = ["pull-request"; 10];
    let mut i = 0;
    while i < REVIEW.len() {
        path[i + 1] = REVIEW[i];
        i += 1;
    }
    path
};

const PR_STEPS: [Step; 5] = [
    step("workflows.start.step.readPull"),
    yours("workflows.start.step.reviewers"),
    step("workflows.start.step.review"),
    step("workflows.start.step.checkComments"),
    yours("workflows.start.step.yourReview"),
];

/// In the order of their cards.
pub static KINDS: [Kind; 8] = [
    kind!(
        "planning",
        "Planning",
        false,
        "plan",
        "ListTodo",
        &[
            "clarify",
            "topics-confirm",
            "research",
            "architect",
            "design",
            "diagram-second-pass",
            "proposal",
            "accept"
        ],
        &[
            yours("workflows.start.step.questions"),
            yours("workflows.start.step.topics"),
            step("workflows.start.step.research"),
            step("workflows.start.step.architecture"),
            step("workflows.start.step.design"),
            step("workflows.start.step.diagrams"),
            step("workflows.start.step.proposal"),
            yours("workflows.start.step.accept"),
        ]
    ),
    kind!(
        "implementation",
        "Implementation",
        false,
        "build",
        "Hammer",
        &["implement"],
        &[
            step("workflows.start.step.tasks"),
            step("workflows.start.step.build"),
            step("workflows.start.step.checks"),
            step("workflows.start.step.review"),
            yours("workflows.start.step.approve"),
        ]
    ),
    kind!(
        "local-review",
        "Local review",
        false,
        "branch",
        "GitBranch",
        &REVIEW,
        &[
            yours("workflows.start.step.reviewers"),
            step("workflows.start.step.review"),
            step("workflows.start.step.checkComments"),
            yours("workflows.start.step.yourReview"),
        ]
    ),
    kind!(
        "pr-review",
        "PR review",
        false,
        "pull",
        "GitPullRequest",
        &PR_PATH,
        &PR_STEPS
    ),
    kind!(
        "push-pr",
        "Push & open PR",
        false,
        "push",
        "Upload",
        &["pr-rounds", "prepare", "review", "open-pr", "publish"],
        &[
            step("workflows.start.step.describe"),
            step("workflows.start.step.checkDescription"),
            yours("workflows.start.step.approve"),
            step("workflows.start.step.open"),
        ]
    ),
    kind!(
        "benchmark-optimization",
        "Benchmark optimization",
        false,
        "faster",
        "Gauge",
        &["optimize"],
        &[
            step("workflows.start.step.measure"),
            step("workflows.start.step.ideas"),
            yours("workflows.start.step.pickIdeas"),
            step("workflows.start.step.buildMeasure"),
            yours("workflows.start.step.approve"),
        ]
    ),
    kind!(
        "standard",
        "Standard Development",
        true,
        "draft",
        "FileText",
        &["plan", "approve", "implement", "review"],
        &[
            step("workflows.start.step.plan"),
            yours("workflows.start.step.approve"),
            step("workflows.start.step.write"),
            step("workflows.start.step.review"),
        ]
    ),
    kind!(
        "optimization",
        "Optimization",
        true,
        "improve",
        "Sparkles",
        &["baseline", "optimize", "approve", "review"],
        &[
            step("workflows.start.step.read"),
            step("workflows.start.step.improve"),
            yours("workflows.start.step.approve"),
            step("workflows.start.step.review"),
        ]
    ),
];

pub fn of(slug: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.slug == slug)
}

/// The known workflow `slug` is: none once its steps were read and differ.
pub fn known(slug: &str, path: Option<&[String]>) -> Option<&'static Kind> {
    of(slug).filter(|kind| path.is_none_or(|path| path == kind.path))
}

/// The known workflow behind a run's template, which says its name and sends no
/// slug: the engine's name for it, or the slug itself, then the same match.
pub fn named(name: &str, path: Option<&[String]>) -> Option<&'static Kind> {
    let kind = KINDS
        .iter()
        .find(|kind| name == kind.template || name == kind.slug)?;
    known(kind.slug, path)
}

/// Where the card of `slug` goes: one that is not here follows the known
/// ones that work on a repository.
pub fn place(slug: &str) -> usize {
    let at = KINDS.iter().position(|kind| kind.slug == slug);
    match at {
        Some(at) if KINDS[at].text_only => at + 1,
        Some(at) => at,
        None => KINDS.iter().filter(|kind| !kind.text_only).count(),
    }
}

/// How many cards go side by side in `rems` of width.
pub fn columns(rems: f32) -> usize {
    match rems {
        rems if rems >= 33. => 3,
        rems if rems >= 26. => 2,
        _ => 1,
    }
}

impl Node {
    /// It stops until the person answers.
    pub fn waits(&self) -> bool {
        matches!(self.r#type.as_str(), "approval" | "items" | "review-gate")
    }
}

impl Template {
    /// The ids of its steps, while each one succeeds or is approved.
    pub fn path_ids(&self) -> Vec<String> {
        let path = self.path_nodes();
        path.into_iter().map(|node| node.id.clone()).collect()
    }

    pub fn path_nodes(&self) -> Vec<&Node> {
        self.path_from(&self.entry)
    }
}
