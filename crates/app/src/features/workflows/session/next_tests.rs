//! What next: the chat the run asks for, and the steps of a finished run.
//! Nothing here reaches the run.
use super::*;
use crate::features::side_question::fake as engine;
use crate::features::workflows::{Next, Open, Prefill};

type Heard = Rc<RefCell<Vec<Next>>>;

/// A session on `run`, and what it asks the workspace for.
fn on(
    cx: &mut TestAppContext,
    run: Value,
) -> (
    Rc<RefCell<Service>>,
    Entity<WorkflowsView>,
    Heard,
    &mut VisualTestContext,
) {
    engine::reset(true);
    let service = serve(run);
    let (view, cx) = open(cx);
    let heard = Heard::default();
    let seen = heard.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, next: &Next, _| {
            seen.borrow_mut().push(next.clone())
        })
        .detach();
    });
    (service, view, heard, cx)
}

fn chats(heard: &Heard) -> Vec<Open> {
    std::mem::take(&mut *heard.borrow_mut())
        .into_iter()
        .filter_map(|next| match next {
            Next::Chat(open) => Some(open),
            _ => None,
        })
        .collect()
}

/// An Implementation run that delivered its branch.
fn delivered() -> Value {
    edit(implementation(), |run| {
        run["run"]["status"] = json!("completed");
        run["run"]["repository"] = json!({"root":"/code/sirius","head":"base1","branch":"main"});
        run["implementation"]["approved"] = json!("done2");
        run["implementation"]["offer"] = json!(null);
        run["implementation"]["results"] = json!([{"name":"check-1","code":0}]);
    })
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

#[gpui_kit::test]
fn a_finished_run_says_what_next_and_what_is_typed_there_opens_its_chat(cx: &mut TestAppContext) {
    let (service, view, heard, cx) = on(cx, delivered());
    shown(cx, &["next-input", "next-send"]);
    hidden(cx, &["side-field", "side-ask", "next-open", "next-go"]);
    view.read_with(cx, |v, cx| {
        let (s, events) = v.page.as_ref().unwrap().detail.as_ref().unwrap();
        assert_eq!(v.question(s, events, &[], cx).0, "What next?");
    });
    click(cx, "next-input");
    cx.simulate_input("create the PR");
    settle(cx);
    assert!(chats(&heard).is_empty(), "typing sends nothing");
    keys(cx, "enter");
    let asked = chats(&heard);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].run, (String::new(), "a".to_owned()));
    assert_eq!(asked[0].folder, "/code/sirius");
    assert_eq!(asked[0].say.as_deref(), Some("create the PR"));
    let message = &asked[0].added.text;
    assert!(message.starts_with("\n\n---\n"), "{message}");
    for fact in [
        "Goal: Add values",
        "Base: main at base1",
        "Delivered: gw/a at done2",
        "Check check-1: exit 0",
        "Run id: a",
    ] {
        assert!(message.contains(fact), "{fact}: {message}");
    }
    // The words stay until a chat has them; the run is told nothing.
    assert_eq!(
        view.read_with(cx, |v, cx| v.next_draft(cx)).trim(),
        "create the PR"
    );
    assert_eq!(sent(&service), []);
    assert!(engine::take().is_empty(), "no side question");
}

#[gpui_kit::test]
fn what_is_written_under_a_step_goes_to_the_runs_chat(cx: &mut TestAppContext) {
    let (service, view, heard, cx) = on(cx, gate());
    shown(cx, &["side-field", "side-ask", "next-open", "next-note"]);
    hidden(cx, &["next-input", "next-go", "next-ask", "next-pr"]);
    // With nothing typed the chat opens, and is told of the step with what
    // the person writes there.
    click(cx, "next-open");
    let asked = chats(&heard);
    assert_eq!(asked.len(), 1);
    assert!(asked[0].start && asked[0].say.is_none() && asked[0].draft.is_none());
    let told = &asked[0].added;
    assert_eq!(told.label, "Check");
    for part in ["Run id: a", "```run-answer\n", "Asked of the person: "] {
        assert!(told.text.contains(part), "{part}: {}", told.text);
    }
    // The button that asks is the one under the pointer, and so does Enter.
    click(cx, "side-field");
    cx.simulate_input("fix the lint");
    settle(cx);
    click(cx, "next-ask");
    assert_eq!(chats(&heard)[0].say.as_deref(), Some("fix the lint"));
    click(cx, "side-field");
    keys(cx, "enter");
    assert_eq!(chats(&heard)[0].say.as_deref(), Some("fix the lint"));
    assert_eq!(
        view.read_with(cx, |v, cx| v.aside_draft(cx)),
        "fix the lint"
    );
    assert_eq!(sent(&service), []);
    assert!(engine::take().is_empty(), "no side question");
}

#[gpui_kit::test]
fn a_step_suggests_what_to_ask_its_chat(cx: &mut TestAppContext) {
    let asked = planning("agent", json!({"questions":["Why?","Where?"]}));
    let (service, _view, heard, cx) = on(cx, asked);
    shown(cx, &["suggest-0", "suggest-1"]);
    click(cx, "suggest-0");
    let asked = chats(&heard).remove(0);
    let says = asked.say.unwrap();
    assert!(
        says.starts_with("Suggest an answer to each question"),
        "{says}"
    );
    let told = &asked.added.text;
    assert!(told.contains("exactly 2") && told.contains("Open question: Where?"));
    assert_eq!(sent(&service), []);
    // Words of one's own take their place.
    click(cx, "side-field");
    cx.simulate_input("x");
    settle(cx);
    hidden(cx, &["suggest-0"]);
}

#[gpui_kit::test]
fn a_side_answer_continues_in_the_chat_as_a_draft(cx: &mut TestAppContext) {
    let (service, _view, heard, cx) = on(cx, gate());
    click(cx, "side-field");
    cx.simulate_input("Why this step?");
    settle(cx);
    click(cx, "side-ask");
    let asked = engine::take().remove(0);
    asked
        .reply
        .try_send(Ok("Because ``` of this\n".repeat(80)))
        .unwrap();
    settle(cx);
    // The card grows with its answer, to half of the pane at most, and the
    // decision stays.
    let card = cx.debug_bounds("side-card").unwrap();
    assert!(card.size.height > px(400.), "{:?}", card.size);
    assert!(card.size.height <= px(900.), "{:?}", card.size);
    let actions = cx.debug_bounds("workflow-actions").unwrap();
    assert!(actions.bottom() <= px(1800.));
    click(cx, "side-chat");
    let open = chats(&heard).remove(0);
    assert!(open.say.is_none(), "nothing is sent");
    let draft = open.draft.unwrap();
    assert!(
        draft.starts_with("Why this step?\n\n> Because ``` of this\n> "),
        "{draft}"
    );
    assert!(open.added.text.contains("Run id: a"));
    assert_eq!(sent(&service), []);
}

#[gpui_kit::test]
fn a_delivered_branch_offers_its_next_steps(cx: &mut TestAppContext) {
    let (service, _view, heard, cx) = on(cx, delivered());
    shown(cx, &["next-pr", "next-merge"]);
    // This service offers no local review, and this is no plan.
    hidden(cx, &["next-review", "next-build"]);
    for (button, verb) in [("next-pr", "pull request"), ("next-merge", "Merge")] {
        click(cx, button);
        let words = chats(&heard).remove(0).say.unwrap();
        for part in [verb, "gw/a", "done2", "main", "base1"] {
            assert!(words.contains(part), "{part}: {words}");
        }
    }
    assert_eq!(sent(&service), []);
}

#[gpui_kit::test]
fn a_run_that_moved_nothing_offers_no_next_step(cx: &mut TestAppContext) {
    let cancelled = edit(gate(), |run| run["run"]["status"] = json!("cancelled"));
    let (_service, _view, _heard, cx) = on(cx, cancelled);
    shown(cx, &["next-input"]);
    hidden(
        cx,
        &[
            "next-pr",
            "next-merge",
            "next-review",
            "next-build",
            "side-field",
        ],
    );
}

#[gpui_kit::test]
fn a_finished_plan_is_built_from_a_filled_form(cx: &mut TestAppContext) {
    let plan = edit(gate(), |run| {
        run["run"]["status"] = json!("completed");
        run["run"]["goal"] = json!("# Add retries\n\nLong document");
        run["run"]["template"]["planning"] = json!(true);
        run["structured"] = json!({"proposal":{}});
    });
    let (service, view, heard, cx) = on(cx, plan);
    // Offered only where Implementation is.
    hidden(cx, &["next-build"]);
    view.update(cx, |v, cx| {
        v.page.as_mut().unwrap().service.implementation = true;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    let at = cx.debug_bounds("next-build").expect("next-build").center();
    cx.simulate_click(at, Modifiers::none());
    let form = heard.borrow_mut().pop();
    let Some(Next::Form(Prefill::Build { folder, plan, goal })) = form else {
        panic!("no form");
    };
    assert_eq!(
        (folder.as_str(), plan.as_str(), goal.as_str()),
        ("/code/sirius", "a", "Build the plan: Add retries")
    );
    assert_eq!(
        view.read_with(cx, |v, cx| v.session_title(cx)),
        "Add retries"
    );
    assert_eq!(sent(&service), []);
}

fn values(view: &Entity<WorkflowsView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, cx| {
        let form = v.forms.get(&v.page.as_ref().unwrap().form_key()).unwrap();
        [&form.repository, &form.base, &form.branch]
            .into_iter()
            .flatten()
            .map(|field| field.read(cx).value().to_string())
            .collect()
    })
}

/// A session with no run yet, of a service that takes reviews of a branch.
fn form(
    cx: &mut TestAppContext,
) -> (
    Rc<RefCell<Service>>,
    Entity<WorkflowsView>,
    &mut VisualTestContext,
) {
    let service = serve(gate());
    service.borrow_mut().fixes = true;
    service.borrow_mut().reviews = true;
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        WorkflowsView::session(
            crate::features::workflows::Host::local(),
            "/code/sirius".into(),
            None,
            false,
            window,
            cx,
        )
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    (service, view, cx)
}

#[gpui_kit::test]
fn a_review_form_opens_filled_in_and_starts_nothing(cx: &mut TestAppContext) {
    let (service, view, cx) = form(cx);
    view.update(cx, |v, cx| {
        let prefill = Prefill::Review {
            folder: "/code/sirius".into(),
            base: "develop".into(),
            branch: "gw/a".into(),
            goal: "Review the change: Retries".into(),
        };
        v.prefill(prefill, cx)
    });
    settle(cx);
    settle(cx);
    assert_eq!(values(&view, cx), ["/code/sirius", "develop", "gw/a"]);
    let goal = view.read_with(cx, |v, cx| v.goal.read(cx).value().to_string());
    assert_eq!(goal, "Review the change: Retries");
    assert_eq!(sent(&service), []);
}

#[gpui_kit::test]
fn a_delivered_branch_can_be_reviewed_where_reviews_are_offered(cx: &mut TestAppContext) {
    let service = serve(delivered());
    service.borrow_mut().fixes = true;
    service.borrow_mut().reviews = true;
    let (view, cx) = open(cx);
    let heard = Heard::default();
    let seen = heard.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, next: &Next, _| {
            seen.borrow_mut().push(next.clone())
        })
        .detach();
    });
    click(cx, "next-review");
    let Some(Next::Form(Prefill::Review {
        folder,
        base,
        branch,
        goal,
    })) = heard.borrow_mut().pop()
    else {
        panic!("no form");
    };
    assert_eq!(
        (folder.as_str(), base.as_str(), branch.as_str()),
        ("/code/sirius", "main", "gw/a")
    );
    assert_eq!(goal, "Review the change: Add values");
    assert_eq!(sent(&service), []);
}

#[gpui_kit::test]
fn a_finished_review_with_fixes_offers_their_pull_request(cx: &mut TestAppContext) {
    let reviewed = edit(local_review("end"), |run| {
        run["run"]["status"] = json!("completed");
        run["run"]["repository"] = json!({"root":"/code/sirius","head":"h","branch":"main"});
        run["fixes"] = json!([{"run":"f1","branch":"gw/f1","base":"h","status":"delivered",
            "comments":[{"id":1,"state":"addressed_by_agents"}],"leftOut":[]}]);
    });
    let (_service, _view, heard, cx) = on(cx, reviewed);
    shown(cx, &["next-pr"]);
    hidden(cx, &["next-merge", "next-review"]);
    click(cx, "next-pr");
    let words = chats(&heard).remove(0).say.unwrap();
    assert!(words.contains("gw/f1") && words.contains("main"), "{words}");
}

#[gpui_kit::test]
fn a_build_form_opens_with_the_plan_and_goal_and_starts_nothing(cx: &mut TestAppContext) {
    let (service, view, cx) = form(cx);
    view.update(cx, |v, cx| {
        let prefill = Prefill::Build {
            folder: "/code/sirius".into(),
            plan: "a".into(),
            goal: "Build the plan: Retries".into(),
        };
        v.prefill(prefill, cx)
    });
    settle(cx);
    settle(cx);
    view.read_with(cx, |v, cx| {
        assert!(v.implementation.chosen);
        assert_eq!(v.goal.read(cx).value().as_ref(), "Build the plan: Retries");
    });
    shown(cx, &["impl-form"]);
    assert_eq!(sent(&service), []);
}

/// Runs "a" and "b", which the test moves on, and a session on "a".
fn two(
    cx: &mut TestAppContext,
    a: Value,
) -> (
    Rc<RefCell<[Value; 2]>>,
    Entity<WorkflowsView>,
    Heard,
    &mut VisualTestContext,
) {
    engine::reset(true);
    let b = edit(a.clone(), |run| run["id"] = json!("b"));
    let runs = Rc::new(RefCell::new([a, b]));
    let shared = runs.clone();
    fake::set(move |method, params| {
        let runs = shared.borrow();
        let row = |run: &Value| json!({"id":run["id"],"goal":run["run"]["goal"],"status":run["run"]["status"]});
        Ok(match method {
            "templates.catalog" => json!([]),
            "templates.get" => runs[0]["run"]["template"].clone(),
            "runs.list" => json!(runs.iter().map(row).collect::<Vec<_>>()),
            "runs.get" => {
                let run = runs.iter().find(|run| run["id"] == params["id"]);
                run.cloned().ok_or(Error::Invalid)?
            }
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    let (view, cx) = open(cx);
    let heard = Heard::default();
    let seen = heard.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, next: &Next, _| {
            seen.borrow_mut().push(next.clone())
        })
        .detach();
    });
    (runs, view, heard, cx)
}

/// The pane goes to another run, as by a link between runs.
fn goes_to(view: &Entity<WorkflowsView>, run: &str, cx: &mut VisualTestContext) {
    cx.update(|_, cx| view.update(cx, |v, cx| v.open_run(run.into(), cx)));
    settle(cx);
}

fn type_in(id: &'static str, words: &str, cx: &mut VisualTestContext) {
    click(cx, id);
    cx.simulate_input(words);
    settle(cx);
}

#[gpui_kit::test]
fn what_is_typed_under_one_run_stays_with_that_run(cx: &mut TestAppContext) {
    let (_, view, heard, cx) = two(cx, delivered());
    // Enter leaves a newline behind.
    let next = |cx: &mut VisualTestContext| {
        let draft = view.read_with(cx, |v, cx| v.next_draft(cx));
        draft.trim().to_owned()
    };
    goes_to(&view, "b", cx);
    type_in("next-input", "for b", cx);
    goes_to(&view, "a", cx);
    assert_eq!(next(cx), "");
    type_in("next-input", "for a", cx);
    // Sent, and waiting for its chat.
    keys(cx, "enter");
    shown(cx, &["next-waiting"]);
    cx.update(|_, cx| view.update(cx, |v, cx| v.chat_failed("No chat for a".into(), cx)));
    settle(cx);
    shown(cx, &["next-failed"]);
    chats(&heard);

    goes_to(&view, "b", cx);
    assert_eq!(next(cx), "for b");
    hidden(cx, &["next-waiting", "next-failed"]);
    click(cx, "next-send");
    let asked = chats(&heard).remove(0);
    assert_eq!(asked.run.1, "b");
    assert_eq!(asked.say.as_deref(), Some("for b"));
    goes_to(&view, "a", cx);
    assert_eq!(next(cx), "for a");
    hidden(cx, &["next-waiting", "next-failed"]);
}

#[gpui_kit::test]
fn words_written_to_a_working_run_stay_when_it_finishes(cx: &mut TestAppContext) {
    let working = edit(delivered(), |run| run["run"]["status"] = json!("running"));
    let (runs, view, heard, cx) = two(cx, working.clone());
    let next = |cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.next_draft(cx));
    let aside = |cx: &mut VisualTestContext| view.read_with(cx, |v, cx| v.aside_draft(cx));
    let finish = |at: usize, cx: &mut VisualTestContext| {
        let mut done = delivered();
        done["id"] = runs.borrow()[at]["id"].clone();
        done["seq"] = json!(runs.borrow()[at]["seq"].as_u64().unwrap() + 1);
        runs.borrow_mut()[at] = done;
        settle(cx);
    };
    type_in("side-field", "why so long", cx);
    // Elsewhere and back.
    goes_to(&view, "b", cx);
    assert_eq!(aside(cx), "");
    goes_to(&view, "a", cx);
    assert_eq!(aside(cx), "why so long");
    finish(0, cx);
    assert_eq!(next(cx), "why so long");
    click(cx, "next-send");
    assert_eq!(chats(&heard)[0].say.as_deref(), Some("why so long"));
    goes_to(&view, "b", cx);
    goes_to(&view, "a", cx);
    assert_eq!(next(cx), "why so long");

    // A finished input with words of its own keeps them; the line's are kept.
    goes_to(&view, "b", cx);
    finish(1, cx);
    type_in("next-input", "mine", cx);
    let again = |cx: &mut VisualTestContext| {
        let mut run = working.clone();
        run["id"] = json!("b");
        run["seq"] = json!(runs.borrow()[1]["seq"].as_u64().unwrap() + 1);
        runs.borrow_mut()[1] = run;
        settle(cx);
    };
    again(cx);
    type_in("side-field", "and this", cx);
    finish(1, cx);
    assert_eq!(next(cx), "mine");
    goes_to(&view, "a", cx);
    goes_to(&view, "b", cx);
    assert_eq!(next(cx), "mine");
    again(cx);
    assert_eq!(aside(cx), "and this");
}

#[gpui_kit::test]
fn a_name_that_could_read_as_a_command_reaches_no_message(cx: &mut TestAppContext) {
    let odd = [
        "gw/a;reboot",
        "gw/a$(id)",
        "gw/a`id`",
        "gw/a|sh",
        "gw/a&",
        "gw/a'",
        "--force",
        "#later",
    ];
    let branch = |name: &str| {
        let mut run = delivered();
        run["implementation"]["branch"] = json!(name);
        run
    };
    let (service, _view, heard, cx) = on(cx, branch(odd[0]));
    let mut seq = 7;
    let mut shows = |mut run: Value, cx: &mut VisualTestContext| {
        seq += 1;
        run["seq"] = json!(seq);
        service.borrow_mut().run = run;
        settle(cx);
    };
    for name in odd {
        shows(branch(name), cx);
        shown(cx, &["next-input"]);
        hidden(cx, &["next-pr", "next-merge", "next-review"]);
    }
    // The base is named by its commit instead.
    let mut run = delivered();
    run["run"]["repository"]["branch"] = json!("main;reboot");
    shows(run, cx);
    for button in ["next-pr", "next-merge"] {
        click(cx, button);
        let words = chats(&heard).remove(0).say.unwrap();
        assert!(
            words.contains("base1") && !words.contains("reboot"),
            "{words}"
        );
    }
    // Every sign a branch name usually has still goes through.
    shows(branch("fix/a_b.c-d+e@f=g,h#1-año"), cx);
    click(cx, "next-merge");
    let words = chats(&heard).remove(0).say.unwrap();
    assert!(words.contains("fix/a_b.c-d+e@f=g,h#1-año"), "{words}");
}
