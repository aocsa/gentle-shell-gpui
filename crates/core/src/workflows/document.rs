//! An agent's output shown as a document: which outputs are Markdown, their
//! text made safe to render, and where a long one folds.
use super::nesting::{
    MAX_BYTES, MAX_NESTING, Ready, deeper_than_the_limit, once, plainly_shallow, read,
};
use super::{literal, step_words};
use crate::markdown::literal_html;
use serde_json::Value;
use std::collections::BTreeSet;

/// A long output shows this much until the person asks for all of it.
pub const HEAD_LINES: usize = 200;
pub const HEAD_BYTES: usize = 16_000;

/// Whether an output holds nothing: blank, an empty JSON value, or a files
/// object without files.
pub fn holds_nothing(body: &str) -> bool {
    let body = body.trim();
    let none = |value: &Value| match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(entries) => entries.is_empty(),
        _ => false,
    };
    // An empty value is short: a long one is not parsed to find out.
    body.is_empty()
        || body.len() <= 64
            && serde_json::from_str::<Value>(body).is_ok_and(|value| {
                let files = value.as_object().filter(|entries| entries.len() == 1);
                none(&value) || files.and_then(|f| f.get("files")).is_some_and(none)
            })
}

/// An output's name as it is read, as a step without a label is: words for an
/// id and for a document. Another kind of file keeps its own name.
pub fn result_name(output: &str) -> String {
    let file = output.rsplit(" · ").next().unwrap_or(output);
    let file = file.rsplit('/').next().unwrap_or(file);
    let stem = match file.rsplit_once('.') {
        None => output,
        Some((_, md)) if md.eq_ignore_ascii_case("md") => &output[..output.len() - md.len() - 1],
        // Another file is called what it is; its step still reads as words.
        Some(_) => {
            return match output.split_once(" · ") {
                Some((step, file)) => format!("{} · {file}", step_words(step)),
                None => output.to_owned(),
            };
        }
    };
    step_words(&stem.replace('/', " · "))
}

/// Whether an output reads as a Markdown document: a Markdown file, or
/// unnamed text with Markdown's blocks or marks. Other files, data and diffs
/// keep their text.
pub fn is_markdown(name: &str, body: &str) -> bool {
    let file = name.rsplit(" · ").next().unwrap_or(name);
    let file = file.rsplit('/').next().unwrap_or(file);
    if let Some((_, extension)) = file.rsplit_once('.') {
        return matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown");
    }
    // A Planning proposal's sections are Markdown files.
    if file.starts_with(":section") {
        return true;
    }
    let body = body.trim_start();
    let data = body.starts_with(['{', '[']) && serde_json::from_str::<Value>(body).is_ok();
    let diff = ["diff --git", "--- ", "@@ "]
        .iter()
        .any(|start| body.starts_with(start));
    !data && !diff && body.lines().any(marked)
}

/// A line with a Markdown block or inline mark.
fn marked(line: &str) -> bool {
    let line = line.trim_start();
    let heading = line.trim_start_matches('#');
    let block =
        heading.len() < line.len() && line.len() - heading.len() <= 6 && heading.starts_with(' ')
            || ["- ", "* ", "+ ", "> ", "```", "~~~", "|"]
                .iter()
                .any(|start| line.starts_with(start));
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = number.len() < line.len() && number.starts_with(". ");
    // A pair around something: a code span or strong text; or a link.
    let pair = |mark: &str| {
        line.split_once(mark)
            .and_then(|(_, rest)| rest.find(mark))
            .is_some_and(|end| end > 0)
    };
    block || numbered || pair("`") || pair("**") || line.contains("](")
}

/// `source` as the renderer may get it: no control or bidi character, also
/// none written as a numeric reference, HTML and images shown as written, and
/// no deeper than [`MAX_NESTING`], whole or folded to its [`head`]. `None` for
/// a text that cannot be made so, or not soon enough.
pub fn markdown_literal(source: &str) -> Option<String> {
    match markdown_ready(source) {
        Ready::Text(text) => Some(text),
        Ready::NotYet | Ready::AsWritten => None,
    }
}

/// [`markdown_literal`], telling a text that is still being read, on a busy
/// computer, from one that stays as written.
pub fn markdown_ready(source: &str) -> Ready {
    if source.len() > MAX_BYTES {
        return Ready::AsWritten;
    }
    // A mark of its encoding at the start is no part of the text.
    let clean = literal(source.trim_start_matches('\u{feff}'));
    let mut out = String::with_capacity(clean.len());
    let mut rest = clean.as_str();
    while let Some(at) = rest.find("&#") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match hidden_reference(rest) {
            Some(length) => {
                out.push('�');
                rest = &rest[length..];
            }
            None => {
                out.push_str("&#");
                rest = &rest[2..];
            }
        }
    }
    out.push_str(rest);
    if plainly_shallow(&out) && !out.contains('<') {
        return Ready::Text(out);
    }
    once(out, prepared)
}

/// HTML and images written over as text, and the result measured. It parses,
/// so it runs on the measuring thread.
fn prepared(mut text: String) -> Option<String> {
    // Writing over an image can bare HTML, and writing over HTML an image. A
    // text that still has one after a few turns shows as written.
    for _ in 0..3 {
        text = literal_html(&text).into_owned();
        let found = read(&text)?;
        if found.deepest > MAX_NESTING {
            return None;
        }
        if found.images.is_empty() {
            let folded = head(&text).is_none_or(|(head, _)| !deeper_than_the_limit(head));
            return folded.then_some(text);
        }
        text = without_images(&text, found.images)?;
    }
    None
}

/// `text` with every mark of each image escaped, so that all of it reads as
/// written: its alt, its address and nothing nested in them.
fn without_images(text: &str, images: Vec<std::ops::Range<usize>>) -> Option<String> {
    let mut escapes = BTreeSet::new();
    for at in images {
        // A line that goes on inside a quote starts with the quote's marks.
        let mut prefix = false;
        for (n, c) in text.get(at.clone())?.char_indices() {
            prefix = c == '\n' || prefix && matches!(c, ' ' | '\t' | '>');
            if c.is_ascii_punctuation() && !prefix {
                escapes.insert(at.start + n);
            }
        }
    }
    let mut out = String::with_capacity(text.len() + escapes.len());
    let mut copied = 0;
    for at in escapes {
        out.push_str(&text[copied..at]);
        out.push('\\');
        copied = at;
    }
    out.push_str(&text[copied..]);
    Some(out)
}

/// The length of a numeric reference at the start of `text`, when it stands
/// for a character [`literal`] replaces.
fn hidden_reference(text: &str) -> Option<usize> {
    let digits = text.strip_prefix("&#")?;
    let (digits, radix) = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (digits, 10),
    };
    let end = digits.find(';').filter(|end| (1..=7).contains(end))?;
    let number = u32::from_str_radix(&digits[..end], radix).ok()?;
    let shown = char::from_u32(number)?.to_string();
    (literal(&shown) != shown).then(|| text.len() - digits.len() + end + 1)
}

/// What a long output shows first, and how many lines that leaves out; `None`
/// when all of it shows. It cuts after a line, or inside one too long alone.
pub fn head(text: &str) -> Option<(&str, usize)> {
    let mut end = 0;
    for (lines, line) in text.split_inclusive('\n').enumerate() {
        if lines == HEAD_LINES || end + line.len() > HEAD_BYTES {
            if end == 0 {
                end = (0..=HEAD_BYTES)
                    .rev()
                    .find(|at| text.is_char_boundary(*at))?;
            }
            let left = text[end..].lines().count();
            return Some((&text[..end], left));
        }
        end += line.len();
    }
    None
}

/// A link of an agent's text that may be opened, as it was parsed: what is
/// shown and what is opened are the same.
#[derive(Debug, PartialEq)]
pub struct Link {
    pub url: String,
    /// The web page's host; an email address has none.
    pub host: Option<String>,
}

/// `None` for anything but a web page or an email: any other scheme, a relative
/// address or a path.
pub fn link(target: &str) -> Option<Link> {
    let url = url::Url::parse(target).ok()?;
    let host = match url.scheme() {
        "http" | "https" => Some(url.host_str()?.to_owned()),
        "mailto" => None,
        _ => return None,
    };
    Some(Link {
        url: url.into(),
        host,
    })
}

/// Whether an output's name only says its step again: one of the step's words.
pub fn repeats(step: &str, output: &str) -> bool {
    let name = output.strip_suffix(".md").unwrap_or(output);
    !name.is_empty()
        && step
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case(name))
}
