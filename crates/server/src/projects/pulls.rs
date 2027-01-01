//! Following the pull requests threads open (`docs/projects.md`): the seam
//! the pull request slice fills. What is detected now is recorded in the
//! project (`Project::add_pulls`, `opened`); reading GitHub, telling the
//! thread of failed checks, conflicts and reviews, and the refresh a person
//! asks for come with that slice, through these two.

use std::sync::Arc;

use crate::host::Server;

/// Pull requests `urls` a thread of project `project` opened: from here on
/// they are followed. The slice that builds it asks `gh` whether the
/// signed-in account wrote them, every `GENTLE_PROJECTS_WATCH_MS`.
pub fn follow_later(_server: &Arc<Server>, _project: &str, _urls: &[String]) {}

/// `project_refresh_pulls`: read the pull requests of project `project`
/// again now.
pub fn refresh(_server: &Arc<Server>, _project: &str) -> Result<(), String> {
    Ok(())
}
