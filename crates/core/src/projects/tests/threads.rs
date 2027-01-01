//! Ported from pi-roam-projects' `test/threads.test.ts` (MIT, Ben Vinegar):
//! its cases on groups, search, pull request groups and quiet threads, with
//! the same inputs and expected outputs. Its cases on prompts, places and
//! `gh` are in `tests/prompt.rs` and `tests/pulls.rs`, `firstProject` in
//! `tests/model.rs`.

use super::*;
use crate::projects::model::{Note, Output, PullSeen, PullState, PullStateKind, ThreadStatus};
use std::collections::HashMap;

fn row(key: &str, name: &str, run: Run, at: i64) -> ThreadRow {
    ThreadRow {
        conversation: key.into(),
        name: name.into(),
        run,
        last_activity_at: at,
        machine: None,
    }
}

fn failed(reason: &str) -> Run {
    Run::Failed {
        reason: reason.into(),
    }
}

fn source() -> ThreadSource {
    let mut notes = Keyed::default();
    notes.insert(
        "3".into(),
        Note {
            line: "Export works".into(),
            at: 1,
        },
    );
    notes.insert(
        "4".into(),
        Note {
            line: "Four layouts pass".into(),
            at: 1,
        },
    );
    ThreadSource {
        open: vec![
            row("2", "Render threads", Run::Busy, 10),
            row("3", "Export comments", Run::Idle, 20),
            row("4", "Test terminals", Run::Idle, 30),
            row("5", "Write docs", failed("model"), 40),
            row("6", "Just started", Run::Idle, 0),
        ],
        archived: vec![row("7", "Data model", Run::Idle, 5)],
        notes,
        questions: HashMap::from([
            ("3".into(), "Send resolved comments too?".into()),
            ("7".into(), "An old question".into()),
        ]),
        ..ThreadSource::default()
    }
}

fn names(source: &ThreadSource, group: Group, query: &str) -> Vec<String> {
    thread_groups(source, query)
        .get(group)
        .iter()
        .map(|thread| thread.name.clone())
        .collect()
}

#[test]
fn groups_threads_by_what_they_need() {
    let source = source();
    assert_eq!(names(&source, Group::Needs, ""), ["Export comments"]);
    assert_eq!(names(&source, Group::Failed, ""), ["Write docs"]);
    assert_eq!(
        names(&source, Group::Working, ""),
        ["Render threads", "Just started"]
    );
    assert_eq!(names(&source, Group::Idle, ""), ["Test terminals"]);
    assert_eq!(names(&source, Group::Resolved, ""), ["Data model"]);
    assert_eq!(
        thread_groups(&source, "")
            .iter()
            .map(|(group, _)| *group)
            .collect::<Vec<_>>(),
        GROUPS,
        "in the panel's order"
    );
    let groups = thread_groups(&source, "");
    let failed = &groups.get(Group::Failed)[0];
    assert_eq!(failed.reason.as_deref(), Some("model"));
}

#[test]
fn shows_the_question_over_the_note_and_searches_both_names_and_lines() {
    let source = source();
    assert_eq!(
        thread_groups(&source, "").get(Group::Needs)[0]
            .line
            .as_deref(),
        Some("Send resolved comments too?")
    );
    assert_eq!(names(&source, Group::Idle, "layouts"), ["Test terminals"]);
    assert!(names(&source, Group::Working, "layouts").is_empty());
    assert_eq!(
        thread_groups(&source, "").get(Group::Resolved)[0].line,
        None,
        "a resolved thread's old question is gone"
    );
}

fn url(number: u32) -> String {
    format!("https://github.com/modem-dev/hunk/pull/{number}")
}

fn pull(number: u32, state: PullStateKind) -> (String, PullSeen) {
    (
        url(number),
        PullSeen {
            is: PullState {
                state,
                checks: crate::projects::model::Checks::Passed,
                title: format!("Change {number}"),
            },
            at: 1,
        },
    )
}

fn group_of_test_terminals(output: Output, pulls: &[(String, PullSeen)]) -> Vec<Group> {
    let mut source = source();
    source.outputs.insert("4".into(), output);
    for (url, seen) in pulls {
        source.pulls.insert(url.clone(), seen.clone());
    }
    thread_groups(&source, "")
        .iter()
        .flat_map(|(group, threads)| {
            threads
                .iter()
                .filter(|thread| thread.name == "Test terminals")
                .map(|_| *group)
        })
        .collect()
}

#[test]
fn puts_a_resting_thread_where_it_says_or_under_review_while_a_pull_request_of_its_own_is_open() {
    let output = |status, pulls: Vec<String>| Output {
        status,
        files: vec![],
        pulls,
    };
    assert_eq!(
        group_of_test_terminals(output(Some(ThreadStatus::Ready), vec![]), &[]),
        [Group::Ready]
    );
    assert_eq!(
        group_of_test_terminals(
            output(Some(ThreadStatus::Waiting), vec![url(1)]),
            &[pull(1, PullStateKind::Open)]
        ),
        [Group::Waiting]
    );
    assert_eq!(
        group_of_test_terminals(output(None, vec![url(1)]), &[pull(1, PullStateKind::Open)]),
        [Group::Ready]
    );
    assert_eq!(
        group_of_test_terminals(
            output(None, vec![url(1)]),
            &[pull(1, PullStateKind::Merged)]
        ),
        [Group::Idle]
    );
    assert_eq!(
        group_of_test_terminals(output(None, vec![url(1)]), &[pull(1, PullStateKind::Draft)]),
        [Group::Idle],
        "a draft doesn't count"
    );
}

#[test]
fn names_up_to_two_pull_requests_of_a_state_and_counts_more() {
    let thread_pull = |n: u32, state| ThreadPull {
        url: url(n),
        number: n.to_string(),
        is: Some(pull(n, state).1.is),
    };
    let all = [1, 2].map(|n| thread_pull(n, PullStateKind::Open));
    let merged = [3, 4, 5].map(|n| thread_pull(n, PullStateKind::Merged));
    let pulls: Vec<_> = merged.into_iter().chain(all).collect();
    assert_eq!(
        pull_groups(&pulls)
            .iter()
            .map(|group| (group.state, group.pulls.len()))
            .collect::<Vec<_>>(),
        [
            (PullStateKind::Open, 1),
            (PullStateKind::Open, 1),
            (PullStateKind::Merged, 3)
        ]
    );
}

const MINUTE: i64 = 60_000;

fn clock(now: i64, seen: &[(&str, i64)]) -> Clock {
    Clock {
        now,
        seen: seen
            .iter()
            .map(|(key, at)| (key.to_string(), *at))
            .collect(),
    }
}

#[test]
fn tells_how_long_a_thread_at_work_has_been_quiet_and_which_was_never_heard_of() {
    let busy = row("2", "Render threads", Run::Busy, 1);
    assert_eq!(quiet_minutes(&busy, &clock(10 * MINUTE, &[])), None);
    assert_eq!(quiet_minutes(&busy, &clock(10 * MINUTE + 1, &[])), Some(10));
    assert_eq!(
        quiet_minutes(&row("3", "Rests", Run::Idle, 1), &clock(99 * MINUTE, &[])),
        None
    );
    let started = row("6", "Just started", Run::Idle, 0);
    assert!(
        !is_unheard(&started, &clock(5 * MINUTE, &[])),
        "not seen before"
    );
    assert!(!is_unheard(
        &started,
        &clock(5 * MINUTE, &[("6", 3 * MINUTE + 1)])
    ));
    assert!(is_unheard(
        &started,
        &clock(5 * MINUTE, &[("6", 3 * MINUTE)])
    ));
    assert!(is_working(&started, &Clock::default()));
    assert!(!is_working(&started, &clock(5 * MINUTE, &[("6", 0)])));

    let mut later = source();
    later.clock = clock(39 * MINUTE, &[("6", 0)]);
    let groups = thread_groups(&later, "");
    assert_eq!(
        groups
            .get(Group::Working)
            .iter()
            .map(|thread| (thread.name.as_str(), thread.quiet))
            .collect::<Vec<_>>(),
        [("Render threads", Some(Quiet::Minutes(38)))]
    );
    assert_eq!(
        groups
            .get(Group::Idle)
            .iter()
            .filter_map(|thread| thread.quiet.map(|quiet| (thread.name.as_str(), quiet)))
            .collect::<Vec<_>>(),
        [("Just started", Quiet::Unheard)]
    );
    // A question and what is resolved say it themselves.
    for group in [Group::Needs, Group::Resolved, Group::Failed] {
        assert!(
            groups
                .get(group)
                .iter()
                .all(|thread| thread.quiet.is_none())
        );
    }

    let mut seen = HashMap::new();
    seen = note_unheard(&seen, &[started.clone(), busy.clone()], 1);
    seen = note_unheard(&seen, std::slice::from_ref(&started), 2);
    seen = note_unheard(&seen, &[], 3);
    assert_eq!(
        seen,
        HashMap::from([("6".to_string(), 1)]),
        "from when it was first seen"
    );
    seen = note_unheard(&seen, &[row("6", "Just started", Run::Busy, 4)], 5);
    assert!(seen.is_empty());
}

// The panel's words for a thread's state, as values the app says in its
// language (`use-quiet.ts`), and the new-activity dot (`panel/seen.ts`).

#[test]
fn says_how_long_in_minutes_hours_or_days() {
    assert_eq!(quiet_for(59), QuietFor::Minutes(59));
    assert_eq!(quiet_for(60), QuietFor::Hours(1, 0));
    assert_eq!(quiet_for(24 * 60 - 1), QuietFor::Hours(23, 59));
    assert_eq!(quiet_for(24 * 60 * 3 + 5), QuietFor::Days(3));
}

#[test]
fn shows_the_new_dot_for_a_resting_thread_with_news_since_it_was_open() {
    let thread = |group, at| Thread {
        conversation: "2".into(),
        name: "Clips".into(),
        group,
        line: None,
        plan: None,
        reason: None,
        at,
        quiet: None,
        machine: None,
        files: vec![],
        pulls: vec![],
    };
    let seen = HashMap::from([("2".to_string(), 50)]);
    assert!(is_new(&seen, &thread(Group::Idle, 51), 0));
    assert!(!is_new(&seen, &thread(Group::Idle, 50), 0));
    assert!(!is_new(&seen, &thread(Group::Working, 99), 0));
    assert!(!is_new(&seen, &thread(Group::Resolved, 99), 0));
    assert!(!is_new(&HashMap::new(), &thread(Group::Idle, 0), 0));
    assert!(is_new(&HashMap::new(), &thread(Group::Needs, 1), 0));
    // Its run ended after it was last open, though it did nothing since.
    assert!(is_new(&seen, &thread(Group::Idle, 50), 51));
    assert!(!is_new(&seen, &thread(Group::Idle, 40), 50));
    assert_eq!(seen_up_to(&seen, "2", Some(51)), Some(51));
    assert_eq!(seen_up_to(&seen, "2", Some(50)), None);
    assert_eq!(seen_up_to(&seen, "2", None), None);
}

#[test]
fn reads_the_newest_question_of_each_thread_and_every_request_oldest_first() {
    let ask = |id: &str, session: &str, conversation: Option<&str>, words: &str| OpenAsk {
        id: id.into(),
        session: session.into(),
        conversation: conversation.map(str::to_string),
        description: words.into(),
    };
    // Newest first, as the inbox gives them.
    let (waiting, asks) = waiting_of(&[
        ask("r3", "s", Some("2"), "Newest?"),
        ask("r2", "s", None, "Nobody's"),
        ask("r1", "s", Some("2"), "Oldest?"),
        ask("r0", "t", Some("2"), "Elsewhere?"),
    ]);
    assert_eq!(waiting["s"]["2"], "Newest?");
    assert_eq!(waiting["t"]["2"], "Elsewhere?");
    assert_eq!(asks["s"]["2"], ["r1", "r3"]);
}
