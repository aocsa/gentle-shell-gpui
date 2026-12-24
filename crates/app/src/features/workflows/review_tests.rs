use super::*;
use serde_json::Value;
use gpui_kit::{point, px, size};

fn missing() -> Page {
    Page {
        catalog: vec![],
        revision: Revision { slug:"test".into(), version:1, builtin:false },
        template: serde_json::from_value(json!({"entry":"gate","nodes":[],"limits":{"maxAttemptsPerNode":1}})).unwrap(),
        runs: vec![],
        detail: None,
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
