//! The options an agent writes inside a question: "(a) … (b) …", or "a) …" at
//! the start of lines. They are read only where there is no doubt; anything
//! else is the question as written.

/// One of the options a question offers.
#[derive(Debug, PartialEq)]
pub struct Offer {
    /// As written, without its letter and without the word that recommends it.
    pub text: String,
    pub recommended: bool,
}

/// A question and what it offers.
#[derive(Debug, PartialEq)]
pub struct Asked {
    /// What is asked, before the first option, and what is said after them.
    pub question: String,
    pub options: Vec<Offer>,
}

const LETTERS: &[u8] = b"abcdefgh";

/// The letter that starts an option, and where it and its text start.
struct Marker {
    letter: u8,
    at: usize,
    end: usize,
    /// "a)" at the start of a line, else "(a)".
    lined: bool,
}

/// `None` for a question without options, or with any doubt about them: they
/// start at a, follow in order, each once, all written the same way, after
/// the question. A remark may follow the last one. Inside a line, the question
/// ends before them: letters in the middle of a sentence number its parts, or
/// name an option.
pub fn asked(text: &str) -> Option<Asked> {
    let markers = options(text, markers(&without_code(text))?);
    let (first, last) = (markers.first()?, markers.last()?);
    let in_order = markers
        .iter()
        .enumerate()
        .all(|(n, m)| LETTERS.get(n) == Some(&m.letter) && m.lined == first.lined);
    let question = text[..first.at].trim();
    // After the sentence that ends the options, a remark on all of it; unless
    // options have sentences of their own.
    let end = match last.lined {
        true => text.len(),
        false => last.end + sentence(&text[last.end..]).unwrap_or(text.len() - last.end),
    };
    let remark = text[end..].trim();
    let mut starts = markers.iter().skip(1).map(|m| m.at);
    let mut before = markers
        .iter()
        .filter_map(|m| Some(&text[m.end..starts.next()?]));
    if !remark.is_empty() && before.any(|option| sentence(option.trim_end()).is_some()) {
        return None;
    }
    if markers.len() < 2
        || !in_order
        || question.is_empty()
        || !first.lined && !stops(&text[..first.at])
        || !last.lined && text[last.end..end].trim().contains('\n')
        || remark.contains('\n')
    {
        return None;
    }
    let after = markers.iter().skip(1).map(|m| m.at).chain([end]);
    let options = markers.iter().zip(after).map(|(marker, to)| {
        let written = &text[marker.end..to];
        // Under its own line, an option goes on only indented.
        let apart = marker.lined
            && written
                .split('\n')
                .skip(1)
                .any(|line| !line.trim().is_empty() && !line.starts_with([' ', '\t']));
        offer(written).filter(|_| !apart)
    });
    Some(Asked {
        question: match remark {
            "" => question.to_owned(),
            remark => format!("{question}\n\n{remark}"),
        },
        options: options.collect::<Option<_>>()?,
    })
}

/// `text` with its code, fenced or inline, written over, byte for byte.
fn without_code(text: &str) -> Vec<u8> {
    let mut shown = text.as_bytes().to_vec();
    let mut fence: Option<&str> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let head = line.trim_start_matches(' ');
        let marks = ["```", "~~~"].into_iter().find(|m| head.starts_with(m));
        if fence.is_some() || marks.is_some() {
            // Its line breaks stay: what follows still starts a line.
            let end = at + line.trim_end_matches('\n').len();
            shown[at..end].fill(b'x');
            fence = match fence {
                Some(open) => (marks != Some(open)).then_some(open),
                None => marks,
            };
        }
        at += line.len();
    }
    let run = |shown: &[u8], at: usize| shown[at..].iter().take_while(|b| **b == b'`').count();
    let mut at = 0;
    while at < shown.len() {
        let ticks = run(&shown, at);
        if ticks == 0 {
            at += 1;
            continue;
        }
        let mut end = at + ticks;
        while end < shown.len() && run(&shown, end) != ticks {
            end += run(&shown, end).max(1);
        }
        // A backtick nothing closes is only a backtick.
        if end < shown.len() {
            shown[at..end + ticks].fill(b'x');
            at = end + ticks;
        } else {
            at += ticks;
        }
    }
    shown
}

/// The option letters outside parentheses; `None` when one stays open.
fn markers(text: &[u8]) -> Option<Vec<Marker>> {
    let blank = |at: usize| text.get(at).is_none_or(u8::is_ascii_whitespace);
    let letter = |at: usize| text.get(at).copied().filter(|c| LETTERS.contains(c));
    let mut found = vec![];
    let (mut at, mut open, mut line_start) = (0, 0usize, true);
    while at < text.len() {
        let c = text[at];
        let marker = if open > 0 {
            None
        } else if c == b'(' && text.get(at + 2) == Some(&b')') && blank(at + 3) {
            letter(at + 1)
                .filter(|_| at == 0 || blank(at - 1))
                .map(|letter| (letter, 3, false))
        } else if line_start && text.get(at + 1) == Some(&b')') && blank(at + 2) {
            letter(at).map(|letter| (letter, 2, true))
        } else {
            None
        };
        if let Some((letter, length, lined)) = marker {
            let end = at + length;
            found.push(Marker {
                letter,
                at,
                end,
                lined,
            });
            (at, line_start) = (end, false);
            continue;
        }
        match c {
            b'(' => open += 1,
            b')' => open = open.saturating_sub(1),
            _ => {}
        }
        line_start = c == b'\n' || line_start && matches!(c, b' ' | b'\t');
        at += 1;
    }
    (open == 0).then_some(found)
}

/// Whether what comes before an option is said in full: it ends in a stop, or
/// in a new line.
fn stops(before: &str) -> bool {
    let before = before.trim_end_matches([' ', '\t']);
    before.ends_with('\n')
        || before
            .trim_end_matches(['*', '_', ')', '"', '\'', '”'])
            .ends_with(['?', ':', '.', '!', '？', '：'])
}

/// Where the first sentence of `said` ends, when another one follows it.
fn sentence(said: &str) -> Option<usize> {
    said.match_indices(['.', '?', '!']).find_map(|(at, _)| {
        let next = said[at + 1..].strip_prefix(' ')?.trim_start();
        let word = said[..at].rsplit(char::is_whitespace).next()?;
        // "e.g. Postgres" goes on.
        let short = word.contains('.') || matches!(word, "etc" | "vs" | "approx" | "p" | "ej");
        let starts = next.starts_with(|c: char| c.is_uppercase() || matches!(c, '¿' | '¡'));
        (starts && !short).then_some(at + 1)
    })
}

/// The markers that start an option. One that repeats a letter in the middle
/// of a sentence only names that option.
fn options(text: &str, found: Vec<Marker>) -> Vec<Marker> {
    let mut kept: Vec<Marker> = vec![];
    for marker in found {
        let before = text[..marker.at].trim_end();
        let word = before.rsplit(char::is_whitespace).next().unwrap_or("");
        let apart = marker.lined
            || before.ends_with([';', ',', '.', '?', '!', ':', ')'])
            || matches!(word, "or" | "and" | "o" | "y");
        if apart || !kept.iter().any(|m| m.letter == marker.letter) {
            kept.push(marker);
        }
    }
    kept
}

/// One option's own words; `None` when what is there is no option, only a
/// mention of one.
fn offer(written: &str) -> Option<Offer> {
    let trimmed = |text: &str| {
        text.trim()
            .trim_end_matches([';', ',', '.', '?', ' '])
            .to_owned()
    };
    let mut text = trimmed(written);
    // The word that joins it to the next one. "o" and "y" only after a stop.
    for (word, stop) in [("or", false), ("and", false), ("o", true), ("y", true)] {
        if let Some(rest) = text.strip_suffix(word)
            && (rest.is_empty() || rest.ends_with(char::is_whitespace))
            && (!stop || rest.trim_end().ends_with([';', ',']))
        {
            text = trimmed(rest);
            break;
        }
    }
    let lower = text.to_ascii_lowercase();
    let mut recommended = false;
    for word in ["recommended", "recomendado", "recomendada"] {
        let alone = format!("({word})");
        let after = [", ", "— ", "- "].map(|mark| format!("{mark}{word}"));
        if let Some(at) = lower.find(&alone) {
            text.replace_range(at..at + alone.len(), "");
            recommended = true;
        } else if let Some(mark) = after.iter().find(|end| lower.ends_with(*end)) {
            text.truncate(text.len() - mark.len());
            recommended = true;
        } else {
            // With its reason, which stays with the option.
            recommended = [" ", ":", ",", ";"]
                .iter()
                .any(|next| lower.contains(&format!("({word}{next}")))
                && !lower.contains(&format!("({word} against"));
        }
        if recommended {
            text = trimmed(&text).replace("  ", " ");
            break;
        }
    }
    let joins = ["or ", "and ", "o ", "y "]
        .iter()
        .any(|start| text.starts_with(start));
    (!text.is_empty() && !joins).then_some(Offer { text, recommended })
}
