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

/// Whether a finding has to be fixed, and is not a note.
pub fn must_fix(finding: &Value) -> bool {
    finding["severity"] == "blocking"
}

/// The catalog key of a reviewer of a build; another one is said as sent.
pub fn reviewer_key(reviewer: &str) -> Option<&'static str> {
    Some(match reviewer {
        "legibility" => "workflows.read.legibility",
        "duplication" => "workflows.read.duplication",
        "frugality" => "workflows.read.frugality",
        "race" => "workflows.read.race",
        "gpu" => "workflows.read.gpu",
        _ => return None,
    })
}

/// A finding as plain Markdown, all of it: `severity` and `fix_label` are the
/// words the card says, `by` its reviewer.
pub fn finding_markdown(
    severity: &str,
    title: &str,
    place: &str,
    by: &str,
    problem: &str,
    fix_label: &str,
    fix: &str,
) -> String {
    let mut head = match severity.is_empty() {
        true => title.to_owned(),
        false if title.is_empty() => format!("**{severity}**"),
        false => format!("**{severity}** — {title}"),
    };
    let place = place.replace('`', "");
    let place = (!place.is_empty()).then(|| format!("`{place}`"));
    let by = (!by.is_empty()).then(|| by.to_owned());
    let at: Vec<_> = place.into_iter().chain(by).collect();
    let fixed = (!fix.is_empty()).then(|| format!("**{fix_label}**\n\n{fix}"));
    let parts = [at.join(" · "), problem.to_owned()]
        .into_iter()
        .chain(fixed);
    for part in parts.filter(|part| !part.is_empty()) {
        if !head.is_empty() {
            head.push_str("\n\n");
        }
        head.push_str(&part);
    }
    head
}

/// Whether the engine named a check itself, which then tells a person nothing.
pub fn automatic_check(name: &str) -> bool {
    let number = name
        .strip_prefix("check-")
        .or_else(|| name.strip_prefix("setup-"));
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A file that a build or a test run leaves behind. A cache is one wherever it
/// is; source folders are also named `build`, `dist` or `target`, so a file in
/// one is litter only where git ignores it.
pub fn is_litter(path: &str, ignored: bool) -> bool {
    const CACHES: [&str; 5] = [
        "__pycache__",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        "node_modules",
    ];
    const BUILDS: [&str; 3] = ["target", "dist", "build"];
    let inside = |folders: &[&str]| path.split(['/', '\\']).any(|part| folders.contains(&part));
    path.ends_with(".pyc") || inside(&CACHES) || ignored && inside(&BUILDS)
}

/// The most of a failure's line that shows before its details are asked for.
const FAILURE: usize = 200;

/// A failure's first line that says something, and whether there is more.
pub fn first_line(text: &str) -> (String, bool) {
    let whole = text.trim();
    let mut lines = whole.lines().map(str::trim);
    let said = |line: &&str| line.chars().any(char::is_alphanumeric);
    let first = lines.find(said).unwrap_or(whole);
    match first.char_indices().nth(FAILURE) {
        Some((at, _)) => (format!("{}…", &first[..at]), true),
        None => (first.to_owned(), first != whole),
    }
}

/// Whether a reason says, in one of the engine's ways, that the agent's answer
/// could not be read.
pub fn unreadable_answer(reason: &str) -> bool {
    const WHOLE: [&str; 3] = ["unverified turn", "invalid JSON", "invalid result"];
    const BEGINS: [&str; 4] = [
        "Not JSON: ",
        "Duplicate key ",
        "planning result: ",
        "Expected path ",
    ];
    WHOLE.contains(&reason) || BEGINS.iter().any(|begins| reason.starts_with(begins))
}

/// A model without its provider's name in front.
pub fn model_name(model: &str) -> &str {
    model.split_once('/').map_or(model, |(_, name)| name)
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

/// Who the engine's question says gave up.
#[derive(Debug, PartialEq)]
pub enum Who<'a> {
    Reviewer(&'a str),
    Task(&'a str),
    /// The agent that splits the work into tasks.
    Breakdown,
    Other,
}

/// An agent that gave no answer the engine could read, after all its tries.
#[derive(Debug, PartialEq)]
pub struct GaveUp<'a> {
    pub who: Who<'a>,
    pub times: u64,
    pub why: &'a str,
}

/// Read `KEY did not finish N times: WHY`, also behind the words of a change
/// that is held. Any other wording is none, and is shown as sent.
pub fn gave_up(reason: &str) -> Option<GaveUp<'_>> {
    let word = |text: &str| !text.is_empty() && !text.contains(char::is_whitespace);
    let held = |head: &str| {
        let id = head
            .strip_prefix("change ")
            .and_then(|h| h.strip_suffix(' '));
        head.is_empty() || id.is_some_and(word)
    };
    let said = match reason.split_once("won but is not clean: ") {
        Some((head, said)) if held(head) => said,
        _ => reason,
    };
    let (key, rest) = said.split_once(" did not finish ")?;
    let (times, why) = rest.split_once(" times: ")?;
    let times = times.parse().ok()?;
    if !word(key) || why.trim().is_empty() {
        return None;
    }
    let task = |name| match name {
        "breakdown" | "@breakdown" => Who::Breakdown,
        name if str::starts_with(name, '@') => Who::Other,
        name => Who::Task(name),
    };
    let who = match key.split_once(':') {
        None => task(key),
        Some((_, "")) => return None,
        Some(("review", reviewer)) => Who::Reviewer(reviewer),
        Some(("implement" | "write_tests" | "repair", name)) => task(name),
        Some(_) => Who::Other,
    };
    Some(GaveUp { who, times, why })
}

/// Whether a change is held only because a review did not finish: nothing
/// blocking is open.
pub fn unfinished_review(reason: &str, findings: &Value) -> bool {
    reason.contains("did not finish") && list(findings).is_empty()
}

impl Snapshot {
    /// The reviewers' findings of a build as (reviewer, its place among that
    /// reviewer's, finding): what must be fixed first, then the notes, each in
    /// the order sent.
    pub fn findings(&self) -> Vec<(&str, usize, &Value)> {
        let reviews = self.implementation["reviews"].as_object();
        let mut found: Vec<_> = reviews
            .into_iter()
            .flatten()
            .flat_map(|(by, found)| {
                let each = list(found).iter().enumerate();
                each.map(move |(n, finding)| (by.as_str(), n, finding))
            })
            .collect();
        found.sort_by_key(|(.., finding)| !must_fix(finding));
        found
    }

    /// What each task of a build reported, as (task, Markdown). Older engines
    /// send none.
    pub fn reports(&self) -> Vec<(&str, &str)> {
        let reports = list(&self.implementation["reports"]).iter();
        let each = reports.map(|report| (field(report, "task"), field(report, "text")));
        each.filter(|(_, text)| !text.trim().is_empty()).collect()
    }

    /// Whether a build's page shows what was built, rather than how far its
    /// tasks are.
    pub fn shows_work(&self) -> bool {
        self.ended() || !self.reports().is_empty()
    }

    /// The pull request's repository, as `owner/name`, of a run that reviews one.
    pub fn pull_repository(&self) -> Option<String> {
        let repo = field(&self.pull_request, "repo");
        let reviews = self.run.template.repository == "pull-request";
        (reviews && !repo.is_empty()).then(|| literal(repo))
    }

    /// The pull request a run reviews, as "#7 Its title", once it was read.
    pub fn pull_title(&self) -> Option<String> {
        self.pull_repository()?;
        let number = self.pull_request["number"].as_u64()?;
        let title = plain_title(field(&self.pull_request, "title"));
        (!title.is_empty()).then(|| format!("#{number} {}", literal(&title)))
    }

    /// The goal's first line, where phase `at` is the only one and its title
    /// is how that line begins.
    fn goal_behind(&self, at: usize) -> Option<String> {
        let phases = list(&self.implementation["phases"]);
        let title = field(phases.get(at)?, "title");
        let line = self.run.goal.trim().lines().next().unwrap_or_default();
        // The engine names the phase so, without control characters.
        let line = line.replace(|c: char| c.is_control(), " ");
        let begins = phases.len() == 1 && !title.is_empty() && line.starts_with(title);
        begins.then_some(line)
    }

    /// The title a "Phase x of y" line says of phase `at`: none where it only
    /// says the goal over it again.
    pub fn phase_title(&self, at: usize) -> Option<String> {
        let title = self.phase_name(at)?;
        let repeats = self.goal_behind(at).is_some()
            || list(&self.implementation["phases"]).len() == 1
                && title == literal(&plain_title(&self.run.goal));
        (!title.is_empty() && !repeats).then_some(title)
    }

    /// Phase `at`'s title as a name. A build without a plan has one phase named
    /// after its goal, cut wherever the engine's limit fell: that one is cut at
    /// a word.
    pub fn phase_name(&self, at: usize) -> Option<String> {
        let phases = list(&self.implementation["phases"]);
        let title = field(phases.get(at)?, "title");
        let said = self.goal_behind(at).map(|line| at_a_word(&line, title));
        let said = said.unwrap_or_else(|| title.to_owned());
        Some(literal(&plain_title(&said)))
    }
}

/// The engine's longest phase title, in the units JavaScript counts.
const PHASE_TITLE: usize = 256;

/// `title`, how `line` begins, with "…" after its last whole word where the
/// engine cut it; all of `line` where there is no word to stop at.
fn at_a_word(line: &str, title: &str) -> String {
    let rest = &line[title.len()..];
    // A character outside the basic plane takes the limit's last two units.
    if rest.is_empty() || title.encode_utf16().count() < PHASE_TITLE - 1 {
        return title.to_owned();
    }
    let whole = rest.starts_with(char::is_whitespace) || title.ends_with(char::is_whitespace);
    let cut = match whole {
        true => Some(title),
        false => title.rsplit_once(char::is_whitespace).map(|(head, _)| head),
    };
    match cut.map(str::trim_end).filter(|cut| !cut.is_empty()) {
        Some(cut) => format!("{cut}…"),
        None => line.to_owned(),
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
