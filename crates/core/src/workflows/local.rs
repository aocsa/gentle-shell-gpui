//! Local review: a draft review of a local branch. Nothing is ever posted.
use super::*;

impl Template {
    pub fn local_review(&self) -> bool {
        self.review == true && self.repository == "read"
    }
}

/// A repository path on one line, inside its code span.
fn name(path: &str) -> String {
    let text = if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        Value::from(path).to_string()
    } else {
        path.into()
    };
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

fn names(paths: &Value) -> Vec<String> {
    list(paths)
        .iter()
        .filter_map(Value::as_str)
        .map(name)
        .collect()
}

fn bullets(rows: Vec<String>) -> String {
    if rows.is_empty() {
        return "None.".into();
    }
    rows.iter()
        .map(|row| format!("- {row}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The command line escapes these over everything it writes.
fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\0'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{61c}'
            | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// The command line's order: severity, then file (general comments last),
/// line and ID. It compares file names as JavaScript does.
fn report_order(a: &Value, b: &Value) -> std::cmp::Ordering {
    let rank = |c: &Value| {
        ["blocking", "major", "minor", "nit"]
            .iter()
            .position(|known| c["severity"] == *known)
            .unwrap_or(4)
    };
    let (file_a, file_b) = (
        field(&a["placement"], "file"),
        field(&b["placement"], "file"),
    );
    rank(a)
        .cmp(&rank(b))
        .then_with(|| file_a.is_empty().cmp(&file_b.is_empty()))
        .then_with(|| file_a.encode_utf16().cmp(file_b.encode_utf16()))
        .then_with(|| {
            let line = |c: &Value| c["placement"]["line"].as_u64().unwrap_or(0);
            line(a).cmp(&line(b))
        })
        .then_with(|| a["id"].as_u64().cmp(&b["id"].as_u64()))
}

/// The report's account of each fix run.
fn fix_rounds(fixes: &Value) -> Option<Vec<String>> {
    if fixes.is_null() {
        return Some(vec![]);
    }
    let mut out = vec![];
    for round in fixes.as_array()? {
        let delivered = match round["commit"].as_str() {
            Some(commit) if !commit.is_empty() => {
                format!(
                    ", delivered on {} as `{commit}`",
                    name(round["branch"].as_str()?)
                )
            }
            _ => String::new(),
        };
        out.push(format!(
            "Run {}: {}{delivered}, from `{}`.",
            round["run"].as_str()?,
            round["status"].as_str()?,
            round["base"].as_str()?
        ));
        let mut rows = vec![];
        for (key, detail, prefix) in [
            ("comments", "text", ""),
            ("leftOut", "reason", "left out, "),
        ] {
            for comment in round[key].as_array()? {
                rows.push(format!(
                    "comment {}, {}: {prefix}{}",
                    comment["id"].as_u64()?,
                    comment["title"].as_str()?,
                    comment[detail].as_str()?
                ));
            }
        }
        out.push(bullets(rows));
    }
    if !out.is_empty() {
        out.insert(0, "## Fix rounds".into());
    }
    Some(out)
}

fn plural(n: u64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

impl Snapshot {
    pub fn local(&self) -> bool {
        self.run.template.local_review() || !self.local_review.is_null()
    }

    /// A draft review, of a pull request or of a local branch.
    pub fn reviewing(&self) -> bool {
        self.run.template.repository == "pull-request" || self.local()
    }

    /// The `review.md` that `gw save` writes, from the active `comments.list`
    /// rows and `review.coverage`. `None` when either cannot be read, or the
    /// fix rounds: a partial report would pass for the whole one.
    pub fn local_report(&self, comments: &Value, coverage: &Value) -> Option<String> {
        let r = &self.local_review;
        let number = |key: &str| r[key].as_u64();
        let (comments, items) = (comments.as_array()?, coverage["items"].as_array()?);
        // JavaScript's \s, which the command line collapses in the goal.
        let space = |c: char| c.is_whitespace() && c != '\u{85}' || c == '\u{feff}';
        let goal = self
            .run
            .goal
            .split(space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let base = r["baseRef"].as_str()?;
        let mut out = vec![
            format!("# Local review: {goal}"),
            format!(
                "Branch {} at `{}` against {} (merge base `{}`).\n{}, {}, +{} -{}.\n\
                 Uncommitted, staged and untracked changes are not included. Nothing was posted.",
                name(r["branch"].as_str()?),
                r["head"].as_str()?,
                name(base.strip_prefix("refs/heads/").unwrap_or(base)),
                r["base"].as_str()?,
                plural(number("commits")?, "commit"),
                plural(number("files")?, "file"),
                number("additions")?,
                number("deletions")?,
            ),
            "## Not shown to reviewers".into(),
            bullets(
                r["withheld"]
                    .as_array()?
                    .iter()
                    .map(|w| {
                        let old = match field(w, "oldPath") {
                            "" => String::new(),
                            old => format!(" (was {})", name(old)),
                        };
                        format!("{}{old} — {}", name(field(w, "path")), field(w, "reason"))
                    })
                    .collect(),
            ),
            "## Coverage".into(),
        ];
        if items.is_empty() {
            out.push("No reviewers ran.".into());
        } else {
            let rows = items.iter().map(|item| {
                let mut row = format!(
                    "{}, section {}: {} findings in {}",
                    field(item, "role"),
                    item["section"],
                    item["count"],
                    names(&item["files"]).join(", ")
                );
                let missing = names(&item["missing"]);
                if !missing.is_empty() {
                    row.push_str(&format!("; not accounted for: {}", missing.join(", ")));
                }
                for problem in list(&item["problems"]).iter().filter_map(Value::as_str) {
                    row.push_str(&format!("\n  - Problem: {problem}"));
                }
                row
            });
            out.push(bullets(rows.collect()));
            let unaccounted = names(&coverage["unaccounted"]).join(", ");
            out.push(format!(
                "Accounted for by no reviewer: {}.",
                if unaccounted.is_empty() {
                    "none"
                } else {
                    &unaccounted
                }
            ));
        }
        out.extend(fix_rounds(&self.fixes)?);
        out.push(format!("## Comments ({})", comments.len()));
        if comments.is_empty() {
            out.push("None.".into());
        }
        let mut ordered: Vec<&Value> = comments.iter().collect();
        ordered.sort_by(|a, b| report_order(a, b));
        for (i, comment) in ordered.into_iter().enumerate() {
            let place = &comment["placement"];
            let mut at = match place["kind"].as_str()? {
                "general" => "General".into(),
                _ => name(place["file"].as_str()?),
            };
            if place["kind"] == "line" {
                let (start, end) = (place["start_line"].as_u64()?, place["line"].as_u64()?);
                let lines = if start == end {
                    format!("line {end}")
                } else {
                    format!("lines {start}–{end}")
                };
                at.push_str(&format!(", {} {lines}", place["side"].as_str()?));
            }
            let by = if comment["user"] == true {
                "Added or edited by you".into()
            } else {
                let roles = list(&comment["roles"]).iter().filter_map(Value::as_str);
                let labels = roles.map(|role| {
                    let label = field(&self.run.template.roles[role], "label");
                    let label = if label.is_empty() { role } else { label };
                    label.strip_prefix("Reviewer: ").unwrap_or(label)
                });
                format!("Reviewer: {}", labels.collect::<Vec<_>>().join(", "))
            };
            out.push(format!(
                "### {}. {}: {} (comment {})",
                i + 1,
                comment["severity"].as_str()?,
                comment["title"].as_str()?,
                comment["id"].as_u64()?
            ));
            out.push(format!("{at}\n{by}"));
            out.push(comment["body"].as_str()?.into());
        }
        Some(visible(&(out.join("\n\n") + "\n")))
    }
}
