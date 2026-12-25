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
    NoNumber,
    /// A decision this app does not know, as sent.
    Other(String),
}

/// The verdict of a change, or of one of its units.
pub fn verdict(change: &Value, unit: Option<&Value>) -> Verdict {
    // Units speak only for a change that was won or lost on its measurement.
    let unit = unit.filter(|_| matches!(field(change, "decision"), "won" | "lost"));
    match field(unit.unwrap_or(change), "decision") {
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
        other => Verdict::Other(other.into()),
    }
}

/// How the measured value moved. The service's `diffPct` is positive when
/// better, whichever way the metric goes.
pub fn value_change(better: &str, diff_pct: f64) -> f64 {
    if better == "higher" {
        diff_pct
    } else {
        -diff_pct
    }
}

pub fn percent_change(change: f64) -> String {
    if change.abs() < 0.05 {
        "0.0%".into()
    } else {
        format!("{change:+.1}%")
    }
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

/// The goal the service gives the run that builds one change.
pub fn built_change(goal: &str) -> bool {
    goal.strip_prefix("Optimization change p")
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(id, _)| !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()))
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
        if let Some(host) = self.host {
            let host = host.trim();
            let alias = host.len() <= 64
                && host.starts_with(|c: char| c.is_ascii_alphanumeric())
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
            if !alias {
                return None;
            }
            params["host"] = host.into();
        }
        Some(with_options(params, setup, self.template))
    }
}

impl Snapshot {
    /// The list of proposed changes waiting for a choice.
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

    /// A run that builds one change for an optimization run, which drives it.
    pub fn builds_change(&self) -> bool {
        let phases = list(&self.implementation["phases"]);
        phases.len() == 1 && phases[0]["id"] == "change" && built_change(&self.run.goal)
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
