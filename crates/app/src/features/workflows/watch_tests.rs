// A machine that watches its runs: what a note asks for, and what is asked
// without one. A scripted service stands for the machine.
use super::{Error, Page, WorkflowsView, json};
use crate::features::workflows::{Held, Host, Show};
use crate::platform::workflows::{Note, Target, fake, subscribe};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px, size,
};
use serde_json::Value;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Service {
    run: Value,
    /// Methods asked for since the last look.
    calls: Vec<String>,
    /// Said by itself while the next run is being read.
    meanwhile: Vec<Note>,
    /// Every change also says this, before and after it is made.
    chatty: bool,
}

fn changed() -> Note {
    Note::Changed {
        run: "a".into(),
        activity: false,
    }
}

fn busy() -> Note {
    Note::Changed {
        run: "a".into(),
        activity: true,
    }
}

/// A Planning run that waits for an answer.
fn planning() -> Value {
    json!({"id":"a","seq":3,"attempts":{},"artifacts":{},"nextTurns":1,
        "estimate":{"turns":2,"parallel":1},"questions":["Why?"],
        "run":{"goal":"Goal a","status":"waiting_approval","node":"gate",
            "template":{"name":"planning","entry":"gate","planning":true,
                "limits":{"maxAttemptsPerNode":3},"nodes":[
                {"id":"gate","type":"agent","next":{"success":"end"}},{"id":"end"}]},
            "repository":{"root":"/srv/sirius","head":"a","branch":"topic"}}})
}

fn answer(service: &mut Service, method: &str, params: &Value) -> Result<Value, Error> {
    service.calls.push(method.into());
    Ok(match method {
        // An engine with neither kind of run, asked that once.
        "implementation.diff" | "optimization.diff" => {
            return Err(Error::Service("unknown method".into()));
        }
        "runs.list" => json!([{"id":"a","goal":"Goal a","status":"running"}]),
        "runs.get" => {
            for note in std::mem::take(&mut service.meanwhile) {
                fake::note("me@zeno", note);
            }
            service.run.clone()
        }
        "runs.events" => {
            let after = params["after"].as_u64().unwrap();
            let events = (after + 1..=service.run["seq"].as_u64().unwrap())
                .map(|seq| json!({"seq":seq,"kind":"success"}));
            Value::Array(events.collect())
        }
        "answers.submit" | "runs.continue" => {
            if service.chatty {
                fake::note("me@zeno", changed());
                fake::note("me@zeno", busy());
            }
            if method == "answers.submit" {
                service.run["seq"] = json!(4);
                service.run["run"]["status"] = json!("running");
                service.run.as_object_mut().unwrap().remove("questions");
            }
            service.run.clone()
        }
        _ => return Err(Error::Invalid),
    })
}

fn machine() -> Rc<RefCell<Service>> {
    let service = Rc::new(RefCell::new(Service {
        run: planning(),
        ..Default::default()
    }));
    let shared = service.clone();
    fake::set_at("me@zeno", move |method, params| {
        answer(&mut shared.borrow_mut(), method, params)
    });
    service
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

/// Seconds with the view on screen.
fn wait(cx: &mut VisualTestContext, seconds: u32) {
    for _ in 0..seconds {
        cx.executor().advance_clock(Duration::from_secs(1));
        draw(cx);
    }
}

fn say(cx: &mut VisualTestContext, note: Note) {
    fake::note("me@zeno", note);
    draw(cx);
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    bound: Option<&str>,
    resume: bool,
) -> (Entity<WorkflowsView>, &'a mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let bound = bound.map(str::to_owned);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let host = Host::machine("ssh://me@zeno");
        WorkflowsView::session(host, "/srv/sirius".into(), bound, resume, window, cx)
    });
    cx.simulate_resize(size(px(1200.), px(1400.)));
    wait(cx, 3);
    (view, cx)
}

fn take(service: &Rc<RefCell<Service>>) -> Vec<String> {
    std::mem::take(&mut service.borrow_mut().calls)
}

/// The machine starts watching and the view catches up.
fn watching(service: &Rc<RefCell<Service>>, cx: &mut VisualTestContext) {
    say(cx, Note::Watching);
    take(service);
}

fn count(calls: &[String], method: &str) -> usize {
    calls.iter().filter(|m| *m == method).count()
}

#[gpui_kit::test]
fn watched_a_run_is_asked_when_told_and_every_twenty_seconds(cx: &mut TestAppContext) {
    let service = machine();
    let (_, cx) = open(cx, Some("a"), false);
    take(&service);
    // What was read before the watch may be behind.
    say(cx, Note::Watching);
    assert_eq!(take(&service), ["runs.get", "runs.events"]);
    wait(cx, 19);
    assert_eq!(take(&service), [""; 0]);
    wait(cx, 1);
    assert_eq!(take(&service), ["runs.get", "runs.events"]);
    say(cx, changed());
    assert_eq!(take(&service), ["runs.get", "runs.events"]);
    // Another run's note is another tab's.
    say(
        cx,
        Note::Changed {
            run: "b".into(),
            activity: false,
        },
    );
    assert_eq!(take(&service), [""; 0]);
    // Activity changes only what the run itself says.
    say(cx, busy());
    assert_eq!(take(&service), ["runs.get"]);
    // Not watched any more: asked every second again.
    say(cx, Note::Ended);
    take(&service);
    wait(cx, 2);
    assert_eq!(count(&take(&service), "runs.get"), 2);
}

/// An optimization's tab shows what the runs building for it do.
#[gpui_kit::test]
fn a_run_reads_when_one_that_builds_for_it_changes(cx: &mut TestAppContext) {
    let service = machine();
    service.borrow_mut().run["optimization"] = json!({"status":"running","stage":"build",
        "proposals":[],"changes":[{"id":"p0","run":"first"}],"current":{"id":"p1","run":"built"}});
    let (_, cx) = open(cx, Some("a"), false);
    watching(&service, cx);
    for (run, activity, reads) in [
        ("built", false, 1),
        ("first", false, 1),
        ("built", true, 0),
        ("other", false, 0),
    ] {
        let run = run.into();
        say(cx, Note::Changed { run, activity });
        assert_eq!(count(&take(&service), "runs.get"), reads);
    }
}

#[gpui_kit::test]
fn a_note_that_the_run_moved_on_brings_its_new_events(cx: &mut TestAppContext) {
    let service = machine();
    let (view, cx) = open(cx, Some("a"), false);
    watching(&service, cx);
    service.borrow_mut().run["seq"] = json!(5);
    say(cx, busy());
    assert_eq!(take(&service), ["runs.get", "runs.events"]);
    view.read_with(cx, |v, _| {
        let (run, events) = v.page.as_ref().unwrap().detail.as_ref().unwrap();
        assert_eq!((run.seq, events.len()), (5, 5));
    });
}

#[gpui_kit::test]
fn notes_during_a_read_cause_exactly_one_more(cx: &mut TestAppContext) {
    let service = machine();
    let (_, cx) = open(cx, Some("a"), false);
    watching(&service, cx);
    service.borrow_mut().meanwhile = vec![changed(), busy(), changed()];
    say(cx, changed());
    assert_eq!(count(&take(&service), "runs.get"), 2);
}

#[gpui_kit::test]
fn a_list_of_runs_is_read_for_any_runs_change(cx: &mut TestAppContext) {
    let service = machine();
    let (_, cx) = open(cx, None, true);
    watching(&service, cx);
    say(
        cx,
        Note::Changed {
            run: "b".into(),
            activity: false,
        },
    );
    assert_eq!(count(&take(&service), "runs.list"), 1);
    // A list says nothing of activity.
    say(cx, busy());
    assert_eq!(take(&service), [""; 0]);
}

/// A pane that may leave its view out, as a tab that is not on screen is.
struct Pane {
    view: Entity<WorkflowsView>,
    shown: bool,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.shown.then(|| self.view.clone()))
    }
}

/// What an agent does says nothing of the rest of the screen, which is still
/// asked for now and then.
#[gpui_kit::test]
fn a_busy_agent_does_not_put_off_the_check(cx: &mut TestAppContext) {
    let service = machine();
    let (_, cx) = open(cx, Some("a"), false);
    watching(&service, cx);
    for _ in 0..21 {
        say(cx, busy());
        wait(cx, 1);
    }
    let calls = take(&service);
    assert_eq!(count(&calls, "runs.events"), 1, "{calls:?}");
}

/// A watch that was on already says nothing to a view opened later.
#[gpui_kit::test]
fn a_new_view_of_a_watched_machine_reads_at_once(cx: &mut TestAppContext) {
    let service = machine();
    cx.update(gpui_kit::init);
    let make = |window: &mut Window, cx: &mut gpui_kit::App| {
        let host = Host::machine("ssh://me@zeno");
        let bound = Some("a".into());
        cx.new(|cx| WorkflowsView::session(host, "/srv/sirius".into(), bound, false, window, cx))
    };
    let (pane, cx) = cx.add_window_view(|window, cx| Pane {
        view: make(window, cx),
        shown: true,
    });
    wait(cx, 3);
    watching(&service, cx);
    let second = cx.update(|window, cx| {
        let second = make(window, cx);
        pane.update(cx, |pane, cx| {
            pane.view = second.clone();
            cx.notify();
        });
        second
    });
    draw(cx);
    wait(cx, 1);
    assert!(second.read_with(cx, |v, _| v.page.is_some()));
}

#[gpui_kit::test]
fn a_view_nobody_sees_reads_a_note_once_it_is_seen(cx: &mut TestAppContext) {
    let service = machine();
    cx.update(gpui_kit::init);
    let (pane, cx) = cx.add_window_view(|window, cx| {
        let host = Host::machine("ssh://me@zeno");
        let view = cx.new(|cx| {
            let bound = Some("a".into());
            WorkflowsView::session(host, "/srv/sirius".into(), bound, false, window, cx)
        });
        Pane { view, shown: true }
    });
    wait(cx, 3);
    watching(&service, cx);
    let show = |shown: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                pane.shown = shown;
                cx.notify();
            })
        });
    };
    show(false, cx);
    wait(cx, 3);
    take(&service);
    say(cx, changed());
    assert_eq!(take(&service), [""; 0]);
    show(true, cx);
    wait(cx, 2);
    assert_eq!(count(&take(&service), "runs.get"), 1);
}

#[gpui_kit::test]
fn answers_typed_and_sent_are_the_same_under_notes(cx: &mut TestAppContext) {
    let service = machine();
    let (view, cx) = open(cx, Some("a"), false);
    watching(&service, cx);
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let field = v.planning.fields[0].0.clone();
            field.update(cx, |s, cx| s.set_value("Because".to_owned(), window, cx));
            cx.notify();
        })
    });
    for _ in 0..3 {
        say(cx, changed());
        say(cx, busy());
    }
    view.read_with(cx, |v, cx| {
        assert_eq!(v.planning.fields[0].0.read(cx).value().as_ref(), "Because");
    });
    service.borrow_mut().chatty = true;
    take(&service);
    let at = cx.debug_bounds("answers.submit").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    say(cx, changed());
    wait(cx, 25);
    let calls = take(&service);
    // Sent once, and continued by itself once.
    assert_eq!(count(&calls, "answers.submit"), 1);
    assert_eq!(count(&calls, "runs.continue"), 1);
}

/// On a real machine: whether it watches and, while a run changes there, the
/// time from a note to the new state held by the client. It only reads. Run by
/// hand:
///
/// ```text
/// GENTLE_WORKFLOWS_MEASURE_MACHINE=ssh://[user@]host[:port] \
/// GENTLE_WORKFLOWS_MEASURE_RUN=<run id> \
/// cargo test --locked -p gentle-shell-gpui --bin gentle-shell-gpui -- \
///     measure_a_note --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement of a real machine, run by hand"]
fn measure_a_note() {
    let var = |name: &str| std::env::var(name).ok();
    let (Some(machine), Some(run)) = (
        var("GENTLE_WORKFLOWS_MEASURE_MACHINE"),
        var("GENTLE_WORKFLOWS_MEASURE_RUN"),
    ) else {
        println!("Set GENTLE_WORKFLOWS_MEASURE_MACHINE and GENTLE_WORKFLOWS_MEASURE_RUN.");
        return;
    };
    fake::reach_for_real();
    let target = Target::machine(&machine).expect("an ssh:// machine address");
    let notes = subscribe(&target).expect("another machine");
    // Each note is stamped as it arrives, also while a read is under way.
    let (stamp, stamped) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(note) = notes.recv_blocking() {
            if stamp.send((Instant::now(), note)).is_err() {
                break;
            }
        }
    });
    let read = |held: Held, activity: bool| {
        let show = Show {
            choice: None,
            selected: Some(run.clone()),
            attach_default: false,
            lists: false,
            starts: false,
        };
        let page = match activity {
            true => Page::activity(&target, held),
            false => Page::load(&target, show, held, Instant::now()),
        };
        page.unwrap_or_else(|error| panic!("the read failed: {error:?}"))
    };
    let mut page = read(Held::default(), false);
    let Ok((_, Note::Watching)) = stamped.recv_timeout(Duration::from_secs(10)) else {
        println!("watch: off (the machine's bridge offers none, or refused it)");
        return;
    };
    println!("watch: on. Waiting up to ten minutes for the run to change.");
    page = read(page.held(), false);
    let mut times: Vec<Duration> = Vec::new();
    let end = Instant::now() + Duration::from_secs(600);
    while times.len() < 10
        && let Ok((since, note)) =
            stamped.recv_timeout(end.saturating_duration_since(Instant::now()))
    {
        let mut activity = match note {
            Note::Changed { run: of, activity } if of == run => activity,
            Note::Ended => break,
            _ => continue,
        };
        // Notes already waiting are answered by the same read, as in the app.
        while let Ok((_, Note::Changed { run: of, activity: a })) = stamped.try_recv() {
            activity &= of != run || a;
        }
        page = read(page.held(), activity);
        let took = since.elapsed();
        let seq = page.detail.as_ref().map(|(s, _)| s.seq);
        let kind = if activity { "activity" } else { "state" };
        println!("{kind} note to new state: {took:?} (seq {seq:?})");
        times.push(took);
    }
    times.sort();
    match times.get(times.len() / 2) {
        Some(median) => println!("median of {}: {median:?}", times.len()),
        None => println!("no note about the run"),
    }
}
