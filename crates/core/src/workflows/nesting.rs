//! How deep an agent's Markdown goes, measured before it is rendered. The
//! parser and the renderer recurse once for each level, so a few thousand
//! overflow the stack and end the process.
//!
//! The text is parsed as the renderer parses it, on a thread whose stack takes
//! any text of [`MAX_BYTES`], and the tree is walked and dropped there without
//! recursion. What cannot be measured counts as too deep.

use markdown::mdast::Node;
use markdown::{ParseOptions, to_mdast};
use std::sync::mpsc::sync_channel;
use std::time::Duration;

/// The deepest text rendered as Markdown. The crash is past a thousand levels
/// on an 8 MiB stack; no document an agent writes comes near this.
pub const MAX_NESTING: usize = 64;

/// A longer text shows as written. A level takes at least one byte of it, so
/// this bounds how deep the parser recurses on the measuring thread.
pub const MAX_BYTES: usize = 256 * 1024;

/// A kibibyte for each level a text of [`MAX_BYTES`] can reach. Reserved, not
/// used: only what the parser touches is ever backed by memory.
const STACK: usize = 256 << 20;

/// The parser's time grows faster than a deep text does, and the person waits
/// for it: what takes longer shows as written.
const PATIENCE: Duration = Duration::from_secs(2);

/// Whether `text` may nest past [`MAX_NESTING`].
pub fn nests_too_deep(text: &str) -> bool {
    if text.len() > MAX_BYTES {
        return true;
    }
    if marks(text) < MAX_NESTING {
        return false;
    }
    let text = text.to_owned();
    on_deep_stack(move || deeper_than_the_limit(&text)) != Some(false)
}

/// `work` run where the parser may recurse over a text of [`MAX_BYTES`];
/// `None` when it panics, takes too long or its thread cannot start.
pub(super) fn on_deep_stack<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (done, result) = sync_channel(1);
    std::thread::Builder::new()
        .name("markdown-depth".into())
        .stack_size(STACK)
        .spawn(move || done.send(work()))
        .ok()?;
    result.recv_timeout(PATIENCE).ok()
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

fn deeper_than_the_limit(text: &str) -> bool {
    depth(text, &rendered_options()).is_none_or(|depth| depth > MAX_NESTING)
}

/// The levels of `source` parsed with `options`; `None` when it does not parse.
fn depth(source: &str, options: &ParseOptions) -> Option<usize> {
    let mut deepest = 0;
    let mut nodes = vec![(to_mdast(source, options).ok()?, 0)];
    // Each node leaves its children behind, so none drops with a tree under it.
    while let Some((mut node, above)) = nodes.pop() {
        let written = node
            .position()
            .and_then(|at| source.get(at.start.offset..at.end.offset))
            .unwrap_or_default();
        let levels = match &node {
            Node::Blockquote(_)
            | Node::ListItem(_)
            | Node::FootnoteDefinition(_)
            | Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Delete(_)
            | Node::Link(_)
            | Node::LinkReference(_) => 1,
            // The parser turns what these hold into plain text, recursing over
            // it, and the tree keeps none of it: each level had its mark.
            Node::Image(_) | Node::ImageReference(_) | Node::FootnoteReference(_) => {
                let label = written.rfind("](").map_or(written, |end| &written[..end]);
                let mark = |b: &u8| matches!(b, b'*' | b'_' | b'~' | b'[');
                label.bytes().filter(mark).count().max(1)
            }
            // The renderer's HTML reader recurses over the tags.
            Node::Html(html) => html.value.matches('<').count(),
            _ => 0,
        };
        deepest = deepest.max(above + levels);
        // The view reads a formula nobody claims again, as ordinary prose.
        if matches!(node, Node::InlineMath(_)) && options.constructs.math_text {
            let mut prose = rendered_options();
            prose.constructs.math_text = false;
            prose.constructs.math_flow = false;
            deepest = deepest.max(above + depth(written, &prose)?);
        }
        if let Some(children) = node.children_mut() {
            let below = above + levels;
            nodes.extend(std::mem::take(children).into_iter().map(|c| (c, below)));
        }
    }
    Some(deepest)
}
