use super::Template;
use super::kinds::*;
use serde_json::json;

fn slugs(text_only: bool) -> Vec<&'static str> {
    let of_group = KINDS.iter().filter(|k| k.text_only == text_only);
    of_group.map(|k| k.slug).collect()
}

fn template(nodes: serde_json::Value) -> Template {
    let entry = nodes[0]["id"].clone();
    serde_json::from_value(json!({"entry":entry,"limits":{"maxAttemptsPerNode":1},"nodes":nodes}))
        .unwrap()
}

#[test]
fn the_cards_come_in_order_with_text_only_last() {
    assert_eq!(
        slugs(false),
        [
            "planning",
            "implementation",
            "local-review",
            "pr-review",
            "push-pr",
            "benchmark-optimization"
        ]
    );
    assert_eq!(slugs(true), ["standard", "optimization"]);
    // A workflow the app does not know comes after the known main ones.
    assert!(place("benchmark-optimization") < place("mine"));
    assert!(place("mine") < place("standard"));
}

#[test]
fn a_known_slug_with_other_steps_is_not_the_known_workflow() {
    let own = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    let known = |slug, path: &[&str]| known(slug, Some(&own(path))).map(|k| k.slug);
    assert_eq!(
        known("implementation", &["implement"]),
        Some("implementation")
    );
    assert_eq!(known("implementation", &["implement", "ship"]), None);
    assert_eq!(known("mine", &["implement"]), None);
    // Its steps are not read yet.
    assert!(super::kinds::known("planning", None).is_some());
}

#[test]
fn each_workflow_says_which_steps_wait_for_the_person() {
    let waits = |slug| {
        let steps = of(slug).unwrap().steps;
        let yours = steps.iter().filter(|s| s.you);
        yours
            .map(|s| s.key.rsplit('.').next().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(waits("planning"), ["questions", "topics", "accept"]);
    assert_eq!(waits("implementation"), ["approve"]);
    assert_eq!(waits("local-review"), ["reviewers", "yourReview"]);
    assert_eq!(waits("pr-review"), ["reviewers", "yourReview"]);
    assert_eq!(waits("push-pr"), ["approve"]);
    assert_eq!(waits("benchmark-optimization"), ["pickIdeas", "approve"]);
    assert_eq!(waits("standard"), ["approve"]);
    assert_eq!(waits("optimization"), ["approve"]);
}

#[test]
fn the_steps_of_a_template_are_its_path() {
    let template = template(json!([
        {"id":"rounds","type":"loop","body":"write","next":{"skip":"end"}},
        {"id":"write","type":"agent","next":{"success":"gate"}},
        {"id":"gate","type":"approval","next":{"approved":"end"}},
        {"id":"end","type":"terminal"}]));
    assert_eq!(template.path_ids(), ["rounds", "write", "gate"]);
    let waits: Vec<_> = template.nodes.iter().map(|n| n.waits()).collect();
    assert_eq!(waits, [false, false, true, false]);
}

#[test]
fn every_key_is_in_the_english_catalog() {
    let english: serde_json::Value =
        serde_json::from_str(include_str!("../../locales/en.json")).unwrap();
    for kind in KINDS.iter() {
        let keys = [kind.name, kind.about, kind.example].into_iter();
        for key in keys.chain(kind.steps.iter().map(|s| s.key)) {
            assert!(english[key].is_string(), "{key}");
        }
    }
    assert!(english[ANY_EXAMPLE].is_string());
}

#[test]
fn cards_take_one_two_or_three_columns() {
    // 420 px, 500 px and a session pane of a 1000 px window, at 16 px a rem.
    assert_eq!(columns(388. / 16.), 1);
    assert_eq!(columns(470. / 16.), 2);
    assert_eq!(columns(566. / 16.), 3);
    assert_eq!(columns(1200. / 16.), 3);
}

#[test]
fn a_runs_template_is_known_by_the_engines_name_and_its_steps() {
    let path = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    let standard = path(&["plan", "approve", "implement", "review"]);
    let slug = |name, path: Option<&[String]>| named(name, path).map(|kind| kind.slug);
    for (name, known) in [
        ("Planning", "planning"),
        ("Implementation", "implementation"),
        ("Local review", "local-review"),
        ("PR review", "pr-review"),
        ("Push & open PR", "push-pr"),
        ("Benchmark optimization", "benchmark-optimization"),
        ("Standard Development", "standard"),
        ("Optimization", "optimization"),
        // One published under the slug itself goes by it.
        ("push-pr", "push-pr"),
    ] {
        // A list of runs sends no steps.
        assert_eq!(slug(name, None), Some(known), "{name}");
        let steps = path_of(known);
        assert_eq!(slug(name, Some(&steps)), Some(known), "{name}");
    }
    assert_eq!(
        slug("Standard Development", Some(&standard)),
        Some("standard")
    );
    // Other steps, or another name, are another workflow.
    assert_eq!(slug("Optimization", Some(&path(&["optimize"]))), None);
    assert_eq!(slug("My own draft", Some(&standard)), None);
    assert_eq!(slug("standard development", None), None);
}

fn path_of(slug: &str) -> Vec<String> {
    of(slug)
        .unwrap()
        .path
        .iter()
        .map(|id| (*id).to_owned())
        .collect()
}
