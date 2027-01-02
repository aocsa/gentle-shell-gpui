//! Start starts: a run just made goes on until it needs the person, by the
//! rules of the continue that follows answers.
use super::*;
use crate::platform::workflows::Failure;

/// A planning run the service has just made; its first step is an agent's.
fn created() -> Value {
    edit(
        planning(
            "agent",
            json!({"nextTurns":1,"estimate":{"turns":3,"parallel":1}}),
        ),
        |run| {
            run["id"] = json!("new");
            run["seq"] = json!(1);
            run["run"]["status"] = json!("running");
        },
    )
}

type Asked = Rc<RefCell<Vec<(String, Value)>>>;

/// A service whose "New workflow" offers `template`; it answers a create with
/// `made`, and records every change it is asked for.
fn serve_new(template: Value, made: Result<Value, Error>) -> Asked {
    let asked = Asked::default();
    let seen = asked.clone();
    let made = RefCell::new(Some(made));
    let run = RefCell::new(created());
    fake::set(move |method, params| {
        if params["key"].is_string() {
            seen.borrow_mut().push((method.into(), params.clone()));
            return match method {
                "runs.create" => match made.borrow_mut().take() {
                    Some(answer) => {
                        if let Ok(snapshot) = &answer {
                            *run.borrow_mut() = snapshot.clone();
                        }
                        answer
                    }
                    None => Ok(run.borrow().clone()),
                },
                _ => Ok(run.borrow().clone()),
            };
        }
        Ok(match method {
            "templates.catalog" => json!([{"slug":"planning","version":1,"builtin":false}]),
            "templates.get" => template.clone(),
            "runs.list" => json!([]),
            "runs.get" => run.borrow().clone(),
            "runs.events" => json!([]),
            _ => return Err(Error::Invalid),
        })
    });
    asked
}

fn template() -> Value {
    created()["run"]["template"].clone()
}

/// A new workflow with its goal written, ready to start.
fn filled(cx: &mut TestAppContext) -> (Entity<WorkflowsView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = crate::features::workflows::Host::local();
        WorkflowsView::session(host, "/w".into(), None, false, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1800.)));
    settle(cx);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.goal
                .update(cx, |s, cx| s.set_value("Ship it", window, cx));
        })
    });
    settle(cx);
    (view, cx)
}

fn methods(asked: &Asked) -> Vec<String> {
    asked.borrow().iter().map(|(m, _)| m.clone()).collect()
}

#[gpui_kit::test]
fn start_creates_the_run_and_continues_it_once(cx: &mut TestAppContext) {
    let asked = serve_new(template(), Ok(created()));
    let (_, cx) = filled(cx);
    // The form says so beside Start.
    let note = cx.debug_bounds("launch-note-starts");
    assert!(note.is_some());
    click(cx, "start-ready");
    settle(cx);
    assert_eq!(methods(&asked), ["runs.create", "runs.continue"]);
    let calls = asked.borrow();
    let (create, next) = (&calls[0].1, &calls[1].1);
    assert_eq!((&next["id"], &next["seq"]), (&json!("new"), &json!(1)));
    assert_ne!(create["key"], next["key"]);
}

#[gpui_kit::test]
fn a_refused_or_lost_create_is_not_continued_also_on_retry(cx: &mut TestAppContext) {
    let failures = [
        // Only where this computer has a service are these its errors.
        #[cfg(unix)]
        Error::Service("no".into()),
        Error::Remote(Failure::Lost),
        #[cfg(unix)]
        Error::Offline,
    ];
    for failure in failures {
        let asked = serve_new(template(), Err(failure));
        let (_, cx) = filled(cx);
        click(cx, "start-ready");
        settle(cx);
        assert_eq!(methods(&asked), ["runs.create"]);
        // Retry sends the create again under its key, and nothing after it.
        click(cx, "retry");
        settle(cx);
        assert_eq!(methods(&asked), ["runs.create", "runs.create"]);
        let calls = asked.borrow();
        assert_eq!(calls[0].1["key"], calls[1].1["key"]);
    }
}

#[gpui_kit::test]
fn a_first_step_that_is_not_an_agents_keeps_its_own_start(cx: &mut TestAppContext) {
    // An approval comes first: nothing is continued, and the note says so.
    let approval = edit(gate(), |run| {
        run["id"] = json!("new");
        run["nextTurns"] = json!(1);
        run["estimate"] = json!({"turns":1,"parallel":1});
        run["run"]["template"]["entry"] = json!("gate");
    });
    let asked = serve_new(approval["run"]["template"].clone(), Ok(approval.clone()));
    let (_, cx) = filled(cx);
    assert!(cx.debug_bounds("launch-note-starts").is_none());
    click(cx, "start-ready");
    settle(cx);
    assert_eq!(methods(&asked), ["runs.create"]);
}

/// Any workflow that starts with an agent goes on until it needs the person,
/// and its form says so. Older ones count no turns ahead.
#[gpui_kit::test]
fn start_runs_every_workflow_that_starts_with_an_agent(cx: &mut TestAppContext) {
    let mut other = template();
    other["planning"] = json!(false);
    let run = edit(created(), |run| {
        run.as_object_mut().unwrap().remove("nextTurns");
        run["run"]["template"]["planning"] = json!(false);
    });
    let asked = serve_new(other, Ok(run));
    let (_, cx) = filled(cx);
    shown(cx, &["launch-note-starts"]);
    click(cx, "start-ready");
    settle(cx);
    assert_eq!(methods(&asked), ["runs.create", "runs.continue"]);
}

/// Its form says that Start reads the pull request, which is no agent's turn.
#[gpui_kit::test]
fn start_reads_the_pull_request_of_a_review(cx: &mut TestAppContext) {
    let run = edit(created(), |run| {
        run["nextTurns"] = json!(0);
        run["run"]["node"] = json!("pull-request");
        run["run"]["template"] = json!({"entry":"pull-request","repository":"pull-request",
            "limits":{"maxAttemptsPerNode":2},"nodes":[
            {"id":"pull-request","type":"pull-request","next":{"success":"choose"}},
            {"id":"choose","type":"review-gate","next":{"launch":"end"}},
            {"id":"end","type":"terminal"}]});
    });
    let asked = serve_new(run["run"]["template"].clone(), Ok(run));
    let (view, cx) = filled(cx);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.goal
                .update(cx, |goal, cx| goal.set_value("o/r#7", window, cx))
        })
    });
    settle(cx);
    click(cx, "start-ready");
    settle(cx);
    assert_eq!(methods(&asked), ["runs.create", "runs.step"]);
}

#[gpui_kit::test]
fn what_an_answer_brings_at_once_is_not_news(cx: &mut TestAppContext) {
    // Approved, the run asks its next approval with no work in between.
    let next = edit(gate(), |run| {
        run["seq"] = json!(4);
        run["run"]["node"] = json!("again");
        run["run"]["template"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"again","type":"approval","next":{"approved":"end"}}));
    });
    let service = serve(gate());
    let (view, cx) = open(cx);
    let told = Rc::new(RefCell::new(0));
    let seen = told.clone();
    let _watch = cx.update(|_, cx| {
        cx.subscribe(
            &view,
            move |_, _: &crate::features::workflows::Happened, _| {
                *seen.borrow_mut() += 1;
            },
        )
    });
    service.borrow_mut().run = next;
    click(cx, "approved");
    settle(cx);
    assert_eq!(*told.borrow(), 0);
}

/// "New workflow" says how the engine of this computer is, and offers what
/// helps.
#[cfg(unix)]
#[gpui_kit::test]
fn a_new_workflow_says_how_the_engine_is(cx: &mut TestAppContext) {
    use crate::platform::workflows::Engine;
    let _asked = serve_new(template(), Ok(created()));
    fake::set_engine(Engine::Ready("0.0.1-abc".into()));
    let (view, cx) = filled(cx);
    let shown = |cx: &mut VisualTestContext, engine: Engine, want: &[&'static str]| {
        fake::set_engine(engine);
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.engine = Default::default();
                v.check_engine(cx);
            })
        });
        settle(cx);
        for id in [
            "engine-ready",
            "engine-starting",
            "engine-trouble",
            "engine-sign-in",
            "engine-again",
        ] {
            assert_eq!(cx.debug_bounds(id).is_some(), want.contains(&id), "{id}");
        }
    };
    assert!(cx.debug_bounds("engine-ready").is_some(), "asked unasked");
    shown(cx, Engine::Starting, &["engine-starting"]);
    shown(cx, Engine::Older, &["engine-trouble", "engine-again"]);
    let out = Engine::SignedOut(String::new());
    shown(
        cx,
        out,
        &["engine-trouble", "engine-sign-in", "engine-again"],
    );
    shown(cx, Engine::Away, &[]);
    // Fixed: pressing "Check again" is enough to see it.
    shown(cx, Engine::Older, &["engine-trouble", "engine-again"]);
    fake::set_engine(Engine::Ready("0.0.1-def".into()));
    click(cx, "engine-again");
    settle(cx);
    assert!(cx.debug_bounds("engine-ready").is_some());
    // It has to be started first: said until it answers.
    let seen = Rc::new(RefCell::new(Vec::new()));
    let states = seen.clone();
    cx.update(|_, cx| {
        cx.observe(&view, move |view, cx| {
            states.borrow_mut().push(view.read(cx).engine_state());
        })
        .detach();
        fake::sleep();
        view.update(cx, |v, cx| {
            v.engine = Default::default();
            v.check_engine(cx);
        })
    });
    settle(cx);
    let seen = seen.borrow().clone();
    let first = seen.iter().position(|s| *s == Some(Engine::Starting));
    assert!(first.is_some(), "{seen:?}");
    assert!(
        matches!(seen.last(), Some(Some(Engine::Ready(_)))),
        "{seen:?}"
    );
    // A run has its own state to show.
    click(cx, "start-ready");
    settle(cx);
    assert!(cx.debug_bounds("engine-ready").is_none());
}
