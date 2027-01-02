//! The Project panel after comparing its screens with the original's: its
//! width, tabs that never cut a name, a view's menu, file sizes and
//! previews, a canvas in its view, a page under what covers it, and a
//! thread line's card beside its line.

use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drawn, next_of, projects_hello, serve_list, summary, thread, view,
    window,
};
use crate::features::projects;
use gentle_core::projects::model::{ProjectFile, View, ViewArtifact};
use gpui_kit::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};
use pi_rpc::remote::relay::projects::{ArtifactView, ProjectView, RunView, project_answer};
use pi_rpc::remote::{Connection, relay as wire};
use serde_json::{Value, json};

use super::super::Workspace;
use super::projects::tests::sel;

fn local(path: &str) -> ProjectFile {
    ProjectFile {
        machine: "local".into(),
        path: path.into(),
    }
}

fn artifact(path: &str, kind: &str, version: &str) -> ArtifactView {
    ArtifactView {
        id: path.into(),
        machine: "local".into(),
        name: path.rsplit('/').next().unwrap().into(),
        kind: kind.into(),
        added: projects::now_ms() - 60_000,
        version: Some(version.into()),
        ..Default::default()
    }
}

/// Project `p1` as `shown` says it in a window `width` px wide, its panel
/// open; the server's end.
fn opened_at(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    shown: ProjectView,
    width: f32,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    opened_scaled(cx, scratch, shown, width, 1.)
}

/// [`opened_at`] at interface size `scale`.
fn opened_scaled(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    shown: ProjectView,
    width: f32,
    scale: f32,
) -> (Entity<Workspace>, VisualTestContext, Connection) {
    let (workspace, mut cx) = window(cx, scratch, width, scale);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[shown],
    );
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    (workspace, cx, relay)
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    cx.debug_bounds(sel(selector.into()))
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

fn show_view(cx: &mut VisualTestContext, view: &str) {
    cx.update(|_, cx| projects::change_own(cx, |own| own.show_view("p1", view)));
    redraw_until(cx, |_| true);
}

fn custom(id: &str, name: &str, thing: Option<&str>) -> View {
    View {
        id: id.into(),
        name: Some(name.into()),
        artifact: thing.map(|thing| ViewArtifact {
            thing: thing.into(),
            name: thing.rsplit('/').next().unwrap().into(),
        }),
    }
}

/// The person's own width for the right sidebar.
fn set_own_width(workspace: &Entity<Workspace>, width: f32, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        workspace.update(cx, |ws, cx| {
            ws.files_sidebar_width = width;
            cx.notify();
        })
    });
    redraw_until(cx, |_| true);
    redraw_until(cx, |_| true);
}

/// 1: where there is room the panel takes about a third of the window, as
/// the original's does; a width the person chose wins.
#[gpui_kit::test]
fn the_panel_takes_a_third_of_the_window_unless_the_person_chose(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-width");
    let (workspace, mut cx, _relay) = opened_at(cx, &scratch, view("p1", "o1", vec![]), 1280.);
    redraw_until(&mut cx, |_| true);
    let wide = bounds(&mut cx, "project-panel").size.width;
    assert!(
        wide > px(380.) && wide < px(440.),
        "about a third of 1280: {wide:?}"
    );
    set_own_width(&workspace, 300., &mut cx);
    let own = bounds(&mut cx, "project-panel").size.width;
    assert!(own < px(310.), "the person's width: {own:?}");
}

fn px(n: f32) -> Pixels {
    gpui_kit::px(n)
}

/// 1: at the narrowest width no tab is cut: they go by whole names, the
/// chosen one in sight, and the others are reached with the arrows.
#[gpui_kit::test]
fn tabs_go_by_whole_names_at_the_narrowest(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-tabs");
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![
        custom("v1", "Budget board", None),
        custom("v2", "Launch checklist", None),
        custom("v3", "Landing page", None),
    ];
    let (workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    set_own_width(
        &workspace,
        gentle_core::workspaces::SIDEBAR_MIN_WIDTH,
        &mut cx,
    );
    show_view(&mut cx, "v3");
    redraw_until(&mut cx, |_| true);
    let whole = |cx: &mut VisualTestContext| {
        let row = bounds(cx, "project-tabs");
        let mut seen = Vec::new();
        for tab in ["threads", "context", "machines", "v1", "v2", "v3"] {
            let Some(at) = cx.debug_bounds(sel(format!("project-tab-{tab}"))) else {
                continue;
            };
            let inside = at.left() >= row.left() - px(0.5) && at.right() <= row.right() + px(0.5);
            let outside = at.right() <= row.left() + px(0.5) || at.left() >= row.right() - px(0.5);
            assert!(inside || outside, "{tab} is cut: {at:?} in {row:?}");
            if inside {
                seen.push(tab);
            }
        }
        seen
    };
    let seen = whole(&mut cx);
    assert!(seen.contains(&"v3"), "the chosen one: {seen:?}");
    assert!(!seen.contains(&"threads"), "{seen:?}");
    for _ in 0..6 {
        if !drawn(&mut cx, "project-tabs-back") {
            break;
        }
        click(&mut cx, "project-tabs-back");
        redraw_until(&mut cx, |_| true);
        whole(&mut cx);
    }
    assert!(whole(&mut cx).contains(&"threads"), "back to the first");
    assert!(drawn(&mut cx, "project-tabs-next"));
}

/// 2: a view's Pin artifact, Rename and Remove are in its ⋯ menu.
#[gpui_kit::test]
fn a_view_s_acts_are_in_its_menu(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-menu");
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![custom("v1", "Budget", None)];
    let (_workspace, mut cx, relay) = opened_at(cx, &scratch, shown, 1280.);
    show_view(&mut cx, "v1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-v1-menu"));
    assert!(!drawn(&mut cx, "project-view-v1-rename"));
    assert!(!drawn(&mut cx, "project-view-v1-remove"));
    assert!(!drawn(&mut cx, "project-view-v1-pick"));
    click(&mut cx, "project-view-v1-menu");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-v1-rename"));
    assert!(drawn(&mut cx, "project-view-v1-pick"));
    cx.simulate_keystrokes("escape");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-view-v1-rename"));
    click(&mut cx, "project-view-v1-menu");
    click(&mut cx, "project-view-v1-remove");
    assert_eq!(
        next_of(&mut cx, &relay, "project_edit")["edit"],
        json!({"do": "remove_view", "view": "v1"})
    );
}

/// A small picture file.
fn picture(path: &std::path::Path) {
    image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 80, 120, 255]))
        .save(path)
        .unwrap();
}

fn label(id: &str, cx: &mut VisualTestContext) -> String {
    let named = format!("\"{id}\"");
    super::super::command_center::tests::nodes(id, cx)
        .into_iter()
        .find(|node| {
            node["element_id"]
                .as_str()
                .is_some_and(|e| e.contains(&named))
        })
        .map(|node| {
            node["aria"]["label"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .unwrap_or_default()
}

/// Waits, in real time, for what a background task draws.
fn wait_for(cx: &mut VisualTestContext, what: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..200 {
        redraw_until(cx, |_| true);
        if what(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never drawn");
}

/// 3: each file with its size beside its kind, a picture of an image file
/// of this computer (one elsewhere keeps its icon), and a search once there
/// are more than a few.
#[gpui_kit::test]
fn files_have_sizes_pictures_and_a_search(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-files");
    let notes = scratch.0.join("notes.md");
    std::fs::write(&notes, "abcd").unwrap();
    let pic = scratch.0.join("shot.png");
    picture(&pic);
    let mut shown = view("p1", "o1", vec![]);
    shown.record.files = vec![
        local(&notes.to_string_lossy()),
        local(&pic.to_string_lossy()),
        ProjectFile {
            machine: "ssh://me@box".into(),
            path: "/far/away.png".into(),
        },
    ];
    let (_workspace, mut cx, relay) = opened_at(cx, &scratch, shown.clone(), 1280.);
    click(&mut cx, "project-tab-context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-file-2"));
    assert!(!drawn(&mut cx, "project-files-search"), "a few: no search");
    // The rows by name: away.png, notes.md, shot.png.
    click(&mut cx, "project-files-sort-name");
    wait_for(&mut cx, |cx| {
        label("project-file-1", cx).contains("MD · 4 bytes")
    });
    wait_for(&mut cx, |cx| drawn(cx, "project-file-2-picture"));
    assert!(
        !drawn(&mut cx, "project-file-0-picture"),
        "elsewhere: its icon"
    );
    // More than a few: a search.
    let mut more = shown;
    more.revision = 2;
    for n in 0..6 {
        let path = scratch.0.join(format!("extra-{n}.txt"));
        std::fs::write(&path, "x").unwrap();
        more.record.files.push(local(&path.to_string_lossy()));
    }
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &more))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-files-search"));
    click(&mut cx, "project-files-search");
    cx.simulate_input("shot");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-file-1"));
    assert!(label("project-file-0", &mut cx).contains("shot.png"));
}

/// 3: a thread's pictures under its row, and a picture of a canvas in the
/// artifacts strip.
#[gpui_kit::test]
fn pictures_under_a_thread_and_in_the_strip(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-pictures");
    let pic = scratch.0.join("chart.png");
    picture(&pic);
    let board = scratch.0.join("plan.canvas");
    std::fs::write(&board, BOARD).unwrap();
    let board = board.to_string_lossy().into_owned();
    let made = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    let mut shown = view("p1", "o1", vec![made]);
    shown.record.outputs.insert(
        "t1".into(),
        gentle_core::projects::model::Output {
            status: None,
            files: vec![local(&pic.to_string_lossy()), local("/w/notes.md")],
            pulls: vec![],
        },
    );
    shown.artifacts = vec![artifact(&board, "board", "1")];
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    // Newest first, as the rules list a thread's files.
    wait_for(&mut cx, |cx| drawn(cx, "project-thread-t1-file-1-picture"));
    assert!(drawn(&mut cx, "project-thread-t1-file-0"), "the other one");
    assert!(!drawn(&mut cx, "project-thread-t1-file-0-picture"));
    wait_for(&mut cx, |cx| drawn(cx, "project-artifact-0-picture"));
}

const BOARD: &str = r#"{"nodes":[{"id":"a","type":"text","text":"Plan","x":0,"y":0,"width":200,"height":80},{"id":"b","type":"text","text":"Ship","x":300,"y":0,"width":200,"height":80}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#;

/// 5: a canvas shows in its view at once, read only, with "Open in a tab".
#[gpui_kit::test]
fn a_canvas_shows_in_its_view_at_once(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-canvas");
    let board = scratch.0.join("plan.canvas");
    std::fs::write(&board, BOARD).unwrap();
    let board = board.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![custom("v1", "Plan", Some(&board))];
    shown.artifacts = vec![artifact(&board, "board", "1")];
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    show_view(&mut cx, "v1");
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-canvas"));
    assert!(drawn(&mut cx, "project-view-v1-open"));
}

/// 4: the instructions' hint wraps in a narrow panel, never cut.
#[gpui_kit::test]
fn the_instructions_hint_wraps(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-hint");
    let (workspace, mut cx, _relay) = opened_at(cx, &scratch, view("p1", "o1", vec![]), 1280.);
    set_own_width(
        &workspace,
        gentle_core::workspaces::SIDEBAR_MIN_WIDTH,
        &mut cx,
    );
    // Reached with the arrow, if it isn't in sight.
    while !drawn(&mut cx, "project-tab-context") {
        click(&mut cx, "project-tabs-next");
    }
    click(&mut cx, "project-tab-context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-instructions-hint"));
    let field = bounds(&mut cx, "project-instructions");
    let hint = bounds(&mut cx, "project-instructions-hint");
    assert!(hint.right() <= field.right(), "{hint:?} in {field:?}");
    assert!(
        hint.size.height > px(24.),
        "on more than one line: {hint:?}"
    );
}

/// The page running in view `view`.
fn running_page(
    workspace: &Entity<Workspace>,
    view: &str,
    cx: &mut VisualTestContext,
) -> Entity<crate::features::browser::WebSurface> {
    cx.update(|_, cx| {
        let panel = workspace
            .read(cx)
            .projects_dock
            .panel
            .as_ref()
            .unwrap()
            .0
            .clone();
        panel.read(cx).running_page(view).expect("a page runs")
    })
}

/// 6: a running page hides under a screen and under the panel's own menus,
/// as the app's other web views do.
#[gpui_kit::test]
fn a_running_page_hides_under_what_covers_it(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-page");
    let page = scratch.0.join("board.html");
    std::fs::write(&page, "<p>Budget</p>").unwrap();
    let page = page.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![custom("v1", "Budget", Some(&page))];
    shown.artifacts = vec![artifact(&page, "widget", "7")];
    let (workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    show_view(&mut cx, "v1");
    click(&mut cx, "project-view-v1-open");
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-page"));
    let surface = running_page(&workspace, "v1", &mut cx);
    assert!(!surface.read_with(&cx, |s, _| s.is_covered()));
    click(&mut cx, "project-view-v1-menu");
    redraw_until(&mut cx, |_| true);
    assert!(
        surface.read_with(&cx, |s, _| s.is_covered()),
        "under its menu"
    );
    cx.simulate_keystrokes("escape");
    redraw_until(&mut cx, |_| true);
    assert!(!surface.read_with(&cx, |s, _| s.is_covered()));
    cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.open_settings(window, cx)));
    redraw_until(&mut cx, |_| true);
    assert!(
        surface.read_with(&cx, |s, _| s.is_covered()),
        "under a screen"
    );
}

/// The orchestrator's conversation hears `events`.
fn hear(workspace: &Entity<Workspace>, events: Vec<Value>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let agent = workspace
            .read(cx)
            .panes
            .values()
            .find_map(|pane| {
                let agent = pane.session.as_ref()?;
                (agent.read(cx).served() == Some("o1")).then(|| agent.clone())
            })
            .expect("the orchestrator's tab");
        agent.update(cx, |agent, cx| {
            agent.handle_batch(
                events
                    .into_iter()
                    .map(pi_rpc::Incoming::Event)
                    .collect::<Vec<_>>(),
                window,
                cx,
            )
        });
    });
    redraw_until(cx, |_| true);
}

fn delivered(kind: &str, from: &str, session: &str, text: &str) -> Value {
    json!({"type": "message_end", "message": {
        "role": "custom", "customType": "gentle-projects", "content": text, "display": true,
        "details": {"kind": kind, "from": from, "session": session}}})
}

/// An orchestrator's chat whose project has thread `t1` named Alpha.
fn chat(cx: &mut TestAppContext, scratch: &Scratch) -> (Entity<Workspace>, VisualTestContext) {
    let mut alpha = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    alpha.name = "Alpha".into();
    let (workspace, mut cx, relay) = opened_at(cx, scratch, view("p1", "o1", vec![alpha]), 1280.);
    relay.send(&wire::sessions(&[])).unwrap();
    redraw_until(&mut cx, |_| true);
    (workspace, cx)
}

/// 8: a `heard` followed by its report draws nothing: one line, at the
/// report.
#[gpui_kit::test]
fn a_heard_before_its_report_draws_nothing(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-heard");
    let (workspace, mut cx) = chat(cx, &scratch);
    hear(
        &workspace,
        vec![
            delivered(
                "heard",
                "Projects",
                "t1",
                "Thread Alpha ran without you asking.",
            ),
            delivered("report", "Alpha", "t1", "Alpha is done"),
        ],
        &mut cx,
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-line-t1"));
    let lines = super::super::command_center::tests::nodes("project-line-t1", &mut cx);
    assert_eq!(lines.len(), 1, "one line: {lines:?}");
}

/// 8: the person's answer, delivered, is drawn as theirs, not as a line.
#[gpui_kit::test]
fn an_answer_delivery_is_the_person_s(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-answer");
    let (workspace, mut cx) = chat(cx, &scratch);
    hear(
        &workspace,
        vec![delivered("answer", "Alpha", "t1", "Ship the index")],
        &mut cx,
    );
    let answered =
        |cx: &mut VisualTestContext| (0..6).any(|ix| drawn(cx, &format!("project-answer-{ix}")));
    redraw_until(&mut cx, |cx| answered(cx) || drawn(cx, "project-line-t1"));
    assert!(answered(&mut cx), "the person's bubble");
    assert!(!drawn(&mut cx, "project-line-t1"));
}

/// 7: a line's card stands under or over its line, not at the pointer,
/// both on hover and on keyboard focus.
#[gpui_kit::test]
fn a_line_s_card_stands_beside_its_line(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-card");
    let (workspace, mut cx) = chat(cx, &scratch);
    hear(
        &workspace,
        vec![delivered("report", "Alpha", "t1", "Alpha is done")],
        &mut cx,
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-line-t1"));
    let line = bounds(&mut cx, "project-line-t1");
    let beside = |cx: &mut VisualTestContext| {
        let card = bounds(cx, "project-thread-card");
        assert!(
            card.top() >= line.bottom() - px(0.5) || card.bottom() <= line.top() + px(0.5),
            "{card:?} beside {line:?}"
        );
        assert!(
            (card.left() - line.left()).abs() < px(24.),
            "{card:?} at {line:?}"
        );
    };
    cx.simulate_mouse_move(
        gpui_kit::point(line.right() - px(4.), line.center().y),
        None,
        Modifiers::none(),
    );
    cx.executor().advance_clock(Duration::from_millis(600));
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-card"));
    beside(&mut cx);
    cx.simulate_mouse_move(gpui_kit::point(px(2.), px(2.)), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(600));
    redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-card"));
    // By keyboard: the line takes the focus and shows its card.
    for _ in 0..80 {
        cx.simulate_keystrokes("shift-tab");
        redraw_until(&mut cx, |_| true);
        if drawn(&mut cx, "project-thread-card") {
            break;
        }
    }
    assert!(drawn(&mut cx, "project-thread-card"), "shown on focus");
    beside(&mut cx);
}

/// 8: + shows the new view once the project has it.
#[gpui_kit::test]
fn the_new_view_shows_after_plus(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-plus");
    let shown = view("p1", "o1", vec![]);
    let (_workspace, mut cx, relay) = opened_at(cx, &scratch, shown.clone(), 1280.);
    click(&mut cx, "project-view-add");
    let add = next_of(&mut cx, &relay, "project_edit");
    relay
        .send(&json!({"type": "project_edited", "id": add["id"], "revision": 2}))
        .unwrap();
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    let mut added = shown;
    added.revision = 2;
    added.views = vec![View {
        id: "n3w".into(),
        name: None,
        artifact: None,
    }];
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &added))
        .unwrap();
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-n3w"));
    let tab = label("project-tab-n3w", &mut cx);
    assert!(!tab.is_empty());
    let selected = super::super::command_center::tests::nodes("project-tab-n3w", &mut cx);
    assert!(
        selected.iter().any(|n| n["aria"]["selected"] == true),
        "{selected:?}"
    );
}

/// 1: in the narrowest panel a file keeps room for its name: its time goes
/// under it, beside its kind and size.
#[gpui_kit::test]
fn a_file_keeps_its_name_in_a_narrow_panel(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-narrow-file");
    let notes = scratch.0.join("release-notes.md");
    std::fs::write(&notes, "abcd").unwrap();
    let notes = notes.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.record.files = vec![local(&notes)];
    shown.artifacts = vec![artifact(&notes, "document", "1")];
    let (workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    set_own_width(
        &workspace,
        gentle_core::workspaces::SIDEBAR_MIN_WIDTH,
        &mut cx,
    );
    while !drawn(&mut cx, "project-tab-context") {
        click(&mut cx, "project-tabs-next");
    }
    click(&mut cx, "project-tab-context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-file-0-name"));
    redraw_until(&mut cx, |_| true);
    let name = bounds(&mut cx, "project-file-0-name");
    assert!(name.size.width >= px(60.), "room for the name: {name:?}");
    assert!(label("project-file-0", &mut cx).contains("release-notes.md"));
}

/// 1: a canvas in its view shrinks to the panel's width, whole, at every
/// width, at interface size `scale`.
fn canvas_fits_at(cx: &mut TestAppContext, scale: f32) {
    let scratch = Scratch::new(&format!("fit-canvas-size-{}", (scale * 100.) as u32));
    let board = scratch.0.join("plan.canvas");
    std::fs::write(&board, BOARD).unwrap();
    let board = board.to_string_lossy().into_owned();
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![custom("v1", "Plan", Some(&board))];
    shown.artifacts = vec![artifact(&board, "board", "1")];
    let (workspace, mut cx, _relay) = opened_scaled(cx, &scratch, shown, 1280., scale);
    for width in [gentle_core::workspaces::SIDEBAR_MIN_WIDTH, 320., 480.] {
        set_own_width(&workspace, width, &mut cx);
        show_view(&mut cx, "v1");
        wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-canvas"));
        redraw_until(&mut cx, |_| true);
        let panel = bounds(&mut cx, "project-view-v1");
        let canvas = bounds(&mut cx, "project-view-v1-canvas");
        assert!(
            canvas.left() >= panel.left() && canvas.right() <= panel.right() + px(0.5),
            "{scale} {width}: {canvas:?} in {panel:?}"
        );
        assert!(canvas.size.width > px(40.), "{scale} {width}: {canvas:?}");
    }
}

#[gpui_kit::test]
fn a_canvas_fits_the_panel_at_80(cx: &mut TestAppContext) {
    canvas_fits_at(cx, 0.8);
}

#[gpui_kit::test]
fn a_canvas_fits_the_panel_at_100(cx: &mut TestAppContext) {
    canvas_fits_at(cx, 1.);
}

#[gpui_kit::test]
fn a_canvas_fits_the_panel_at_150(cx: &mut TestAppContext) {
    canvas_fits_at(cx, 1.5);
}

/// 2: no tooltip over a menu it opened: the panel's ⋯ menus say what they
/// are until opened.
#[gpui_kit::test]
fn no_tooltip_stands_over_an_open_menu(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-tips");
    let mut shown = view("p1", "o1", vec![thread("t1", RunView::Idle, 5)]);
    shown.views = vec![custom("v1", "Budget", None)];
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    let tips = |cx: &mut VisualTestContext, at: &str, open: bool| {
        redraw_until(cx, |cx| drawn(cx, at));
        let middle = bounds(cx, at).center();
        if open {
            click(cx, at);
        }
        projects::tips_built_take();
        cx.simulate_mouse_move(middle, None, Modifiers::none());
        cx.simulate_mouse_move(
            middle + gpui_kit::point(px(1.), px(0.)),
            None,
            Modifiers::none(),
        );
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        redraw_until(cx, |_| true);
        projects::tips_built_take()
    };
    let label = |key: &str, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::shared::language::text(
                cx,
                match key {
                    "view" => "projects.view_menu",
                    _ => "projects.thread_menu",
                },
            )
        })
    };
    let thread = label("thread", &mut cx);
    assert!(
        tips(&mut cx, "project-thread-t1-menu", false).contains(&thread),
        "it says what it is"
    );
    assert!(
        !tips(&mut cx, "project-thread-t1-menu", true).contains(&thread),
        "not over its menu"
    );
    cx.simulate_keystrokes("escape");
    show_view(&mut cx, "v1");
    let view_tip = label("view", &mut cx);
    assert!(tips(&mut cx, "project-view-v1-menu", false).contains(&view_tip));
    assert!(!tips(&mut cx, "project-view-v1-menu", true).contains(&view_tip));
}

/// The newest picture read of `path`: its size in pixels.
fn picture_size(path: &str, cx: &mut VisualTestContext) -> Option<(i32, i32)> {
    cx.update(|_, cx| projects::preview_size(path, cx))
}

/// 3: a picture a thread changes is read again once the view says so, and
/// not before.
#[gpui_kit::test]
fn a_changed_picture_is_read_again(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-reread");
    let pic = scratch.0.join("chart.png");
    picture(&pic);
    let path = pic.to_string_lossy().into_owned();
    let output = |path: &str| gentle_core::projects::model::Output {
        status: None,
        files: vec![local(path)],
        pulls: vec![],
    };
    let now = projects::now_ms();
    let mut shown = view("p1", "o1", vec![thread("t1", RunView::Idle, now - 5000)]);
    shown.record.outputs.insert("t1".into(), output(&path));
    let (_workspace, mut cx, relay) = opened_at(cx, &scratch, shown.clone(), 1280.);
    wait_for(&mut cx, |cx| drawn(cx, "project-thread-t1-file-0-picture"));
    assert_eq!(picture_size(&path, &mut cx), Some((40, 30)));
    // The thread draws it anew.
    image::RgbaImage::from_pixel(80, 20, image::Rgba([1, 2, 3, 255]))
        .save(&pic)
        .unwrap();
    redraw_until(&mut cx, |_| true);
    std::thread::sleep(Duration::from_millis(100));
    redraw_until(&mut cx, |_| true);
    assert_eq!(picture_size(&path, &mut cx), Some((40, 30)), "no polling");
    let mut changed = shown;
    changed.revision = 2;
    changed.threads[0].last_activity = now;
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &changed))
        .unwrap();
    wait_for(&mut cx, |cx| picture_size(&path, cx) == Some((80, 20)));
}

/// 4: a view chosen before the panel first draws is in sight at once.
#[gpui_kit::test]
fn the_chosen_tab_is_in_sight_from_the_first_draw(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-first");
    let mut shown = view("p1", "o1", vec![]);
    shown.views = vec![
        custom("v1", "Budget board", None),
        custom("v2", "Launch checklist", None),
        custom("v3", "Landing page", None),
    ];
    let (workspace, mut cx) = window(cx, &scratch, 1280., 1.);
    let relay = attach(&mut cx, &projects_hello());
    serve_list(
        &mut cx,
        &relay,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[shown],
    );
    cx.update(|_, cx| {
        workspace.update(cx, |ws, cx| {
            ws.files_sidebar_width = gentle_core::workspaces::SIDEBAR_MIN_WIDTH;
            cx.notify();
        })
    });
    cx.update(|_, cx| projects::change_own(cx, |own| own.show_view("p1", "v3")));
    click(&mut cx, "project-row-p1");
    redraw_until(&mut cx, |cx| drawn(cx, "project-panel"));
    redraw_until(&mut cx, |_| true);
    let row = bounds(&mut cx, "project-tabs");
    let chosen = cx.debug_bounds(sel("project-tab-v3".into()));
    assert!(
        chosen.is_some_and(|at| at.left() >= row.left() && at.right() <= row.right() + px(0.5)),
        "{chosen:?} in {row:?}"
    );
}

/// 4: a thread line of a long name is cut inside the chat, never past it.
#[gpui_kit::test]
fn a_long_thread_line_stays_in_the_chat(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-long-line");
    let mut alpha = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    let long = "Alpha: make trail search faster on old phones with small screens and slow storage, and then some more words so it never fits";
    alpha.name = long.into();
    let (workspace, mut cx, relay) = opened_at(cx, &scratch, view("p1", "o1", vec![alpha]), 1024.);
    relay.send(&wire::sessions(&[])).unwrap();
    hear(
        &workspace,
        vec![delivered("report", long, "t1", "Alpha is done")],
        &mut cx,
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-line-t1"));
    let line = bounds(&mut cx, "project-line-t1");
    let panel = bounds(&mut cx, "project-panel");
    assert!(line.right() <= panel.left(), "{line:?} before {panel:?}");
}

/// A thread's row has its own line, also while it works, and never its
/// steps: those are on its card, as in the original.
#[gpui_kit::test]
fn a_row_says_the_thread_s_line_and_leaves_steps_to_its_card(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-row-steps");
    let now = projects::now_ms();
    let mut shown = view("p1", "o1", vec![thread("t1", RunView::Busy, now - 1000)]);
    shown.record.notes.insert(
        "t1".into(),
        gentle_core::projects::model::Note {
            line: "Measuring on the index".into(),
            at: now,
        },
    );
    shown.record.plans.insert(
        "t1".into(),
        gentle_core::projects::model::Plan {
            steps: vec!["Read the index".into(), "Ship it".into()],
            done: 1,
        },
    );
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1"));
    let rows: Vec<String> =
        super::super::command_center::tests::nodes("project-thread-t1", &mut cx)
            .into_iter()
            .filter(|n| n["aria"]["role"] == "ListItem")
            .map(|n| n["aria"]["label"].as_str().unwrap_or_default().to_string())
            .collect();
    assert!(rows[0].contains("Measuring on the index"), "{rows:?}");
    assert!(!rows[0].contains("of 2"), "{rows:?}");
    assert!(!drawn(&mut cx, "project-thread-t1-steps"));
}

/// An answer that came after the person left the thread has the dot,
/// though the thread did nothing else since; one seen as it came has none.
#[gpui_kit::test]
fn an_answer_that_came_after_leaving_a_thread_is_news(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-news");
    let now = projects::now_ms();
    let mut rests = thread("t1", RunView::Idle, now - 9000);
    rests.ended = now - 5000;
    let mut calm = thread("t2", RunView::Idle, now - 9500);
    calm.ended = now - 5000;
    let shown = view("p1", "o1", vec![rests, calm]);
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    cx.update(|_, cx| {
        projects::change_own(cx, |own| {
            own.see("p1", "t1", now - 9000) | own.see("p1", "t2", now - 5000)
        })
    });
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1"));
    let mut row = |id: &str| -> String {
        super::super::command_center::tests::nodes(id, &mut cx)
            .into_iter()
            .find(|n| n["aria"]["role"] == "ListItem")
            .map(|n| n["aria"]["label"].as_str().unwrap_or_default().to_string())
            .unwrap()
    };
    let (left, seen) = (row("project-thread-t1"), row("project-thread-t2"));
    assert!(left.contains("New activity"), "{left}");
    assert!(!seen.contains("New activity"), "{seen}");
}

/// Each step of a thread's card reads with its state.
#[gpui_kit::test]
fn a_card_s_steps_read_with_their_state(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-card-steps");
    let mut alpha = thread("t1", RunView::Busy, projects::now_ms() - 1000);
    alpha.name = "Alpha".into();
    let (workspace, mut cx, relay) = opened_at(cx, &scratch, view("p1", "o1", vec![alpha]), 1280.);
    relay.send(&wire::sessions(&[])).unwrap();
    let mut planned = view(
        "p1",
        "o1",
        vec![thread("t1", RunView::Busy, projects::now_ms())],
    );
    planned.threads[0].name = "Alpha".into();
    planned.revision = 2;
    planned.record.plans.insert(
        "t1".into(),
        gentle_core::projects::model::Plan {
            steps: vec![
                "Read the index".into(),
                "Measure search".into(),
                "Ship it".into(),
            ],
            done: 1,
        },
    );
    relay
        .send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &relay, "project_get");
    relay
        .send(&project_answer(get["id"].as_str().unwrap(), &planned))
        .unwrap();
    hear(
        &workspace,
        vec![delivered("heard", "Alpha", "t1", "Alpha heard")],
        &mut cx,
    );
    redraw_until(&mut cx, |cx| drawn(cx, "project-line-t1"));
    for _ in 0..80 {
        cx.simulate_keystrokes("shift-tab");
        redraw_until(&mut cx, |_| true);
        if drawn(&mut cx, "project-thread-card") {
            break;
        }
    }
    let steps: Vec<String> =
        super::super::command_center::tests::nodes("project-card-step", &mut cx)
            .into_iter()
            .filter(|n| n["aria"]["role"] == "ListItem")
            .map(|n| n["aria"]["label"].as_str().unwrap_or_default().to_string())
            .collect();
    assert_eq!(
        steps,
        [
            "Done: Read the index",
            "Now: Measure search",
            "To come: Ship it"
        ],
        "{steps:?}"
    );
}

/// A thread that asks while its run goes on can be stopped from its
/// row; Resolve waits until it rests, as the original offers it.
#[gpui_kit::test]
fn a_working_thread_with_a_question_has_stop(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-stop-asking");
    let mut asking = thread("t1", RunView::Busy, projects::now_ms() - 1000);
    asking.questions = vec![pi_rpc::remote::relay::projects::QuestionView {
        dialog: "q1".into(),
        text: "Stop me?".into(),
        options: vec!["Yes".into(), "No".into()],
        ..Default::default()
    }];
    let (_workspace, mut cx, relay) =
        opened_at(cx, &scratch, view("p1", "o1", vec![asking]), 1280.);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-stop"));
    assert!(!drawn(&mut cx, "project-thread-t1-resolve"));
    click(&mut cx, "project-thread-t1-stop");
    let act = next_of(&mut cx, &relay, "project_thread");
    assert_eq!(act["do"], "stop");
}

/// A project whose thread `t1` has pull requests `pulls` (number, state,
/// checks).
fn with_pulls(
    pulls: &[(
        u32,
        gentle_core::projects::model::PullStateKind,
        gentle_core::projects::model::Checks,
    )],
) -> ProjectView {
    use gentle_core::projects::model::{Output, PullSeen, PullState};
    let mut shown = view(
        "p1",
        "o1",
        vec![thread("t1", RunView::Idle, projects::now_ms() - 1000)],
    );
    let urls: Vec<String> = pulls
        .iter()
        .map(|(n, ..)| format!("https://github.com/acme/sample/pull/{n}"))
        .collect();
    shown.record.outputs.insert(
        "t1".into(),
        Output {
            status: None,
            files: vec![],
            pulls: urls.clone(),
        },
    );
    for ((_, state, checks), url) in pulls.iter().zip(urls) {
        shown.record.pulls.insert(
            url,
            PullSeen {
                is: PullState {
                    state: *state,
                    checks: *checks,
                    title: "Fix".into(),
                },
                at: 1,
            },
        );
    }
    shown
}

/// 7: a pull request's checks have a mark that can't be taken for a close
/// button, and words in its label.
#[gpui_kit::test]
fn checks_have_a_mark_with_words(cx: &mut TestAppContext) {
    use gentle_core::projects::model::{Checks, PullStateKind};
    let scratch = Scratch::new("fit-checks");
    let shown = with_pulls(&[
        (7, PullStateKind::Open, Checks::Failed),
        (8, PullStateKind::Open, Checks::Running),
        (9, PullStateKind::Draft, Checks::Passed),
    ]);
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-pull-0"));
    let marks: Vec<String> = super::super::command_center::tests::nodes("-checks", &mut cx)
        .into_iter()
        .map(|n| n["aria"]["label"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(marks.len(), 3, "{marks:?}");
    for words in ["checks failed", "checks running", "checks passed"] {
        assert!(marks.iter().any(|m| m == words), "{words} in {marks:?}");
    }
}

/// 8: the row reads its pull requests in the order they are drawn.
#[gpui_kit::test]
fn pull_requests_read_in_the_order_drawn(cx: &mut TestAppContext) {
    use gentle_core::projects::model::{Checks, PullStateKind};
    let scratch = Scratch::new("fit-pull-order");
    let shown = with_pulls(&[
        (7, PullStateKind::Open, Checks::None),
        (20, PullStateKind::Merged, Checks::None),
        (30, PullStateKind::Closed, Checks::None),
    ]);
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-pull-2"));
    let drawn_order: Vec<String> = (0..3)
        .map(|n| label(&format!("project-thread-t1-pull-{n}"), &mut cx))
        .map(|l| l.split(',').next().unwrap_or_default().to_string())
        .collect();
    let row = label("project-thread-t1", &mut cx);
    let at = |words: &str| {
        row.find(words)
            .unwrap_or_else(|| panic!("{words} in {row}"))
    };
    let read: Vec<usize> = drawn_order.iter().map(|w| at(w)).collect();
    assert!(
        read.windows(2).all(|w| w[0] < w[1]),
        "{drawn_order:?} in {row}"
    );
}

/// 7: Resolve stands apart from the next group by the design system's
/// space between sections.
#[gpui_kit::test]
fn a_row_s_words_stand_apart_from_the_next_group(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-group-space");
    let now = projects::now_ms();
    let mut failed = thread(
        "t1",
        RunView::Failed {
            reason: "model_error".into(),
        },
        now - 1000,
    );
    failed.name = "Broke".into();
    let idle = thread("t2", RunView::Idle, now - 2000);
    let (_workspace, mut cx, _relay) =
        opened_at(cx, &scratch, view("p1", "o1", vec![failed, idle]), 1280.);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-resolve"));
    let resolve = bounds(&mut cx, "project-thread-t1-resolve");
    let heading = bounds(&mut cx, "project-group-idle");
    assert!(
        heading.top() - resolve.bottom() >= px(12.),
        "{resolve:?} then {heading:?}"
    );
}

/// 7: "Show more" stands where a cut question's text ends, and Submit says
/// why it waits.
#[gpui_kit::test]
fn a_cut_question_shows_more_where_it_ends(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-cut-question");
    let mut asking = thread("t1", RunView::Idle, projects::now_ms() - 1000);
    asking.questions = vec![pi_rpc::remote::relay::projects::QuestionView {
        dialog: "q1".into(),
        text: "Search is instant if the index ships with the app. ".repeat(8),
        options: vec!["Ship".into(), "Wait".into()],
        ..Default::default()
    }];
    let (_workspace, mut cx, _relay) =
        opened_at(cx, &scratch, view("p1", "o1", vec![asking]), 1280.);
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-more"));
    let more = bounds(&mut cx, "project-thread-t1-more");
    let first = bounds(&mut cx, "project-thread-t1-answer-0");
    assert!(more.bottom() <= first.top(), "{more:?} before {first:?}");
    redraw_until(&mut cx, |cx| drawn(cx, "project-thread-t1-waits"));
    let why = label("project-thread-t1-waits", &mut cx);
    assert!(!why.is_empty());
    click(&mut cx, "project-thread-t1-more");
    click(&mut cx, "project-thread-t1-answer-0");
    redraw_until(&mut cx, |cx| !drawn(cx, "project-thread-t1-waits"));
}

/// The engine's note of what came in draws nothing, with no report
/// after it either; a pull request's news still shows.
#[gpui_kit::test]
fn the_engine_s_note_draws_nothing_alone(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-engine-note");
    let (workspace, mut cx) = chat(cx, &scratch);
    hear(
        &workspace,
        vec![
            delivered(
                "heard",
                "Projects",
                "t1",
                "Thread Alpha ran without you asking.",
            ),
            delivered(
                "pull",
                "Projects",
                "t1",
                "Pull request #7 failed its checks.",
            ),
        ],
        &mut cx,
    );
    redraw_until(&mut cx, |_| true);
    let shown: Vec<bool> = (0..8)
        .map(|ix| drawn(&mut cx, &format!("project-delivery-{ix}")))
        .collect();
    assert_eq!(
        shown.iter().filter(|s| **s).count(),
        1,
        "only the pull's: {shown:?}"
    );
    assert!(!drawn(&mut cx, "project-line-t1"));
}

/// One assistant message's calls, each starting thread `name` as `id`.
fn script(stamp: u64, calls: &[(&str, &str)]) -> Vec<Value> {
    let blocks: Vec<Value> = calls
        .iter()
        .map(|(id, name)| {
            json!({"type": "toolCall", "id": id, "name": "project_start_thread",
                "arguments": {"name": name, "task": "go"}})
        })
        .collect();
    let message = json!({"role": "assistant", "content": blocks, "timestamp": stamp, "stopReason": "toolUse"});
    let mut events = vec![
        json!({"type": "message_start", "message": message}),
        json!({"type": "message_end", "message": message}),
    ];
    for (id, name) in calls {
        events.push(json!({"type": "tool_execution_start", "toolCallId": id,
            "toolName": "project_start_thread", "args": {"name": name, "task": "go"}}));
        events.push(json!({"type": "tool_execution_end", "toolCallId": id,
            "toolName": "project_start_thread", "isError": false,
            "result": {"content": [{"type": "text", "text": "Started."}]}}));
    }
    events
}

/// Each script that starts threads has a line of its own: calls of one
/// assistant message share one, calls of separate messages don't.
#[gpui_kit::test]
fn two_scripts_make_two_lines(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-scripts");
    let now = projects::now_ms();
    let mut alpha = thread("t1", RunView::Busy, now - 1000);
    alpha.name = "Alpha".into();
    let mut beta = thread("t2", RunView::Busy, now - 1000);
    beta.name = "Beta".into();
    let mut gamma = thread("t3", RunView::Busy, now - 1000);
    gamma.name = "Gamma".into();
    let (workspace, mut cx, relay) = opened_at(
        cx,
        &scratch,
        view("p1", "o1", vec![alpha, beta, gamma]),
        1280.,
    );
    relay.send(&wire::sessions(&[])).unwrap();
    let mut events = vec![json!({"type": "agent_start"})];
    events.extend(script(1, &[("c1", "Alpha")]));
    events.extend(script(2, &[("c2", "Beta"), ("c3", "Gamma")]));
    hear(&workspace, events, &mut cx);
    redraw_until(&mut cx, |cx| drawn(cx, "project-line-t1"));
    assert!(
        drawn(&mut cx, "project-lines-2"),
        "Beta and Gamma, one script"
    );
    assert!(!drawn(&mut cx, "project-lines-3"), "never all three");
}

/// Every tab whole in the strip now.
fn tabs_in_sight(cx: &mut VisualTestContext, all: &[String]) -> Vec<String> {
    redraw_until(cx, |_| true);
    let row = bounds(cx, "project-tabs");
    all.iter()
        .filter(|tab| {
            cx.debug_bounds(sel(format!("project-tab-{tab}")))
                .is_some_and(|at| {
                    at.left() >= row.left() - px(0.5) && at.right() <= row.right() + px(0.5)
                })
        })
        .cloned()
        .collect()
}

/// With twelve custom views every tab is reached at 1280 × 820: with
/// the arrows, each press bringing one in, with the wheel and with the
/// keyboard.
#[gpui_kit::test]
fn twelve_views_are_all_reached(cx: &mut TestAppContext) {
    let scratch = Scratch::new("fit-twelve");
    let mut shown = view("p1", "o1", vec![]);
    shown.views = (0..12)
        .map(|n| View {
            id: format!("v{n:02}"),
            name: None,
            artifact: None,
        })
        .collect();
    // A place on another machine gives it the Machines tab.
    shown.places = vec![gentle_core::projects::model::Place {
        machine: "ssh://me@box".into(),
        name: "box".into(),
        folder: "/srv".into(),
        vms: false,
    }];
    let mut all: Vec<String> = ["threads", "context", "machines"]
        .map(String::from)
        .to_vec();
    all.extend(shown.views.iter().map(|v| v.id.clone()));
    let (_workspace, mut cx, _relay) = opened_at(cx, &scratch, shown, 1280.);
    cx.simulate_resize(gpui_kit::size(px(1280.), px(820.)));
    let mut seen = std::collections::BTreeSet::new();
    seen.extend(tabs_in_sight(&mut cx, &all));
    for _ in 0..20 {
        if !drawn(&mut cx, "project-tabs-next") {
            break;
        }
        let before = tabs_in_sight(&mut cx, &all);
        click(&mut cx, "project-tabs-next");
        let after = tabs_in_sight(&mut cx, &all);
        assert!(
            after.iter().any(|t| !before.contains(t)),
            "More tabs brings one in: {before:?} → {after:?}"
        );
        seen.extend(after);
    }
    assert_eq!(seen.len(), all.len(), "every tab: {seen:?}");
    assert!(tabs_in_sight(&mut cx, &all).contains(&"v11".to_string()));
    // The wheel goes back to the first.
    let row = bounds(&mut cx, "project-tabs");
    for _ in 0..20 {
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: row.center(),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(60.))),
            ..Default::default()
        });
        redraw_until(&mut cx, |_| true);
    }
    assert!(
        tabs_in_sight(&mut cx, &all).contains(&"threads".to_string()),
        "wheel back"
    );
    // By keyboard: on a tab, the arrows choose the next one, which comes
    // into sight.
    click(&mut cx, "project-tab-threads");
    for tab in all.iter().skip(1) {
        cx.simulate_keystrokes("right");
        let now = tabs_in_sight(&mut cx, &all);
        assert!(now.contains(tab), "{tab} chosen and in sight: {now:?}");
    }
    let chosen = super::super::command_center::tests::nodes("project-tab-v11", &mut cx);
    assert!(
        chosen.iter().any(|n| n["aria"]["selected"] == true),
        "{chosen:?}"
    );
}

/// Files dropped beyond what one edit takes are added too, in more edits,
/// in the order dropped.
#[gpui_kit::test]
fn files_dropped_beyond_one_edit_are_all_added(cx: &mut TestAppContext) {
    use gentle_core::projects::model::FILES_AT_ONCE;
    let scratch = Scratch::new("fit-drop");
    let (_workspace, mut cx, relay) = opened_at(cx, &scratch, view("p1", "o1", vec![]), 1280.);
    click(&mut cx, "project-tab-context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-files-add"));
    let paths: Vec<std::path::PathBuf> = (0..=FILES_AT_ONCE)
        .map(|n| scratch.0.join(format!("f{n}.md")))
        .collect();
    let position = bounds(&mut cx, "project-files-add").center();
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.simulate_event(gpui_kit::FileDropEvent::Entered {
        position,
        paths: gpui_kit::ExternalPaths(paths.clone().into()),
    });
    redraw_until(&mut cx, |_| true);
    cx.simulate_event(gpui_kit::FileDropEvent::Submit { position });
    let mut added = Vec::new();
    for size in [FILES_AT_ONCE, 1] {
        let edit = next_of(&mut cx, &relay, "project_edit")["edit"].clone();
        assert_eq!(edit["do"], "add_files");
        let files = edit["files"].as_array().unwrap();
        assert_eq!(files.len(), size);
        added.extend(
            files
                .iter()
                .map(|f| f["path"].as_str().unwrap().to_string()),
        );
    }
    let dropped: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(added, dropped);
}
