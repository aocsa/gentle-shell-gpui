use super::*;
use serde_json::Value;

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
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(600.)));
    cx.update(|w, cx| { _ = w.draw(cx); });
    assert!(cx.debug_bounds("COMMENT").is_some());
    for id in ["APPROVE", "REQUEST_CHANGES", "review.post"] { assert!(cx.debug_bounds(id).is_none()); }
    v.update(cx, |v, cx| {
        v.pr.event = "COMMENT";
        v.pr.payload = json!({"target":{"repo":"a/b","number":1},"viewer":"me","event":"COMMENT","marker":"marker","body":"marker","hash":"h","comments":[]});
        v.review = v.page.as_ref().unwrap().detail.as_ref().unwrap().0.post_ticket(&v.pr.payload, v.pr.event);
        assert!(v.post_request(cx).is_none());
        cx.notify();
    });
    for _ in 0..4 { cx.run_until_parked(); cx.update(|w, cx| { _ = w.draw(cx); }); }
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
