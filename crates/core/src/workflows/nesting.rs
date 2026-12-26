//! How deep an agent's Markdown goes, measured before it is parsed. The parser
//! and the renderer recurse once for each level, so a few thousand overflow the
//! stack and end the process.
//!
//! The measure is a linear scan that never counts fewer levels than the parser
//! makes: what it cannot be sure about, it counts. Block levels are the quote,
//! list and footnote marks that open a line, with its indentation; inline ones
//! are the emphasis, strikethrough and brackets still open.

/// The deepest text rendered as Markdown. The crash is past a thousand levels
/// on an 8 MiB stack; no document an agent writes comes near this.
pub const MAX_NESTING: usize = 64;

/// Whether `text` may nest past [`MAX_NESTING`].
pub fn nests_too_deep(text: &str) -> bool {
    let (mut blocks, mut inline) = (0, Inline::default());
    // The open fence's mark and length. Its lines are code: nothing nests.
    let mut fence: Option<(char, usize)> = None;
    // Fences are passed over only while each one is sure to be a fence.
    let (mut sure, mut defining) = (true, false);
    // An indented fence: its mark, its length and its indent. It may stand on
    // its own or inside a list item.
    let mut indented: Option<(char, usize, usize)> = None;
    for line in text.split('\n') {
        if let Some((mark, length)) = fence {
            if closes(line, mark, length) {
                fence = None;
            }
            continue;
        }
        let head = line.trim_start_matches(' ');
        let indent = line.len() - head.len();
        if let Some((mark, length, from)) = indented {
            // Where it ends is not known once a line stands left of it: no
            // fence is certain after that.
            sure &= indent >= from || head.is_empty();
            if closes(line, mark, length) {
                indented = None;
            }
        } else if (1..=3).contains(&indent) {
            indented = opens(head).map(|(mark, length)| (mark, length, indent));
        }
        if indent <= 3 && (head.starts_with('<') || head.starts_with("$$")) {
            // HTML and formulas can hold what looks like a fence.
            sure = false;
        }
        if let Some(opened) = opens(line) {
            // So can a definition's title.
            sure &= !defining && indented.is_none();
            if sure {
                inline.end();
                fence = Some(opened);
                continue;
            }
        }
        defining = !blank(line) && (defining || indent <= 3 && head.starts_with('['));
        let prefix = Prefix::read(line);
        if prefix.marks > 0 {
            blocks = blocks.max(prefix.marks + prefix.columns / 2);
        }
        let rest = &line[prefix.end..];
        let empty = blank(rest);
        let heading = prefix.columns <= 3 && heading(rest);
        // A blank line, an item that interrupts and a heading end what is open.
        if empty && !prefix.listed || !empty && prefix.interrupts || heading {
            inline.end();
        }
        inline.line(line, prefix.end);
        if heading {
            inline.end();
        }
        if blocks + inline.deepest > MAX_NESTING {
            return true;
        }
    }
    false
}

/// Nothing but what Markdown takes for blank: not a no-break space.
fn blank(text: &str) -> bool {
    text.trim_matches([' ', '\t']).is_empty()
}

/// The fence a line at the margin opens. Indented, it may be inside a list
/// item and end with it, so it is read as text.
fn opens(line: &str) -> Option<(char, usize)> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = line.chars().take_while(|c| *c == mark).count();
    (length >= 3 && !(mark == '`' && line[length..].contains('`'))).then_some((mark, length))
}

fn closes(line: &str, mark: char, length: usize) -> bool {
    let head = line.trim_start_matches(' ');
    let run = head.chars().take_while(|c| *c == mark).count();
    line.len() - head.len() <= 3 && run >= length && blank(&head[run..])
}

fn heading(rest: &str) -> bool {
    let rest = rest.trim_start_matches(' ');
    let after = rest.trim_start_matches('#');
    (1..=6).contains(&(rest.len() - after.len()))
        && (after.is_empty() || after.starts_with([' ', '\t']))
}

/// The quote, list and footnote marks a line opens with.
struct Prefix {
    marks: usize,
    /// Indentation besides the one space each mark takes.
    columns: usize,
    /// Where the line's own text starts.
    end: usize,
    /// One of them is a list's.
    listed: bool,
    /// It starts an item that ends a paragraph before it.
    interrupts: bool,
}

impl Prefix {
    fn read(line: &str) -> Self {
        let bytes = line.as_bytes();
        let mut prefix = Self {
            marks: 0,
            columns: 0,
            end: 0,
            listed: false,
            interrupts: false,
        };
        let mut at = 0;
        loop {
            let before = prefix.columns;
            while let Some(space @ (b' ' | b'\t')) = bytes.get(at) {
                prefix.columns += if *space == b'\t' { 4 } else { 1 };
                at += 1;
            }
            let indent = prefix.columns - before;
            let spaced = |at: usize| matches!(bytes.get(at), None | Some(b' ' | b'\t'));
            let digits = bytes[at..]
                .iter()
                .take(10)
                .take_while(|b| b.is_ascii_digit())
                .count();
            let (width, list, first) = match bytes.get(at) {
                Some(b'>') => (1, false, false),
                Some(b'-' | b'*' | b'+') if spaced(at + 1) => (1, true, true),
                Some(b'0'..=b'9')
                    if digits <= 9
                        && matches!(bytes.get(at + digits), Some(b'.' | b')'))
                        && spaced(at + digits + 1) =>
                {
                    (digits + 1, true, &bytes[at..at + digits] == b"1")
                }
                Some(b'[') if bytes.get(at + 1) == Some(&b'^') => match line[at..].find("]:") {
                    Some(label) => (label + 2, false, false),
                    None => break,
                },
                _ => break,
            };
            if list && !prefix.listed {
                prefix.listed = true;
                prefix.interrupts = first && indent <= 3;
            }
            prefix.marks += 1;
            at += width;
            if matches!(bytes.get(at), Some(b' ' | b'\t')) {
                at += 1;
            }
        }
        prefix.end = at;
        prefix
    }
}

/// What stays open inside a block of text. Where the scan cannot tell where
/// something ends, it stays open until the block does.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// Emphasis or strikethrough: its mark, its length, and whether it can
    /// only open.
    Run(char, usize, bool),
    Bracket,
    /// What binds tighter than emphasis, so nothing closes across it.
    /// A link's address, which a `)` ends while it has no space in it.
    Destination,
    /// A tag or address whose end is not known.
    Angle,
    /// A formula's mark, by its length.
    Dollar(usize),
    Tick,
}

impl Open {
    fn binds(self) -> bool {
        matches!(self, Self::Destination | Self::Angle | Self::Dollar(_))
    }

    fn levels(self) -> usize {
        match self {
            Self::Run(_, length, _) => length,
            Self::Bracket => 1,
            _ => 0,
        }
    }
}

#[derive(Default)]
struct Inline {
    open: Vec<Open>,
    depth: usize,
    deepest: usize,
    /// A backtick was left alone: a later one may close it, lines below.
    unsure: bool,
    /// The open addresses, tags and formulas: a backtick in one opens nothing.
    tight: usize,
    /// A space stood in one of them, so a `)` may be part of a title.
    spaced: bool,
}

impl Inline {
    fn end(&mut self) {
        self.open.clear();
        self.depth = 0;
        self.unsure = false;
        self.tight = 0;
        self.spaced = false;
    }

    fn push(&mut self, open: Open) {
        self.depth += open.levels();
        self.tight += usize::from(open.binds());
        self.deepest = self.deepest.max(self.depth);
        self.open.push(open);
    }

    /// Closes `open` when nothing opened after it is still open.
    fn close(&mut self, open: Open) -> bool {
        let closed = self.open.last() == Some(&open);
        if closed {
            self.open.pop();
            self.depth -= open.levels();
            self.tight -= usize::from(open.binds());
        }
        closed
    }

    fn space(&mut self) {
        self.spaced |= self.tight > 0;
    }

    fn toggle(&mut self, open: Open) {
        if !self.close(open) {
            self.push(open);
        }
    }

    /// The text of `line` from `from`, the marks before it being ASCII.
    fn line(&mut self, line: &str, from: usize) {
        let chars: Vec<char> = line.chars().collect();
        let run = |at: usize| chars[at..].iter().take_while(|c| **c == chars[at]).count();
        let mut at = from;
        // In a bare address, which may hold a backtick that opens nothing.
        let mut address = false;
        while at < chars.len() {
            let c = chars[at];
            let next = chars.get(at + 1).copied();
            if c.is_whitespace() {
                address = false;
                self.space();
            }
            address |= chars[at..].starts_with(&[':', '/', '/'])
                || chars[at..].starts_with(&['w', 'w', 'w', '.']);
            match c {
                '\\' if next.is_some_and(|c| c.is_ascii_punctuation()) => {
                    at += 1;
                    if address {
                        at += self.escaped_or_not(&chars, at) - 1;
                    }
                }
                '`' => {
                    let length = run(at);
                    // Within what binds as tightly, it may open nothing.
                    self.unsure |= address || self.tight > 0;
                    // A span closed on its line holds nothing that nests.
                    let mut end = at + length;
                    while !self.unsure && end < chars.len() {
                        if chars[end] != '`' {
                            end += 1;
                        } else if run(end) == length {
                            break;
                        } else {
                            end += run(end);
                        }
                    }
                    if !self.unsure && end < chars.len() {
                        at = end + length - 1;
                    } else {
                        self.unsure = true;
                        self.push(Open::Tick);
                        at += length - 1;
                    }
                }
                '*' | '_' | '~' => {
                    let length = run(at);
                    self.delimiters(&chars, at, length);
                    at += length - 1;
                }
                '[' => self.push(Open::Bracket),
                ']' => {
                    self.close(Open::Bracket);
                    if next == Some('(') {
                        self.push(Open::Destination);
                        at += 1;
                    }
                }
                '(' if self.open.last() == Some(&Open::Destination) => self.push(Open::Destination),
                ')' if !self.spaced => {
                    self.close(Open::Destination);
                }
                '<' if next.is_some_and(|c| c.is_alphabetic() || "/!?".contains(c)) => {
                    self.push(Open::Angle)
                }
                '$' => {
                    let length = run(at);
                    if address {
                        // Part of the address: it starts no formula.
                        self.push(Open::Angle);
                    } else {
                        self.toggle(Open::Dollar(length));
                    }
                    at += length - 1;
                }
                _ => {}
            }
            at += 1;
        }
        self.space();
    }

    /// After a backslash in a bare address, which may have taken it: what
    /// follows may open, and closes nothing. Returns the characters read.
    fn escaped_or_not(&mut self, chars: &[char], at: usize) -> usize {
        let mark = chars[at];
        match mark {
            '*' | '_' | '~' => {
                let length = chars[at..].iter().take_while(|c| **c == mark).count();
                // One of three tildes may be escaped, leaving two that count.
                let counted = if mark == '~' { length.min(2) } else { length };
                self.push(Open::Run(mark, counted, false));
                return length;
            }
            '[' => self.push(Open::Bracket),
            '`' | '<' | '$' => {
                self.unsure = true;
                self.push(Open::Angle);
            }
            _ => {}
        }
        1
    }

    /// A run that can only close takes off the one it surely closes: the last
    /// open, of its mark and length, that could only open. Any run that may
    /// open is counted. What the parser takes as able to do either is wider
    /// than CommonMark's words: beside another mark, a run does both.
    fn delimiters(&mut self, chars: &[char], at: usize, length: usize) {
        let mark = chars[at];
        if mark == '~' && length > 2 {
            return;
        }
        let before = at.checked_sub(1).map(|at| chars[at]);
        let after = chars.get(at + length).copied();
        // Surely a space: the parser takes more characters for one.
        let space = |c: Option<char>| c.is_none_or(|c| c == ' ' || c == '\t');
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        // Inside a word, `_` neither opens nor closes.
        if mark == '_' && word(before) && word(after) {
            return;
        }
        // Punctuation that ends a clause, up to a space: no address goes on.
        let ends = || {
            let rest = &chars[at + length..];
            let next = rest.iter().find(|c| !".,:;!?)]\"'".contains(**c));
            space(next.copied())
        };
        let closes_only =
            before.is_some_and(|c| !c.is_whitespace()) && space(after) || word(before) && ends();
        if closes_only {
            self.close(Open::Run(mark, length, true));
        } else if !space(after) && !(mark == '_' && word(before)) {
            let marked = |c: char| c.is_ascii_punctuation() && !"*_~".contains(c);
            let opens_only = space(before) || before.is_some_and(marked) && word(after);
            self.push(Open::Run(mark, length, opens_only));
        }
    }
}
