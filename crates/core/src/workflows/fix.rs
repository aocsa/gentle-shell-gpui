//! Fix rounds: agents fix the comments of a Local review in an Implementation
//! run, and the review says what is known about each.
use super::implementation::{command_lists, with_options};
use super::optimization::host_alias;
use super::*;
use serde_json::json;

/// `implementation.create` for a fix run, without its request key, or `None`
/// while the service would refuse it. The service takes the goal, repository
/// and starting commit from the review.
pub fn fix_params(
    review: &str,
    comments: &[u64],
    checks: &str,
    setup: &str,
    template: Option<(&str, u64)>,
) -> Option<Value> {
    let (checks, setup) = command_lists(checks, setup)?;
    if review.is_empty() || !(1..=512).contains(&comments.len()) {
        return None;
    }
    let params = json!({"review":review,"comments":comments,"checks":checks});
    Some(with_options(params, setup, template))
}

/// Where a run's setup and checks go; `None` keeps them on this machine.
pub fn with_check_host(mut params: Value, host: Option<&str>) -> Option<Value> {
    if let Some(host) = host {
        let host = host.trim();
        if !host_alias(host) {
            return None;
        }
        params["checkHost"] = host.into();
    }
    Some(params)
}

/// How many comments of a round are in each state, known states first.
pub fn fix_counts(round: &Value) -> Vec<(String, usize)> {
    let mut states: Vec<&str> = vec![
        "addressed_by_agents",
        "not_addressed",
        "not_delivered",
        "changed",
        "open",
    ];
    let comments = list(&round["comments"]);
    for comment in comments {
        let state = field(comment, "state");
        if !states.contains(&state) {
            states.push(state);
        }
    }
    states
        .into_iter()
        .map(|state| {
            let count = comments.iter().filter(|c| c["state"] == state).count();
            (state.to_owned(), count)
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

fn present(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

impl Snapshot {
    /// A fix round can start: a Local review at rest without an open one.
    pub fn can_fix(&self) -> bool {
        self.local()
            && self.attempt.is_none()
            && matches!(self.run.status.as_str(), "waiting_approval" | "completed")
            && self.open_fix().is_none()
    }

    /// The fix run still under way.
    pub fn open_fix(&self) -> Option<&str> {
        list(&self.fixes)
            .iter()
            .find(|round| round["status"] == "open")
            .and_then(|round| present(&round["run"]))
    }

    /// The latest round that took the comment, and what it says about it.
    pub fn comment_fix(&self, id: &Value) -> Option<(&Value, &Value)> {
        list(&self.fixes).iter().rev().find_map(|round| {
            let comment = list(&round["comments"]).iter().find(|c| c["id"] == *id)?;
            Some((round, comment))
        })
    }

    /// Why agents cannot fix the comment: its file is withheld from them.
    pub fn withheld(&self, comment: &Value) -> Option<&str> {
        let file = present(&comment["placement"]["file"])?;
        list(&self.local_review["withheld"])
            .iter()
            .find(|w| w["path"] == file || w["oldPath"] == file)
            .map(|w| field(w, "reason"))
    }

    /// The Local review a fix run works on.
    pub fn fix_of(&self) -> Option<&str> {
        present(&self.implementation["review"]["run"])
    }

    /// What a Local review of a finished fix run would look at: the
    /// repository, the run's branch and the commit it started from. `None`
    /// when nothing new was delivered.
    pub fn result_review(&self) -> Option<(&str, &str, &str)> {
        let repository = self.run.repository.as_ref()?;
        let approved = present(&self.implementation["approved"])?;
        if self.fix_of().is_none()
            || self.run.status != "completed"
            || approved == repository.head
            || repository.root.is_empty()
            || repository.head.is_empty()
        {
            return None;
        }
        Some((
            &repository.root,
            present(&self.implementation["branch"])?,
            &repository.head,
        ))
    }

    /// The commit a delivery moved the branch to while the run was cancelled.
    pub fn delivered(&self) -> Option<&str> {
        present(&self.implementation["delivered"])
    }

    /// A pull request review that is public.
    pub fn posted(&self) -> bool {
        self.run.status == "completed" && self.posting["phase"] == "public"
    }
}
