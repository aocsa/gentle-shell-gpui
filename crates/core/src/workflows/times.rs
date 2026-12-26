//! How long a run's steps worked, from the service's own clock.
use super::*;

impl Snapshot {
    /// How long `node` worked up to the service's `now`, in milliseconds, and
    /// whether it works now. Entries that overlap, as parallel items do, count
    /// once; those one after another add up. `None`: the service says nothing.
    pub fn worked(&self, node: &str) -> Option<(u64, bool)> {
        let now = self.now.as_u64()?;
        let mut spans = vec![];
        let mut running = false;
        for entry in list(&self.times).iter().filter(|e| e["node"] == node) {
            let Some(start) = entry["start"].as_u64() else {
                continue;
            };
            let end = entry["end"].as_u64();
            running |= end.is_none();
            spans.push((start, end.unwrap_or(now).max(start)));
        }
        spans.sort_unstable();
        let (mut total, mut reached) = (0, 0);
        for (start, end) in &spans {
            total += end.saturating_sub((*start).max(reached));
            reached = reached.max(*end);
        }
        (!spans.is_empty()).then_some((total, running))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overlapping_entries_count_once_and_later_ones_add_up() {
        let run = |extra: Value| -> Snapshot {
            let mut run = json!({"id":"a","seq":1,"attempts":{},"artifacts":{},
                "run":{"goal":"g","status":"running","node":"n",
                    "template":{"entry":"n","limits":{"maxAttemptsPerNode":1},"nodes":[]}}});
            run.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value(run).unwrap()
        };
        let timed = run(json!({"now":100,"times":[
            {"node":"n","start":10,"end":30,"item":"a"},
            {"node":"n","start":20,"end":40,"item":"b"},
            {"node":"other","start":0,"end":90},
            {"node":"n","start":90}]}));
        assert_eq!(timed.worked("n"), Some((40, true)));
        assert_eq!(timed.worked("other"), Some((90, false)));
        assert_eq!(timed.worked("none"), None);
        // A run from before says nothing.
        assert_eq!(run(json!({})).worked("n"), None);
    }
}
