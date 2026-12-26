//! How a run's pages read: titles without Markdown's marks, and names a person
//! knows. It only changes what is shown: no goal, request or published text.
use super::*;

/// A title in one line of plain text: no heading marks, backticks or emphasis
/// marks. What a code span holds, and a name such as `lower_bound`, stay.
pub fn plain_title(text: &str) -> String {
    let (line, code) = without_backticks(next::title_line(text));
    let mut kept = vec![true; line.len()];
    // Emphasis runs that may still be closed: where each starts and ends.
    let mut open: Vec<(usize, usize)> = vec![];
    let mut at = 0;
    while at < line.len() {
        let mark = line[at];
        if !matches!(mark, '*' | '_') || code[at] {
            at += 1;
            continue;
        }
        let end = (at..line.len())
            .find(|i| line[*i] != mark || code[*i])
            .unwrap_or(line.len());
        let before = at.checked_sub(1).map(|i| line[i]);
        let after = line.get(end).copied();
        let inked = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
        let bound =
            |c: Option<char>, marks: &str| c.is_none_or(|c| c.is_whitespace() || marks.contains(c));
        let closes =
            inked(before) && bound(after, ".,:;!?)]}\"'\u{201d}\u{2019}\u{2014}-\u{2026}*_");
        let pair = closes
            .then(|| {
                open.iter()
                    .rposition(|(from, to)| line[*from] == mark && to - from == end - at)
            })
            .flatten();
        if let Some(found) = pair {
            let (from, to) = open[found];
            open.truncate(found);
            // `__init__` is a name, not two underlined words.
            let name =
                mark == '_' && to - from > 1 && !line[to..at].iter().any(|c| c.is_whitespace());
            if !name {
                kept[from..to].fill(false);
                kept[at..end].fill(false);
            }
        } else if inked(after) && bound(before, "([{\"'\u{201c}\u{2018}\u{2014}-:*_") {
            open.push((at, end));
        }
        at = end;
    }
    let shown = line.iter().zip(kept).filter(|(_, kept)| *kept);
    shown.map(|(c, _)| c).collect::<String>().trim().to_owned()
}

/// `line` without its backticks, and which characters a code span holds: those
/// are read as written.
fn without_backticks(line: &str) -> (Vec<char>, Vec<bool>) {
    let written: Vec<char> = line.chars().collect();
    let run = |at: usize| written[at..].iter().take_while(|c| **c == '`').count();
    let (mut out, mut code) = (vec![], vec![]);
    let mut at = 0;
    let mut inside = None;
    while at < written.len() {
        let ticks = run(at);
        if ticks == 0 {
            out.push(written[at]);
            code.push(inside.is_some());
            at += 1;
            continue;
        }
        match inside {
            Some(opened) if opened == ticks => inside = None,
            // A span opens only where the same run closes it.
            None => {
                let mut rest = at + ticks;
                while rest < written.len() {
                    let found = run(rest);
                    if found == ticks {
                        inside = Some(ticks);
                        break;
                    }
                    rest += found.max(1);
                }
            }
            Some(_) => {}
        }
        at += ticks;
    }
    (out, code)
}

/// Whether a folder is one of the engine's copies of a pull request, named
/// `pr-<id>`, which tells a person nothing.
pub fn is_pr_store(folder: &str) -> bool {
    // As its own machine spells it, with either separator.
    let name = folder.rsplit(['/', '\\']).find(|part| !part.is_empty());
    name.and_then(|name| name.strip_prefix("pr-"))
        .is_some_and(|id| {
            id.len() == 36
                && id.char_indices().all(|(i, c)| match i {
                    8 | 13 | 18 | 23 => c == '-',
                    _ => c.is_ascii_hexdigit(),
                })
        })
}

impl Snapshot {
    /// The pull request's repository, as `owner/name`, of a run that reviews one.
    pub fn pull_repository(&self) -> Option<String> {
        let repo = field(&self.pull_request, "repo");
        let reviews = self.run.template.repository == "pull-request";
        (reviews && !repo.is_empty()).then(|| literal(repo))
    }

    /// The title a "Phase x of y" line says of phase `at`: none where the run
    /// has only that phase and its title is the run's own.
    pub fn phase_title(&self, at: usize) -> Option<String> {
        let phases = list(&self.implementation["phases"]);
        let title = literal(&plain_title(field(phases.get(at)?, "title")));
        let repeats = phases.len() == 1 && title == literal(&plain_title(&self.run.goal));
        (!title.is_empty() && !repeats).then_some(title)
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
