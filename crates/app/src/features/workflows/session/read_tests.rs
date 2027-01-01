//! A run's pages read at a glance: plain titles, checks and findings as cards,
//! what was built, results first and a failure in one line.
use super::copy::{COPY, COPY_ALL, bounds, clipboard, hovered, menu, menu_at, selected};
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

/// A finished build: two checks, four notes and one thing to fix.
fn built() -> Value {
    edit(implementation(), |run| {
        run["run"]["status"] = json!("completed");
        let i = &mut run["implementation"];
        i["status"] = json!("completed");
        i.as_object_mut().unwrap().remove("offer");
        i["phases"] = json!([{"title":"Core"}]);
        i["approvals"] = json!([{"phase":"core","commit":COMMIT}]);
        i["approved"] = json!(COMMIT);
        i["round"] = json!(1);
        i["roundLimit"] = json!(5);
        i["checkHost"] = json!("gpu-box");
        i["tasks"] = json!([{"id":"a","title":"Store the `tree`"},{"id":"b","title":"Measure it"}]);
        i["units"] = json!([]);
        i["pending"] = json!([]);
        i["commands"] = json!([{"name":"check-1","command":"make test"},
            {"name":"lint","command":"make lint"}]);
        i["results"] = json!([{"name":"check-1","code":0,"stopped":null,"output":"ok"},
            {"name":"lint","code":1,"stopped":null}]);
        let note = |n: u8| {
            json!({"severity":"note","where":format!("src/{n}"),
                "problem":format!("Note {n}"),"fix":"Rename it"})
        };
        i["reviews"] = json!({
            "legibility":[note(1),note(2),note(3)],
            "race":[note(4),{"severity":"blocking","title":"Races on `root`",
                "where":"src/a.rs:4","problem":"Two writers share `root`.",
                "fix":"Take the `lock`."}],
            "frugality":[]});
    })
}

/// A session tall enough to hold a whole run.
fn open_run(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, VisualTestContext) {
    let (view, mut cx) = open_window(cx);
    cx.simulate_resize(size(px(1200.), px(4000.)));
    settle(&mut cx);
    (view, cx)
}

#[gpui_kit::test]
fn findings_are_cards_with_what_must_be_fixed_first(cx: &mut TestAppContext) {
    let service = serve(built());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "impl-findings-count", COPY),
        "1 must fix · 4 notes"
    );
    let first = bounds(cx, "impl-finding-race-1");
    assert!(first.bottom() <= bounds(cx, "impl-finding-legibility-0").top());
    for (id, said) in [
        ("impl-finding-chip-race-1", "Must fix"),
        ("impl-finding-title-race-1", "Races on root"),
        ("impl-finding-place-race-1", "src/a.rs:4"),
        ("impl-finding-by-race-1", "Race conditions"),
        ("impl-finding-chip-legibility-0", "Note"),
        ("impl-finding-by-legibility-0", "Legibility"),
        ("impl-no-findings", "Nothing found: Frugality"),
    ] {
        assert_eq!(menu(cx, id, COPY), said, "{id}");
    }
    shown(
        cx,
        &[
            "impl-finding-doc-race-1",
            "impl-finding-fix-doc-race-1",
            "impl-finding-legibility-2",
        ],
    );
    // All of it, as plain Markdown.
    assert_eq!(
        hovered(cx, "impl-finding-race-1"),
        "**Must fix** — Races on `root`\n\n`src/a.rs:4` · Race conditions\n\n\
         Two writers share `root`.\n\n**Suggested fix**\n\nTake the `lock`."
    );
    // The fourth note is asked for.
    hidden(cx, &["impl-finding-race-0"]);
    assert_eq!(menu(cx, "impl-more-notes", COPY), "Show 1 more note");
    click(cx, "impl-more-notes");
    shown(cx, &["impl-finding-race-0"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_check_is_one_row(cx: &mut TestAppContext) {
    let service = serve(built());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    let row = bounds(cx, "impl-check-0");
    for id in ["impl-command-0", "impl-result-0", "impl-show-output-0"] {
        let part = bounds(cx, id);
        assert!(row.contains(&part.center()), "{id}");
        assert!(
            (part.center().y - row.center().y).abs() < px(6.),
            "{id}: {part:?} {row:?}"
        );
    }
    // An automatic name says nothing; a given one does.
    hidden(cx, &["impl-check-name-0"]);
    for (id, said) in [
        ("impl-check-name-1", "lint"),
        ("impl-check-mark-0", "✓"),
        ("impl-check-mark-1", "✗"),
        ("impl-command-0", "make test"),
        ("impl-result-0", "Passed"),
        ("impl-result-1", "Failed · exit 1"),
    ] {
        assert_eq!(menu(cx, id, COPY), said, "{id}");
    }
    // A long command stays on its line and is copied whole.
    let long = "make test ".repeat(40).trim_end().to_owned();
    service.borrow_mut().run = edit(built(), |run| {
        run["seq"] = json!(8);
        run["implementation"]["commands"][0]["command"] = json!(long);
    });
    cx.simulate_resize(size(px(420.), px(5000.)));
    settle(cx);
    let (row, command) = (bounds(cx, "impl-check-0"), bounds(cx, "impl-command-0"));
    assert!(
        row.right() <= px(420.) && command.size.height < px(30.),
        "{command:?}"
    );
    assert!(bounds(cx, "impl-show-output-0").right() <= px(420.));
    // The whole page fits a narrow pane.
    for id in [
        "impl-result",
        "impl-built",
        "impl-finding-race-1",
        "impl-counters",
    ] {
        let part = bounds(cx, id);
        assert!(
            part.left() >= px(0.) && part.right() <= px(420.),
            "{id}: {part:?}"
        );
    }
    assert_eq!(menu(cx, "impl-command-0", COPY), long);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn delivered_work_is_short_to_read_and_copied_whole(cx: &mut TestAppContext) {
    let service = serve(built());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "impl-branch", COPY),
        "Approved work is on a branch of its own. Your branch and files are not changed; \
         nothing is pushed."
    );
    assert_eq!(menu(cx, "impl-result-branch", COPY), "gw/a");
    // Short to read, whole when copied.
    assert_eq!(menu(cx, "impl-result-commit", COPY), COMMIT);
    assert_eq!(selected(cx, "impl-result-commit"), &COMMIT[..12]);
    click(cx, "impl-copy-branch");
    assert_eq!(clipboard(cx), "gw/a");
    click(cx, "impl-copy-commit");
    assert_eq!(clipboard(cx), COMMIT);
    click(cx, "impl-copy");
    assert_eq!(clipboard(cx), "git log -p gw/a");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_finished_runs_counters_are_one_line_under_its_results(cx: &mut TestAppContext) {
    let service = serve(built());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    let counters = bounds(cx, "impl-counters");
    for above in [
        "impl-check-1",
        "impl-finding-legibility-2",
        "impl-no-findings",
    ] {
        assert!(bounds(cx, above).bottom() <= counters.top(), "{above}");
    }
    let turns = bounds(cx, "impl-turns");
    for id in ["impl-round", "impl-turns", "impl-limits", "impl-check-host"] {
        let part = bounds(cx, id);
        assert!(counters.contains(&part.center()), "{id}");
        assert_eq!(part.size.height, turns.size.height, "{id}");
    }
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn what_was_built_comes_before_the_checks(cx: &mut TestAppContext) {
    let service = serve(built());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    // An older run: its tasks, each with its state.
    assert_eq!(menu(cx, "impl-task-0", COPY), "Store the tree · Merged");
    assert!(bounds(cx, "impl-built").bottom() <= bounds(cx, "impl-check-0").top());
    hidden(cx, &["impl-report-doc-0"]);
    service.borrow_mut().run = edit(built(), |run| {
        run["seq"] = json!(8);
        run["implementation"]["reports"] = json!([
            {"task":"a","text":"Stores the tree in `store.rs`."},
            {"task":"@integration","text":"Fixed the build."}]);
    });
    settle(cx);
    assert_eq!(menu(cx, "impl-task-0", COPY), "Store the tree");
    assert_eq!(menu(cx, "impl-task-1", COPY), "Repair of shared problems");
    // A task without a report still says where it stands.
    assert_eq!(menu(cx, "impl-task-2", COPY), "Measure it · Merged");
    shown(cx, &["impl-report-doc-0", "impl-report-doc-1"]);
    assert!(bounds(cx, "impl-built").bottom() <= bounds(cx, "impl-check-0").top());
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn build_litter_left_unmerged_is_one_quiet_line(cx: &mut TestAppContext) {
    let left = |paths: &[&str]| {
        let files: Vec<_> = paths.iter().map(|p| json!({"task":"a","path":p})).collect();
        edit(implementation(), |run| {
            run["implementation"]["merges"] = json!([{ "ignored": files }]);
        })
    };
    let service = serve(left(&["src/__pycache__/x.pyc", "node_modules/a/i.js"]));
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    hidden(cx, &["impl-unmerged", "impl-litter-list"]);
    assert_eq!(
        menu(cx, "impl-litter", COPY),
        "New build files not merged: 2"
    );
    click(cx, "impl-litter-toggle");
    shown(cx, &["impl-litter-list"]);
    assert!(menu(cx, "impl-litter-0", COPY).starts_with("src/__pycache__/x.pyc"));
    // Any other file keeps the warning.
    service.borrow_mut().run = edit(left(&["target/a.o", "src/new.rs"]), |run| {
        run["seq"] = json!(8);
    });
    settle(cx);
    shown(cx, &["impl-unmerged"]);
    hidden(cx, &["impl-litter", "impl-litter-list"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn an_offer_still_being_read_says_so_and_cannot_be_pressed(cx: &mut TestAppContext) {
    let service = serve(implementation());
    let (view, mut cx) = open_run(cx);
    let cx = &mut cx;
    shown(cx, &["impl-review-offer"]);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.implementation.diff.text = None;
            cx.notify();
        });
        _ = window.draw(cx);
    });
    hidden(cx, &["impl-review-offer"]);
    let loading = bounds(cx, "impl-review-offer-loading");
    cx.simulate_click(loading.center(), Modifiers::none());
    view.read_with(cx, |v, _| {
        assert!(v.pending.is_none() && v.review.is_none())
    });
    assert!(sent(&service).is_empty());
}

/// A benchmark run that ended: one change kept, one slower on one benchmark.
fn measured() -> Value {
    let unit = |name: &str, after: f64, diff: f64, decision: &str| {
        json!({"name":name,"before":8.942,"after":after,"diffPct":diff,"noisePct":2.3,
            "decision":decision})
    };
    let extra = json!({"outcome":"delivered","kept":COMMIT,"branch":"gw/o",
        "metric":{"unit":"ms","better":"lower"},
        "baseline":{"units":[{"name":"groups16","median":8.942,"noisePct":1.5}]},
        "changes":[
            {"id":"p1","title":"One `histogram` pass","checks":"passed","decision":"won",
                "kept":true,"units":[unit("groups16",4.915,45.0,"won")]},
            {"id":"p2","title":"Pinned buffers","checks":"passed","decision":"lost",
                "units":[unit("groups16",10.0,-12.0,"lost"),unit("groups256",11.0,-23.0,"lost")],
                "findings":[{"reviewer":"race","where":"src/a","problem":"A race",
                    "fix":"Lock it"}]}],
        "rejected":[{"title":"Rewrite it","reason":"No finding"},
            {"title":"Narrow keys","reason":"Too many"}]});
    edit(optimization("completed", "deliver", extra), |run| {
        run["run"]["status"] = json!("completed");
    })
}

#[gpui_kit::test]
fn a_benchmarks_results_come_first_a_block_for_each_change(cx: &mut TestAppContext) {
    let service = serve(measured());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    for (id, said) in [
        ("opt-title-0", "p1 One histogram pass"),
        ("opt-verdict-0-faster", "Faster 45%"),
        ("opt-title-1", "p2 Pinned buffers"),
        // Two benchmarks: the chip claims no one size.
        ("opt-verdict-1-slower", "Slower"),
    ] {
        assert_eq!(menu(cx, id, COPY), said, "{id}");
    }
    hidden(cx, &["opt-verdict-2-slower", "opt-rejected-0"]);
    // A title on its own line, then the decision, then the numbers.
    assert!(bounds(cx, "opt-title-0").bottom() <= bounds(cx, "opt-verdict-0-faster").top());
    assert!(bounds(cx, "opt-verdict-0-faster").bottom() <= bounds(cx, "opt-col-before-0").top());
    assert!(bounds(cx, "opt-block-0").bottom() <= bounds(cx, "opt-block-1").top());
    // Results before the baseline and the counters; the ideas not offered last.
    for below in ["opt-baseline-line", "opt-turns", "opt-not-offered"] {
        assert!(
            bounds(cx, "opt-block-1").bottom() <= bounds(cx, below).top(),
            "{below}"
        );
    }
    assert!(bounds(cx, "opt-turns").bottom() <= bounds(cx, "opt-not-offered").top());
    assert_eq!(menu(cx, "opt-not-offered", COPY), "Not offered · 2");
    click(cx, "opt-not-offered");
    shown(cx, &["opt-rejected-0", "opt-rejected-1"]);
    // What reviewers object to is a card like any finding.
    assert_eq!(menu(cx, "opt-finding-by-1-0", COPY), "Race conditions");
    // Each column head stands over its numbers, and none squeezes another.
    for width in [1100., 420.] {
        cx.simulate_resize(size(px(width), px(6000.)));
        settle(cx);
        let columns = ["before", "after", "difference", "noise", "checks"];
        let mut edge = px(0.);
        for column in columns {
            let head = bounds(cx, &format!("opt-col-{column}-0"));
            let value = bounds(cx, &format!("opt-{column}-0"));
            assert_eq!(head.left(), value.left(), "{column} at {width}");
            assert!(head.left() >= edge, "{column} at {width}: {head:?}");
            edge = head.right();
        }
        assert!(edge <= px(width), "{edge:?}");
    }
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_benchmarks_delivered_work_is_copied_whole(cx: &mut TestAppContext) {
    let service = serve(measured());
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "opt-branch", COPY),
        "The kept changes are on a branch of its own. Your branch and files are not changed; \
         nothing is pushed."
    );
    assert_eq!(selected(cx, "opt-result-commit"), &COMMIT[..12]);
    click(cx, "opt-copy-commit");
    assert_eq!(clipboard(cx), COMMIT);
    click(cx, "opt-copy-branch");
    assert_eq!(clipboard(cx), "gw/o");
    click(cx, "opt-copy");
    assert_eq!(clipboard(cx), "git log -p gw/o");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_benchmarks_offer_still_being_read_says_so(cx: &mut TestAppContext) {
    let offer = json!({"offer":{"commit":COMMIT,"checks":"digest","changes":["p1"]}});
    let service = serve(optimization("awaiting_approval", "approval", offer));
    let (view, mut cx) = open_run(cx);
    let cx = &mut cx;
    shown(cx, &["opt-review-offer"]);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.optimization.diff.text = None;
            cx.notify();
        });
        _ = window.draw(cx);
    });
    hidden(cx, &["opt-review-offer"]);
    let loading = bounds(cx, "opt-review-offer-loading");
    cx.simulate_click(loading.center(), Modifiers::none());
    view.read_with(cx, |v, _| {
        assert!(v.pending.is_none() && v.review.is_none())
    });
    assert!(sent(&service).is_empty());
}

/// Four files: one edited, one too long to start open, one renamed, one gone.
fn patch() -> String {
    "diff --git a/src/a b.rs b/src/a b.rs\nindex 1..2 100644\n--- a/src/a b.rs\n\
     +++ b/src/a b.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n kept\n\
     diff --git a/gen.txt b/gen.txt\nnew file mode 100644\nindex 0..3\n--- /dev/null\n\
     +++ b/gen.txt\n@@ -0,0 +1,401 @@\n"
        .to_owned()
        + &"+x\n".repeat(401)
        + "diff --git a/old.sh b/new.sh\nsimilarity index 100%\nrename from old.sh\n\
           rename to new.sh\ndiff --git a/gone b/gone\ndeleted file mode 100644\n\
           index 4..0\n--- a/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n-bye\n"
}

#[gpui_kit::test]
fn the_change_to_approve_is_read_file_by_file(cx: &mut TestAppContext) {
    let service = serve(implementation());
    let (view, mut cx) = open_run(cx);
    let cx = &mut cx;
    let patch = patch();
    let read = patch.clone();
    view.update(cx, |v, cx| {
        v.implementation.diff.text = Some(Ok((read.into(), true)));
        cx.notify();
    });
    settle(cx);
    for (id, said) in [
        ("impl-diff-path-0", "src/a b.rs"),
        ("impl-diff-added-0", "+1"),
        ("impl-diff-removed-0", "−1"),
        ("impl-diff-path-1", "gen.txt"),
        ("impl-diff-what-1", "new file"),
        ("impl-diff-added-1", "+401"),
        ("impl-diff-path-2", "new.sh"),
        ("impl-diff-what-2", "renamed from old.sh"),
        ("impl-diff-what-3", "deleted"),
    ] {
        assert_eq!(menu(cx, id, COPY), said, "{id}");
    }
    // Only the hunks: git's lines about the file are said above them.
    let lines = selected(cx, "impl-diff-lines-0");
    for kept in ["@@ -1,2 +1,2 @@", "old", "new", "kept"] {
        assert!(lines.contains(kept), "{lines:?}");
    }
    for gone in ["diff --git", "index", "---", "+++"] {
        assert!(!lines.contains(gone), "{lines:?}");
    }
    // What was cut is still said.
    shown(cx, &["impl-diff-cut", "impl-diff-lines-3"]);
    // Copy takes the exact patch.
    click(cx, "session-title");
    assert_eq!(hovered(cx, "impl-diff"), patch);
    // The long file starts folded.
    hidden(cx, &["impl-diff-lines-1", "impl-diff-next"]);
    click(cx, "impl-diff-fold-1");
    shown(cx, &["impl-diff-lines-1", "impl-diff-next"]);
    click(cx, "impl-diff-fold-1");
    hidden(cx, &["impl-diff-lines-1", "impl-diff-next"]);
    cx.simulate_resize(size(px(420.), px(5000.)));
    settle(cx);
    for id in [
        "impl-diff-path-0",
        "impl-diff-removed-0",
        "impl-diff-lines-0",
    ] {
        let part = bounds(cx, id);
        assert!(
            part.left() >= px(0.) && part.right() <= px(420.),
            "{id}: {part:?}"
        );
    }
    assert!(sent(&service).is_empty());
}

/// A pull request's description waiting to be published.
fn publishing(body: &str) -> Value {
    edit(gate(), |run| {
        run["artifacts"] = json!({});
        run["run"]["node"] = json!("open-pr");
        run["run"]["template"] = json!({"entry":"open-pr","limits":{"maxAttemptsPerNode":3},
            "nodes":[{"id":"open-pr","type":"approval","next":{"publish":"publish",
                "rejected":"end"}},
                {"id":"publish","type":"publish","next":{"success":"end"}},{"id":"end"}]});
        run["publication"] = json!({"host":"github.com","repo":"a/b","remote":"origin",
            "branch":"topic","head":"abc","base":"main","title":"Test","draft":true,
            "commits":1,"review":"skip","bodySha256":"digest"});
        run["publicationHash"] = json!("shown");
        run["publicationBody"] = json!(body);
    })
}

#[gpui_kit::test]
fn a_text_to_publish_suggests_checking_it(cx: &mut TestAppContext) {
    // Also where the service takes the text back.
    for rework in [false, true] {
        let run = edit(publishing("## Summary"), |run| {
            if rework {
                run["run"]["template"]["nodes"][0]["next"]["rework"] = json!("open-pr");
            }
        });
        let service = serve(run);
        let (_, mut cx) = open_run(cx);
        let cx = &mut cx;
        crate::shared::copy::drawn::take();
        cx.update(|window, _| window.refresh());
        settle(cx);
        let said: Vec<_> = crate::shared::copy::drawn::take()
            .into_iter()
            .map(|text| text.shown.to_string())
            .collect();
        assert!(said.iter().any(|text| text == "Check the text"), "{said:?}");
        assert!(
            !said.iter().any(|text| text == "Why did it stop?"),
            "{said:?}"
        );
        assert!(sent(&service).is_empty());
    }
}

#[gpui_kit::test]
fn a_description_reads_formatted_with_its_exact_text_a_click_away(cx: &mut TestAppContext) {
    let body = "## Summary\n\nAdds `group_sum` and [docs](https://example.com/d).";
    let service = serve(publishing(body));
    let (view, mut cx) = open_run(cx);
    let cx = &mut cx;
    shown(cx, &["publication-body-doc-body"]);
    hidden(cx, &["workflow-publication-body"]);
    assert_eq!(
        menu(cx, "publication-exact-note", COPY),
        "The exact text is what gets published."
    );
    // Copying the formatted view gives the text that is published.
    assert_eq!(hovered(cx, "publication-body-doc-body"), body);
    let switch = bounds(cx, "publication-view");
    cx.simulate_click(
        point(switch.right() - px(12.), switch.center().y),
        Modifiers::none(),
    );
    settle(cx);
    shown(cx, &["workflow-publication-body", "publication-exact-note"]);
    hidden(cx, &["publication-body-doc-body"]);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.artifacts[":body"].read(cx).value().as_ref(), body);
    });
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_failed_turn_says_its_first_line_and_keeps_the_rest_for_details(cx: &mut TestAppContext) {
    let why = "{\nThe model is overloaded\n  at send (client.ts:4)\n  at run (engine.ts:9)";
    let service = serve(edit(gate(), |run| {
        run["run"]["status"] = json!("paused");
        run["reason"] = json!(why);
        run["retryReason"] = json!("It was not JSON");
    }));
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        selected(cx, "workflow-stopped"),
        "Stopped: The model is overloaded"
    );
    hidden(cx, &["workflow-stopped-full", "retry-reason-details"]);
    // Copy takes all of it.
    click(cx, "session-title");
    assert_eq!(hovered(cx, "workflow-stopped"), format!("Stopped: {why}"));
    click(cx, "workflow-stopped-details");
    shown(cx, &["workflow-stopped-full"]);
    click(cx, "workflow-stopped-details");
    hidden(cx, &["workflow-stopped-full"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_reviewer_card_says_its_model_in_one_line_and_three_are_ticked_at_once(
    cx: &mut TestAppContext,
) {
    let reviewer = |key: &str| {
        json!({"key":key,"label":format!("Reviewer: {key}"),"focus":"Reads",
            "model":"anthropic/claude-opus-5-5","effort":"medium"})
    };
    let service = serve(local_review("choose"));
    service.borrow_mut().catalog = json!({"reviewers":[reviewer("correctness"),
        reviewer("design"), reviewer("tests"), reviewer("speed")],
        "exclude":[],"withheld":[]});
    let (view, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "pr-model-correctness", COPY),
        "claude-opus-5-5 · medium"
    );
    hidden(cx, &["pr-role-correctness-facts"]);
    assert_eq!(menu(cx, "pr-general", COPY), "General three");
    assert!(bounds(cx, "pr-general").right() <= bounds(cx, "choose-all").left());
    click(cx, "pr-general");
    view.read_with(cx, |v, _| {
        let ticked: Vec<_> = v.pr.selected.iter().map(String::as_str).collect();
        assert_eq!(ticked, ["correctness", "design", "tests"]);
    });
    // Narrow, all of the row stays.
    cx.simulate_resize(size(px(420.), px(5000.)));
    settle(cx);
    for id in ["pr-selected-count", "pr-general", "choose-all"] {
        assert!(bounds(cx, id).right() <= px(420.), "{id}");
    }
    assert!(sent(&service).is_empty());
}

/// A review at its gate whose reviewers answered, with `rows` as its comments.
fn reviewed(rows: Value) -> Rc<RefCell<Service>> {
    let run = edit(local_review("review"), |run| {
        run["review"] = json!({"skipped":["sweep: nothing","defend: nothing"]});
        run["run"]["template"]["roles"] = json!({
            "reviewer_correctness":{"label":"Reviewer: Correctness"},
            "reviewer_tests":{"label":"Reviewer: Tests + CI"},
            "reviewer_design":{"label":"Reviewer: Design"}});
    });
    let service = serve(run);
    let item = |role: &str, problems: &[&str], summary: Option<&str>| {
        json!({"role":role,"section":1,"files":["a"],"missing":[],"problems":problems,
            "summary":summary})
    };
    let mut s = service.borrow_mut();
    s.rows = rows;
    s.coverage = json!({"batches":[{"batch":1,"items":[
        item("reviewer_correctness", &[], Some("Read `both` files.")),
        item("reviewer_tests", &[], None),
        item("reviewer_design", &["no answer was recorded"], None)]}],
        "excluded":[],"unaccounted":[],"withheld":[]});
    drop(s);
    service
}

#[gpui_kit::test]
fn a_comments_title_shows_no_marks_and_is_copied_as_written(cx: &mut TestAppContext) {
    let title = "Explain why the file is opened with `newline`";
    let service = reviewed(
        json!([{"id":1,"revision":1,"state":"draft","severity":"nit",
        "title":title,"body":"It looks redundant.","path":"a.py","line":45,"side":"new",
        "roles":[],"history":[],"placement":{}}]),
    );
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let shown = crate::shared::copy::drawn::take()
        .into_iter()
        .find(|text| text.path.contains("pr-title-text-1"))
        .expect("the comment's title");
    assert_eq!(shown.shown, "Explain why the file is opened with newline");
    // The comment itself, which is what gets posted, keeps them.
    let whole = menu_at(cx, shown.bounds.center(), COPY_ALL);
    assert!(whole.contains(title), "{whole}");
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_review_without_comments_says_who_found_nothing(cx: &mut TestAppContext) {
    let service = reviewed(json!([]));
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "pr-nothing", COPY),
        "Correctness and Tests + CI found nothing to change."
    );
    // One that gave no answer is not said to have found nothing.
    assert_eq!(
        menu(cx, "pr-no-answer", COPY),
        "Design did not give a complete answer: see Problems and coverage."
    );
    assert_eq!(menu(cx, "pr-said-name-0", COPY), "Correctness");
    shown(cx, &["pr-summary-doc-0"]);
    // The steps that had nothing to do are one of the run's details.
    hidden(cx, &["pr-skipped", "pr-removed-all"]);
    click(cx, "about-fold");
    shown(cx, &["about-skipped"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_review_whose_comments_were_all_removed_says_so(cx: &mut TestAppContext) {
    let service = reviewed(
        json!([{"id":1,"revision":2,"state":"removed","severity":"major",
        "title":"Gone","body":"Body","roles":[],"history":[],"placement":{}}]),
    );
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "pr-removed-all", COPY),
        "Every comment was removed."
    );
    hidden(cx, &["pr-nothing"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_review_no_reviewer_ran_on_says_nothing_of_its_own(cx: &mut TestAppContext) {
    let service = reviewed(json!([]));
    service.borrow_mut().coverage =
        json!({"batches":[],"excluded":[],"unaccounted":[],"withheld":[]});
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    hidden(cx, &["pr-nothing", "pr-removed-all", "pr-no-answer"]);
    assert!(sent(&service).is_empty());
}

#[gpui_kit::test]
fn a_reviewer_that_left_files_out_is_not_said_to_have_found_nothing(cx: &mut TestAppContext) {
    let service = reviewed(json!([]));
    service.borrow_mut().coverage["batches"][0]["items"][0]["missing"] = json!(["src/left.rs"]);
    let (_, mut cx) = open_run(cx);
    let cx = &mut cx;
    assert_eq!(
        menu(cx, "pr-nothing", COPY),
        "Tests + CI found nothing to change."
    );
    assert_eq!(
        menu(cx, "pr-no-answer", COPY),
        "Correctness and Design did not give a complete answer: see Problems and coverage."
    );
}
