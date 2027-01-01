//! Gentle AI's code review questions in a project's sessions (`docs/projects.md`,
//! "Code reviews"): once the person chose "Don't ask for code reviews in this project", each one of a
//! session on the project's home gets the provider's own option that skips
//! it, at once, and is kept with the project so that nothing is hidden. Which
//! dialog is that question, and which option skips, is core's rule
//! ([`gentle_core::projects::reviews::skip_choice`]); anything it doesn't
//! know stays the person's.
//!
//! Never given here: a review, the host's "always allow", a change of the
//! review mode, or an answer for a thread on another machine, where the
//! person never decided.
//!
//! The host asks [`skips`] while it holds its state lock, before the dialog
//! reaches anyone: only the engine's own lock is taken, nothing is read or
//! written, and the save happens later on a thread of its own.

use std::sync::Arc;

use gentle_core::projects::reviews::{
    Reviews, SkippedReview, risk_and_target, skip_choice, was_skipped,
};
use pi_rpc::{UiAnswer, UiMethod, UiRequest};

use super::{Inner, MACHINE, Projects, apart, now};
use crate::host::Server;

/// A review question open in a session of a project's home, while the
/// project asks: answered with its skip when the person chooses so.
#[derive(Clone, Debug)]
pub(crate) struct Open {
    pub dialog: String,
    pub skip: String,
    pub title: String,
}

/// The project `session` is on its home for, by index, and the question's
/// skip, when `request` is the review question and the session is one the
/// person decides for here: the orchestrator, or a thread on this machine.
fn recognised(
    inner: &Inner,
    session: &str,
    request: &UiRequest,
) -> Option<(usize, String, String)> {
    let UiMethod::Select { title, options } = &request.method else {
        return None;
    };
    let at = inner.of(session)?;
    let member = inner.projects[at].member(session)?;
    if member.machine != MACHINE {
        return None;
    }
    let skip = options.get(skip_choice(title, options)?)?.clone();
    Some((at, skip, title.clone()))
}

/// The skip to give `request` of `session` for the person: some only when it
/// is the review question, the project skips reviews, and this question
/// wasn't answered so before.
pub(crate) fn skips(engine: &Projects, session: &str, request: &UiRequest) -> Option<UiAnswer> {
    if engine.guests.is_guest(session) {
        return None;
    }
    let inner = engine.inner.lock().unwrap();
    let (at, skip, _) = recognised(&inner, session, request)?;
    let record = &inner.projects[at].record;
    (record.reviews == Reviews::Skip && !was_skipped(&record.skipped, session, &request.id))
        .then_some(UiAnswer::Value(skip))
}

/// `request` of `session` got its skip: kept with the project, saved later.
pub(crate) fn skipped(engine: &Projects, session: &str, request: &UiRequest) {
    let id = {
        let mut inner = engine.inner.lock().unwrap();
        let Some((at, _, title)) = recognised(&inner, session, request) else {
            return;
        };
        if !keep(&mut inner, at, session, &request.id, &title) {
            return;
        }
        inner.touch(at, true).0
    };
    if let Some(server) = engine.server() {
        apart("project-review", move || {
            server.projects.persist(&id);
            super::engine::changed(&server, &id);
        });
    }
}

/// Keeps the skip of dialog `dialog` of `session` with project `at`.
fn keep(inner: &mut Inner, at: usize, session: &str, dialog: &str, title: &str) -> bool {
    let project = &mut inner.projects[at];
    let name = project
        .member(session)
        .map(|m| m.name.clone())
        .unwrap_or_default();
    let (risk, target) = risk_and_target(title);
    project.record.review_skipped(SkippedReview {
        thread: session.into(),
        name,
        dialog: dialog.into(),
        at: now(),
        risk,
        target,
    })
}

/// A dialog that reached the person in `session`: a review question is kept
/// until it is answered, for the person's later "Don't ask for code reviews in this project".
pub(crate) fn heard(engine: &Projects, session: &str, request: &UiRequest) {
    let mut inner = engine.inner.lock().unwrap();
    let Some((_, skip, title)) = recognised(&inner, session, request) else {
        return;
    };
    let live = inner.live.entry(session.into()).or_default();
    live.reviews.push(Open {
        dialog: request.id.clone(),
        skip,
        title,
    });
}

/// `session`'s dialog `dialog` was answered, or its time passed.
pub(crate) fn gone(engine: &Projects, session: &str, dialog: &str) {
    let mut inner = engine.inner.lock().unwrap();
    if let Some(live) = inner.live.get_mut(session) {
        live.reviews.retain(|open| open.dialog != dialog);
    }
}

/// The person chose "Don't ask for code reviews in this project" for project `id`: each review
/// question open in its sessions here gets its skip, as a client's answer
/// does, and is kept. On a thread of its own.
pub(crate) fn skip_open(server: &Arc<Server>, id: &str) {
    let open: Vec<(String, Open)> = {
        let inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.project(id) else {
            return;
        };
        let project = &inner.projects[at];
        std::iter::once(&project.orchestrator)
            .chain(&project.threads)
            .filter(|member| member.machine == MACHINE)
            .filter_map(|member| Some((member.session.clone(), inner.live.get(&member.session)?)))
            .flat_map(|(session, live)| {
                live.reviews
                    .iter()
                    .map(move |open| (session.clone(), open.clone()))
            })
            .collect()
    };
    if open.is_empty() {
        return;
    }
    let (server, id) = (server.clone(), id.to_string());
    apart("project-reviews", move || {
        let mut kept = false;
        for (session, open) in open {
            // Still skipping: the person may have asked again meanwhile.
            let skipping = {
                let inner = server.projects.inner.lock().unwrap();
                inner
                    .project(&id)
                    .is_some_and(|at| inner.projects[at].record.reviews == Reviews::Skip)
            };
            if !skipping {
                break;
            }
            let answer = UiAnswer::Value(open.skip.clone());
            if server
                .answer_project_question(&session, &open.dialog, answer)
                .is_err()
            {
                continue;
            }
            let mut inner = server.projects.inner.lock().unwrap();
            if let Some(at) = inner.project(&id)
                && keep(&mut inner, at, &session, &open.dialog, &open.title)
            {
                inner.touch(at, true);
                kept = true;
            }
        }
        if kept {
            server.projects.persist(&id);
            super::engine::changed(&server, &id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::store::{Member, Saved};
    use super::*;

    const TITLE: &str = "Gentle AI can review this change before you call it done.\nRisk: high; 1 changed file(s), 2 changed line(s).\nTarget: sha256:1\n\nOwnership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant.";
    const OPTIONS: [&str; 3] = [
        "1. Review this change\nEffect: Reviews only this change.",
        "2. Skip this time\nEffect: Skips only this change.",
        gentle_core::projects::reviews::HOST_OPTION,
    ];

    fn request(id: &str) -> UiRequest {
        UiRequest {
            id: id.into(),
            method: UiMethod::Select {
                title: TITLE.into(),
                options: OPTIONS.map(String::from).to_vec(),
            },
            timeout: None,
        }
    }

    fn engine(reviews: Reviews) -> (Projects, std::path::PathBuf) {
        let state = std::env::temp_dir().join(format!("gss-reviews-{}", crate::saved::new_id()));
        std::fs::create_dir_all(&state).unwrap();
        let projects = Projects::load(&state);
        let mut away = Member::new("away", "/w", "ssh://box", "Away", 2);
        away.machine = "ssh://box".into();
        let mut saved = Saved {
            id: "p1".into(),
            name: "Shop".into(),
            created: 1,
            revision: 1,
            record: Default::default(),
            orchestrator: Member::new("main", "/w", MACHINE, "Shop", 1),
            threads: vec![Member::new("home", "/w", MACHINE, "Home", 2), away],
            deliveries: Vec::new(),
            added: Default::default(),
            questions: Vec::new(),
        };
        saved.record.set_reviews(reviews);
        projects.inner.lock().unwrap().projects.push(saved);
        (projects, state)
    }

    /// Threads on other machines keep asking: the person decided here.
    #[test]
    fn only_the_homes_sessions_are_skipped_and_only_once_set() {
        let (projects, state) = engine(Reviews::Skip);
        let given = |projects: &Projects, session: &str, dialog: &str| match skips(
            projects,
            session,
            &request(dialog),
        ) {
            Some(UiAnswer::Value(value)) => Some(value),
            Some(other) => panic!("not a skip: {other:?}"),
            None => None,
        };
        let skip = Some(OPTIONS[1].to_string());
        assert_eq!(given(&projects, "main", "d1"), skip);
        assert_eq!(given(&projects, "home", "d2"), skip);
        assert_eq!(given(&projects, "away", "d3"), None, "another machine");
        assert_eq!(given(&projects, "nobody", "d4"), None, "no project's");
        skipped(&projects, "home", &request("d2"));
        assert_eq!(given(&projects, "home", "d2"), None, "answered once");
        let (asking, asking_state) = engine(Reviews::Ask);
        assert_eq!(given(&asking, "main", "d1"), None, "ask by default");
        for state in [state, asking_state] {
            let _ = std::fs::remove_dir_all(state);
        }
    }
}
