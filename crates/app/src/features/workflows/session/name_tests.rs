//! A workflow the app knows goes by its card's name, wherever a run or a list
//! of runs names it; the run's details keep the template's own.
use super::*;
use crate::features::workflows::Host;

/// The words drawn inside `id`.
fn worded(cx: &mut VisualTestContext, id: &'static str) -> String {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    crate::shared::copy::drawn::take();
    cx.update(|window, _| window.refresh());
    settle(cx);
    let texts = crate::shared::copy::drawn::take().into_iter();
    let inside = texts.filter(|text| at.contains(&text.bounds.center()));
    let mut words: Vec<String> = inside.map(|text| text.shown.to_string()).collect();
    words.dedup();
    words.join("\n")
}

/// A finished run of a template called `name`, with the standard steps.
fn run_of(name: &str, steps: &[&str]) -> Value {
    let mut nodes: Vec<_> = steps
        .iter()
        .enumerate()
        .map(|(n, id)| {
            let next = steps.get(n + 1).copied().unwrap_or("end");
            json!({"id":id,"type":"agent","next":{"success":next}})
        })
        .collect();
    nodes.push(json!({"id":"end","type":"terminal"}));
    edit(gate(), |run| {
        run["run"]["status"] = json!("completed");
        run["run"]["node"] = json!("end");
        run["run"]["template"] = json!({"name":name,"entry":steps[0],
            "limits":{"maxAttemptsPerNode":3},"nodes":nodes});
    })
}

const STANDARD: [&str; 4] = ["plan", "approve", "implement", "review"];

#[gpui_kit::test]
fn a_run_is_named_as_its_card_is(cx: &mut TestAppContext) {
    let service = serve(run_of("Standard Development", &STANDARD));
    let (view, cx) = open(cx);
    assert_eq!(
        worded(cx, "session-context"),
        "Draft and review a text in sirius"
    );
    // The run's details say which template it is.
    let snapshot: gentle_core::workflows::Snapshot =
        serde_json::from_value(run_of("Standard Development", &STANDARD)).unwrap();
    let about = view.read_with(cx, |v, cx| v.about(&snapshot, &[], cx));
    let workflow = about.iter().find(|fact| fact.id == "about-workflow");
    assert_eq!(workflow.unwrap().lines, ["Standard Development"]);
    // One with other steps is not the card's workflow.
    service.borrow_mut().run = edit(run_of("Standard Development", &["plan"]), |run| {
        run["seq"] = json!(4);
    });
    settle(cx);
    assert_eq!(
        worded(cx, "session-context"),
        "Standard Development in sirius"
    );
}

#[gpui_kit::test]
fn the_runs_to_resume_are_named_as_their_cards_are(cx: &mut TestAppContext) {
    let runs = json!([
        {"id":"a","goal":"One","status":"completed","root":"/w","template":"Optimization"},
        {"id":"b","goal":"Two","status":"completed","root":"/w","template":"Benchmark optimization"},
        {"id":"c","goal":"Three","status":"completed","root":"/w","template":"My own draft"}]);
    fake::set(move |method, _| {
        Ok(match method {
            "templates.catalog" => json!([]),
            "runs.list" => runs.clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::session(Host::local(), "/w".into(), None, true, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    for (id, name) in [
        ("run-template-a", "Improve a text"),
        ("run-template-b", "Make it faster"),
        ("run-template-c", "My own draft"),
    ] {
        assert_eq!(worded(cx, id), name);
    }
}
