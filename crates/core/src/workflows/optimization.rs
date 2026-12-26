//! Benchmark optimization runs: what may be approved, and what a measurement
//! allows one to say. The snapshot is read field by field, so a newer service
//! degrades safely.
use super::implementation::{Question, command_lists, with_options};
use super::*;
use serde_json::json;

/// What a measurement allows one to say.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Faster,
    Slower,
    /// Better beyond noise, but short of the bar fixed before measuring.
    BelowBar,
    TooClose,
    TooNoisy,
    FailedChecks,
    NotBuilt,
    /// The same-output command printed other bytes.
    OutputDiffers,
    NotClean,
    Uncounted,
    NoNumber,
    /// A decision this app does not know, as sent.
    Other(String),
}

/// The verdict of a change, or of one of its units.
pub fn verdict(change: &Value, unit: Option<&Value>) -> Verdict {
    // Other bytes than the kept commit's: no decision or number beside that
    // makes it a gain.
    if change["output"] == "different" {
        return Verdict::OutputDiffers;
    }
    // Each unit of a measured change is worded by its own decision. A change
    // decided otherwise, or in a way this app does not know, lends none.
    let decided = field(change, "decision");
    let measured = matches!(decided, "won" | "lost" | "unresolved" | "won_not_clean");
    let unit = unit.filter(|_| measured);
    match field(unit.unwrap_or(change), "decision") {
        // Faster, in a change that nothing keeps.
        "won" if decided == "unresolved" => Verdict::Uncounted,
        "won" if decided == "won_not_clean" => Verdict::NotClean,
        "won" => Verdict::Faster,
        "lost" => {
            let gained = |u: &Value| u["diffPct"].as_f64().is_some_and(|d| d > 0.);
            let below = match unit {
                Some(unit) => gained(unit),
                None => {
                    let mut lost = list(&change["units"])
                        .iter()
                        .filter(|u| u["decision"] == "lost")
                        .peekable();
                    lost.peek().is_some() && lost.all(gained)
                }
            };
            if below {
                Verdict::BelowBar
            } else {
                Verdict::Slower
            }
        }
        "unresolved" => Verdict::TooClose,
        "high_variance" => Verdict::TooNoisy,
        "no_number" if unit.is_none() && change["checks"] == "failed" => Verdict::FailedChecks,
        "no_number" => Verdict::NoNumber,
        "not_built" => Verdict::NotBuilt,
        // Measured faster, and reviewers still object: never kept.
        "won_not_clean" => Verdict::NotClean,
        other => Verdict::Other(other.into()),
    }
}

/// What a measured difference may be called.
#[derive(Debug, PartialEq)]
pub enum Direction {
    Faster,
    Slower,
    Better,
    Worse,
    Noise,
    TooNoisy,
    Unjudged,
}

/// A metric whose values are durations: less is faster.
pub fn timed(unit: &str, better: &str) -> bool {
    better == "lower"
        && matches!(
            unit.to_ascii_lowercase().as_str(),
            "ns" | "us"
                | "µs"
                | "ms"
                | "s"
                | "sec"
                | "secs"
                | "second"
                | "seconds"
                | "min"
                | "mins"
                | "minute"
                | "minutes"
                | "h"
                | "hr"
                | "hrs"
                | "hour"
                | "hours"
        )
}

/// How the bar a change must clear is worded, as a catalog key: only a
/// duration that should drop can be asked to be faster.
pub fn bar_key(unit: &str, better: &str) -> &'static str {
    if timed(unit, better) {
        "workflows.session.barFaster"
    } else {
        "workflows.session.barImprove"
    }
}

/// A unit's difference as its size and what it may be called. As in `gw show`,
/// a positive `diffPct` is an improvement, whichever way the metric goes. Only
/// a measured difference is worded as one.
pub fn difference(
    unit: &str,
    better: &str,
    change: &Value,
    row: &Value,
) -> Option<(String, Direction)> {
    let pct = row["diffPct"].as_f64()?;
    if verdict(change, None) == Verdict::OutputDiffers {
        return None;
    }
    let rounded = (pct.abs() * 10.).round() / 10.;
    let size = format!("{rounded:.1}");
    let size = format!("{}%", size.strip_suffix(".0").unwrap_or(&size));
    let direction = match verdict(change, Some(row)) {
        // A number of a change that is not kept is still what it is.
        Verdict::Faster
        | Verdict::Slower
        | Verdict::BelowBar
        | Verdict::NotClean
        | Verdict::Uncounted => match (pct > 0., timed(unit, better)) {
            (true, true) => Direction::Faster,
            (true, false) => Direction::Better,
            (false, true) => Direction::Slower,
            (false, false) => Direction::Worse,
        },
        Verdict::TooClose => Direction::Noise,
        Verdict::TooNoisy => Direction::TooNoisy,
        _ => Direction::Unjudged,
    };
    Some((size, direction))
}

/// Six significant digits, as the command line prints measurements.
pub fn number(value: f64) -> String {
    if value == 0. || !value.is_finite() {
        return value.to_string();
    }
    let decimals = 5 - value.abs().log10().floor() as i32;
    if decimals <= 0 {
        let scale = 10f64.powi(-decimals);
        return format!("{:.0}", (value / scale).round() * scale);
    }
    let text = format!("{value:.*}", decimals as usize);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Fields a newer service sends that this app has no place for yet, readable.
pub fn unknown_fields(value: &Value, known: &[&str]) -> Vec<(String, String)> {
    let Some(object) = value.as_object() else {
        return vec![];
    };
    object
        .iter()
        .filter(|(key, value)| !known.contains(&key.as_str()) && !value.is_null())
        .map(|(key, value)| {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            let mut short: String = text.chars().take(500).collect();
            if short.len() < text.len() {
                short.push('…');
            }
            (key.clone(), short)
        })
        .collect()
}

/// The title in the goal an older service gives the run that builds a change:
/// `Optimization change p<N>: <title>`.
pub fn built_change(goal: &str) -> Option<&str> {
    let (id, title) = goal
        .strip_prefix("Optimization change p")?
        .split_once(": ")?;
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()) && !title.is_empty()).then_some(title)
}

/// How the phase of such a run begins.
const CHANGE_PHASE: &str = r#"Make the one change described in documents["proposal.json"]"#;

/// Literal paths no change may touch, one per line, as the service accepts them.
fn protected(text: &str) -> Option<Vec<&str>> {
    let paths: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.strip_prefix("./")
                .unwrap_or(line)
                .trim_end_matches('/')
        })
        .collect();
    let literal = |path: &&str| {
        path.encode_utf16().count() <= 1024
            && !path.starts_with(':')
            && !path.contains(['\\', '*', '?'])
            && literal_text(path) == *path
            && path
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git"))
    };
    (paths.len() <= 64 && paths.iter().all(literal)).then_some(paths)
}

fn literal_text(path: &str) -> String {
    literal(path).replace(['\n', '\t'], "�")
}

/// The launcher's fields, as typed.
#[derive(Default)]
pub struct Bench<'a> {
    pub goal: &'a str,
    pub repository: &'a str,
    pub checks: &'a str,
    pub setup: &'a str,
    pub benchmark: &'a str,
    pub unit: &'a str,
    pub higher: bool,
    pub runs: &'a str,
    pub noise: &'a str,
    /// `None` measures on this machine.
    pub host: Option<&'a str>,
    /// One literal path per line that no change may touch.
    pub protect: &'a str,
    /// A command whose output must not change, or empty.
    pub same_output: &'a str,
    /// On an ssh host, keep setup and checks on this machine.
    pub checks_here: bool,
    pub template: Option<(&'a str, u64)>,
}

impl Bench<'_> {
    /// `optimization.create` without its request key, or `None` while the
    /// service would refuse it.
    pub fn params(&self) -> Option<Value> {
        let (checks, setup) = command_lists(self.checks, self.setup)?;
        let length = |text: &str| text.encode_utf16().count();
        let benchmark = self.benchmark.trim();
        let unit = self.unit.trim();
        let runs: u64 = self.runs.trim().parse().ok()?;
        let noise: f64 = self.noise.trim().parse().ok()?;
        if self.goal.trim().is_empty()
            || length(self.goal) > 32_768
            || !std::path::Path::new(self.repository).is_absolute()
            || benchmark.is_empty()
            || length(benchmark) > 8192
            || benchmark.contains(['\n', '\0'])
            || !(1..=32).contains(&length(unit))
            || !unit
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_%/.µ-".contains(c))
            || !(3..=20).contains(&runs)
            || !(noise > 0. && noise <= 100.)
        {
            return None;
        }
        let better = if self.higher { "higher" } else { "lower" };
        let mut params = json!({"goal":self.goal,"repository":self.repository,"checks":checks,
            "benchmark":{"command":benchmark},"metric":{"unit":unit,"better":better},
            "runs":runs,"maxNoisePct":noise});
        let protect = protected(self.protect)?;
        if !protect.is_empty() {
            params["protect"] = json!(protect);
        }
        let same = self.same_output.trim();
        if length(same) > 8192 || same.contains(['\n', '\0']) {
            return None;
        }
        if !same.is_empty() {
            params["sameOutput"] = json!({"command":same});
        }
        let mut checks = checks;
        let mut setup = setup;
        if let Some(host) = self.host {
            let host = host.trim();
            if !host_alias(host) {
                return None;
            }
            params["host"] = host.into();
            // Kept on this machine one by one; the service's default is the host.
            if self.checks_here {
                for command in checks.iter_mut().chain(&mut setup) {
                    command["local"] = true.into();
                }
                params["checks"] = Value::Array(checks);
            }
        }
        Some(with_options(params, setup, self.template))
    }
}

/// The files the benchmark and same-output commands name, by their words: the
/// service lets no change touch them.
pub fn named_files(commands: &[&str]) -> Vec<String> {
    let mut files: Vec<String> = vec![];
    let breaks = |c: char| c.is_whitespace() || ";&|()<>\"'`=".contains(c);
    for word in commands.iter().flat_map(|command| command.split(breaks)) {
        let word = word.trim_start_matches("./");
        let name = word.rsplit('/').next().unwrap_or_default();
        let Some((stem, extension)) = name.rsplit_once('.') else {
            continue;
        };
        let is_file = !word.starts_with('-')
            && !word.contains("//")
            && !stem.is_empty()
            && (1..=5).contains(&extension.len())
            && extension.bytes().all(|b| b.is_ascii_alphanumeric())
            && extension.bytes().any(|b| b.is_ascii_alphabetic());
        if is_file && !files.iter().any(|file| file == word) {
            files.push(word.to_owned());
        }
    }
    files
}

impl Snapshot {
    /// The list of proposed changes waiting for a choice.
    /// The files that kept every idea from being offered, when each one would
    /// change a file the person's own commands or list protect.
    pub fn protected_from_ideas(&self) -> Vec<&str> {
        let o = &self.optimization;
        let rejected = list(&o["rejected"]);
        if self.pick_list().is_none() || !list(&o["proposals"]).is_empty() {
            return vec![];
        }
        let mut files = vec![];
        for idea in rejected {
            let Some((file, _)) = field(idea, "reason").split_once(": protected: ") else {
                return vec![];
            };
            if !files.contains(&file) {
                files.push(file);
            }
        }
        files
    }

    pub fn pick_list(&self) -> Option<&str> {
        (self.run.status == "waiting_approval" && self.optimization["status"] == "picking")
            .then(|| field(&self.optimization, "list"))
            .filter(|list| !list.is_empty())
    }

    /// The offer on screen, identified by its commit and results.
    pub fn opt_offer(&self) -> Option<Ticket> {
        let offer = &self.optimization["offer"];
        let (commit, checks) = (field(offer, "commit"), field(offer, "checks"));
        if self.run.status != "waiting_approval"
            || self.optimization["status"] != "awaiting_approval"
            || !matches!(commit.len(), 40 | 64)
            || !commit.bytes().all(|c| c.is_ascii_hexdigit())
            || checks.is_empty()
        {
            return None;
        }
        Some(Ticket {
            id: self.id.clone(),
            seq: self.seq,
            hash: format!("{commit} {checks}"),
        })
    }

    /// The offer, only while everything it keeps is shown to be a measured win.
    pub fn opt_approvable(&self) -> Option<Ticket> {
        let o = &self.optimization;
        let kept = list(&o["offer"]["changes"]);
        let won = |id: &Value| {
            list(&o["changes"]).iter().any(|c| {
                c["id"] == *id
                    && c["decision"] == "won"
                    && c["kept"] == true
                    && c["checks"] == "passed"
                    && c["output"] != "different"
            })
        };
        if o["kept"] != o["offer"]["commit"] || kept.is_empty() || !kept.iter().all(won) {
            return None;
        }
        self.opt_offer()
    }

    pub fn opt_question(&self) -> Option<Question> {
        let question = &self.optimization["question"];
        let id = field(question, "id");
        (self.run.status == "waiting_approval"
            && self.optimization["status"] == "asking"
            && !id.is_empty())
        .then(|| Question {
            id: id.into(),
            kind: field(question, "kind").into(),
            reason: field(question, "reason").into(),
        })
    }

    /// The optimization run a change run says it belongs to.
    pub fn parent_run(&self) -> Option<&str> {
        Some(field(&self.implementation["parent"], "runId")).filter(|id| !id.is_empty())
    }

    /// A run that builds one change for an optimization run, which drives it.
    /// The service's `parent` says so. An older service says nothing, and its
    /// change runs are known by their exact shape.
    pub fn builds_change(&self) -> bool {
        self.parent_run().is_some() || !self.parents_named && self.shaped_as_change()
    }

    fn shaped_as_change(&self) -> bool {
        let i = &self.implementation;
        let [phase] = list(&i["phases"]) else {
            return false;
        };
        phase["id"] == "change"
            && i["planning"].is_null()
            && i["review"].is_null()
            && built_change(&self.run.goal).is_some_and(|title| phase["title"] == title)
            && field(phase, "goal").starts_with(CHANGE_PHASE)
    }

    pub(super) fn optimization_waiting_label(&self) -> &'static str {
        if self.opt_question().is_some() {
            "workflows.implAsking"
        } else if self.pick_list().is_some() {
            "workflows.optWaitPick"
        } else if self.opt_offer().is_some() {
            "workflows.implWaitApproval"
        } else {
            "workflows.waitDecision"
        }
    }
}

/// An ssh host alias as the service accepts it: no user and no options.
pub(super) fn host_alias(host: &str) -> bool {
    host.len() <= 64
        && host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Where a run measures.
#[derive(Debug, PartialEq)]
pub enum Machine<'a> {
    Here,
    /// The ssh host's alias.
    Ssh(&'a str),
    Unknown,
}

/// `target` alone says whether it is this machine: it is `local` or `ssh`, with
/// the alias in `host`. Earlier services put the alias itself in `target`.
pub fn measured_on(optimization: &Value) -> Machine<'_> {
    match field(optimization, "target") {
        "local" => Machine::Here,
        "" => Machine::Unknown,
        target => match field(optimization, "host") {
            "" => Machine::Ssh(target),
            host => Machine::Ssh(host),
        },
    }
}

/// What cleanup left behind, each entry as the service wrote it: a folder on a
/// host, or a sentence saying what may remain and why.
pub fn leftovers(value: &Value) -> Vec<String> {
    let entries = list(value).iter().filter_map(Value::as_str);
    entries.map(str::to_owned).collect()
}

/// What may be said of the current change's measured win.
#[derive(Debug, PartialEq)]
pub enum Standing {
    Reviewing,
    Objected,
    Skipped,
    NotKept,
}

/// `None` when there is no measured win to show: none yet, not a win, or the
/// reviewed commit is being measured again, so the numbers are another's.
pub fn current_standing(status: &str, optimization: &Value) -> Option<Standing> {
    let current = &optimization["current"];
    if current["measured"]["decision"] != "won" {
        return None;
    }
    Some(if current["skipped"] == true {
        Standing::Skipped
    } else if matches!(status, "completed" | "cancelled") {
        Standing::NotKept
    } else if current["unclean"].is_object() {
        Standing::Objected
    } else if optimization["stage"] == "build" {
        Standing::Reviewing
    } else {
        return None;
    })
}
