//! How deep an agent's Markdown goes, measured before it is rendered. The
//! parser and the renderer recurse once for each level, on the view's worker
//! threads too, and a stack overflow ends the process.
//!
//! The text is parsed as the renderer parses it, on a thread whose stack takes
//! any text of [`MAX_BYTES`], and the tree is walked and dropped there without
//! recursion. What cannot be measured counts as too deep.

use markdown::mdast::Node;
use markdown::{ParseOptions, to_mdast};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The deepest text rendered as Markdown. On the 512 KiB stack of a dispatch
/// worker, where the view parses a long text, the parser of gpui-base 1.0.0
/// overflows from 108 levels on (emphasis and lists; quotes from 217), so
/// there is a margin of three; an app test keeps it. No plan an agent writes
/// nests past a dozen.
pub const MAX_NESTING: usize = 32;

/// A longer text shows as written. A level takes at least one byte of it, so
/// this bounds how deep the parser recurses on the measuring thread.
pub const MAX_BYTES: usize = 256 * 1024;

/// A kibibyte for each level a text of [`MAX_BYTES`] can reach. Reserved, not
/// used: only what the parser touches is ever backed by memory.
const STACK: usize = 256 << 20;

/// How long the person waits for a document's measuring. The parser's time
/// grows faster than a deep text does.
const PATIENCE: Duration = Duration::from_secs(1);

/// Whether `text` may nest past [`MAX_NESTING`], or holds an image, whose own
/// nesting its tree does not show.
pub fn nests_too_deep(text: &str) -> bool {
    if text.len() > MAX_BYTES {
        return true;
    }
    if plainly_shallow(text) {
        return false;
    }
    let text = text.to_owned();
    on_deep_stack(move || deeper_than_the_limit(&text)) != Some(false)
}

/// Whether `text` cannot pass the limit nor hold an image, whatever the parser
/// makes of it, so that nothing needs to parse it.
pub(super) fn plainly_shallow(text: &str) -> bool {
    marks(text) < MAX_NESTING && !text.contains("![")
}

/// `work` run where the parser may recurse over a text of [`MAX_BYTES`];
/// `None` when it panics, takes too long or its thread cannot start.
fn on_deep_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, result) = sync_channel(1);
    deep_thread(move || _ = done.send(work()));
    result.recv_timeout(PATIENCE).ok()
}

/// Starts `work` on a deep stack; one that cannot start is dropped.
fn deep_thread(work: impl FnOnce() + Send + 'static) {
    _ = std::thread::Builder::new()
        .name("markdown-depth".into())
        .stack_size(STACK)
        .spawn(work);
}

/// A text that a busy computer takes this long to read is given up for good.
const GIVE_UP: Duration = Duration::from_secs(10);

/// What came of making a text safe to render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ready {
    Text(String),
    /// Still being read: it shows as written, and can be asked for again.
    NotYet,
    AsWritten,
}

/// One text being made ready, and what came of it.
struct Job {
    answer: Mutex<Option<Option<String>>>,
    done: Condvar,
    started: Instant,
}

static RUNNING: LazyLock<Mutex<HashMap<String, Arc<Job>>>> = LazyLock::new(Default::default);
/// The texts given up on, by their hash: they are not read again.
static REFUSED: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Default::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends a job, also when its work panics or its thread never starts.
struct Ending {
    job: Arc<Job>,
    answer: Option<String>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        *lock(&self.job.answer) = Some(self.answer.take());
        self.job.done.notify_all();
    }
}

/// What `work` makes of `text` on a deep stack. Only the first to ask waits,
/// for [`PATIENCE`]; what is ready later is there for whoever asks again. A
/// text it refused, or did not finish by [`GIVE_UP`], is never read again, and
/// one still being read gets no second thread.
pub(super) fn once(text: String, work: fn(String) -> Option<String>) -> Ready {
    within(text, work, PATIENCE, GIVE_UP)
}

pub(super) fn within(
    text: String,
    work: fn(String) -> Option<String>,
    patience: Duration,
    give_up: Duration,
) -> Ready {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    let key = hasher.finish();
    if lock(&REFUSED).contains(&key) {
        return Ready::AsWritten;
    }
    let (job, start) = {
        let mut running = lock(&RUNNING);
        match running.get(&text) {
            Some(job) => (job.clone(), false),
            None => {
                let job = Arc::new(Job {
                    answer: Mutex::default(),
                    done: Condvar::new(),
                    started: Instant::now(),
                });
                running.insert(text.clone(), job.clone());
                (job, true)
            }
        }
    };
    if start {
        let ending = Ending {
            job: job.clone(),
            answer: None,
        };
        let text = text.clone();
        deep_thread(move || {
            // It ends the job when it drops, after the work or in its panic.
            let mut ending = ending;
            ending.answer = work(text);
        });
    }
    let patience = if start { patience } else { Duration::ZERO };
    let waited = job
        .done
        .wait_timeout_while(lock(&job.answer), patience, |answer| answer.is_none());
    let answer = waited.unwrap_or_else(PoisonError::into_inner).0.clone();
    let ready = match answer {
        Some(Some(text)) => Ready::Text(text),
        None if job.started.elapsed() < give_up => return Ready::NotYet,
        _ => Ready::AsWritten,
    };
    if ready == Ready::AsWritten {
        lock(&REFUSED).insert(key);
    }
    lock(&RUNNING).remove(&text);
    ready
}

/// The characters a level can start with. Each level takes one of them, but
/// for a bare address, which adds a single one: with fewer than
/// [`MAX_NESTING`], a text cannot pass it, whatever the parser makes of it.
fn marks(text: &str) -> usize {
    let mut before = ' ';
    text.chars()
        .filter(|c| {
            let numbered = matches!(c, '.' | ')') && before.is_ascii_digit();
            before = *c;
            numbered || matches!(c, '>' | '-' | '*' | '+' | '_' | '~' | '[' | '<')
        })
        .count()
}

/// The options of the conversations' Markdown view (`TextView::markdown` with
/// no extensions of ours).
fn rendered_options() -> ParseOptions {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options
}

/// Whether the parsed `text` is past the limit or holds an image. To be run on
/// a deep stack.
pub(super) fn deeper_than_the_limit(text: &str) -> bool {
    read(text).is_none_or(|read| read.deepest > MAX_NESTING || !read.images.is_empty())
}

/// What a parsed text holds.
#[derive(Default)]
pub(super) struct Reading {
    /// Its levels.
    pub deepest: usize,
    /// Where each image the view would show is written, or the formula it
    /// reads as prose that holds one.
    pub images: Vec<std::ops::Range<usize>>,
}

/// `text` as the view reads it; `None` when it does not parse. To be run on a
/// deep stack.
pub(super) fn read(text: &str) -> Option<Reading> {
    read_with(text, to_mdast(text, &rendered_options()).ok()?, true)
}

fn read_with(source: &str, root: Node, math: bool) -> Option<Reading> {
    let mut found = Reading::default();
    let mut nodes = vec![(root, 0)];
    // Each node leaves its children behind, so none drops with a tree under it.
    while let Some((mut node, above)) = nodes.pop() {
        let at = node
            .position()
            .map(|at| at.start.offset..at.end.offset)
            .unwrap_or_default();
        let written = source.get(at.clone()).unwrap_or_default();
        let levels = match &node {
            Node::Blockquote(_)
            | Node::ListItem(_)
            | Node::FootnoteDefinition(_)
            | Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Delete(_)
            | Node::Link(_)
            | Node::LinkReference(_) => 1,
            Node::Image(_) | Node::ImageReference(_) => {
                found.images.push(at.clone());
                0
            }
            // The parser turns its label into plain text, recursing over it,
            // and the tree keeps none of it: each level had its mark.
            Node::FootnoteReference(_) => {
                let mark = |b: &u8| matches!(b, b'*' | b'_' | b'~' | b'[');
                written.bytes().filter(mark).count().max(1)
            }
            // The renderer's HTML reader recurses over the tags.
            Node::Html(html) => html.value.matches('<').count(),
            _ => 0,
        };
        found.deepest = found.deepest.max(above + levels);
        // The view reads a formula nobody claims again, as ordinary prose.
        if math && matches!(node, Node::InlineMath(_)) {
            let mut prose = rendered_options();
            prose.constructs.math_text = false;
            prose.constructs.math_flow = false;
            let root = to_mdast(written, &prose).ok()?;
            // It shows that reading only when it is one paragraph.
            let shown = matches!(
                root.children().map(Vec::as_slice),
                Some([Node::Paragraph(_)])
            );
            let inside = read_with(written, root, false)?;
            found.deepest = found.deepest.max(above + inside.deepest);
            if shown && !inside.images.is_empty() {
                found.images.push(at.clone());
            }
        }
        if let Some(children) = node.children_mut() {
            let below = above + levels;
            nodes.extend(std::mem::take(children).into_iter().map(|c| (c, below)));
        }
    }
    Some(found)
}
