use super::*;
use serde_json::Value;
use gpui_kit::{VisualTestContext, point, px, size};

fn missing() -> Page {
    Page {
        catalog: vec![],
        revision: Revision { slug:"test".into(), version:1, builtin:false },
        template: serde_json::from_value(json!({"entry":"gate","nodes":[],"limits":{"maxAttemptsPerNode":1}})).unwrap(),
        runs: vec![],
        detail: None,
        service: Default::default(),
    }
}

fn preview(v:&mut WorkflowsView, lines:usize) {
    v.pr.event="COMMENT";
    v.pr.payload=json!({"target":{"repo":"a/b","number":1},"viewer":"me","event":"COMMENT","marker":"marker","body":"marker\n".to_owned()+&"line\n".repeat(lines),"hash":"h","comments":[]});
    v.review=v.page.as_ref().unwrap().detail.as_ref().unwrap().0.post_ticket(&v.pr.payload,v.pr.event);
}

#[gpui_kit::test]
fn visible_preview_waits_for_settled_frame(cx:&mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view,cx)=cx.add_window_view(|w,cx|gate("review",w,cx));
    cx.simulate_resize(size(px(1200.),px(1500.)));
    cx.update(|w,cx| { _=w.draw(cx); });
    cx.update(|w,cx| {
        view.update(cx,|v,cx|{preview(v,1);cx.notify();});
        _=w.draw(cx);
        view.update(cx,|v,_|{
            assert!(v.pending.is_none(),"armed on scroll frame at {:?}",v.body_scroll.offset());
        });
    });
    for _ in 0..4 {cx.run_until_parked();cx.update(|w,cx|{_=w.draw(cx);});}
    let viewport=cx.debug_bounds("workflows-body").unwrap();
    let preview=cx.debug_bounds("pr-payload").unwrap();
    assert!(preview.top()>=viewport.top() && preview.top()<viewport.bottom());
    assert!(cx.debug_bounds("review.post").is_some());
}

#[gpui_kit::test]
fn missing_after_display_preserves_scroll_but_disarms(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    let (view,cx)=cx.add_window_view(|w,cx|gate("review",w,cx));
    cx.simulate_resize(size(px(1200.),px(850.)));
    view.update(cx,|v,cx|{
        v.page.as_mut().unwrap().detail.as_mut().unwrap().0.run.goal="Goal\n".repeat(60);
        preview(v,100);
        cx.notify();
    });
    for _ in 0..5 {cx.run_until_parked();cx.update(|w,cx|{_=w.draw(cx);});}
    let pos=cx.debug_bounds("review.post").unwrap().center();
    cx.simulate_click(pos,Modifiers::none());
    let offset=view.update(cx,|v,cx|{
        assert!(v.post_request(cx).is_some());
        let offset=v.body_scroll.offset();
        assert!(offset.y<px(0.));
        v.accept_page(missing());
        cx.notify();
        offset
    });
    cx.update(|w,cx|{_=w.draw(cx);});
    view.update(cx,|v,cx|{
        assert_eq!(v.body_scroll.offset(),offset);
        assert!(v.page.as_ref().unwrap().detail.is_some());
        assert!(v.poll_error.is_some() && v.pr.confirmed.is_none() && v.post_request(cx).is_none());
        assert!(v.begin(Some(Request::new("runs.cancel",json!({"id":"a","seq":3})))).is_none());
    });
    assert!(cx.debug_bounds("review.post").is_none());
    assert!(cx.debug_bounds("pr-post-disabled").is_some());
    assert!(cx.debug_bounds("workflow-connection").is_some());
    view.update(cx,|v,cx|{
        let page=v.page.take().unwrap();
        v.accept_page(page);
        cx.notify();
    });
    for _ in 0..5 {cx.run_until_parked();cx.update(|w,cx|{_=w.draw(cx);});}
    assert!(cx.debug_bounds("review.post").is_some());
    let viewport=cx.debug_bounds("workflows-body").unwrap();
    assert!(viewport.contains(&cx.debug_bounds("pr-target").unwrap().center()));
    view.update(cx,|v,cx|{
        assert!(v.post_request(cx).is_none());
        v.body_scroll.set_offset(point(px(0.),px(-50.)));
    });
    for _ in 0..4 {
        view.update(cx,|v,cx|{
            let p=v.page.take().unwrap();
            v.accept_page(p);
            cx.notify();
        });
        cx.update(|w,cx|{_=w.draw(cx);});
        view.update(cx,|v,_|assert_eq!(v.body_scroll.offset().y,px(-50.)));
    }
}

#[gpui_kit::test]
fn missing_before_display_and_manual_reveal(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    let (view,cx)=cx.add_window_view(|w,cx|gate("review",w,cx));
    cx.simulate_resize(size(px(1200.),px(850.)));
    view.update(cx,|v,cx|{preview(v,1);v.accept_page(missing());cx.notify();});
    cx.update(|w,cx|{_=w.draw(cx);});
    assert!(cx.debug_bounds("workflow-detail").is_some());
    assert!(cx.debug_bounds("review.post").is_none());
    view.update(cx,|v,cx|{
        let p=v.page.take().unwrap();
        v.accept_page(p);
        cx.notify();
    });
    for _ in 0..5 {cx.run_until_parked();cx.update(|w,cx|{_=w.draw(cx);});}
    assert!(cx.debug_bounds("review.post").is_some());
    let cancel=cx.debug_bounds("runs.cancel").unwrap().center();
    cx.simulate_click(cancel,Modifiers::none());
    cx.update(|w,cx|{_=w.draw(cx);});
    assert!(cx.debug_bounds("review.post").is_none());
    let show=cx.debug_bounds("pr-show-preview").unwrap().center();
    cx.simulate_click(show,Modifiers::none());
    for _ in 0..5 {cx.run_until_parked();cx.update(|w,cx|{_=w.draw(cx);});}
    assert!(cx.debug_bounds("review.post").is_some());
}

#[gpui_kit::test]
fn interrupted_reveal_does_not_arm_or_scroll_again(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|w, cx| gate("review", w, cx));
    cx.simulate_resize(size(px(1200.), px(850.)));
    cx.update(|w, cx| {
        _ = w.draw(cx);
        view.update(cx, |v, cx| {
            v.page.as_mut().unwrap().detail.as_mut().unwrap().0.run.goal = "Goal\n".repeat(60);
            preview(v, 100);
            cx.notify();
        });
        _ = w.draw(cx);
        view.update(cx, |v, _| {
            assert!(v.body_scroll.offset().y < px(0.));
            v.body_scroll.set_offset(point(px(0.), px(0.)));
        });
    });
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, cx| { _ = w.draw(cx); });
    }
    view.update(cx, |v, _| {
        assert_eq!(v.body_scroll.offset().y, px(0.));
        assert!(v.pending.is_none());
    });
    assert!(cx.debug_bounds("review.post").is_none());
    assert!(cx.debug_bounds("pr-show-preview").is_some());
}

#[gpui_kit::test]
fn publication_and_planning_refuse_missing_detail(cx:&mut TestAppContext){
    cx.update(gpui_kit::init);
    let (view,cx)=cx.add_window_view(fixture);
    view.update(cx,|v,cx|{
        publication(v,"open-pr","waiting_approval");
        let t=v.page.as_ref().unwrap().detail.as_ref().unwrap().0.ticket().unwrap();
        v.pending=Some(t.clone());
        v.accept_page(missing());
        assert!(v.confirm_publication(&t).is_none());
        assert!(v.page.as_ref().unwrap().detail.is_some());
        let p=v.page.take().unwrap();
        v.accept_page(p);
        assert!(v.confirm_publication(&t).is_none());
        planning(v,json!({"questions":["Why?"]}));
        v.accept_page(missing());
        assert!(v.begin(Some(Request::new("answers.submit",json!({"id":"a","seq":3})))).is_none());
        cx.notify();
    });
    cx.update(|w,cx|{_=w.draw(cx);});
    assert!(cx.debug_bounds("workflow-now").is_some());
}

fn gate(node: &str, window: &mut Window, cx: &mut Context<WorkflowsView>) -> WorkflowsView {
    let mut v = fixture(window, cx);
    let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
    *s = serde_json::from_value(json!({
        "id":"a","seq":3,"artifacts":{},"attempts":{},
        "pullRequest":{"repo":"a/b","number":1,"viewer":"me","ownPullRequest":true},
        "run":{"template":{"entry":node,"repository":"pull-request","limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":node,"type":"review-gate"}]},"goal":"Review","node":node,"status":"waiting_approval"}
    })).unwrap();
    v.pr.key = ("a".into(), 3);
    v
}

#[gpui_kit::test]
fn preview_before_launch_and_withheld_locked(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (v, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("choose", w, cx);
        v.pr.catalog = json!({"reviewers":[{"key":"a","label":"A"}],"withheld":[{"path":"secret"}]});
        v.pr.paths = vec!["secret".into()];
        v
    });
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("review.launch").is_none());
    assert!(cx.debug_bounds("pr-withheld").is_some());
    assert!(cx.debug_bounds("pr-file-0").is_none());
    v.update(cx, |v, cx| {
        v.pr.selected.insert("a".into());
        v.pr.preview = json!({"turns":1,"maxFollowing":6,"sections":[{"index":1}]});
        cx.notify();
    });
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("review.launch").is_some());
}

#[gpui_kit::test]
fn selectable_reviewer_and_effort(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (v, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("choose", w, cx);
        v.pr.catalog = json!({"reviewers":[{"key":"custom","label":"Reviewer: Custom","focus":"Focus","effort":"medium"}]});
        v
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(1300.)));
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("pr-selected-count").is_some());
    assert!(cx.debug_bounds("pr-incomplete").is_none());
    assert!(cx.debug_bounds("pr-proposed").is_none());
    let row = cx.debug_bounds("pr-role-custom").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    cx.update(|w, cx| { _ = w.draw(cx); });
    let effort = cx.debug_bounds("pr-effort-custom-high").unwrap();
    cx.simulate_click(effort.center(), Modifiers::none());
    v.update(cx, |v, cx| {
        assert!(v.pr.selected.contains("custom"));
        assert_eq!(v.pr.value("custom-effort",cx),"high");
    });
}

#[gpui_kit::test]
fn suggestion_switches_to_diff(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (v, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("review", w, cx);
        v.pr.rows = json!([{"id":1,"state":"draft","placement":{"file":"join.py","side":"RIGHT","line":5},"body":"Try\n```suggestion\nnew\n```"}]);
        v
    });
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("pr-suggestion").is_some());
    v.update(cx, |v, cx| {
        v.pr.diff = json!([{"path":"join.py","hunks":[{"lines":[{"new":5,"kind":"added","text":"old"}]}]}]);
        cx.notify();
    });
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("pr-suggestion").is_none());
    assert!(cx.debug_bounds("pr-replacement").is_some());
}

#[gpui_kit::test]
fn long_list_and_conflict_keep_edit(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (v, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("review", w, cx);
        v.pr.rows = Value::Array((1..=500).map(|id| json!({"id":id,"state":"draft","revision":2,"body":"current"})).collect());
        v.pr.edit(&json!({"id":1,"revision":1,"body":"mine"}), w, cx);
        v
    });
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("pr-conflict").is_some());
    assert!(cx.debug_bounds("pr-next").is_some());
    assert!(cx.debug_bounds("pr-edit-500").is_none());
    v.update(cx, |v, cx| assert_eq!(v.pr.value("body", cx), "mine"));
}

#[gpui_kit::test]
fn own_pull_post_after_display_and_confirmation_expires(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (v, cx) = cx.add_window_view(|w, cx| gate("review", w, cx));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(1200.)));
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("COMMENT").is_some());
    for id in ["APPROVE", "REQUEST_CHANGES", "review.post"] { assert!(cx.debug_bounds(id).is_none()); }
    assert!(cx.debug_bounds("pr-event-hint").is_some());
    v.update(cx, |v, _| assert!(v.pr.event.is_empty()));
    let comment = cx.debug_bounds("COMMENT").unwrap().center();
    cx.simulate_click(comment, Modifiers::none());
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("pr-event-hint").is_none());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(600.)));
    v.update(cx, |v, cx| {
        assert_eq!(v.pr.event,"COMMENT");
        v.pr.payload = json!({"target":{"repo":"a/b","number":1},"viewer":"me","event":"COMMENT","marker":"marker","body":"marker","hash":"h","comments":[]});
        v.review = v.page.as_ref().unwrap().detail.as_ref().unwrap().0.post_ticket(&v.pr.payload, v.pr.event);
        assert!(v.post_request(cx).is_none());
        cx.notify();
    });
    for _ in 0..4 { cx.run_until_parked(); cx.update(|w, cx| { _ = w.draw(cx); }); }
    assert!(cx.debug_bounds("pr-destination").is_some());
    let body = cx.debug_bounds("workflows-body").unwrap();
    let target = cx.debug_bounds("pr-target").unwrap();
    assert!(body.contains(&target.center()));
    let pos = cx.debug_bounds("review.post").unwrap().center();
    v.update(cx, |v, cx| assert!(v.post_request(cx).is_none()));
    cx.simulate_click(pos, Modifiers::none());
    v.update(cx, |v, cx| {
        let req = v.post_request(cx).unwrap();
        assert_eq!(req.method, "review.post");
        assert_eq!(req.params["hash"], "h");
        let mut p = v.page.take().unwrap();
        p.detail.as_mut().unwrap().0.seq += 1;
        v.accept_page(p);
        assert!(v.post_request(cx).is_none());
    });
}

const POST_NOTES: &[&str] = &[
    "workflows.preflight", "workflows.privateDraft", "workflows.checkDraft", "workflows.submitReview",
    "workflows.submitted", "workflows.public", "workflows.cancelPost",
    "workflows.postHeldApproved", "workflows.postCreationUnconfirmed", "workflows.postHeldDraft",
    "workflows.postSubmitUnconfirmed", "workflows.postSubmittedHeld", "workflows.postDeleting",
    "workflows.postDeleteUnconfirmed", "workflows.postDeleted", "workflows.postDeletedUnverified",
    "workflows.postRejected", "workflows.postCancelledDeleted", "workflows.postDeletionUncertain",
    "workflows.postCancelledUnknown", "workflows.postSubmitRequested", "workflows.postUncertainHelp",
    "workflows.postUncertainRunning", "workflows.postApprovedHelp", "workflows.postCancelRequested",
    "workflows.postCancelPending",
    "workflows.postSubmittedHelp", "workflows.postStartOver", "workflows.postAuthorConflict",
    "workflows.postAuthorLocalCancel", "workflows.postAuthorStuck", "workflows.postMissing",
    "workflows.postViewer", "workflows.postFoundByContent", "workflows.postDriftRepository",
    "workflows.postDriftViewer", "workflows.postDriftHead", "workflows.postDriftBase",
    "workflows.postDriftState", "workflows.postDriftUnknown",
];

/// Renders each posting snapshot and requires exactly the expected messages.
fn assert_post_notes(cx: &mut TestAppContext, status: &str, cases: &[(Value, &[&str])]) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|w, cx| gate("review", w, cx));
    cx.simulate_resize(size(px(1200.), px(1500.)));
    for (posting, expected) in cases {
        view.update(cx, |v, cx| {
            let s = &mut v.page.as_mut().unwrap().detail.as_mut().unwrap().0;
            s.run.status = status.into();
            s.attempt = (status == "running").then(|| "x".into());
            s.posting = posting.clone();
            cx.notify();
        });
        cx.update(|w, cx| { _ = w.draw(cx); });
        let shown: Vec<_> = POST_NOTES.iter().copied().filter(|key| cx.debug_bounds(key).is_some()).collect();
        let wanted: Vec<_> = POST_NOTES.iter().copied().filter(|key| expected.contains(key)).collect();
        assert_eq!(wanted.len(), expected.len(), "unknown key in {expected:?}");
        assert_eq!(shown, wanted, "{posting}");
    }
}

fn posting(phase: &str, extra: Value) -> Value {
    let mut p = json!({"phase":phase,"payload":{"viewer":"me"}});
    for (key, value) in extra.as_object().unwrap() {
        p[key.as_str()] = value.clone();
    }
    p
}

#[gpui_kit::test]
fn held_uncertain_creation_is_read_only_and_cancel_is_local(cx: &mut TestAppContext) {
    let uncertain: &[&str] = &["workflows.postCreationUnconfirmed", "workflows.postUncertainHelp", "workflows.postMissing", "workflows.postViewer"];
    assert_post_notes(cx, "paused", &[
        (posting("creating", json!({})), uncertain),
        // Older snapshots inferred an ID from the marker; it is not a receipt.
        (posting("pending", json!({"reviewId":7})), uncertain),
        (posting("submitting", json!({"reviewId":7})), &["workflows.postSubmitUnconfirmed", "workflows.postUncertainHelp", "workflows.postMissing", "workflows.postViewer"]),
        (posting("submitted", json!({"reviewId":7})), &["workflows.postSubmittedHeld", "workflows.postUncertainHelp", "workflows.postMissing", "workflows.postViewer"]),
    ]);
}

#[gpui_kit::test]
fn running_post_keeps_progress_labels(cx: &mut TestAppContext) {
    let receipt = json!({"confirmedCreate":true,"reviewId":7});
    assert_post_notes(cx, "running", &[
        (posting("approved", json!({})), &["workflows.preflight", "workflows.postApprovedHelp", "workflows.postViewer"]),
        (posting("creating", json!({})), &["workflows.privateDraft", "workflows.postUncertainRunning", "workflows.postViewer"]),
        (posting("pending", receipt.clone()), &["workflows.checkDraft", "workflows.cancelPost", "workflows.postViewer"]),
        (posting("submitting", receipt.clone()), &["workflows.submitReview", "workflows.cancelPost", "workflows.postViewer"]),
        (posting("submitted", receipt.clone()), &["workflows.submitted", "workflows.postSubmittedHelp", "workflows.postViewer"]),
        (posting("deleting", receipt), &["workflows.postDeleting", "workflows.postCancelRequested", "workflows.postViewer"]),
    ]);
}

#[gpui_kit::test]
fn held_confirmed_post_describes_only_recorded_evidence(cx: &mut TestAppContext) {
    let receipt = json!({"confirmedCreate":true,"reviewId":7});
    let cancelled = json!({"confirmedCreate":true,"reviewId":7,"cancel":true});
    assert_post_notes(cx, "paused", &[
        (posting("approved", json!({})), &["workflows.postHeldApproved", "workflows.postApprovedHelp", "workflows.postViewer"]),
        (posting("pending", receipt.clone()), &["workflows.postHeldDraft", "workflows.cancelPost", "workflows.postMissing", "workflows.postViewer"]),
        (posting("pending", cancelled.clone()), &["workflows.postHeldDraft", "workflows.postCancelRequested", "workflows.postMissing", "workflows.postViewer"]),
        (posting("submitting", receipt.clone()), &["workflows.postSubmitUnconfirmed", "workflows.cancelPost", "workflows.postMissing", "workflows.postViewer"]),
        (posting("submitted", cancelled.clone()), &["workflows.postSubmittedHeld", "workflows.postSubmittedHelp", "workflows.postMissing", "workflows.postViewer"]),
        (posting("deleting", cancelled), &["workflows.postDeleteUnconfirmed", "workflows.postCancelRequested", "workflows.postMissing", "workflows.postViewer"]),
        // Already cancelled without a receipt: no read or change on GitHub follows.
        (posting("approved", json!({"cancel":true})), &["workflows.postHeldApproved", "workflows.postCancelPending"]),
        (posting("creating", json!({"cancel":true})), &["workflows.postCreationUnconfirmed", "workflows.postCancelPending"]),
        (posting("rejected", json!({})), &["workflows.postRejected", "workflows.postStartOver"]),
        (posting("deleted", receipt), &["workflows.postDeleted", "workflows.postStartOver"]),
        (posting("deleted", json!({"reviewId":7})), &["workflows.postDeletedUnverified", "workflows.postStartOver"]),
    ]);
}

#[gpui_kit::test]
fn other_author_needs_a_manual_check(cx: &mut TestAppContext) {
    assert_post_notes(cx, "paused", &[
        (posting("creating", json!({"authorConflict":"other"})), &["workflows.postCreationUnconfirmed", "workflows.postAuthorConflict", "workflows.postAuthorLocalCancel"]),
        (posting("submitting", json!({"authorConflict":"other","confirmedCreate":true,"reviewId":7})), &["workflows.postSubmitUnconfirmed", "workflows.postAuthorConflict", "workflows.postAuthorStuck"]),
    ]);
}

#[gpui_kit::test]
fn cancelled_post_never_infers_unposted_or_deleted(cx: &mut TestAppContext) {
    assert_post_notes(cx, "cancelled", &[
        (posting("cancelled", json!({})), &["workflows.postCancelledUnknown"]),
        (posting("cancelled", json!({"reviewId":7,"submitRequested":true})), &["workflows.postCancelledUnknown", "workflows.postSubmitRequested"]),
        (posting("cancelled", json!({"confirmedCreate":true,"reviewId":7})), &["workflows.postCancelledDeleted"]),
        (posting("cancelled", json!({"confirmedCreate":true,"reviewId":7,"deletionUncertain":true})), &["workflows.postDeletionUncertain"]),
        (posting("cancelled", json!({"confirmedCreate":true,"reviewId":7,"deletionUncertain":true,"submitRequested":true})), &["workflows.postDeletionUncertain", "workflows.postSubmitRequested"]),
    ]);
}

#[gpui_kit::test]
fn public_post_reports_content_adoption_and_drift(cx: &mut TestAppContext) {
    let drift = |field: &str| {
        let mut d = json!({"repository":false,"viewer":false,"head":false,"base":false,"state":false});
        d[field] = json!(true);
        posting("public", json!({"result":{"id":7,"foundByContent":false,"drift":d}}))
    };
    let none = json!({"repository":false,"viewer":false,"head":false,"base":false,"state":false});
    assert_post_notes(cx, "completed", &[
        // Older results carry neither field: nothing is claimed about them.
        (posting("public", json!({"result":{"id":7}})), &["workflows.public"]),
        (posting("public", json!({"result":{"id":7,"foundByContent":false,"drift":none.clone()}})), &["workflows.public"]),
        (posting("public", json!({"result":{"id":7,"foundByContent":true,"drift":none}})), &["workflows.public", "workflows.postFoundByContent"]),
        (drift("repository"), &["workflows.public", "workflows.postDriftRepository"]),
        (drift("viewer"), &["workflows.public", "workflows.postDriftViewer"]),
        (drift("head"), &["workflows.public", "workflows.postDriftHead"]),
        (drift("base"), &["workflows.public", "workflows.postDriftBase"]),
        (drift("state"), &["workflows.public", "workflows.postDriftState"]),
        (posting("public", json!({"result":{"id":7,"foundByContent":false,"drift":null}})), &["workflows.public", "workflows.postDriftUnknown"]),
    ]);
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| {
        _ = w.draw(cx);
    });
}

fn draft(id: u64, severity: &str, file: &str, line: u64) -> Value {
    json!({"id":id,"state":"draft","revision":1,"severity":severity,"title":"T","body":"B",
        "placement":{"file":file,"side":"RIGHT","line":line,"start_line":line}})
}

#[gpui_kit::test]
fn drafts_show_the_worst_first_with_their_file_on_each_card(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("review", w, cx);
        let mut general = draft(5, "later", "", 0);
        general["placement"] = json!({"kind":"general"});
        v.pr.rows = json!([
            draft(1, "nit", "a.py", 1),
            draft(2, "blocking", "z.py", 9),
            draft(3, "major", "a.py", 3),
            draft(4, "minor", "a.py", 2),
            general,
        ]);
        v
    });
    cx.simulate_resize(size(px(900.), px(2400.)));
    draw(cx);
    let tops = ["pr-card-2", "pr-card-3", "pr-card-4", "pr-card-1", "pr-card-5"]
        .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).top());
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
    // Each card names its file and opens its diff, also when a file repeats.
    for id in ["pr-place-1", "pr-place-5", "pr-diff-1", "pr-diff-2", "pr-diff-3", "pr-diff-4"] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
    assert!(cx.debug_bounds("pr-diff-5").is_none());
}

#[gpui_kit::test]
fn the_first_page_holds_the_worst_draft(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("review", w, cx);
        let mut rows: Vec<Value> = (1..=13).map(|id| draft(id, "nit", "a.py", id)).collect();
        rows.push(draft(14, "blocking", "z.py", 1));
        v.pr.rows = Value::Array(rows);
        v
    });
    draw(cx);
    assert!(cx.debug_bounds("pr-card-14").is_some());
    assert!(cx.debug_bounds("pr-card-13").is_none());
}

#[gpui_kit::test]
fn an_empty_suggestion_says_the_lines_are_deleted(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("review", w, cx);
        let mut row = draft(1, "minor", "join.py", 5);
        row["body"] = json!("Drop it.\n```suggestion\n```");
        v.pr.rows = json!([row]);
        v
    });
    draw(cx);
    assert!(cx.debug_bounds("pr-delete").is_some());
    assert!(cx.debug_bounds("pr-suggestion").is_none());
    assert!(cx.debug_bounds("pr-delete-lines").is_none());
    view.update(cx, |v, cx| {
        v.pr.diff = json!([{"path":"join.py","hunks":[{"lines":[{"new":5,"kind":"added","text":"old"}]}]}]);
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("pr-delete").is_some());
    assert!(cx.debug_bounds("pr-delete-lines").is_some());
    assert!(cx.debug_bounds("pr-replacement").is_none());
}

#[gpui_kit::test]
fn a_long_path_wraps_inside_its_card(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|w, cx| {
        let mut v = gate("review", w, cx);
        v.pr.rows = json!([draft(1, "minor", &"deeply/".repeat(30), 4)]);
        v
    });
    cx.simulate_resize(size(px(420.), px(2400.)));
    draw(cx);
    let (card, place) = (
        cx.debug_bounds("pr-card-1").unwrap(),
        cx.debug_bounds("pr-place-1").unwrap(),
    );
    assert!(card.right() <= px(420.), "{card:?}");
    assert!(place.left() >= card.left() && place.right() <= card.right(), "{place:?} {card:?}");
}

#[gpui_kit::test]
fn a_review_says_its_comments_are_loading_until_they_answer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    // As a review opens: its comments come with a second request.
    let (v, cx) = cx.add_window_view(|w, cx| gate("review", w, cx));
    cx.simulate_resize(size(px(900.), px(2400.)));
    crate::shared::copy::drawn::take();
    draw(cx);
    let words = crate::shared::copy::drawn::take();
    assert!(words.iter().any(|text| text.shown == "Loading the comments…"));
    assert!(cx.debug_bounds("pr-loading").is_some());
    assert!(cx.debug_bounds("pr-removed-all").is_none());
    // The first answer: what it says of an empty review shows only now.
    v.update(cx, |v, cx| {
        let mut removed = draft(1, "nit", "a.py", 1);
        removed["state"] = json!("deleted");
        v.pr.rows = json!([removed]);
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("pr-loading").is_none());
    assert!(cx.debug_bounds("pr-removed-all").is_some());
    // A load that failed keeps its own message.
    v.update(cx, |v, cx| {
        v.pr.rows = Value::Null;
        v.pr.error = Some(Error::Invalid);
        cx.notify();
    });
    crate::shared::copy::drawn::take();
    draw(cx);
    let said = v.update(cx, |_, cx| super::super::message(&Error::Invalid, cx));
    let words = crate::shared::copy::drawn::take();
    assert!(cx.debug_bounds("pr-loading").is_none());
    assert!(words.iter().any(|text| text.shown == said), "{said}");
}
