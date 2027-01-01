// Not a glob: keeps the names these tests use in sight.
use super::{
    HOST_OPTION, Reviews, SKIPPED_MAX, SkippedReview, keep_skipped, risk_and_target, skip_choice,
    was_skipped,
};

/// The question of the first real run of R6, side B (out-real/opus-R6, its
/// picture): Gentle AI's words with the host's whole ownership text.
const REAL: &str = "Gentle AI can review this change before you call it done.

Reason: Review can help identify potential security issues.
Value: Reviewing takes a little longer and makes the result safer.
Risk: high; 12 changed file(s), 602 changed line(s).
Target: sha256:002dbdc54ea3a37e6e7b12b52f680ca0d230eac0078adf91a96857c42c00c140
Projection: workspace
Risk evidence:
- an executable permission change in blood/build.sh
- code that starts other processes in blood/build.sh
- shell scripting in blood/build.sh

Ownership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant for this frozen candidate and lets the host use one fresh validated provider grant for each later candidate while this exact Pi session and canonical Git repository identity, including sibling worktrees, remain active. Reload preserves it; new, resume, fork, quit, process restart, or explicit revocation ends it. It grants no verdict, acknowledgement, maintenance, delivery, or cross-repository authority.

Off-path note: To turn reviews off for good, run 'gentle-ai review mode disable'.
Off-path command: gentle-ai review mode disable";

/// The scripted runs' question (scripts/projects-real/lib/choices.mjs), its
/// target on the line after `Target:`.
const SCRIPTED: &str = "Gentle AI can review this change before you call it done.

Reason: Review can help identify potential security issues.
Value: Reviewing takes a little longer and makes the result safer.
Risk: high; 5 changed file(s), 770 changed line(s).
Target:
sha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1
Projection: workspace
Risk evidence:
- an executable permission change in cpp/build.sh

Ownership: The first two actions are provider-owned and apply only to this candidate. The third action is owned by the Pi host. It runs the current provider grant for this frozen candidate and lets the host use one fresh validated provider grant for each later candidate while this exact Pi session and canonical Git repository identity, including sibling worktrees, remain active.";

const REVIEW: &str = "1. Review this change\nEffect: Reviews only this change; later medium- or high-risk changes ask again, and delivery needs separate approval.";
const SKIP: &str = "2. Skip this time\nEffect: Skips only this change; no review record is created, and future reviews stay enabled.";
/// The wording of gentle-pi's captured consent (tests/fixtures/devbinary).
const NOT_NOW: &str = "2. Not now, just this once\nEffect: Skips the review for this exact candidate only; no review lineage or receipt is created, and ordinary delivery is unmanaged by candidate choice. The next candidate is asked again. This is not the kill switch.";

fn options(list: &[&str]) -> Vec<String> {
    list.iter().map(|one| one.to_string()).collect()
}

#[test]
fn the_host_option_is_the_hosts_label_and_effect() {
    assert_eq!(
        HOST_OPTION,
        format!("3. {}\n{}", super::HOST_LABEL, super::HOST_EFFECT)
    );
}

#[test]
fn the_real_and_the_scripted_questions_are_recognised_by_their_skip() {
    for title in [REAL, SCRIPTED] {
        assert_eq!(
            skip_choice(title, &options(&[REVIEW, SKIP, HOST_OPTION])),
            Some(1)
        );
        assert_eq!(
            skip_choice(title, &options(&[REVIEW, NOT_NOW, HOST_OPTION])),
            Some(1),
            "the other known wording"
        );
    }
}

#[test]
fn anything_that_differs_stays_a_question_for_the_person() {
    let changed_skip = "2. Skip for now\nEffect: Skips only this change.";
    let changed_host = HOST_OPTION.replace("revoke anytime", "revoke later");
    let cases: Vec<(&str, String, Vec<String>)> = vec![
        (
            "a changed wording of the skip",
            REAL.into(),
            options(&[REVIEW, changed_skip, HOST_OPTION]),
        ),
        (
            "a changed host option",
            REAL.into(),
            options(&[REVIEW, SKIP, &changed_host]),
        ),
        (
            "the tui's host label",
            REAL.into(),
            options(&[
                REVIEW,
                SKIP,
                "3. Review and allow this session\nEffect: Reviews this change and allows later reviews in this session and repository; revoke anytime.",
            ]),
        ),
        (
            "no ownership text",
            REAL.replace("Ownership: The first two", "Ownership: The two"),
            options(&[REVIEW, SKIP, HOST_OPTION]),
        ),
        (
            "another dialog",
            "Allow guarded command?\nrm -rf build".into(),
            options(&["Allow once", "Skip this time", HOST_OPTION]),
        ),
        ("two options", REAL.into(), options(&[SKIP, HOST_OPTION])),
        (
            "four options",
            REAL.into(),
            options(&[REVIEW, SKIP, HOST_OPTION, "4. Something else"]),
        ),
        (
            "skip first",
            REAL.into(),
            options(&[SKIP, REVIEW, HOST_OPTION]),
        ),
        (
            "host first",
            REAL.into(),
            options(&[HOST_OPTION, SKIP, REVIEW]),
        ),
        (
            "skip last",
            REAL.into(),
            options(&[REVIEW, HOST_OPTION, SKIP]),
        ),
        (
            "two skips",
            REAL.into(),
            options(&[NOT_NOW, SKIP, HOST_OPTION]),
        ),
        (
            "a skip only in its effect",
            REAL.into(),
            options(&[
                REVIEW,
                "2. Review later\nEffect: Skip this time",
                HOST_OPTION,
            ]),
        ),
    ];
    for (what, title, list) in cases {
        assert_eq!(skip_choice(&title, &list), None, "{what}");
    }
}

#[test]
fn the_risk_line_and_target_come_from_the_question() {
    assert_eq!(
        risk_and_target(REAL),
        (
            "high; 12 changed file(s), 602 changed line(s).".to_string(),
            "sha256:002dbdc54ea3a37e6e7b12b52f680ca0d230eac0078adf91a96857c42c00c140".to_string()
        )
    );
    assert_eq!(
        risk_and_target(SCRIPTED).1,
        "sha256:7d383dd0acbe53911b959dab39f6583f0afc22c8b9453115e5d0c6abd0edd8c1"
    );
    assert_eq!(
        risk_and_target("Which color?"),
        (String::new(), String::new())
    );
}

fn skipped(thread: &str, dialog: &str, at: i64) -> SkippedReview {
    SkippedReview {
        thread: thread.into(),
        name: thread.into(),
        dialog: dialog.into(),
        at,
        ..Default::default()
    }
}

#[test]
fn skipped_reviews_are_kept_once_and_at_most_two_hundred() {
    let mut list = Vec::new();
    assert!(keep_skipped(&mut list, skipped("t1", "d1", 1)));
    assert!(!keep_skipped(&mut list, skipped("t1", "d1", 2)), "once");
    assert!(
        keep_skipped(&mut list, skipped("t2", "d1", 3)),
        "another thread's"
    );
    for n in 0..SKIPPED_MAX {
        keep_skipped(&mut list, skipped("t3", &format!("n{n}"), 10 + n as i64));
    }
    assert_eq!(list.len(), SKIPPED_MAX);
    assert!(!was_skipped(&list, "t1", "d1"), "the oldest went first");
    assert_eq!(list.last().unwrap().dialog, format!("n{}", SKIPPED_MAX - 1));
}

#[test]
fn reviews_are_ask_by_default_and_only_ask_or_skip() {
    assert_eq!(Reviews::default(), Reviews::Ask);
    assert_eq!(Reviews::parse("skip"), Some(Reviews::Skip));
    assert_eq!(Reviews::parse("ask"), Some(Reviews::Ask));
    for other in ["Skip", "yes", "", "always"] {
        assert_eq!(Reviews::parse(other), None, "{other}");
    }
}
