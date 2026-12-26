//! The commands a project was last checked with, and what it was last
//! measured with. The next build, fix or benchmark of the same folder starts
//! with them written in its form, where the person sees them and changes them.
use super::*;
use gentle_core::workflows::next::always_passes;
use gentle_core::workflows::{field, list};
use gpui_kit::component::input::TextareaState;

impl WorkflowsView {
    fn checks_of(&self, folder: &str, what: &str) -> drafts::Key {
        let machine = self.host.machine_id().unwrap_or_default();
        let folder = folder.trim().trim_end_matches('/');
        [machine.to_owned(), folder.to_owned(), what.to_owned()]
    }

    /// Remember what an accepted benchmark `request` measures with. What it
    /// left empty is forgotten.
    fn keep_bench(&self, request: &Request, cx: &mut Context<Self>) {
        let params = &request.params;
        let Some(folder) = params["repository"].as_str() else {
            return;
        };
        let number = |value: &Value| value.as_f64().map(|n| n.to_string()).unwrap_or_default();
        let protect = list(&params["protect"]).iter().filter_map(Value::as_str);
        for (what, kept) in [
            ("benchmark", field(&params["benchmark"], "command").into()),
            ("sameOutput", field(&params["sameOutput"], "command").into()),
            ("protect", protect.collect::<Vec<_>>().join("\n")),
            ("unit", field(&params["metric"], "unit").into()),
            ("better", field(&params["metric"], "better").into()),
            ("runs", number(&params["runs"])),
            ("noise", number(&params["maxNoisePct"])),
        ] {
            drafts::set(self.checks_of(folder, what), &kept, cx);
        }
    }

    /// What `folder` was last started with, of `what`.
    pub(super) fn last_started(&self, folder: &str, what: &str, cx: &mut App) -> Option<String> {
        drafts::get(&self.checks_of(folder, what), cx)
    }

    /// Remember the commands an accepted `request` checks with. One that
    /// tests nothing is not worth it.
    pub(super) fn keep_checks(&self, request: &Request, cx: &mut Context<Self>) {
        if request.method == "optimization.create" {
            self.keep_bench(request, cx);
        }
        let lines = |what: &str| -> Vec<&str> {
            let commands = list(&request.params[what]).iter();
            commands.map(|c| field(c, "command")).collect()
        };
        let checks = lines("checks");
        if checks.iter().all(|check| always_passes(check)) {
            return;
        }
        let reviewed = || {
            let (s, _) = self.page.as_ref()?.detail.as_ref()?;
            Some(s.run.repository.as_ref()?.root.clone())
        };
        let named = request.params["repository"].as_str().map(str::to_owned);
        if let Some(folder) = named.or_else(reviewed) {
            drafts::set(self.checks_of(&folder, "checks"), &checks.join("\n"), cx);
            let setup = lines("setup").join("\n");
            drafts::set(self.checks_of(&folder, "setup"), &setup, cx);
        }
    }

    /// Write the commands of `folder` in a form's fields, where they are
    /// still empty.
    pub(super) fn write_checks(
        &self,
        folder: &str,
        checks: &Entity<TextareaState>,
        setup: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !checks.read(cx).value().trim().is_empty() || folder.trim().is_empty() {
            return;
        }
        for (field, what) in [(checks, "checks"), (setup, "setup")] {
            if let Some(known) = drafts::get(&self.checks_of(folder, what), cx) {
                field.update(cx, |field, cx| field.set_value(known, window, cx));
            }
        }
    }
}
