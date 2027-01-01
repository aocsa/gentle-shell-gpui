//! The project record's edits, caps and order. The first four cases port the
//! host-independent parts of pi-roam-projects' `test/server.test.ts` (MIT,
//! Ben Vinegar); the rest check each limit of its `contract.ts` and
//! `server.ts` the same way.

use super::*;
use crate::projects::pulls::PullNow;

const URL: &str = "https://github.com/acme/films/pull/7";
const OTHER: &str = "https://github.com/acme/films/pull/8";

fn file(path: &str) -> ProjectFile {
    ProjectFile {
        machine: "m1".into(),
        path: path.into(),
    }
}

fn view_id(n: usize) -> String {
    format!("{n:08x}")
}

// server.test.ts

#[test]
fn keeps_lines_added_while_a_person_edits_the_memory_and_refuses_any_other_change() {
    let mut project = Project::default();
    project.set_memory("- Use bun", "").unwrap();
    // Edited from the empty memory while the line above came in.
    project.set_memory("Films. ", "").unwrap();
    assert_eq!(project.memory, "Films. - Use bun");
    assert_eq!(
        project.set_memory("- Use npm", "- Use node"),
        Err(EditError::MemoryChanged)
    );
    assert_eq!(project.memory, "Films. - Use bun");
}

#[test]
fn keeps_a_views_name_and_artifact_apart() {
    let mut project = Project::default();
    let view = project.add_view(&view_id(1)).unwrap();
    let artifact = ViewArtifact {
        thing: "t1".into(),
        name: "Digest".into(),
    };
    project
        .set_view(&view, None, Some(artifact.clone()))
        .unwrap();
    project.set_view(&view, Some("Weekly"), None).unwrap();
    assert_eq!(project.views[0].name.as_deref(), Some("Weekly"));
    assert_eq!(project.views[0].artifact.as_ref(), Some(&artifact));
    project.set_view(&view, Some(""), None).unwrap();
    assert_eq!(project.views[0].name, None, "its own name");
    project.set_view(&view, Some("  Trimmed "), None).unwrap();
    assert_eq!(project.views[0].name.as_deref(), Some("Trimmed"));
    project.remove_view(&view);
    assert!(project.views.is_empty());
    assert_eq!(
        project.set_view(&view, Some("Late"), None),
        Err(EditError::ViewRemoved)
    );
    for n in 0..VIEWS_KEPT {
        project.add_view(&view_id(n + 10)).unwrap();
    }
    assert_eq!(project.add_view(&view_id(99)), Err(EditError::ViewsFull));
    assert_eq!(
        EditError::ViewsFull.agent_text(),
        "projects: a project has at most 12 custom views: remove one first"
    );
}

#[test]
fn keeps_what_an_agent_writes_on_one_line_each() {
    let mut project = Project::default();
    project
        .set_note("2", "Cut\nand\u{2028}ready", None, 1)
        .unwrap();
    project
        .set_plan("2", Some(vec!["Cut\r\nit".into(), "Share it".into()]), None)
        .unwrap();
    project.remember("Films are\n\n1080p").unwrap();
    assert_eq!(project.memory, "- Films are 1080p");
    assert_eq!(project.notes.get("2").unwrap().line, "Cut and ready");
    assert_eq!(project.plans.get("2").unwrap().steps[0], "Cut it");
}

fn now(state: PullStateKind, title: &str) -> PullNow {
    PullNow {
        address: None,
        is: PullState {
            state,
            checks: if state == PullStateKind::Unknown {
                Checks::None
            } else {
                Checks::Passed
            },
            title: title.into(),
        },
        head: String::new(),
        conflict: false,
        words: vec![],
    }
}

#[test]
fn keeps_what_it_knows_of_a_pull_request_while_github_cant_be_read() {
    let mut project = Project::default();
    let open = now(PullStateKind::Open, "Export comments");
    project.add_pulls("2", &[URL.into()], true).unwrap();
    let look = project.pull_look().unwrap();
    assert_eq!(look.ask, [URL]);
    project.settle_look(&look, &[(URL.into(), open.clone())], &mut |_, _| false, 10);
    assert_eq!(project.pulls.get(URL).unwrap().is, open.is);

    // The watch's read fails, then the page's, a minute later; one never read says so.
    project.add_pulls("2", &[OTHER.into()], true).unwrap();
    let look = project.pull_look().unwrap();
    let unknown = now(PullStateKind::Unknown, "");
    project.settle_look(
        &look,
        &[
            (URL.into(), unknown.clone()),
            (OTHER.into(), unknown.clone()),
        ],
        &mut |_, _| false,
        20,
    );
    assert_eq!(project.pulls.get(URL).unwrap().is, open.is);
    assert_eq!(
        project.pulls.get(OTHER).unwrap().is.state,
        PullStateKind::Unknown
    );
    let due = project.refresh_due(20 + 120_000);
    assert_eq!(due, [URL, OTHER]);
    project.record_refresh(&[(URL.into(), unknown)], 20 + 120_000);
    assert_eq!(project.pulls.get(URL).unwrap().is, open.is);
    assert_eq!(project.pulls.get(URL).unwrap().at, 20 + 120_000);

    let look = project.pull_look().unwrap();
    project.settle_look(
        &look,
        &[(URL.into(), now(PullStateKind::Merged, "Export comments"))],
        &mut |_, _| false,
        30,
    );
    assert_eq!(
        project.pulls.get(URL).unwrap().is.state,
        PullStateKind::Merged
    );
    assert!(project.watch.get(URL).is_none(), "followed no more");
    assert!(
        project
            .refresh_due(30 + 999_999)
            .iter()
            .all(|url| url != URL),
        "a merged one stays as it is"
    );
}

// contract.ts and server.ts, limit by limit.

#[test]
fn takes_instructions_and_notes_up_to_their_length_in_characters() {
    let mut project = Project::default();
    assert!(project.set_instructions(&"x".repeat(GOAL_MAX)).is_ok());
    assert_eq!(
        project.set_instructions(&"x".repeat(GOAL_MAX + 1)),
        Err(EditError::TooLong {
            field: "goal",
            max: GOAL_MAX
        })
    );
    // A schema's length counts characters: an emoji is one.
    assert!(
        project
            .set_note("2", &"🎉".repeat(NOTE_MAX), None, 1)
            .is_ok()
    );
    assert!(
        project
            .set_note("2", &"🎉".repeat(NOTE_MAX + 1), None, 1)
            .is_err()
    );
    assert_eq!(
        project.set_note("2", "", None, 1),
        Err(EditError::Empty { field: "line" })
    );
}

#[test]
fn keeps_the_newest_two_hundred_notes_and_sets_a_status_or_none() {
    let mut project = Project::default();
    for n in 0..205 {
        project
            .set_note(&format!("c{n}"), "Going", None, 1_000 + n)
            .unwrap();
    }
    assert_eq!(project.notes.len(), NOTES_KEPT);
    assert!(project.notes.get("c4").is_none());
    assert!(project.notes.get("c5").is_some());
    // Kept newest first once some went.
    assert_eq!(project.notes.keys().next(), Some("c204"));
    project
        .set_note("c204", "Done", Some(ThreadStatus::Ready), 5_000)
        .unwrap();
    assert_eq!(
        project.outputs.get("c204").unwrap().status,
        Some(ThreadStatus::Ready)
    );
    project.set_note("c204", "Again", None, 5_001).unwrap();
    assert_eq!(project.outputs.get("c204").unwrap().status, None);
    assert_eq!(project.outputs.len(), NOTES_KEPT);
    assert_eq!(
        project.outputs.keys().last(),
        Some("c204"),
        "the newest last"
    );
}

#[test]
fn takes_one_to_ten_steps_of_up_to_eighty_characters_and_done_after_steps() {
    let mut project = Project::default();
    assert_eq!(
        project.set_plan("2", None, Some(1)),
        Err(EditError::StepsBeforeDone)
    );
    assert_eq!(
        EditError::StepsBeforeDone.agent_text(),
        "projects: give `steps` before `done`"
    );
    assert!(project.set_plan("2", Some(vec![]), None).is_err());
    assert!(
        project
            .set_plan("2", Some(vec!["a".into(); STEPS_MAX + 1]), None)
            .is_err()
    );
    assert!(
        project
            .set_plan("2", Some(vec!["x".repeat(STEP_MAX + 1)]), None)
            .is_err()
    );
    assert!(
        project
            .set_plan("2", Some(vec![String::new()]), None)
            .is_err()
    );
    assert!(project.set_plan("2", None, Some(STEPS_MAX + 1)).is_err());
    project
        .set_plan("2", Some(vec!["a".into(), "b".into()]), None)
        .unwrap();
    project.set_plan("2", None, Some(9)).unwrap();
    assert_eq!(project.plans.get("2").unwrap().done, 2);
}

#[test]
fn keeps_two_hundred_files_fifty_at_once_and_twelve_per_thread() {
    let mut project = Project::default();
    let many: Vec<_> = (0..51).map(|n| file(&format!("/w/{n}"))).collect();
    assert_eq!(
        project.add_files(&many, None),
        Err(EditError::TooMany {
            field: "files",
            max: FILES_AT_ONCE
        })
    );
    for round in 0..5 {
        let files: Vec<_> = (0..50)
            .map(|n| file(&format!("/w/{}", round * 50 + n)))
            .collect();
        project.add_files(&files, Some("2")).unwrap();
    }
    assert_eq!(project.files.len(), FILES_KEPT);
    assert_eq!(project.files[0], file("/w/50"));
    let output = project.outputs.get("2").unwrap();
    assert_eq!(output.files.len(), OUTPUTS_KEPT);
    assert_eq!(output.files.last(), Some(&file("/w/249")));
    // One there already moves to the end.
    project.add_files(&[file("/w/60")], None).unwrap();
    assert_eq!(project.files.last(), Some(&file("/w/60")));
    assert_eq!(project.files.len(), FILES_KEPT);
}

#[test]
fn takes_a_file_off_everywhere_and_keeps_thirty_pins() {
    let mut project = Project::default();
    project
        .add_files(&[file("/a"), file("/b")], Some("2"))
        .unwrap();
    project.set_pin(Pin::File { file: file("/a") }, true);
    project.remove_file(&file("/a"));
    assert_eq!(project.files, [file("/b")]);
    assert_eq!(project.outputs.get("2").unwrap().files, [file("/b")]);
    assert!(project.pins.is_empty());
    for n in 0..35 {
        project.set_pin(
            Pin::Thing {
                thing: format!("t{n}"),
                name: String::new(),
            },
            true,
        );
    }
    assert_eq!(project.pins.len(), PINS_KEPT);
    // Pinned again, one moves to the end; unpinned, it goes.
    project.set_pin(
        Pin::Thing {
            thing: "t5".into(),
            name: "Renamed".into(),
        },
        true,
    );
    assert!(matches!(project.pins.last(), Some(Pin::Thing { thing, .. }) if thing == "t5"));
    assert_eq!(project.pins.len(), PINS_KEPT);
    project.set_pin(
        Pin::Thing {
            thing: "t5".into(),
            name: String::new(),
        },
        false,
    );
    assert_eq!(project.pins.len(), PINS_KEPT - 1);
}

#[test]
fn keeps_sixty_pull_requests_per_thread_each_once() {
    let mut project = Project::default();
    let url = |n: usize| format!("https://github.com/acme/films/pull/{n}");
    assert!(
        project
            .add_pulls("2", &["https://example.com/pull/1".into()], false)
            .is_err()
    );
    assert!(
        project
            .add_pulls("2", &(1..=61).map(url).collect::<Vec<_>>(), false)
            .is_err()
    );
    project
        .add_pulls("2", &(1..=60).map(url).collect::<Vec<_>>(), false)
        .unwrap();
    project
        .add_pulls(
            "2",
            &["https://github.com/Acme/Films/pull/1".into(), url(61)],
            false,
        )
        .unwrap();
    let pulls = &project.outputs.get("2").unwrap().pulls;
    assert_eq!(pulls.len(), PULLS_KEPT);
    assert_eq!(
        pulls.first(),
        Some(&url(2)),
        "written otherwise, the same one"
    );
    assert_eq!(pulls.last(), Some(&url(61)));
    assert!(
        project.watch.is_empty(),
        "only those it opened are followed"
    );
}

#[test]
fn refuses_a_memory_over_its_length_in_utf16_units_as_the_original_does() {
    let mut project = Project::default();
    // 6,000 characters, 11,998 UTF-16 units: an emoji is two.
    project
        .set_memory(&format!("- {}", "🎉".repeat(5_998)), "")
        .unwrap();
    assert_eq!(project.remember("x"), Err(EditError::MemoryFull));
    assert_eq!(
        EditError::MemoryFull.agent_text(),
        "projects: the shared memory holds 12000 characters: shorten or drop what no longer matters first"
    );
    let mut project = Project::default();
    project.set_memory(&"x".repeat(MEMORY_MAX - 4), "").unwrap();
    assert!(project.remember("y").is_ok(), "exactly full");
    assert_eq!(project.memory.len(), MEMORY_MAX);
    assert_eq!(project.remember("z"), Err(EditError::MemoryFull));
    assert!(project.remember(&"y".repeat(MEMORY_LINE_MAX + 1)).is_err());
}

#[test]
fn edits_the_one_place_old_stands_in_the_memory() {
    let mut project = Project::default();
    project.set_memory("- One\n- Two\n- One", "").unwrap();
    assert_eq!(
        project.edit_memory("- One", "- Three"),
        Err(EditError::OldNotOnce)
    );
    assert_eq!(
        EditError::OldNotOnce.agent_text(),
        "projects: `old` must occur exactly once in the memory"
    );
    assert_eq!(
        project.edit_memory("- Four", "x"),
        Err(EditError::OldNotOnce)
    );
    project.edit_memory("- Two", "- $& $1 Two").unwrap();
    assert_eq!(
        project.memory, "- One\n- $& $1 Two\n- One",
        "words, not a pattern"
    );
    // "aa" is in "aaa" once, as JavaScript's `split` counts it.
    project.set_memory("aaa", &project.memory.clone()).unwrap();
    project.edit_memory("aa", "b").unwrap();
    assert_eq!(project.memory, "ba");
    let mut full = Project::default();
    full.set_memory(&format!("{}!", "x".repeat(MEMORY_MAX - 1)), "")
        .unwrap();
    assert_eq!(full.edit_memory("!", "??"), Err(EditError::MemoryFull));
}

#[test]
fn sets_a_machines_place_in_its_own_spot_and_takes_it_off() {
    let place = |machine: &str, name: &str| Place {
        machine: machine.into(),
        name: name.into(),
        folder: "/w".into(),
        vms: false,
    };
    let mut project = Project::default();
    assert_eq!(
        project.set_place("a", Some(place("b", "B"))),
        Err(EditError::PlaceOfOtherMachine)
    );
    project.set_place("a", Some(place("a", "A"))).unwrap();
    project.set_place("b", Some(place("b", "B"))).unwrap();
    project.set_place("a", Some(place("a", "A2"))).unwrap();
    assert_eq!(
        project
            .places
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["A2", "B"]
    );
    project.set_place("a", None).unwrap();
    assert_eq!(project.places, [place("b", "B")]);
}

#[test]
fn shows_an_artifact_once_in_the_first_empty_view_else_a_new_one() {
    let artifact = |thing: &str| ViewArtifact {
        thing: thing.into(),
        name: String::new(),
    };
    let mut project = Project::default();
    project.show_artifact(artifact("t1"), &view_id(1)).unwrap();
    project.show_artifact(artifact("t1"), &view_id(2)).unwrap();
    assert_eq!(
        project.views.len(),
        1,
        "one shown already stays where it is"
    );
    project.add_view(&view_id(3)).unwrap();
    project.add_view(&view_id(4)).unwrap();
    project.show_artifact(artifact("t2"), &view_id(5)).unwrap();
    assert_eq!(project.views[1].id, view_id(3));
    assert_eq!(project.views[1].artifact, Some(artifact("t2")));
    assert_eq!(project.views.len(), 3);
    assert_eq!(project.add_view("nothex!!"), Err(EditError::BadViewId));
}

#[test]
fn reads_a_stored_project_whatever_it_lacks_or_has_more_of() {
    let project: Project = serde_json::from_str(
        r#"{
            "memory": "- Use bun",
            "future": {"anything": 1},
            "pins": [{"kind": "file", "file": {"machine": "m", "path": "/a"}}, {"kind": "board"}, 7],
            "pulls": {"u": {"is": {"state": "reopened", "checks": "weird", "title": "T"}, "at": 3}},
            "notes": {"2": {"line": "Going", "at": 1, "extra": true}, "3": "broken"},
            "reacts": "yes"
        }"#,
    )
    .unwrap();
    assert_eq!(project.memory, "- Use bun");
    assert!(project.reacts, "on unless turned off");
    assert_eq!(project.pins.len(), 1);
    let pull = &project.pulls.get("u").unwrap().is;
    assert_eq!(
        (pull.state, pull.checks),
        (PullStateKind::Unknown, Checks::None)
    );
    assert_eq!(project.notes.len(), 1);
    assert_eq!(
        serde_json::from_str::<Project>("{}").unwrap(),
        Project::default()
    );
    assert_eq!(
        serde_json::from_str::<Project>("5").ok(),
        None,
        "no project at all"
    );
    // What it writes it reads again, in the same order.
    let mut written = Project::default();
    written.set_note("9", "Nine", None, 1).unwrap();
    written.set_note("10", "Ten", None, 2).unwrap();
    written.set_reacts(false);
    let json = serde_json::to_string(&written).unwrap();
    let read: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(read, written);
    assert_eq!(read.notes.keys().collect::<Vec<_>>(), ["9", "10"]);
}

#[test]
fn takes_the_first_project_made_in_whatever_order_they_are_listed() {
    let (first, second) = ("01a2be34-c510", "01a2be35-0001");
    assert_eq!(first_project(&[first, second], |one| one), Some(&first));
    assert_eq!(first_project(&[second, first], |one| one), Some(&first));
    assert_eq!(first_project::<&str>(&[], |one| one), None);
}

/// Side A, G9 (T12b): every text limit counts as the original's does. A
/// schema's `max` counts characters (Unicode code points), so 160 `é`, or
/// 159 `a` and an emoji, fit a line; the memory's total is JavaScript's
/// `.length`, UTF-16 units, where an emoji is two.
#[test]
fn every_text_limit_counts_as_the_original_at_its_edge() {
    let at = |n: usize, tail: &str| "a".repeat(n - tail.chars().count()) + tail;
    let mut project = Project::default();
    for tail in ["é", "😀"] {
        assert!(
            project.set_instructions(&at(GOAL_MAX, tail)).is_ok(),
            "{tail}"
        );
        assert!(
            project.set_instructions(&at(GOAL_MAX + 1, tail)).is_err(),
            "{tail}"
        );
        assert!(project.set_note("t", &at(NOTE_MAX, tail), None, 1).is_ok());
        assert!(
            project
                .set_note("t", &at(NOTE_MAX + 1, tail), None, 1)
                .is_err()
        );
        let step = |n| Some(vec![at(n, tail)]);
        assert!(project.set_plan("t", step(STEP_MAX), None).is_ok());
        assert!(project.set_plan("t", step(STEP_MAX + 1), None).is_err());
        let mut fresh = Project::default();
        assert!(fresh.remember(&at(MEMORY_LINE_MAX, tail)).is_ok());
        assert!(fresh.remember(&at(MEMORY_LINE_MAX + 1, tail)).is_err());
        let place = |n| Place {
            machine: "local".into(),
            name: at(n, tail),
            folder: "/w".into(),
            vms: false,
        };
        assert!(project.set_place("local", Some(place(NAME_MAX))).is_ok());
        assert!(
            project
                .set_place("local", Some(place(NAME_MAX + 1)))
                .is_err()
        );
        let mut memory = Project::default();
        assert!(memory.set_memory(&at(MEMORY_MAX, "é"), "").is_ok());
        assert!(memory.set_memory(&at(MEMORY_MAX + 1, "é"), "").is_err());
    }
    // The memory's total is in UTF-16 units: 11,999 `a` and an emoji are
    // 12,001 of them, one too many, though 12,000 characters.
    let mut memory = Project::default();
    assert_eq!(
        memory.set_memory(&at(MEMORY_MAX, "😀"), ""),
        Err(EditError::MemoryChanged)
    );
    let mut full = Project::default();
    full.set_memory(&"a".repeat(MEMORY_MAX - 3), "").unwrap();
    assert!(
        full.remember("é").is_err(),
        "the bar and a line break count"
    );
}

/// S12: a file from before reviews reads as "ask", and "ask" with nothing
/// skipped writes nothing new; "skip" and what was skipped are kept.
#[test]
fn reviews_are_ask_in_old_files_and_kept_once_set() {
    let old: Project = serde_json::from_str(r#"{"memory": "- Use bun"}"#).unwrap();
    assert_eq!(old.reviews, Reviews::Ask);
    assert!(old.skipped.is_empty());
    let odd: Project = serde_json::from_str(r#"{"reviews": "always", "skipped": 7}"#).unwrap();
    assert_eq!(odd.reviews, Reviews::Ask, "an unknown value is no skip");
    let written = serde_json::to_value(Project::default()).unwrap();
    assert!(written.get("reviews").is_none() && written.get("skipped").is_none());
    let mut project = Project::default();
    project.set_reviews(Reviews::Skip);
    assert!(
        project.review_skipped(crate::projects::reviews::SkippedReview {
            thread: "t1".into(),
            name: "Build".into(),
            dialog: "d1".into(),
            at: 5,
            risk: "high".into(),
            target: "sha256:1".into(),
        })
    );
    let written = serde_json::to_value(&project).unwrap();
    assert_eq!(written["reviews"], "skip");
    assert_eq!(written["skipped"][0]["dialog"], "d1");
    let read: Project = serde_json::from_value(written).unwrap();
    assert_eq!(read, project);
}
