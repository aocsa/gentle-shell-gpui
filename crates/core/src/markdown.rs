//! Markdown helpers: where a preview's Mermaid diagrams are, so the app can
//! draw them in place of their source, a sent message as the Markdown its
//! bubble renders ([`sent_message`]), and the code spans of an answer that
//! name a file ([`paths`]).

use std::ops::Range;

use markdown::ParseOptions;
use markdown::mdast::Node;

pub mod paths;
mod segmentation;
mod sent;

pub use segmentation::{MarkdownPlan, MarkdownSegment, SegmentKind, segment_source};
pub use sent::{literal_html, sent_message, trim_folded};

/// Run the `markdown` parser; `None` when it can't parse `source`.
///
/// `markdown` 1.0.0 panics on some setext heading underlines
/// (wooorm/markdown-rs#275) and the text often comes from a model, so the
/// panic is caught here. Nothing the parser holds outlives the call.
pub(crate) fn to_mdast(source: &str, options: &ParseOptions) -> Option<Node> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(source, options)
    }))
    .ok()?
    .ok()
}

/// A fenced block of one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FencedBlock {
    /// The whole block, fences included (line ends after the closing fence).
    pub range: Range<usize>,
    /// What is between the fences.
    pub source: Range<usize>,
}

/// Every closed ` ```mermaid ` block in `text`.
pub fn mermaid_blocks(text: &str) -> Vec<FencedBlock> {
    fenced_blocks(text, "mermaid")
}

/// Every closed block of `language` in `text`, in order. A fence is up to
/// three spaces of indent and three or more backticks or tildes with the info
/// string `language`; it closes at the first line of the same character, at
/// least as long, with nothing after it. An unclosed block is left alone
/// (it is still being typed).
pub fn fenced_blocks(text: &str, language: &str) -> Vec<FencedBlock> {
    let mut blocks = Vec::new();
    let mut lines = line_spans(text);
    while let Some((start, line)) = lines.next() {
        let Some((fence, count, info)) = fence(line) else {
            continue;
        };
        let closes = |l: &str| {
            fence_run(l)
                .is_some_and(|(c, n, rest)| c == fence && n >= count && rest.trim().is_empty())
        };
        let wanted = info.split_whitespace().next() == Some(language);
        let source_start = start + line.len();
        // Skip to this fence's end whatever its language, so a ```` ```mermaid ```` shown
        // inside a longer fence isn't taken for a block of its own.
        let mut end = None;
        for (at, l) in lines.by_ref() {
            if closes(l) {
                end = Some((at, at + l.len()));
                break;
            }
        }
        if let (true, Some((source_end, block_end))) = (wanted, end) {
            blocks.push(FencedBlock {
                range: start..block_end,
                source: source_start..source_end,
            });
        }
    }
    blocks
}

/// A line of text without the backticks of its code spans, and where those
/// spans are in it. A backtick nothing closes stays.
pub fn code_spans(text: &str) -> (String, Vec<Range<usize>>) {
    let mut plain = String::with_capacity(text.len());
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('`') {
        let ticks = rest[at..].bytes().take_while(|b| *b == b'`').count();
        let inside = &rest[at + ticks..];
        let mut from = 0;
        let end = loop {
            let Some(next) = inside[from..].find('`').map(|next| from + next) else {
                break None;
            };
            let run = inside[next..].bytes().take_while(|b| *b == b'`').count();
            if run == ticks {
                break Some(next);
            }
            from = next + run;
        };
        let Some(end) = end else {
            plain.push_str(&rest[..at + ticks]);
            rest = inside;
            continue;
        };
        plain.push_str(&rest[..at]);
        let start = plain.len();
        let code = &inside[..end];
        // One space around code that starts or ends with a backtick.
        let padded = code.len() > 2 && code.starts_with(' ') && code.ends_with(' ');
        plain.push_str(if padded {
            &code[1..code.len() - 1]
        } else {
            code
        });
        if plain.len() > start {
            spans.push(start..plain.len());
        }
        rest = &inside[end + ticks..];
    }
    plain.push_str(rest);
    (plain, spans)
}

/// `(offset, line)` with each line's ending included.
fn line_spans(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n').map(move |line| {
        let start = at;
        at += line.len();
        (start, line)
    })
}

/// An opening fence: its character, length and info string.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let (c, n, rest) = fence_run(line)?;
    // A backtick fence's info string can't contain backticks.
    (c == '~' || !rest.contains('`')).then_some((c, n, rest.trim()))
}

/// Three or more backticks or tildes after at most three spaces.
fn fence_run(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim_end_matches(['\n', '\r']);
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let body = &line[indent..];
    let c = body.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = body.chars().take_while(|x| *x == c).count();
    (n >= 3).then(|| (c, n, &body[n..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(text: &str) -> Vec<&str> {
        mermaid_blocks(text)
            .into_iter()
            .map(|b| &text[b.source])
            .collect()
    }

    #[test]
    fn code_spans_lose_their_backticks_and_are_found() {
        let of = |text| {
            let (plain, spans) = code_spans(text);
            let spans: Vec<_> = spans.into_iter().map(|s| plain[s].to_owned()).collect();
            (plain, spans)
        };
        assert_eq!(
            of("As `file` and ``a`b``, é"),
            (
                "As file and a`b, é".into(),
                vec!["file".into(), "a`b".into()]
            )
        );
        for plain in ["none", "it`s", "``open `x", ""] {
            let (said, spans) = of(plain);
            assert_eq!(said, plain);
            assert!(spans.is_empty(), "{plain}");
        }
    }

    #[test]
    fn finds_mermaid_blocks_and_their_extent() {
        let text = "# T\n\n```mermaid\nflowchart LR\n  a --> b\n```\nafter\n";
        let blocks = mermaid_blocks(text);
        assert_eq!(blocks.len(), 1);
        assert_eq!(&text[blocks[0].source.clone()], "flowchart LR\n  a --> b\n");
        assert_eq!(
            &text[blocks[0].range.clone()],
            "```mermaid\nflowchart LR\n  a --> b\n```\n"
        );
    }

    #[test]
    fn other_languages_tildes_and_longer_fences() {
        let text = "```rust\nfn main() {}\n```\n~~~mermaid\nerDiagram\n~~~\n````mermaid\ngraph TD\n```\nstill inside\n````\n";
        assert_eq!(
            sources(text),
            vec!["erDiagram\n", "graph TD\n```\nstill inside\n"]
        );
    }

    #[test]
    fn a_fence_shown_inside_another_is_not_a_diagram() {
        let text = "````markdown\n```mermaid\nflowchart LR\n```\n````\n";
        assert!(sources(text).is_empty());
    }

    #[test]
    fn unclosed_and_indented_blocks_are_left_alone() {
        assert!(sources("```mermaid\nflowchart LR\n  a --> b\n").is_empty());
        // Four spaces is an indented code block, not a fence.
        assert!(sources("    ```mermaid\n    flowchart LR\n    ```\n").is_empty());
        // A closing fence with text after it doesn't close.
        assert_eq!(
            sources("```mermaid\ngraph\n``` x\n```\n"),
            vec!["graph\n``` x\n"]
        );
    }

    #[test]
    fn windows_line_endings_and_no_final_newline() {
        let text = "```mermaid\r\nflowchart LR\r\n```";
        let blocks = mermaid_blocks(text);
        assert_eq!(&text[blocks[0].source.clone()], "flowchart LR\r\n");
        assert_eq!(blocks[0].range.end, text.len());
    }
}
