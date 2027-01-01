//! What the panel shows of a file besides its name: its size, a small
//! picture of an image file, a picture of a canvas, and the first lines of a
//! document. All of it is read off the UI thread, once per version of the
//! file, and only for files of this computer: one elsewhere keeps its icon.
//! Pictures come from files of at most [`MAX_BYTES`], as the original's
//! thumbnails do, and are kept small: never the whole picture.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gentle_core::canvas::{Color, Doc, Kind, Rect, Shape, Style};
use gpui_kit::*;

use crate::shared::language;

/// The biggest file a picture is drawn from.
pub(crate) const MAX_BYTES: u64 = 12 * 1024 * 1024;

/// The files that are pictures, by their ending.
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// How many entries the cache keeps before it starts again.
const KEPT: usize = 512;

/// How many tokens one entry's look answers: rows that show one file with
/// tokens of their own share it instead of asking again in turn.
const TOKENS: usize = 8;

/// What is wanted of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Want {
    /// Its size, and for a picture a small one (a file's row).
    Small,
    /// Its size, and for a picture a larger one (under a thread).
    Large,
    /// A canvas drawn to fit `width` × `height` pixels.
    Board { width: u32, height: u32 },
    /// A document's first lines.
    Text,
}

impl Want {
    /// The most pixels a picture has: twice its size on screen, for sharp
    /// screens.
    fn pixels(self) -> (u32, u32) {
        match self {
            Want::Small => (72, 72),
            Want::Large => (240, 150),
            Want::Board { width, height } => (width, height),
            Want::Text => (0, 0),
        }
    }
}

/// What was read of a file.
#[derive(Default)]
pub(crate) struct Look {
    /// Its size; none when it can't be read.
    pub(crate) bytes: Option<u64>,
    pub(crate) picture: Option<Arc<RenderImage>>,
    pub(crate) text: Option<String>,
    /// The file's time and size when it was read.
    stamp: Option<(std::time::SystemTime, u64)>,
}

/// A file, what is wanted of it, and whether for a light theme.
type Key = (String, Want, bool);

/// What is known of one file, and for which turn of what names it.
struct Entry {
    /// What the last reads were asked for, newest last: the artifact's
    /// version, or the time of what shows the file. A new one reads the
    /// file again.
    tokens: Vec<String>,
    look: Option<Arc<Look>>,
    reading: bool,
}

#[derive(Default)]
struct Previews {
    looks: HashMap<Key, Entry>,
}

impl Global for Previews {}

/// Whether `name` is a picture's.
pub(crate) fn is_picture(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, end)| PICTURES.contains(&end.to_ascii_lowercase().as_str()))
}

/// What is known of file `path` of this computer; none until it is first
/// read, and windows draw again once it is. `token` is the artifact's
/// `version` or the time of what shows the file (a thread's last activity,
/// the project's revision): a new one has the file looked at again, off the
/// UI thread, and read anew only when its time or size changed. Nothing
/// polls: a file is looked at again only when what shows it says so.
pub(crate) fn look(path: &str, token: &str, want: Want, cx: &mut App) -> Option<Arc<Look>> {
    let light = crate::shared::themes::palette(|p| p.light);
    let key = (path.to_string(), want, light);
    let previews = cx.default_global::<Previews>();
    if previews.looks.len() >= KEPT && !previews.looks.contains_key(&key) {
        previews.looks.clear();
    }
    let entry = previews.looks.entry(key.clone()).or_insert_with(|| Entry {
        tokens: Vec::new(),
        look: None,
        reading: false,
    });
    let shown = entry.look.clone();
    if entry.reading || (entry.tokens.iter().any(|t| t == token) && shown.is_some()) {
        return shown;
    }
    // One asked while reading isn't kept: the next draw looks once more.
    entry.tokens.push(token.to_string());
    if entry.tokens.len() > TOKENS {
        entry.tokens.remove(0);
    }
    entry.reading = true;
    let file = std::path::PathBuf::from(path);
    let old = shown.clone();
    let read = cx
        .background_executor()
        .spawn(async move { read_again(&file, want, light, old) });
    cx.spawn(async move |cx| {
        let look = read.await;
        cx.update(|cx| {
            if let Some(entry) = cx.default_global::<Previews>().looks.get_mut(&key) {
                entry.look = Some(look);
                entry.reading = false;
            }
            cx.refresh_windows();
        });
    })
    .detach();
    shown
}

/// The size of the newest picture read of `path`.
#[cfg(test)]
pub(crate) fn preview_size(path: &str, cx: &mut App) -> Option<(i32, i32)> {
    cx.default_global::<Previews>()
        .looks
        .iter()
        .filter(|((file, ..), _)| file == path)
        .find_map(|(_, entry)| {
            let size = entry.look.as_ref()?.picture.as_ref()?.size(0);
            Some((size.width.0, size.height.0))
        })
}

/// When `path` last changed and how big it is.
fn stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    Some((meta.modified().ok()?, meta.len()))
}

/// `old` again when `path` has its time and size still, else what `want`
/// asks of it read anew.
fn read_again(path: &Path, want: Want, light: bool, old: Option<Arc<Look>>) -> Arc<Look> {
    let now = stamp(path);
    if let Some(old) = old.filter(|old| now.is_some() && old.stamp == now) {
        return old;
    }
    let mut look = read(path, want, light);
    look.stamp = now;
    Arc::new(look)
}

/// Reads what `want` asks of `path`.
fn read(path: &Path, want: Want, light: bool) -> Look {
    let bytes = std::fs::metadata(path)
        .ok()
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len());
    let mut look = Look {
        bytes,
        ..Look::default()
    };
    if !bytes.is_some_and(|size| size > 0 && size <= MAX_BYTES) {
        return look;
    }
    let name = path.to_string_lossy();
    let (width, height) = want.pixels();
    match want {
        Want::Small | Want::Large if is_picture(&name) => {
            look.picture = image::open(path)
                .ok()
                .map(|picture| {
                    // Smaller ones as they are: never drawn bigger.
                    if picture.width() <= width && picture.height() <= height {
                        picture.to_rgba8()
                    } else {
                        picture.thumbnail(width, height).to_rgba8()
                    }
                })
                .and_then(render);
        }
        Want::Board { .. } => {
            look.picture = std::fs::read_to_string(path)
                .ok()
                .and_then(|json| board(&json, width, height, light));
        }
        Want::Text => {
            look.text = std::fs::read_to_string(path)
                .ok()
                .map(|text| first_lines(&text));
        }
        _ => {}
    }
    look
}

/// Straight RGBA as GPUI paints it (BGRA).
fn render(mut picture: image::RgbaImage) -> Option<Arc<RenderImage>> {
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

/// A document's first lines, plain: what a card has room for.
pub(crate) fn first_lines(text: &str) -> String {
    text.lines()
        .map(|line| line.trim_start_matches(['#', '>', '-', '*', ' ']).trim())
        .filter(|line| !line.is_empty())
        .take(4)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(240)
        .collect()
}

/// A canvas drawn to fit `width` × `height` pixels: the app's own canvas
/// file, or a JSON Canvas (`nodes` and `edges`). None for an empty one.
fn board(json: &str, width: u32, height: u32, light: bool) -> Option<Arc<RenderImage>> {
    let doc = canvas_doc(json)?;
    let bounds = doc.content_bounds()?;
    let margin = 16.;
    let area = Rect {
        x: bounds.x - margin,
        y: bounds.y - margin,
        w: bounds.w + 2. * margin,
        h: bounds.h + 2. * margin,
    };
    let scale = (width as f32 / area.w).min(height as f32 / area.h).min(2.);
    let size = (
        (area.w * scale).ceil().max(1.) as u32,
        (area.h * scale).ceil().max(1.) as u32,
    );
    // The canvas's text names families a Linux desktop may lack: common
    // ones of its own come after them.
    let svg = gentle_core::canvas::agent::svg(&doc, &area, light).replace(
        "Helvetica, Arial, sans-serif",
        "Helvetica, Arial, Noto Sans, DejaVu Sans, Liberation Sans, Ubuntu, Cantarell, sans-serif",
    );
    let pixmap = crate::shared::backdrop::preview::rasterize_at(&svg, size, scale).ok()?;
    let picture = image::RgbaImage::from_raw(size.0, size.1, pixmap.data().to_vec())?;
    render(picture)
}

/// The shapes of a canvas file: the app's own, or a JSON Canvas's nodes as
/// notes and boxes and its edges as arrows.
pub(crate) fn canvas_doc(json: &str) -> Option<Doc> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let Some(nodes) = value["nodes"].as_array() else {
        let doc = Doc::parse(json).ok()?;
        return (!doc.shapes.is_empty()).then_some(doc);
    };
    let mut doc = Doc::default();
    let mut boxes = HashMap::new();
    let number = |node: &serde_json::Value, key: &str| node[key].as_f64().unwrap_or(0.) as f32;
    for node in nodes {
        let rect = Rect {
            x: number(node, "x"),
            y: number(node, "y"),
            w: number(node, "width").max(1.),
            h: number(node, "height").max(1.),
        };
        if let Some(id) = node["id"].as_str() {
            boxes.insert(id.to_string(), rect);
        }
        let words = |key: &str| node[key].as_str().unwrap_or_default().to_string();
        let kind = match node["type"].as_str() {
            Some("text") => Kind::Note {
                rect,
                text: words("text"),
            },
            Some("file") => Kind::Rect {
                rect,
                label: words("file").rsplit('/').next().unwrap_or_default().into(),
            },
            Some("link") => Kind::Rect {
                rect,
                label: words("url"),
            },
            _ => Kind::Rect {
                rect,
                label: words("label"),
            },
        };
        // A note is yellow, as the app's canvas makes one; a node's own
        // colour (JSON Canvas's presets 1 to 6) wins.
        let mut style = Style::default();
        if matches!(kind, Kind::Note { .. }) {
            style.color = Color::Yellow;
        }
        style.color = match node["color"].as_str() {
            Some("1") => Color::Red,
            Some("2") => Color::Orange,
            Some("3") => Color::Yellow,
            Some("4") => Color::Green,
            Some("5") => Color::Cyan,
            Some("6") => Color::Violet,
            _ => style.color,
        };
        doc.shapes.push(Shape {
            id: doc.next_id(),
            kind,
            style,
        });
    }
    for edge in value["edges"].as_array().into_iter().flatten() {
        let end = |key: &str| boxes.get(edge[key].as_str().unwrap_or_default()).copied();
        let (Some(from), Some(to)) = (end("fromNode"), end("toNode")) else {
            continue;
        };
        let (a, b) = facing(&from, &to);
        doc.shapes.push(Shape {
            id: doc.next_id(),
            kind: Kind::Arrow { a, b },
            style: Style::default(),
        });
    }
    (!doc.shapes.is_empty()).then_some(doc)
}

/// Where an arrow from box `from` to box `to` starts and ends: the middles
/// of the sides that face each other.
fn facing(from: &Rect, to: &Rect) -> ([f32; 2], [f32; 2]) {
    let centre = |r: &Rect| [r.x + r.w / 2., r.y + r.h / 2.];
    let (a, b) = (centre(from), centre(to));
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    if dx.abs() >= dy.abs() {
        let (fx, tx) = if dx >= 0. {
            (from.x + from.w, to.x)
        } else {
            (from.x, to.x + to.w)
        };
        ([fx, a[1]], [tx, b[1]])
    } else {
        let (fy, ty) = if dy >= 0. {
            (from.y + from.h, to.y)
        } else {
            (from.y, to.y + to.h)
        };
        ([a[0], fy], [b[0], ty])
    }
}

/// A size in bytes as people read it, as the original writes it: bytes
/// below a kilobyte, then the largest unit that keeps the number at least
/// 1 (1000 to a step), with at most one decimal.
pub(crate) fn size_words(bytes: u64, cx: &App) -> String {
    const UNITS: [&str; 4] = [
        "projects.size.kb",
        "projects.size.mb",
        "projects.size.gb",
        "projects.size.tb",
    ];
    if bytes < 1000 {
        let key = if bytes == 1 {
            "projects.size.byte"
        } else {
            "projects.size.bytes"
        };
        return language::text(cx, key).replace("{}", &bytes.to_string());
    }
    let (number, unit) = scaled(bytes);
    let mut number = number;
    if language::code(cx) == "es" {
        number = number.replace('.', ",");
    }
    language::text(cx, UNITS[unit]).replace("{}", &number)
}

/// `bytes` at or over a kilobyte: the number with at most one decimal, and
/// which unit from kB.
fn scaled(bytes: u64) -> (String, usize) {
    let mut value = bytes as f64 / 1000.;
    let mut unit = 0;
    while value >= 1000. && unit < 3 {
        value /= 1000.;
        unit += 1;
    }
    let number = format!("{:.1}", (value * 10.).round() / 10.);
    let number = number.strip_suffix(".0").unwrap_or(&number).to_string();
    (number, unit)
}

#[cfg(test)]
mod tests {
    use super::{Kind, Previews, Want, canvas_doc, first_lines, is_picture, look, scaled};

    /// Two rows that show one file with tokens of their own share what was
    /// read of it: drawing them in turn doesn't read it again and again.
    #[gpui_kit::test]
    fn rows_with_their_own_tokens_settle_on_one_look(cx: &mut gpui_kit::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("gentle-previews-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.md");
        std::fs::write(&file, "# Notes").unwrap();
        let path = file.to_string_lossy().into_owned();
        for token in ["a", "b"] {
            cx.update(|cx| look(&path, token, Want::Small, cx));
            cx.run_until_parked();
        }
        for token in ["a", "b", "a", "b"] {
            cx.update(|cx| {
                assert!(look(&path, token, Want::Small, cx).is_some());
                let looks = &cx.default_global::<Previews>().looks;
                assert!(!looks.values().any(|e| e.reading), "{token} read again");
            });
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sizes_read_as_the_original_writes_them() {
        assert_eq!(scaled(2_100), ("2.1".into(), 0));
        assert_eq!(scaled(1_000), ("1".into(), 0));
        assert_eq!(scaled(412_000), ("412".into(), 0));
        assert_eq!(scaled(1_300_000), ("1.3".into(), 1));
        assert_eq!(scaled(5_000_000_000), ("5".into(), 2));
    }

    #[test]
    fn pictures_are_known_by_their_ending() {
        assert!(is_picture("shot.PNG"));
        assert!(is_picture("/a/b/photo.jpeg"));
        assert!(!is_picture("notes.md"));
        assert!(!is_picture("png"));
    }

    #[test]
    fn a_json_canvas_is_drawn_as_notes_and_arrows() {
        let doc = canvas_doc(
            r#"{"nodes":[{"id":"a","type":"text","text":"Plan","x":0,"y":0,"width":200,"height":80},
                {"id":"b","type":"file","file":"docs/spec.md","x":300,"y":0,"width":200,"height":80}],
                "edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#,
        )
        .unwrap();
        assert_eq!(doc.shapes.len(), 3);
        assert!(matches!(&doc.shapes[1].kind, Kind::Rect { label, .. } if label == "spec.md"));
        assert!(
            matches!(doc.shapes[2].kind, Kind::Arrow { a, b } if a == [200., 40.] && b == [300., 40.])
        );
        assert!(canvas_doc(r#"{"nodes":[]}"#).is_none());
    }

    #[test]
    fn a_document_gives_its_first_lines() {
        assert_eq!(first_lines("# Plan\n\n- one\n- two\n"), "Plan\none\ntwo");
    }
}
