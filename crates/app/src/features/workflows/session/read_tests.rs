//! A run's pages read at a glance: plain titles, checks and findings as cards,
//! what was built, results first and a failure in one line.
use super::copy::{COPY, clipboard, menu};
use super::*;

#[gpui_kit::test]
fn a_title_and_its_phase_line_show_no_markdown_marks(cx: &mut TestAppContext) {
    let goal = "# Architecture: faster `find` in the **B-tree**\n\nKeep the order.";
    let service = serve(edit(implementation(), |run| {
        run["run"]["goal"] = json!(goal);
        run["implementation"]["phases"] =
            json!([{"title":"# Architecture: faster `find` in the **B-tree**"}]);
    }));
    let (view, mut cx) = open_window(cx);
    let cx = &mut cx;
    view.read_with(cx, |v, cx| {
        assert_eq!(
            v.session_title(cx),
            "Architecture: faster find in the B-tree"
        );
    });
    // One phase named like the run is not said twice.
    assert_eq!(menu(cx, "impl-phase", COPY), "Phase 1 of 1");
    // The goal itself is as written.
    assert_eq!(menu(cx, "session-title", COPY), goal);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_pull_request_review_names_its_repository_not_its_store(cx: &mut TestAppContext) {
    let store = "/var/gw/pr-bdeae438-0fa0-4dfb-a99d-f1fa20dac784";
    let service = serve(edit(local_review("review"), |run| {
        run["localReview"] = Value::Null;
        run["run"]["template"]["repository"] = json!("pull-request");
        run["run"]["repository"] = json!({"root":store,"head":COMMIT,"branch":"main"});
        run["pullRequest"] = json!({"repo":"aocsa/btree_project","number":13,"title":"Remove",
            "author":"aocsa","state":"open","files":2,"additions":1,"deletions":2,
            "mergeBase":COMMIT,"mergeBaseConfirmed":true,"incomplete":[]});
    }));
    let (_, mut cx) = open_window(cx);
    let cx = &mut cx;
    let context = menu(cx, "session-context", COPY);
    assert!(context.contains("aocsa/btree_project"), "{context:?}");
    assert!(!context.contains("pr-bdea"), "{context:?}");
    // The starting commit is one of the run's details, not of the review.
    hidden(cx, &["pr-base"]);
    click(cx, "about-fold");
    hidden(cx, &["about-folder"]);
    shown(cx, &["about-pull"]);
    click(cx, "about-copy");
    let details = clipboard(cx);
    assert!(details.contains("aocsa/btree_project #13"), "{details:?}");
    assert!(
        details.contains(&format!("Starting commit confirmed: Yes · {COMMIT}")),
        "{details:?}"
    );
    assert!(!details.contains("pr-bdea"), "{details:?}");
    assert!(sent(&service).is_empty());
}
