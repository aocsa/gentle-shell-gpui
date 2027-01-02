//! A project's view as the rules of `gentle_core::projects::threads` take
//! it, and how the panel says what they give, in the interface's language.
//! No rule is decided here: groups, order, search, quiet times, the new dot
//! and the steps are the core's.

use gentle_core::projects::model::{Checks, PullStateKind};
use gentle_core::projects::threads::{
    Clock, Group, Quiet, QuietFor, Run, Thread, ThreadGroups, ThreadPull, ThreadRow, ThreadSource,
    quiet_for, thread_groups,
};
use gpui_kit::App;
use pi_rpc::remote::relay::projects::{ProjectView, RunView};

use super::Projects;
use crate::shared::language;

/// The view's threads as the rules list them: the open ones, then those put
/// away.
pub(crate) fn rows(view: &ProjectView) -> [Vec<ThreadRow>; 2] {
    let row = |thread: &pi_rpc::remote::relay::projects::ThreadView| ThreadRow {
        conversation: thread.session.clone(),
        name: thread.name.clone(),
        run: match &thread.run {
            RunView::Idle => Run::Idle,
            RunView::Busy => Run::Busy,
            RunView::Failed { reason } => Run::Failed {
                reason: reason.clone(),
            },
        },
        last_activity_at: thread.last_activity,
        machine: Some(thread.machine.clone()),
    };
    let (archived, open): (Vec<_>, Vec<_>) = view.threads.iter().partition(|t| t.archived);
    [
        open.into_iter().map(row).collect(),
        archived.into_iter().map(row).collect(),
    ]
}

/// What the rules need of `view` at `now`.
pub(crate) fn source(view: &ProjectView, projects: &Projects, now: i64) -> ThreadSource {
    let [open, archived] = rows(view);
    ThreadSource {
        open,
        archived,
        notes: view.record.notes.clone(),
        plans: view.record.plans.clone(),
        outputs: view.record.outputs.clone(),
        pulls: view.record.pulls.clone(),
        questions: view
            .threads
            .iter()
            .filter_map(|t| {
                let first = super::asks::questions_of(view, &t.session)
                    .into_iter()
                    .next()?;
                Some((t.session.clone(), first.text.clone()))
            })
            .collect(),
        clock: Clock {
            now,
            seen: projects.unheard(&view.id),
        },
    }
}

/// Nothing was heard of `thread` of `project` since `at`, as if it was first
/// listed then.
#[cfg(all(test, unix))]
pub(crate) fn unheard_since(project: &str, thread: &str, at: i64, cx: &mut App) {
    let projects = cx.global_mut::<Projects>();
    let seen = projects.unheard.entry(project.to_string()).or_default();
    seen.insert(thread.to_string(), at);
    cx.refresh_windows();
}

/// `view`'s threads by group, those matching `query`.
pub(crate) fn groups(
    view: &ProjectView,
    projects: &Projects,
    now: i64,
    query: &str,
) -> ThreadGroups {
    thread_groups(&source(view, projects, now), query)
}

/// A group's name in the automation ids and in what is kept folded.
pub(crate) fn group_name(group: Group) -> &'static str {
    match group {
        Group::Needs => "needs",
        Group::Ready => "ready",
        Group::Failed => "failed",
        Group::Working => "working",
        Group::Waiting => "waiting",
        Group::Idle => "idle",
        Group::Resolved => "resolved",
    }
}

/// "Waiting on you · 2".
pub(crate) fn heading(group: Group, count: usize, cx: &App) -> String {
    let key = match group {
        Group::Needs => "projects.group.needs",
        Group::Ready => "projects.group.ready",
        Group::Failed => "projects.group.failed",
        Group::Working => "projects.group.working",
        Group::Waiting => "projects.group.waiting",
        Group::Idle => "projects.group.idle",
        Group::Resolved => "projects.group.resolved",
    };
    language::text(cx, key).replace("{}", &count.to_string())
}

/// How a group stands, in one word or two.
fn stand_word(group: Group, cx: &App) -> String {
    let key = match group {
        Group::Needs => "projects.stand.needs",
        Group::Ready => "projects.stand.ready",
        Group::Failed => "projects.stand.failed",
        Group::Working => "projects.working",
        Group::Waiting => "projects.stand.waiting",
        Group::Idle => "projects.stand.idle",
        Group::Resolved => "projects.stand.resolved",
    };
    language::text(cx, key)
}

/// "38 min", "1 h 5 min", "2 days".
pub(crate) fn quiet_time(minutes: i64, cx: &App) -> String {
    match quiet_for(minutes) {
        QuietFor::Minutes(n) => {
            language::text(cx, "projects.minutes").replace("{}", &n.to_string())
        }
        QuietFor::Hours(h, 0) => language::text(cx, "projects.hours").replace("{}", &h.to_string()),
        QuietFor::Hours(h, m) => language::text(cx, "projects.hours_minutes")
            .replacen("{}", &h.to_string(), 1)
            .replacen("{}", &m.to_string(), 1),
        QuietFor::Days(1) => language::text(cx, "projects.day"),
        QuietFor::Days(n) => language::text(cx, "projects.days").replace("{}", &n.to_string()),
    }
}

/// "quiet for 38 min".
pub(crate) fn quiet_words(minutes: i64, cx: &App) -> String {
    language::text(cx, "projects.quiet_for").replace("{}", &quiet_time(minutes, cx))
}

/// How a thread stands: its group, and that nothing was heard of it for
/// long ("Working, quiet for 38 min"; "No news since it started").
pub(crate) fn stand(thread: &Thread, cx: &App) -> String {
    match thread.quiet {
        Some(Quiet::Unheard) => language::text(cx, "projects.no_news"),
        Some(Quiet::Minutes(minutes)) => {
            format!(
                "{}, {}",
                stand_word(thread.group, cx),
                quiet_words(minutes, cx)
            )
        }
        None => stand_word(thread.group, cx),
    }
}

/// How long ago `at` was, as the lists say it.
pub(crate) fn ago(now: i64, at: i64, cx: &App) -> String {
    gentle_core::sessions::relative_time(now, at, &|key| language::text(cx, key))
}

/// A pull request's state, and its checks while it isn't done, in words.
pub(crate) fn pull_words(pull: &ThreadPull, cx: &App) -> (PullStateKind, Checks, String) {
    let state = pull
        .is
        .as_ref()
        .map_or(PullStateKind::Unknown, |is| is.state);
    let checks = match &pull.is {
        Some(is) if matches!(state, PullStateKind::Open | PullStateKind::Draft) => is.checks,
        _ => Checks::None,
    };
    let state_key = match state {
        PullStateKind::Open => "projects.pull.open",
        PullStateKind::Draft => "projects.pull.draft",
        PullStateKind::Merged => "projects.pull.merged",
        PullStateKind::Closed => "projects.pull.closed",
        PullStateKind::Unknown => "projects.pull.unknown",
    };
    let mut words = language::text(cx, state_key);
    let checks_key = match checks {
        Checks::Running => Some("projects.checks.running"),
        Checks::Passed => Some("projects.checks.passed"),
        Checks::Failed => Some("projects.checks.failed"),
        Checks::None => None,
    };
    if let Some(key) = checks_key {
        words = format!("{words}, {}", language::text(cx, key));
    }
    (state, checks, words)
}

/// Several pull requests of one state, as their count says them.
pub(crate) fn pull_count(state: PullStateKind, count: usize, cx: &App) -> String {
    let key = match state {
        PullStateKind::Open => "projects.pulls.open",
        PullStateKind::Draft => "projects.pulls.draft",
        PullStateKind::Merged => "projects.pulls.merged",
        PullStateKind::Closed => "projects.pulls.closed",
        PullStateKind::Unknown => "projects.pulls.unknown",
    };
    language::text(cx, key).replace("{}", &count.to_string())
}

/// What a failed run's reason says to a person; the host's code as it is
/// when there are no words for it.
pub(crate) fn failure(reason: &str, cx: &App) -> String {
    // The reasons the engine gives, in words of ours.
    let key = match reason.trim() {
        "" => "projects.stand.failed",
        "model_error" => "projects.failure.model_error",
        "interrupted" => "projects.failure.interrupted",
        "start" => "projects.failure.start",
        "exited" => "projects.failure.exited",
        _ => return reason.to_string(),
    };
    language::text(cx, key)
}

/// "2 need you": how many threads wait on the person, one or more.
pub(crate) fn needs_words(count: usize, cx: &App) -> String {
    let key = if count == 1 {
        "projects.needs_count_one"
    } else {
        "projects.needs_count"
    };
    language::text(cx, key).replace("{}", &count.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::projects::model::Project;
    use gentle_core::projects::prompt::ProjectContext;
    use pi_rpc::remote::relay::projects::{ProjectSettings, QuestionView, ThreadView};

    fn thread(session: &str, run: RunView, last: i64) -> ThreadView {
        ThreadView {
            session: session.into(),
            name: session.into(),
            archived: false,
            run,
            last_activity: last,
            started: 1,
            machine: "local".into(),
            folder: "/w".into(),
            line: None,
            steps: None,
            question: None,
            pulls: vec![],
            files: vec![],
            answer: None,
            ..Default::default()
        }
    }

    pub(crate) fn view(threads: Vec<ThreadView>) -> ProjectView {
        ProjectView {
            id: "p1".into(),
            name: "Shop".into(),
            revision: 1,
            session: "o1".into(),
            folder: "/w".into(),
            machine: "local".into(),
            threads,
            record: Project::default(),
            context: ProjectContext::default(),
            places: vec![],
            views: vec![],
            settings: ProjectSettings { reacts: true },
            ..Default::default()
        }
    }

    /// A failed run's reason in the original's words, in both
    /// languages; a reason with no words stays as it is.
    #[gpui_kit::test]
    fn a_failure_reads_in_words(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            language::use_for_test("en", cx);
            assert_eq!(
                failure("model_error", cx),
                "The model didn't finish its answer"
            );
            // Every reason the engine gives has words.
            for reason in ["model_error", "interrupted", "start", "exited"] {
                assert_ne!(failure(reason, cx), reason);
            }
            assert_eq!(failure("odd_code", cx), "odd_code");
            language::use_for_test("es", cx);
            assert_eq!(
                failure("model_error", cx),
                "El modelo no terminó su respuesta"
            );
            assert_eq!(failure("odd_code", cx), "odd_code");
        });
    }

    /// How many threads need the person, one or more, in both languages
    /// (the original says "1 need you"; ours agrees in number).
    #[gpui_kit::test]
    fn who_needs_you_is_counted(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            language::use_for_test("en", cx);
            assert_eq!(needs_words(1, cx), "1 needs you");
            assert_eq!(needs_words(2, cx), "2 need you");
            language::use_for_test("es", cx);
            assert_eq!(needs_words(1, cx), "1 te necesita");
            assert_eq!(needs_words(3, cx), "3 te necesitan");
        });
    }

    /// Every group comes from the core's rules, in the panel's order, and a
    /// question wins over what the run says.
    #[test]
    fn every_state_lands_in_its_group() {
        let mut asks = thread("asks", RunView::Busy, 50);
        asks.question = Some(QuestionView {
            dialog: "d".into(),
            text: "Ship it?".into(),
            ..Default::default()
        });
        let mut resolved = thread("done", RunView::Idle, 40);
        resolved.archived = true;
        let failed = thread(
            "broke",
            RunView::Failed {
                reason: "error".into(),
            },
            30,
        );
        let working = thread("busy", RunView::Busy, 60);
        let idle = thread("rests", RunView::Idle, 20);
        let mut view = view(vec![asks, resolved, failed, working, idle]);
        view.record.outputs.insert(
            "rests".into(),
            gentle_core::projects::model::Output {
                status: Some(gentle_core::projects::model::ThreadStatus::Waiting),
                ..Default::default()
            },
        );
        let projects = Projects::default();
        let groups = groups(&view, &projects, 100, "");
        let named: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|(group, threads)| {
                let names = threads.iter().map(|t| t.name.as_str()).collect();
                (group_name(*group), names)
            })
            .collect();
        assert_eq!(
            named,
            [
                ("needs", vec!["asks"]),
                ("ready", vec![]),
                ("failed", vec!["broke"]),
                ("working", vec!["busy"]),
                ("waiting", vec!["rests"]),
                ("idle", vec![]),
                ("resolved", vec!["done"]),
            ]
        );
    }
}
