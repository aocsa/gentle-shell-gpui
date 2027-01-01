//! Ported from pi-roam-projects (MIT, Ben Vinegar): `test/plain-text.test.ts`
//! (its first case; the others are in `tests/prompt.rs` and
//! `tests/changes.rs`), `test/plan.test.ts` (its first two cases) and
//! `test/items.test.ts`, with the same inputs and expected outputs.

use super::*;
use crate::projects::model::{Pin, Plan, ProjectFile};
use crate::projects::threads::Group;

/// Every way a line may end.
const BREAKS: [&str; 8] = [
    "\n", "\r\n", "\r", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}",
];

// plain-text.test.ts

#[test]
fn keeps_to_one_line_whatever_ends_one() {
    for end in BREAKS {
        assert_eq!(
            one_line(&format!("Use blue{end}{end} here ")),
            "Use blue here",
            "{end:?}"
        );
        assert_eq!(
            barred(&format!("- one{end}{end}- two")),
            "| - one\n| - two",
            "{end:?}"
        );
    }
    assert_eq!(quoted("Say \"yes\"\nnow"), "\"Say \\\"yes\\\" now\"");
}

/// JavaScript's `\s` and `\p{Cc}`, as the original's `oneLine` takes them,
/// checked against the original's own output (Node 26).
#[test]
fn one_line_takes_javascripts_spaces_and_controls() {
    assert_eq!(
        one_line("\u{feff}a\u{85}b\u{a0}c\u{200b}d\u{3000}e "),
        "a b c\u{200b}d e"
    );
    assert_eq!(
        quoted("tab\there \u{7} bell \u{7f} del \u{2028}x"),
        "\"tab here bell del x\""
    );
    assert_eq!(
        lines_of("a\u{85}b\r\n\r\n  \nc  \u{2028} d"),
        ["a", "b", "c", " d"]
    );
}

// plan.test.ts

fn plan(steps: &[&str], done: usize) -> Plan {
    Plan {
        steps: steps.iter().map(|step| step.to_string()).collect(),
        done,
    }
}

#[test]
fn starts_new_steps_with_none_done_and_never_counts_past_the_last() {
    assert_eq!(
        planned(None, None, Some(1)),
        None,
        "nothing to be done with"
    );
    let first = planned(None, Some(vec!["Cut".into(), "Share".into()]), None).unwrap();
    assert_eq!(first, plan(&["Cut", "Share"], 0));
    assert_eq!(
        planned(Some(&first), None, Some(9)),
        Some(plan(&["Cut", "Share"], 2))
    );
    assert_eq!(
        planned(
            Some(&plan(&["Cut", "Share"], 2)),
            Some(vec!["Again".into()]),
            None
        ),
        Some(plan(&["Again"], 0))
    );
    assert_eq!(
        standing(&plan(&["a", "b", "c"], 1))
            .iter()
            .map(|step| step.stand)
            .collect::<Vec<_>>(),
        [StepStand::Done, StepStand::Now, StepStand::Next]
    );
}

#[test]
fn says_a_threads_line_where_its_steps_dont_tell_what_goes_on() {
    let two = plan(&["a", "b"], 1);
    assert!(!says_line(Some(&two), Group::Working));
    assert!(says_line(None, Group::Working));
    assert!(
        says_line(Some(&plan(&["a", "b"], 2)), Group::Working),
        "at work on something else by now"
    );
    assert!(says_line(Some(&two), Group::Needs));
}

// items.test.ts

fn file(path: &str) -> ProjectFile {
    ProjectFile {
        machine: "m1".into(),
        path: path.into(),
    }
}

fn row(path: &str, at: i64, kind: FileKind, added: bool) -> Item {
    Item {
        key: file_key(&file(path)),
        name: path.rsplit('/').next().unwrap().into(),
        pin: Pin::File { file: file(path) },
        at: Some(at),
        kind: ItemKind::File {
            kind,
            file: file(path),
            size: 1,
            added,
            own: false,
        },
    }
}

fn items() -> Vec<Item> {
    vec![
        row("/w/b.png", 3, FileKind::File, true),
        row("/w/a.png", 5, FileKind::File, false),
        row("/w/films", 1, FileKind::Folder, false),
        row("/w/b.png", 3, FileKind::File, false),
    ]
}

fn names(query: &str, by: SortBy, down: bool) -> Vec<String> {
    list_items(&items(), query, Sort { by, down })
        .into_iter()
        .map(|item| item.name.clone())
        .collect()
}

#[test]
fn lists_each_file_once_folders_first() {
    assert_eq!(
        names("", SortBy::Changed, true),
        ["films", "a.png", "b.png"]
    );
    assert_eq!(names("", SortBy::Name, true), ["films", "b.png", "a.png"]);
    let all = items();
    let twice = list_items(
        &all,
        "b.png",
        Sort {
            by: SortBy::Name,
            down: false,
        },
    );
    assert_eq!(twice.len(), 1);
    assert!(
        matches!(twice[0].kind, ItemKind::File { added: true, .. }),
        "the added one, which can be removed"
    );
}

#[test]
fn names_an_upload_as_the_persons_file_was_named() {
    assert_eq!(file_name("/Pi/uploads/01a2/be28e7ff-shot.png"), "shot.png");
    assert_eq!(file_name("/w/be28e7ff-shot.png"), "be28e7ff-shot.png");
}

#[test]
fn knows_a_pinned_thing_by_its_id_whatever_its_name_was() {
    let thing = |name: &str| Pin::Thing {
        thing: "t1".into(),
        name: name.into(),
    };
    assert!(same_pin(&thing("Old"), &thing("New")));
    assert!(!same_pin(&Pin::File { file: file("/a") }, &thing("a")));
}

// Pi Roam's word search and last name, rebuilt from what they do (observed
// on Pi Roam 1.12.0; none of its code is used).

#[test]
fn matches_words_by_the_start_of_each_folded_word() {
    for (name, query, matches) in [
        ("Four layouts pass", "layouts", true),
        ("Four layouts pass", "lay", true),
        ("Four layouts pass", "outs", false),
        ("Éxport café", "export cafe", true),
        ("Export-comments", "comments", true),
        ("Export_comments", "comments", true),
        ("#12 Change", "#12", true),
        ("a.png", "a.p", true),
        ("camelCase", "case", false),
        ("Test terminals", "TEST  term", true),
        ("x", "  ", true),
        ("x", "🎉", true),
        ("日本語テキスト", "本", false),
        ("日本語", "日本", true),
        ("a1b", "b", false),
        ("İstanbul", "istanbul", true),
        ("São Paulo", "sao", true),
        ("Ångström", "angst", true),
        ("ÉMILE", "émile", true),
        ("Straße", "strasse", false),
        ("ΑΒΓ", "αβ", true),
        ("ﬁle", "file", true),
        ("a b", "a c", false),
        ("", "", true),
        ("a", "b", false),
    ] {
        assert_eq!(matches_words(name, query), matches, "{name:?} {query:?}");
    }
}

#[test]
fn a_paths_last_name_by_either_systems_separators() {
    for (path, name) in [
        ("/w/a.png", "a.png"),
        ("/", ""),
        ("C:\\x\\y.txt", "y.txt"),
        ("C:\\", ""),
        ("a/b/", "b"),
        ("rel", "rel"),
        ("\\\\server\\share", ""),
        ("/w/films/", "films"),
    ] {
        assert_eq!(last_name(path), name, "{path:?}");
    }
    assert_eq!(file_name("/"), "/", "a root is called by itself");
}

#[test]
fn counts_utf16_units_as_javascript_does() {
    assert_eq!(utf16_len("🎉a"), 3);
    assert_eq!(
        json_units(&"a🎉".encode_utf16().collect::<Vec<_>>()[..2]),
        "\"a\\ud83c\""
    );
}
