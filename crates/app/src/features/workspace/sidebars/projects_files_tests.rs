//! A project of another machine: its documents, pictures and files are read
//! there, never from this computer's same path; offline it says so and keeps
//! what was read; a new version is read once; + picks a file there and the
//! edit goes there; a file dropped from this computer adds nothing; a file
//! opens read there. Two servers, driven through the window.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::machines::launcher_tests::redraw_until;
use super::projects::tests::{
    Scratch, attach, click, drain, drawn, id, ipc, next_of, panel_with, projects_hello, summary,
    thread, view, window,
};
use crate::features::files::FileView;
use crate::features::projects;
use crate::features::remote;
use gentle_core::projects::model::{Output, ProjectFile, View, ViewArtifact};
use gentle_core::remote_machines::{Machine as Saved, SshAddress};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
use pi_rpc::remote::Connection;
use pi_rpc::remote::relay::projects::{
    ArtifactView, ProjectSummary, ProjectView, RunView, project_answer,
};
use pi_rpc::remote::relay::{self as wire, FsFile};
use serde_json::{Value, json};

use super::super::{Overlay, Workspace};

/// The other machine's files as its server reads them: by path, the bytes
/// and when they were written (Unix ms).
type Disk = Arc<Mutex<HashMap<String, (Vec<u8>, u64)>>>;

/// What the other machine was asked of its files.
type Heard = Arc<Mutex<Vec<Value>>>;

const FAR_NOTES: &str = "# Far notes\n\nWritten on zeno.";
const HERE_NOTES: &str = "# Here notes\n\nWritten on this computer.";

/// The other machine, reached over SSH.
fn far() -> Saved {
    Saved::over_ssh(&SshAddress::parse("me@zeno-01.lan").unwrap())
}

/// The other machine connected: its end.
fn attach_far(cx: &mut VisualTestContext) -> Connection {
    let (placeholder, _peer) = ipc();
    let (desktop, relay) = ipc();
    let saved = far();
    let key = saved.fingerprint.clone();
    cx.update(|_, cx| {
        remote::serve_machine(saved, placeholder, &projects_hello(), Vec::new(), cx);
        remote::reconnect(&key, Some(desktop), &projects_hello(), cx);
    });
    relay
}

/// The other machine reads its files from `disk` for the app from now on,
/// on a thread of its own: what it is asked.
fn serve_files(cx: &mut VisualTestContext, disk: &Disk) -> Heard {
    let (desktop, heard) = files_server(disk);
    let key = far().fingerprint;
    cx.update(|_, cx| remote::run_over(&key, desktop, cx));
    heard
}

/// A server reading its files from `disk`, on a thread of its own: the
/// app's end, and what it is asked.
fn files_server(disk: &Disk) -> (Connection, Heard) {
    let (desktop, server) = ipc();
    let heard = Heard::default();
    let (log, disk) = (heard.clone(), disk.clone());
    std::thread::spawn(move || {
        let incoming = server.incoming();
        while let Ok(asked) = incoming.recv_blocking() {
            log.lock().unwrap().push(asked.clone());
            let id = asked["id"].as_str().unwrap_or_default();
            let answer = match asked["type"].as_str() {
                Some("fs_read") => {
                    let path = asked["path"].as_str().unwrap_or_default();
                    match disk.lock().unwrap().get(path) {
                        Some((data, modified)) => {
                            let limit = asked["limit"].as_u64().unwrap_or(0) as usize;
                            let part = data[..data.len().min(limit)].to_vec();
                            let file = FsFile {
                                len: data.len() as u64,
                                modified: Some(*modified),
                                truncated: part.len() < data.len(),
                                data: part,
                            };
                            wire::fs_read_result(id, &file)
                        }
                        None => json!({"type": "error", "id": id, "message": "No such file"}),
                    }
                }
                _ => continue,
            };
            if server.send(&answer).is_err() {
                break;
            }
        }
    });
    (desktop, heard)
}

/// `relay`'s server answers its list with `list`, and the views it is asked
/// for with those of `views`.
fn answer(
    cx: &mut VisualTestContext,
    relay: &Connection,
    list: &[ProjectSummary],
    views: &[ProjectView],
) {
    let asked = next_of(cx, relay, "project_list");
    let said = json!({"type": "projects", "id": id(&asked), "projects": list, "unreadable": []});
    relay.send(&said).unwrap();
    for _ in views {
        let get = next_of(cx, relay, "project_get");
        let wanted = get["project"].as_str().unwrap();
        let view = views.iter().find(|view| view.id == wanted).unwrap();
        relay.send(&project_answer(id(&get), view)).unwrap();
    }
    redraw_until(cx, |cx| {
        cx.update(|_, cx| {
            let p = projects::get(cx).unwrap();
            list.iter().all(|s| p.summary(&s.id).is_some())
                && views.iter().all(|v| p.view(&v.id).is_some())
        })
    });
}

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

/// A PNG picture `width` × `height` pixels.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([20, 160, 90, 255]))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

/// The other machine's project `p2`, in `/far/app`: its thread `t2` made
/// the picture `shot`; its view `v1` shows the document `notes`, also one
/// of its files.
fn far_view(notes: &str, shot: &str, version: &str) -> ProjectView {
    let made = thread("t2", RunView::Idle, projects::now_ms() - 1000);
    let mut shown = view("p2", "o2", vec![made]);
    shown.folder = "/far/app".into();
    shown.record.outputs.insert(
        "t2".into(),
        Output {
            status: None,
            files: vec![local(shot)],
            pulls: vec![],
        },
    );
    shown.record.files = vec![local(notes)];
    shown.views = vec![View {
        id: "v1".into(),
        name: Some("Notes".into()),
        artifact: Some(ViewArtifact {
            thing: notes.into(),
            name: "notes.md".into(),
        }),
    }];
    shown.artifacts = vec![artifact(notes, "document", version)];
    shown
}

/// What the tests share: this computer's `notes.md` and `shot.png`, and the
/// other machine's files at the same paths with other contents.
struct Files {
    notes: String,
    shot: String,
    disk: Disk,
}

fn files(scratch: &Scratch) -> Files {
    let (notes, shot) = (scratch.0.join("notes.md"), scratch.0.join("shot.png"));
    std::fs::write(&notes, HERE_NOTES).unwrap();
    image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 80, 120, 255]))
        .save(&shot)
        .unwrap();
    let (notes, shot) = (
        notes.to_string_lossy().into_owned(),
        shot.to_string_lossy().into_owned(),
    );
    let disk = Disk::default();
    disk.lock()
        .unwrap()
        .insert(notes.clone(), (FAR_NOTES.as_bytes().to_vec(), 1_000));
    disk.lock()
        .unwrap()
        .insert(shot.clone(), (png(6, 4), 1_000));
    Files { notes, shot, disk }
}

/// Both machines with their projects: this computer's `p1`, the other's
/// `p2` as `shown` says, its files read from `disk`; `p2`'s panel open. The
/// window, both servers' ends, and what the other machine was asked of its
/// files.
fn two(
    cx: &mut TestAppContext,
    scratch: &Scratch,
    shown: ProjectView,
    disk: &Disk,
) -> (
    Entity<Workspace>,
    VisualTestContext,
    Connection,
    Connection,
    Heard,
) {
    let (workspace, mut cx) = window(cx, scratch, 1280., 1.);
    let here = attach(&mut cx, &projects_hello());
    answer(
        &mut cx,
        &here,
        &[summary("p1", "Shop", "o1", 10, 0)],
        &[view("p1", "o1", vec![])],
    );
    let there = attach_far(&mut cx);
    let heard = serve_files(&mut cx, disk);
    answer(
        &mut cx,
        &there,
        &[summary("p2", "Far", "o2", 20, 0)],
        &[shown],
    );
    click(&mut cx, "project-row-p2");
    redraw_until(&mut cx, |cx| {
        drawn(cx, "project-panel") && drawn(cx, "project-search")
    });
    (workspace, cx, here, there, heard)
}

fn wait_for(cx: &mut VisualTestContext, what: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..300 {
        redraw_until(cx, |_| true);
        if what(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never drawn");
}

/// Draws a while, time passing.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        redraw_until(cx, |_| true);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn show_view(cx: &mut VisualTestContext) {
    cx.update(|_, cx| projects::change_own(cx, |own| own.show_view("p2", "v1")));
    redraw_until(cx, |_| true);
}

fn texts(cx: &mut VisualTestContext, path: &str) -> Vec<String> {
    cx.update(|_, cx| projects::preview_texts(path, cx))
}

/// The reads of `path` with some of its bytes the other machine was asked.
fn reads(heard: &Heard, path: &str) -> usize {
    (heard.lock().unwrap().iter())
        .filter(|m| m["type"] == "fs_read" && m["path"] == path && m["limit"] != 0)
        .count()
}

/// The label of the element `id` as a screen reader hears it.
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
            let label = node["aria"]["label"].as_str().unwrap_or_default();
            label.to_string()
        })
        .unwrap_or_default()
}

/// The project-edit requests `relay`'s server got, after the app settled.
fn edits(cx: &mut VisualTestContext, relay: &Connection) -> Vec<Value> {
    (drain(cx, relay).into_iter())
        .filter(|m| m["type"] == "project_edit")
        .collect()
}

/// A picture and a document of the other machine's project show what is
/// there, though this computer has other files at the same paths.
#[gpui_kit::test]
fn a_document_and_a_picture_show_the_other_machine_s_contents(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-show");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (_workspace, mut cx, _here, _there, heard) = two(cx, &scratch, shown, &disk);
    click(&mut cx, "project-tab-threads");
    wait_for(&mut cx, |cx| drawn(cx, "project-thread-t2-file-0-picture"));
    let size = cx.update(|_, cx| projects::preview_size(&shot, cx));
    assert_eq!(size, Some((6, 4)), "the other machine's picture");
    assert!(reads(&heard, &shot) > 0);

    show_view(&mut cx);
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-document"));
    let read = texts(&mut cx, &notes);
    assert!(read.iter().any(|t| t == FAR_NOTES), "{read:?}");
    assert!(read.iter().all(|t| !t.contains("Here")), "{read:?}");
    assert!(reads(&heard, &notes) > 0);
}

/// Offline, the document stays as read, and the words say so with the
/// machine's name; back, it is read again.
#[gpui_kit::test]
fn offline_it_says_so_and_keeps_what_was_read(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-offline");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (_workspace, mut cx, _here, _there, _heard) = two(cx, &scratch, shown, &disk);
    show_view(&mut cx);
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-document"));
    assert!(!drawn(&mut cx, "project-view-v1-said"));

    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-said"));
    assert!(drawn(&mut cx, "project-view-v1-document"), "what was read");
    assert!(texts(&mut cx, &notes).iter().any(|t| t == FAR_NOTES));
    click(&mut cx, "project-tab-context");
    wait_for(&mut cx, |cx| {
        label("project-file-0", cx).contains("Can't reach zeno-01.lan right now.")
    });

    // Back: read again, said no more.
    let (desktop, back) = ipc();
    cx.update(|_, cx| remote::reconnect(&key, Some(desktop), &projects_hello(), cx));
    let heard = serve_files(&mut cx, &disk);
    answer(&mut cx, &back, &[summary("p2", "Far", "o2", 30, 0)], &[]);
    wait_for(&mut cx, |cx| {
        let said = label("project-file-0", cx);
        said.contains("notes.md") && !said.contains("Can't reach")
    });
    let looked = (heard.lock().unwrap().iter())
        .filter(|m| m["type"] == "fs_read" && m["path"] == notes.as_str())
        .count();
    assert!(looked > 0, "looked at again once back");
}

/// A new version of the document is read again, once.
#[gpui_kit::test]
fn a_new_version_is_read_again_once(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-version");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (_workspace, mut cx, _here, there, heard) = two(cx, &scratch, shown, &disk);
    show_view(&mut cx);
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-document"));
    settle(&mut cx);
    let before = reads(&heard, &notes);

    let newer = "# Far notes, second\n\nChanged on zeno.";
    disk.lock()
        .unwrap()
        .insert(notes.clone(), (newer.as_bytes().to_vec(), 2_000));
    there
        .send(&json!({"type": "projects_changed", "project": "p2", "revision": 2}))
        .unwrap();
    let mut list = summary("p2", "Far", "o2", 20, 0);
    list.revision = 2;
    let mut changed = far_view(&notes, &shot, "2");
    changed.revision = 2;
    answer(&mut cx, &there, &[list], &[changed]);
    wait_for(&mut cx, |cx| texts(cx, &notes).iter().any(|t| t == newer));
    settle(&mut cx);
    assert_eq!(reads(&heard, &notes), before + 1);
}

/// + picks on the other machine, and the file it names there goes to that
/// machine's server only.
#[gpui_kit::test]
fn adding_a_file_names_its_path_there_and_the_edit_goes_there(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-add");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (workspace, mut cx, here, there, _heard) = two(cx, &scratch, shown, &disk);
    click(&mut cx, "project-tab-context");
    let _ = edits(&mut cx, &here);
    click(&mut cx, "project-files-add");
    // The explorer browses the project's folder there.
    let browse = next_of(&mut cx, &there, "browse");
    assert_eq!(browse["path"], "/far/app");
    there
        .send(
            &json!({"type": "folder", "id": browse["id"], "path": "/far/app",
            "entries": [{"name": "src", "dir": true}, {"name": "data.csv", "dir": false}]}),
        )
        .unwrap();
    wait_for(&mut cx, |cx| {
        cx.update(|_, cx| {
            let Some((Overlay::Explorer(explorer), _)) = &workspace.read(cx).overlay else {
                return false;
            };
            explorer.read(cx).lists("data.csv")
        })
    });
    cx.simulate_input("data");
    cx.simulate_keystrokes("enter");
    let edit = next_of(&mut cx, &there, "project_edit");
    assert_eq!(edit["project"], "p2");
    assert_eq!(edit["edit"]["do"], "add_files");
    assert_eq!(
        edit["edit"]["files"],
        json!([{"machine": "local", "path": "/far/app/data.csv"}])
    );
    assert!(edits(&mut cx, &here).is_empty());
}

/// A file dropped from this computer on the other machine's project adds
/// nothing, and says why.
#[gpui_kit::test]
fn a_file_dropped_from_this_computer_adds_nothing(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-drop");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (_workspace, mut cx, here, there, _heard) = two(cx, &scratch, shown, &disk);
    click(&mut cx, "project-tab-context");
    redraw_until(&mut cx, |cx| drawn(cx, "project-files-add"));
    let position = cx.debug_bounds("project-files-add").unwrap().center();
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.simulate_event(gpui_kit::FileDropEvent::Entered {
        position,
        paths: gpui_kit::ExternalPaths(vec![scratch.0.join("notes.md")].into()),
    });
    redraw_until(&mut cx, |_| true);
    cx.simulate_event(gpui_kit::FileDropEvent::Submit { position });
    wait_for(&mut cx, |cx| drawn(cx, "project-files-drop-refused"));
    assert!(edits(&mut cx, &there).is_empty());
    assert!(edits(&mut cx, &here).is_empty());
}

/// A file of the other machine's project opens in its own tab, read there.
#[gpui_kit::test]
fn a_file_opens_read_on_the_other_machine(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-open");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (workspace, mut cx, _here, _there, heard) = two(cx, &scratch, shown, &disk);
    click(&mut cx, "project-tab-context");
    click(&mut cx, "project-file-0-open");
    let opened = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |ws, cx| {
            ws.panes.values().any(|pane| {
                let Ok(view) = pane.item.view.clone().downcast::<FileView>() else {
                    return false;
                };
                let folder = view.read(cx).machine_folder().cloned();
                pane.path.is_none()
                    && folder.is_some_and(|folder| {
                        folder.path() == std::path::Path::new("/far/app")
                            && folder.machine().map(|m| m.fingerprint().to_string())
                                == Some(far().fingerprint)
                    })
            })
        })
    };
    wait_for(&mut cx, opened);
    let asked = heard.lock().unwrap().clone();
    assert!(
        asked
            .iter()
            .any(|m| m["type"] == "fs_read" && m["path"] == notes.as_str()),
        "{asked:?}"
    );
}

/// + picks a file of this computer for a project of this computer.
#[gpui_kit::test]
fn a_file_of_this_computer_is_picked_too(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-add-here");
    let root = scratch.0.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("data.csv"), "1,2").unwrap();
    let (_workspace, mut cx, here) = panel_with(cx, &scratch, vec![], vec![]);
    let mut view = super::projects::tests::view("p1", "o1", vec![]);
    view.folder = root.display().to_string();
    view.revision = 2;
    here.send(&json!({"type": "projects_changed", "project": "p1", "revision": 2}))
        .unwrap();
    let get = next_of(&mut cx, &here, "project_get");
    here.send(&project_answer(get["id"].as_str().unwrap(), &view))
        .unwrap();
    click(&mut cx, "project-tab-context");
    wait_for(&mut cx, |cx| {
        cx.update(|_, cx| {
            let view = crate::features::projects::get(cx).and_then(|p| p.view("p1"));
            view.is_some_and(|v| v.revision == 2)
        })
    });
    click(&mut cx, "project-files-add");
    wait_for(&mut cx, |cx| drawn(cx, "explorer"));
    settle(&mut cx);
    cx.simulate_input("data");
    cx.simulate_keystrokes("enter");
    let edit = next_of(&mut cx, &here, "project_edit");
    let path = root.join("data.csv").display().to_string();
    assert_eq!(
        edit["edit"]["files"],
        json!([{"machine": "local", "path": path}])
    );
}

/// An agent's page opened again after it changed runs as it is now, never
/// an earlier version; offline it says so and runs nothing.
#[gpui_kit::test]
fn a_changed_page_never_runs_as_it_was(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-page");
    let Files { notes, shot, disk } = files(&scratch);
    let page = "/far/app/report.html";
    let at = |version: &str, revision: u64| {
        let mut shown = far_view(&notes, &shot, "1");
        shown.revision = revision;
        shown.views[0].artifact = Some(ViewArtifact {
            thing: page.into(),
            name: "report.html".into(),
        });
        shown.artifacts = vec![artifact(page, "widget", version)];
        shown
    };
    let put = |text: &str, when: u64| {
        let mut disk = disk.lock().unwrap();
        disk.insert(page.into(), (text.as_bytes().to_vec(), when));
    };
    put("<p>first</p>", 1_000);
    let (workspace, mut cx, _here, there, _heard) = two(cx, &scratch, at("1", 0), &disk);
    let html = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let dock = &workspace.read(cx).projects_dock;
            let panel = dock.panel.as_ref().unwrap().0.clone();
            panel.read(cx).page_html("v1").unwrap_or_default()
        })
    };
    let changes = |cx: &mut VisualTestContext, version: &str, revision: u64| {
        there
            .send(&json!({"type": "projects_changed", "project": "p2", "revision": revision}))
            .unwrap();
        let mut list = summary("p2", "Far", "o2", 20, 0);
        list.revision = revision;
        answer(cx, &there, &[list], &[at(version, revision)]);
        wait_for(cx, |cx| {
            cx.update(|_, cx| projects::get(cx).unwrap().view("p2").unwrap().revision == revision)
        });
    };
    show_view(&mut cx);
    click(&mut cx, "project-view-v1-open");
    wait_for(&mut cx, |cx| html(cx) == "<p>first</p>");

    put("<p>second</p>", 2_000);
    changes(&mut cx, "2", 2);
    click(&mut cx, "project-view-v1-open");
    wait_for(&mut cx, |cx| drawn(cx, "project-view-page"));
    assert_eq!(html(&mut cx), "<p>second</p>");

    put("<p>third</p>", 3_000);
    changes(&mut cx, "3", 3);
    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    redraw_until(&mut cx, |cx| drawn(cx, "project-view-v1-open"));
    click(&mut cx, "project-view-v1-open");
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-cannot"));
    assert!(!drawn(&mut cx, "project-view-page"));
    assert_eq!(html(&mut cx), "<p>second</p>", "the third never ran");
}

/// An empty document is empty, not one that can't be read.
#[gpui_kit::test]
fn an_empty_document_shows_as_one(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-empty");
    let Files { notes, shot, disk } = files(&scratch);
    disk.lock()
        .unwrap()
        .insert(notes.clone(), (Vec::new(), 1_000));
    let shown = far_view(&notes, &shot, "1");
    let (_workspace, mut cx, _here, _there, _heard) = two(cx, &scratch, shown, &disk);
    show_view(&mut cx);
    wait_for(&mut cx, |cx| drawn(cx, "project-view-v1-document"));
    assert!(!drawn(&mut cx, "project-view-v1-cannot"));
}

/// A file opened while its machine is offline says it can't be read; once
/// the machine is connected again it is read there by itself, once.
#[gpui_kit::test]
fn a_file_opened_offline_is_read_once_back(cx: &mut TestAppContext) {
    let scratch = Scratch::new("files-open-offline");
    let Files { notes, shot, disk } = files(&scratch);
    let shown = far_view(&notes, &shot, "1");
    let (workspace, mut cx, _here, _there, _heard) = two(cx, &scratch, shown, &disk);
    click(&mut cx, "project-tab-context");
    let key = far().fingerprint;
    cx.update(|_, cx| remote::reconnect(&key, None, &projects_hello(), cx));
    wait_for(&mut cx, |cx| {
        label("project-file-0", cx).contains("Can't reach")
    });
    click(&mut cx, "project-file-0-open");
    let file = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |ws, cx| {
            let view = (ws.panes.values())
                .find_map(|pane| pane.item.view.clone().downcast::<FileView>().ok())?;
            let view = view.read(cx);
            Some((view.refused(), view.shown_text(cx)))
        })
    };
    wait_for(&mut cx, |cx| {
        file(cx).is_some_and(|(refused, _)| refused.is_some())
    });

    // Back, its files read by a server that answers.
    let (desktop, back) = ipc();
    let (files, heard) = files_server(&disk);
    cx.update(|_, cx| {
        remote::reconnect(&key, Some(desktop), &projects_hello(), cx);
        remote::run_over(&key, files, cx);
    });
    answer(&mut cx, &back, &[summary("p2", "Far", "o2", 30, 0)], &[]);
    wait_for(&mut cx, |cx| {
        file(cx).is_some_and(|(_, text)| text.as_deref() == Some(FAR_NOTES))
    });
    settle(&mut cx);
    assert_eq!(reads(&heard, &notes), 1, "read once");
}
