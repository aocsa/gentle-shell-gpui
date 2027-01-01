//! A thread's steps, plain one-line text, and the project's list of files
//! and artifacts: how a change lands on the steps, how each stands, how
//! text that agents wrote stays on its own line, and how the list is found
//! and sorted.
//!
//! Ported from pi-roam-projects' `src/shared/plan.ts`, `plain-text.ts` and
//! `items.ts` (MIT, Ben Vinegar). Lengths and cuts that the original makes
//! with JavaScript strings count UTF-16 units here too ([`utf16_len`],
//! [`json_units`]), so that an emoji counts as two wherever it did there.

use super::model::{Pin, Plan, ProjectFile};
use super::threads::Group;
use std::cmp::Ordering;
use std::collections::HashSet;

// JavaScript's strings.

/// Whether JavaScript's `\s` (and `trim`) takes `c`: Unicode's White_Space
/// but U+0085, and U+FEFF besides.
pub fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `text` without JavaScript's whitespace at either end (`trim`).
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// `text` without JavaScript's whitespace at its end (`trimEnd`).
pub fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(is_js_space)
}

/// How long JavaScript says `text` is: its UTF-16 units.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `text` as `JSON.stringify` writes a string.
pub fn json_string(text: &str) -> String {
    json_units(&text.encode_utf16().collect::<Vec<_>>())
}

/// UTF-16 units as `JSON.stringify` writes them: half of a pair that a cut
/// left alone is written as `\udXXX`, as JavaScript does.
pub fn json_units(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len() + 2);
    out.push('"');
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok('"') => out.push_str("\\\""),
            Ok('\\') => out.push_str("\\\\"),
            Ok('\u{8}') => out.push_str("\\b"),
            Ok('\t') => out.push_str("\\t"),
            Ok('\n') => out.push_str("\\n"),
            Ok('\u{c}') => out.push_str("\\f"),
            Ok('\r') => out.push_str("\\r"),
            Ok(c) if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            Ok(c) => out.push(c),
            Err(lone) => out.push_str(&format!("\\u{:04x}", lone.unpaired_surrogate())),
        }
    }
    out.push('"');
    out
}

// plain-text.ts: text that agents wrote or named, as it goes into a line of a
// prompt or of the panel.

/// `text` on one line, without control characters.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for c in text.chars() {
        if is_js_space(c) || c.is_control() {
            gap = true;
        } else {
            if gap {
                out.push(' ');
                gap = false;
            }
            out.push(c);
        }
    }
    if gap {
        out.push(' ');
    }
    js_trim(&out).to_string()
}

/// `text` on one line in quotes; quotes of its own are escaped, so it ends
/// where the last one stands.
pub fn quoted(text: &str) -> String {
    json_string(&one_line(text))
}

/// Whether `c` ends a line, whatever wrote it.
fn is_break(c: char) -> bool {
    matches!(
        c,
        '\r' | '\n' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// The lines of `text` that say something, whatever ends one.
pub fn lines_of(text: &str) -> Vec<String> {
    text.split(is_break)
        .filter(|line| !js_trim(line).is_empty())
        .map(|line| js_trim_end(line).to_string())
        .collect()
}

/// The lines of `text`, each after a bar: none can pass for a line of what
/// stands around it.
pub fn barred(text: &str) -> String {
    lines_of(text)
        .iter()
        .map(|line| format!("| {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

// Word search, as the host's search does it: each folded word of the query
// starts a word of the name. Rebuilt from what Pi Roam does; none of its code.

/// Latin letters with a diacritic, each by the letter it folds to.
const FOLDED: [(&str, char); 19] = [
    ("àáâãäåāăą", 'a'),
    ("çćĉċč", 'c'),
    ("ď", 'd'),
    ("èéêëēĕėęě", 'e'),
    ("ĝğġģ", 'g'),
    ("ĥ", 'h'),
    ("ìíîïĩīĭį", 'i'),
    ("ĵ", 'j'),
    ("ķ", 'k'),
    ("ĺļľ", 'l'),
    ("ñńņň", 'n'),
    ("òóôõöōŏő", 'o'),
    ("ŕŗř", 'r'),
    ("śŝşš", 's'),
    ("ţť", 't'),
    ("ùúûüũūŭůűų", 'u'),
    ("ŵ", 'w'),
    ("ýÿŷ", 'y'),
    ("źżž", 'z'),
];

/// `text` in small letters without diacritics: decomposed marks go, Latin
/// letters with one become the letter, and the `ﬀ`–`ﬆ` ligatures their
/// letters.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            'ǆ' => out.push_str("dz"),
            'ǉ' => out.push_str("lj"),
            'ǌ' => out.push_str("nj"),
            _ => match FOLDED.iter().find(|(from, _)| from.contains(c)) {
                Some((_, to)) => out.push(*to),
                None => out.push(c),
            },
        }
    }
    out
}

/// The words of folded `text`: its runs of letters and digits.
fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

/// Whether `name` matches `query`: each folded word of the query starts a
/// word of the name. A query without words matches everything.
pub fn matches_words(name: &str, query: &str) -> bool {
    let (name, query) = (fold(name), fold(query));
    let known = words(&name);
    words(&query)
        .iter()
        .all(|word| known.iter().any(|one| one.starts_with(word)))
}

// plan.ts: a thread's steps.

/// `before` with new `steps`, more of them `done`, or both; none where there
/// are no steps to be done with.
pub fn planned(
    before: Option<&Plan>,
    steps: Option<Vec<String>>,
    done: Option<usize>,
) -> Option<Plan> {
    let all = steps.or_else(|| before.map(|plan| plan.steps.clone()))?;
    let done = done.unwrap_or(0).min(all.len());
    Some(Plan { steps: all, done })
}

/// How a step stands: over, the one the thread is at, or still to come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStand {
    Done,
    Now,
    Next,
}

/// A step and how it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepNow<'a> {
    pub step: &'a str,
    pub stand: StepStand,
}

/// `plan`'s steps, each with how it stands.
pub fn standing(plan: &Plan) -> Vec<StepNow<'_>> {
    plan.steps
        .iter()
        .enumerate()
        .map(|(at, step)| StepNow {
            step,
            stand: match at.cmp(&plan.done) {
                Ordering::Less => StepStand::Done,
                Ordering::Equal => StepStand::Now,
                Ordering::Greater => StepStand::Next,
            },
        })
        .collect()
}

/// Whether a card says the thread's line too: where its steps don't tell
/// what goes on, as it has none, all are done, or it rests.
pub fn says_line(plan: Option<&Plan>, group: Group) -> bool {
    match plan {
        None => true,
        Some(plan) => group != Group::Working || plan.done >= plan.steps.len(),
    }
}

// items.ts: the project's files and artifacts as one list.

/// Whether two files are the same place on the same machine.
pub fn same_file(a: &ProjectFile, b: &ProjectFile) -> bool {
    a.machine == b.machine && a.path == b.path
}

/// Whether two pins pin the same thing; a thing's name plays no part.
pub fn same_pin(a: &Pin, b: &Pin) -> bool {
    match (a, b) {
        (Pin::File { file: a }, Pin::File { file: b }) => same_file(a, b),
        (Pin::Thing { thing: a, .. }, Pin::Thing { thing: b, .. }) => a == b,
        _ => false,
    }
}

/// A file's row key.
pub fn file_key(file: &ProjectFile) -> String {
    format!("file:{}:{}", file.machine, file.path)
}

/// A thing's row key.
pub fn thing_key(thing: &str) -> String {
    format!("thing:{thing}")
}

/// A pin's row key: the item it pins.
pub fn pin_key(pin: &Pin) -> String {
    match pin {
        Pin::File { file } => file_key(file),
        Pin::Thing { thing, .. } => thing_key(thing),
    }
}

/// Path `path`'s last name, by either system's separators; "" for a root
/// (`/`, `C:\`, a share's `\\server\share` counts whole).
pub fn last_name(path: &str) -> &str {
    let is_separator = |c: char| c == '/' || c == '\\';
    let trimmed = path.trim_end_matches(is_separator);
    let bytes = trimmed.as_bytes();
    if trimmed.is_empty()
        || (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return "";
    }
    let share = ["\\\\", "//"].iter().any(|start| path.starts_with(start));
    if share && trimmed[2..].matches(is_separator).count() <= 1 {
        return "";
    }
    match trimmed.rfind(is_separator) {
        Some(at) => &trimmed[at + 1..],
        None => trimmed,
    }
}

/// What a file's row is called: its last name (an upload's own, without the
/// host's `uploads/<session>/<8 hex>-` prefix), or the path itself for a root.
pub fn file_name(path: &str) -> String {
    static UPLOADED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[\\/]uploads[\\/][^\\/]+[\\/][0-9a-f]{8}-([^\\/]+)$")
            .expect("valid upload pattern")
    });
    if let Some(uploaded) = UPLOADED.captures(path) {
        return uploaded[1].to_string();
    }
    match last_name(path) {
        "" => path.to_string(),
        name => name.to_string(),
    }
}

/// What a file row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    File,
    Folder,
    Missing,
    Unread,
}

/// A row's own part: a file or folder on a machine, or a thing of the session.
#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    File {
        kind: FileKind,
        file: ProjectFile,
        size: u64,
        /// Added by hand or by an agent, so it can be taken off again; the
        /// project's folder and what is in it can't.
        added: bool,
        /// The folder the project works in.
        own: bool,
    },
    Thing {
        thing: String,
        thing_kind: String,
    },
}

/// One row of the project's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The row's name in the list, the same for a file listed twice (in the
    /// project's folder and added).
    pub key: String,
    pub name: String,
    pub pin: Pin,
    pub at: Option<i64>,
    pub kind: ItemKind,
}

impl Item {
    fn is_folder(&self) -> bool {
        matches!(
            self.kind,
            ItemKind::File {
                kind: FileKind::Folder,
                ..
            }
        )
    }
}

/// What the list is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Changed,
}

/// How the list is sorted: by what, and whether the other way round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub by: SortBy,
    pub down: bool,
}

/// Names compared as people read them: folded first, then as written. The
/// original uses the browser's `localeCompare`; this is its approximation.
fn name_order(a: &str, b: &str) -> Ordering {
    fold(a).cmp(&fold(b)).then_with(|| a.cmp(b))
}

/// `items` matching `query`, each key once (the first wins), folders first,
/// then by `sort`.
pub fn list_items<'a>(items: &'a [Item], query: &str, sort: Sort) -> Vec<&'a Item> {
    let mut seen = HashSet::new();
    let searched = !js_trim(query).is_empty();
    let mut shown: Vec<&Item> = items
        .iter()
        .filter(|item| {
            if seen.contains(item.key.as_str()) || (searched && !matches_words(&item.name, query)) {
                return false;
            }
            seen.insert(item.key.as_str());
            true
        })
        .collect();
    shown.sort_by(|a, b| {
        let folders = b.is_folder().cmp(&a.is_folder());
        if folders != Ordering::Equal {
            return folders;
        }
        let changed = match sort.by {
            SortBy::Changed => a.at.unwrap_or(0).cmp(&b.at.unwrap_or(0)),
            SortBy::Name => Ordering::Equal,
        };
        let order = changed.then_with(|| name_order(&a.name, &b.name));
        if sort.down { order.reverse() } else { order }
    });
    shown
}

#[cfg(test)]
#[path = "tests/steps.rs"]
mod tests;
