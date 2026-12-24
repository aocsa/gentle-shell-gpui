use super::review::*;
use super::*;

#[test]
fn references_and_same_pull_links() {
    let url = "https://github.com/a/b/pull/7";
    assert!(valid_pull("a/b#7") && valid_pull(url));
    for bad in [
        "a/b#01",
        "-a/b#1",
        "a/..#1",
        "a/b.git#1",
        "a/b#2147483648",
        "https://github.com/a/b#1",
    ] {
        assert!(!valid_pull(bad));
    }
    let p = json!({"repo":"a/b","number":7,"url":url});
    assert!(safe_link(&p, url));
    assert!(safe_link(&p, &format!("{url}#discussion_r2")));
    assert!(!safe_link(&p, &format!("{url}#discussion_r2/..")));
    assert!(!safe_link(&p, "https://github.com/a/x/pull/7"));
}

#[test]
fn choices_and_turn_text() {
    let custom = json!({"key":"custom","brief":" "});
    assert!(selection("r", vec![custom], &Default::default(), true).is_none());
    let r = json!({"key":"a","model":"p/m","effort":"low"});
    assert_eq!(
        selection("r", vec![r.clone()], &["a".into()].into(), false).unwrap(),
        json!({"id":"r","reviewers":[r],"exclude":["a"],"sectioned":false})
    );
    assert_eq!(
        turns("{n} + {m}", &json!({"turns":2,"maxFollowing":6})).unwrap(),
        "2 + 6"
    );
}

#[test]
fn filters_conflicts_and_suggestions() {
    let c = json!({"id":2,"revision":3,"state":"draft","placement":{"file":"z","line":4,"side":"RIGHT"},"body":"```suggestion\nnew\n```"});
    let rows = json!([c,{"state":"deleted"},{"state":"draft","placement":{"file":"a"}}]);
    assert_eq!(comments(&rows, false)[1], &c);
    assert_eq!(comments(&rows, true).len(), 1);
    assert_eq!(conflict(&json!({"id":2,"revision":2}), &rows), Some(&c));
    let diff = json!([{"path":"z","hunks":[{"lines":[{"old":4,"text":"gone"},{"new":4,"text":"before"}]}]}]);
    assert_eq!(
        excerpt(&diff, &c).unwrap().1,
        vec![("before".into(), "new".into())]
    );
}

#[test]
fn confirmation_requires_matching_revision_and_event() {
    let mut s = run("review", "waiting_approval");
    s.posting = Value::Null;
    s.pull_request = json!({"repo":"a/b","number":7,"viewer":"me","ownPullRequest":true});
    let p = json!({"target":s.pull_request,"viewer":"me","event":"COMMENT","hash":"h","comments":[],"body":"marker","marker":"marker"});
    let t = s.post_ticket(&p, "COMMENT").unwrap();
    assert!(s.post_ticket(&p, "APPROVE").is_none());
    s.seq += 1;
    assert_ne!(s.post_ticket(&p, "COMMENT").unwrap(), t);
}
use serde_json::json;

fn run(node: &str, status: &str) -> Snapshot {
    serde_json::from_value(json!({
        "id":"a","seq":3,"artifacts":{},"attempts":{},"reason":"held",
        "posting":(node=="review").then(||json!({"phase":"pending"})),
        "run":{"template":{"repository":"pull-request","entry":node,"limits":{"maxAttemptsPerNode":3},
        "nodes":[{"id":node,"type":if node=="review"{"review-gate"}else{"pull-request"}}]},
        "goal":"Review","node":node,"status":status}
    })).unwrap()
}

#[test]
fn service_read_and_held_post_actions() {
    assert_eq!(
        run("pull-request", "running").actions(),
        ["runs.step", "runs.cancel"]
    );
    assert_eq!(
        run("pull-request", "paused").actions(),
        ["runs.retry", "runs.cancel"]
    );
    assert_eq!(
        run("review", "paused").actions(),
        ["review.reconcile", "runs.cancel"]
    );
}
