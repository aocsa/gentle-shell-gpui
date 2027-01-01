//! Threads' git worktrees (`docs/projects.md`, "Worktrees"): the seam the
//! worktree slice fills. [`make`] and [`remove`] are the tools'; until that
//! slice they refuse with the reason. [`moved_input`] is what `check` answers
//! for a thread whose record has a worktree folder: its later calls are put
//! there, since its session keeps its process folder.

use std::path::Path;
use std::sync::Arc;

use serde_json::Value;

use super::store::Member;
use crate::host::Server;

/// What the tools say until worktrees are built.
pub const NOT_BUILT: &str = "projects: worktrees are not built yet in this version of Gentle Shell: work in the folder you have, or ask the person";

/// `project_make_worktree` for session `session`: the folder made, its base
/// and whether the remote was reached (`{folder, base, fresh}`). The slice
/// that builds it notes the folder in the thread's record
/// ([`Member::worktree`]).
pub fn make(_server: &Arc<Server>, _session: &str, _input: &Value) -> Result<Value, String> {
    Err(NOT_BUILT.into())
}

/// `project_remove_worktree` for session `session`.
pub fn remove(_server: &Arc<Server>, _session: &str, _input: &Value) -> Result<(), String> {
    Err(NOT_BUILT.into())
}

/// The tools whose relative `path` means one in the worktree.
const PATH_TOOLS: [&str; 6] = ["read", "edit", "write", "grep", "find", "ls"];

/// The arguments to change of call `tool` with `input` of `member`, when its
/// record has a worktree: `bash` starts there, and a relative path of a file
/// tool means one in it. None: the call goes as it is.
pub fn moved_input(member: &Member, tool: &str, input: &Value) -> Option<Value> {
    let folder = member.worktree.as_deref()?;
    if tool == "bash" {
        let command = input["command"].as_str()?;
        return Some(
            serde_json::json!({"command": format!("cd {} && {command}", shell_quoted(folder))}),
        );
    }
    if !PATH_TOOLS.contains(&tool) {
        return None;
    }
    let path = input["path"].as_str().unwrap_or(".");
    if Path::new(path).is_absolute() {
        return None;
    }
    let joined = Path::new(folder).join(path);
    Some(serde_json::json!({"path": joined.display().to_string()}))
}

/// `text` in single quotes for a POSIX shell.
fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_thread_with_a_worktree_works_there_and_one_without_as_it_is() {
        let mut member = Member::new("t", "/repo", "local", "Fix", 0);
        assert_eq!(
            moved_input(&member, "bash", &json!({"command": "ls"})),
            None
        );
        member.worktree = Some("/w/it's".into());
        assert_eq!(
            moved_input(&member, "bash", &json!({"command": "ls"})),
            Some(json!({"command": "cd '/w/it'\\''s' && ls"}))
        );
        assert_eq!(
            moved_input(&member, "read", &json!({"path": "src/a.rs"})),
            Some(json!({"path": "/w/it's/src/a.rs"}))
        );
        assert_eq!(
            moved_input(&member, "read", &json!({"path": "/etc/x"})),
            None
        );
        assert_eq!(moved_input(&member, "web_search", &json!({})), None);
    }
}
