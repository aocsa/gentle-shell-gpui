//! Threads' git worktrees (`docs/projects.md`, "Worktrees"), ported from the
//! original's `src/agents/worktrees.ts` (MIT, Ben Vinegar): a folder and a
//! branch of its own for each thread, so that threads in one repository
//! never write over each other, kept in the machine's home outside every
//! repository ([`WORKTREES_FOLDER`]). Its scripts are the original's, run by
//! `sh` with the same limits: ten minutes (a first clone), the last 8,000
//! characters of what they print, never a prompt.
//!
//! [`make`] and [`remove`] are the tools'. A thread's record keeps the folder
//! it works in ([`Member::worktree`]); since its session keeps its process
//! folder, `check` answers [`moved_input`] for each of its later calls. The
//! orchestrator's is kept the same way, until its run ends: it does a
//! short task itself only in a worktree, and [`in_persons_copy`] says where
//! its `edit` and `write` would change the person's own copy.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gentle_core::projects::{WORKTREE_MARK, WORKTREES_FOLDER};
use pi_rpc::remote::relay::Exec;
use serde_json::{Value, json};

use gentle_core::projects::prompt::THREAD_AT_WORK;

use super::store::{Member, Run};
use crate::host::Server;

/// The longest branch.
const BRANCH_MAX: usize = 120;

/// Long enough for a first clone.
const TIMEOUT_MS: u64 = 600_000;

/// How much of what a script printed is read: its end.
const OUTPUT_MAX: usize = 8_000;

/// Made: the worktree's folder, what it starts from, and whether that is
/// fresh (the remote was reached).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub folder: String,
    pub base: String,
    pub fresh: bool,
}

/// `$1` a folder in the repository, or its address (cloned once per
/// machine), `$2` the branch. Prints the worktree's folder, what it starts
/// from, and whether that is fresh. The original's, word for word but for
/// the folder (`@FOLDER@`), the mark (`@MARK@`), and a clone that is made
/// under a hidden name and takes its own once whole.
const MAKE: &str = r#"set -e
# The GitHub repository folder $1 was cloned from, as owner/name in small letters; nothing for any other.
origin() {
	git config --file "$1/.git/config" --get remote.origin.url | tr A-Z a-z |
		sed -nE 's#^(https://([^/@]*@)?github\.com/|(ssh://)?git@github\.com[:/])([^/]+/[^/]+)/?$#\4#p' | sed 's/\.git$//'
}
repo=$1
case "$1" in https://github.com/*|git@github.com:*)
	slug=${1#*github.com?}; slug=${slug%.git}
	clones="$HOME/@FOLDER@/.clones"
	# Its clone is the one whose origin it is, whatever its folder is called: an address may come in other capitals, and
	# another repository may have the folder of this name, as a-b/c and a/b-c make the same.
	want=$(printf %s "$slug" | tr A-Z a-z) repo=
	for one in "$clones"/*; do
		if [ "$(origin "$one")" = "$want" ]; then repo=$one; break; fi
	done
	if [ -z "$repo" ]; then
		# Made where the search above never looks, so that one cut short is never used.
		mkdir -p "$clones"
		part=$(mktemp -d "$clones/.part-XXXXXX")
		git clone --quiet -- "$1" "$part" >&2 || gh repo clone "$slug" "$part" -- --quiet >&2
		taken="$clones/$(printf %s "$slug" | tr / -)" n=2
		repo=$taken
		while [ -e "$repo" ]; do repo="$taken-$n"; n=$((n + 1)); done
		mv "$part" "$repo"
	fi ;;
esac
cd "$repo"
common=$(git rev-parse --path-format=absolute --git-common-dir)
fresh=no
if git fetch --quiet origin 2>/dev/null; then fresh=yes; fi
base=$(git symbolic-ref --quiet --short refs/remotes/origin/HEAD || git rev-parse --abbrev-ref HEAD)
folder="$HOME/@FOLDER@/$(basename "$(dirname "$common")")/$(printf %s "$2" | tr / -)"
# Another branch may have this folder: a/b and a-b make the same.
taken=$folder n=2
while [ -e "$folder" ]; do folder="$taken-$n"; n=$((n + 1)); done
git worktree add --quiet --no-track -b "$2" "$folder" "$base" >&2
: > "$(git -C "$folder" rev-parse --absolute-git-dir)/@MARK@"
printf '%s\n%s\n%s\n' "$folder" "$base" "$fresh""#;

/// What an install or a build makes again, as git's ignored paths name it:
/// a folder anywhere in a path, or a file's end.
const MADE_AGAIN: [&str; 4] = [
    r"(^|/)(node_modules|bower_components|vendor|Pods|\.venv|venv|__pycache__|\.tox|\.gradle|\.terraform)(/|$)",
    r"(^|/)(dist|build|out|target|coverage|\.next|\.nuxt|\.output|\.svelte-kit|\.astro|\.turbo|\.vite|\.cache|\.parcel-cache)(/|$)",
    r"(^|/)\.(mypy_cache|pytest_cache|ruff_cache|eslintcache|DS_Store)(/|$)",
    r"\.(pyc|tsbuildinfo)$",
];

/// `$1` a worktree's folder, `$2` what may go ([`MADE_AGAIN`]). Both it and
/// the folder the worktrees are kept in are compared with every link
/// followed. git refuses one with uncommitted work, and keeps its branch;
/// what it ignores it would delete without a word, so that is named here.
/// The original's, word for word but for the folder and the mark.
const REMOVE: &str = r#"set -e
no() { echo "$1" >&2; exit 1; }
root=$(cd "$HOME/@FOLDER@" 2>/dev/null && pwd -P) || no "not a worktree made here"
cd -- "$1"
cd "$(git rev-parse --show-toplevel)"
folder=$(pwd -P)
case "$folder" in "$root"/.clones/*) no "not a worktree made here" ;; "$root"/*/*) ;; *) no "not a worktree made here" ;; esac
common=$(git rev-parse --path-format=absolute --git-common-dir)
own=$(git rev-parse --absolute-git-dir)
[ "$own" != "$common" ] || no "not a worktree made here"
# One from before they were marked is known by its place: the repository's name, then its branch's.
[ -e "$own/@MARK@" ] || [ "$folder" = "$root/$(basename "$(dirname "$common")")/$(git branch --show-current | tr / -)" ] ||
	no "not a worktree made here: remove it with git if it is yours"
kept=$(git ls-files -z --others --ignored --exclude-standard | tr '\n\0' '?\n' | grep -vE "$2" || true)
if [ -n "$kept" ]; then
	more=$(($(printf '%s\n' "$kept" | wc -l) - 10))
	[ "$more" -gt 0 ] && more=" and $more more" || more=
	no "git ignores these files, which would be lost: $(printf '%s\n' "$kept" | head -10 | paste -sd , - | sed 's/,/, /g')$more. Keep what is needed elsewhere and delete them, then remove the worktree"
fi
cd "$common"
# Untracked files count as uncommitted work, whatever the person's git shows of them.
git -c status.showUntrackedFiles=all worktree remove "$folder" >&2
rmdir "$(dirname "$folder")" 2>/dev/null || true
dirname "$common""#;

/// `$1` a new worktree's folder, `$2` the repository as the tool named it.
/// Prints the commit the worktree starts from; for a folder, also the top of
/// that repository and its first ten uncommitted changes, as `git status`
/// shows them, then how many there are. Reads only: no lock git could take
/// is taken in the person's copy. Ours.
const START: &str = r#"set -e
git -C "$1" rev-parse HEAD
case "$2" in https://github.com/*|git@github.com:*) exit 0 ;; esac
own=$(git -C "$2" rev-parse --show-toplevel)
printf '%s\n' "$own"
git --no-optional-locks -C "$own" status --porcelain --untracked-files=normal | awk 'NR <= 10 { print } END { print NR }'"#;

/// `script` with this build's folder and mark.
fn script(script: &str) -> String {
    script
        .replace("@FOLDER@", WORKTREES_FOLDER)
        .replace("@MARK@", WORKTREE_MARK)
}

/// Makes branch `branch` in a worktree of the repository at `repo` (a folder
/// in it, from `cwd` when relative, or its GitHub address, cloned once), from
/// its remote's default branch as it is now; `home` keeps them.
pub fn make_at(home: &Path, cwd: &Path, repo: &str, branch: &str) -> Result<Made, String> {
    let printed = run(home, cwd, &script(MAKE), &[repo, branch])?;
    let mut lines = printed.trim().split('\n');
    match (lines.next(), lines.next(), lines.next()) {
        (Some(folder), Some(base), fresh) if !folder.is_empty() => Ok(Made {
            folder: folder.to_string(),
            base: base.to_string(),
            fresh: fresh == Some("yes"),
        }),
        _ => Err("projects: git answered no folder".into()),
    }
}

/// What `project_make_worktree` answers of `made`, of repository `repo` as
/// the tool named it (from `cwd` when relative): its folder, the branch and
/// commit it starts from, and, for a folder, the uncommitted changes of that
/// repository, of which the worktree holds none, so that an agent doesn't
/// spend a turn comparing them. What git can't tell is left out.
pub fn made_answer(home: &Path, cwd: &Path, repo: &str, made: &Made) -> Value {
    let mut answer = json!({"folder": made.folder, "base": made.base, "fresh": made.fresh});
    let Ok(printed) = run(home, cwd, START, &[&made.folder, repo]) else {
        return answer;
    };
    let lines: Vec<&str> = printed.lines().collect();
    let Some((commit, rest)) = lines.split_first() else {
        return answer;
    };
    answer["commit"] = json!(commit);
    let short: String = commit.chars().take(12).collect();
    let mut note = format!("It starts clean from {} at {short}", made.base);
    match rest.split_first() {
        Some((own, [changes @ .., count])) => {
            let names: Vec<&str> = changes
                .iter()
                .map(|line| line.get(3..).unwrap_or(line))
                .collect();
            let total = count.parse().unwrap_or(names.len()).max(names.len());
            answer["copy"] = json!(own);
            answer["uncommitted"] = json!(names);
            if total == 0 {
                note.push_str(&format!("; {own} has no uncommitted changes."));
            } else {
                let mut list = names.join(", ");
                if total > names.len() {
                    answer["more"] = json!(total - names.len());
                    list.push_str(&format!(", and {} more", total - names.len()));
                }
                note.push_str(&format!(
                    ": it holds none of the {total} uncommitted changes in {own} ({list})."
                ));
            }
        }
        _ => note.push('.'),
    }
    answer["note"] = json!(note);
    answer
}

/// Whether `path` is in a git repository outside a worktree made here: the
/// person's own copy, or one made by hand. A path not there yet counts where
/// it would be made, and links are followed, also those to nothing yet. Its
/// `..` are undone by their words, as the tools do. One in no repository is
/// not.
pub fn in_persons_copy(path: &Path) -> bool {
    let mut there = plain(path);
    let mut links = 0;
    while !there.exists() {
        // A link to nothing yet: the file is made where it points.
        if links < 40
            && let Ok(to) = std::fs::read_link(&there)
        {
            links += 1;
            let from = there.parent().map(Path::to_path_buf).unwrap_or_default();
            there = plain(&from.join(to));
            continue;
        }
        if !there.pop() {
            return false;
        }
    }
    let Ok(real) = there.canonicalize() else {
        return false;
    };
    for folder in real.ancestors() {
        let git = folder.join(".git");
        let Ok(meta) = std::fs::metadata(&git) else {
            continue;
        };
        // A folder git wouldn't take for a repository's, without a `HEAD`,
        // is none.
        if meta.is_dir() {
            if git.join("HEAD").is_file() {
                return true;
            }
            continue;
        }
        // A worktree, or a submodule: its own git folder says whose it is.
        let text = std::fs::read_to_string(&git).unwrap_or_default();
        return match text.trim().strip_prefix("gitdir:") {
            Some(own) => !folder.join(own.trim()).join(WORKTREE_MARK).is_file(),
            None => true,
        };
    }
    false
}

/// `path` without `.` and with each `..` taking off the name before it, as
/// Node's `path.resolve` does, whether or not that folder is there.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    plain
}

/// Removes the worktree at `folder` (from `cwd` when relative); its branch
/// stays. Answers the repository's own folder.
pub fn remove_at(home: &Path, cwd: &Path, folder: &str) -> Result<String, String> {
    let made_again = MADE_AGAIN.join("|");
    let printed = run(home, cwd, &script(REMOVE), &[folder, &made_again])?;
    Ok(printed.trim().to_string())
}

/// What `script` printed, run by `sh` in `cwd` with `args` and home `home`;
/// its error's words when it fails.
fn run(home: &Path, cwd: &Path, script: &str, args: &[&str]) -> Result<String, String> {
    let argv = ["sh", "-c", script, "sh"]
        .into_iter()
        .chain(args.iter().copied())
        .map(str::to_string)
        .collect();
    let exec = Exec {
        cwd: cwd.display().to_string(),
        argv,
        env: [
            ("HOME", home.display().to_string()),
            // Never a question nobody can answer: a password, an editor.
            ("GIT_TERMINAL_PROMPT", "0".into()),
            ("GIT_SSH_COMMAND", "ssh -oBatchMode=yes".into()),
            ("GH_PROMPT_DISABLED", "1".into()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect(),
        timeout_ms: Some(TIMEOUT_MS),
    };
    let ran = crate::exec::run(&exec, || false)
        .map_err(|error| format!("projects: git didn't run: {error}"))?;
    if ran.code != Some(0) {
        let said = last(&ran.stderr);
        let said = said.trim();
        return Err(if said.is_empty() {
            "projects: git failed".into()
        } else {
            format!("projects: {said}")
        });
    }
    Ok(last(&ran.stdout).to_string())
}

/// The last [`OUTPUT_MAX`] characters of `text`.
fn last(text: &str) -> &str {
    match text.char_indices().rev().nth(OUTPUT_MAX - 1) {
        Some((at, _)) => &text[at..],
        None => text,
    }
}

/// Whether `name` may be a branch: nothing git, a shell or a path would read
/// as something else (the original's `BRANCH_PATTERN`,
/// `^[A-Za-z0-9][A-Za-z0-9._-]*(/[A-Za-z0-9][A-Za-z0-9._-]*)*$`).
pub fn is_branch(name: &str) -> bool {
    name.split('/').all(|piece| {
        let mut chars = piece.chars();
        chars
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
            && chars.all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    })
}

/// Whether `repo` is a repository's GitHub address, by https or ssh (the
/// original's `REPO_PATTERN`,
/// `^(https://github\.com/|git@github\.com:)[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$`).
pub fn is_github_address(repo: &str) -> bool {
    let Some(slug) = repo
        .strip_prefix("https://github.com/")
        .or_else(|| repo.strip_prefix("git@github.com:"))
    else {
        return false;
    };
    let piece = |piece: &str| {
        !piece.is_empty()
            && piece
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
    };
    slug.split_once('/')
        .is_some_and(|(owner, name)| piece(owner) && piece(name))
}

/// `input`'s repository and branch, as the tool takes them: a GitHub
/// address or a folder, and a branch of 1 to 120 characters.
pub fn asked(input: &Value) -> Result<(String, String), String> {
    let repo = input["repo"]
        .as_str()
        .filter(|repo| !repo.is_empty() && !repo.contains('\0'))
        .ok_or("projects: `repo` is a folder in the repository or its GitHub address")?;
    let address = repo.contains("://") || repo.contains("::") || repo.starts_with("git@");
    if address && !is_github_address(repo) {
        return Err("projects: `repo` is a folder in the repository or its GitHub address".into());
    }
    let branch = input["branch"].as_str().unwrap_or_default();
    if branch.chars().count() > BRANCH_MAX || !is_branch(branch) {
        return Err(format!(
            "projects: `branch` is 1 to {BRANCH_MAX} letters, digits, `.`, `_` and `-`, in pieces split by `/`, each starting with a letter or a digit"
        ));
    }
    Ok((repo.to_string(), branch.to_string()))
}

/// The home that keeps worktrees.
pub(crate) fn home() -> Result<PathBuf, String> {
    dirs::home_dir().ok_or_else(|| "projects: this machine has no home folder".into())
}

/// Where a session of a project works now, and who it is.
struct Working {
    /// Its worktree while it is there, else its own folder.
    cwd: PathBuf,
    /// Its own folder, where its process runs.
    own: String,
    thread: bool,
    /// A thread of its project works, or has work come in to start on.
    threads_at_work: bool,
}

/// Where session `session` works now.
fn working(server: &Server, session: &str) -> Result<Working, String> {
    let (own, worktree, thread, threads_at_work) = {
        let inner = server.projects.inner.lock().unwrap();
        let at = inner.of(session).ok_or(super::calls::NOT_OURS)?;
        let project = &inner.projects[at];
        let member = project.member(session).expect("a member");
        let at_work = project
            .threads
            .iter()
            .any(|one| !one.archived && (one.run == Run::Busy || !one.inputs.is_empty()));
        (
            member.folder.clone(),
            member.worktree.clone(),
            inner.is_thread(session),
            at_work,
        )
    };
    let worktree = worktree.map(PathBuf::from).filter(|path| path.is_dir());
    Ok(Working {
        cwd: worktree.unwrap_or_else(|| PathBuf::from(&own)),
        own,
        thread,
        threads_at_work,
    })
}

/// Session `session` works in `folder` from its next call on: its record
/// keeps it, unless it is its own folder, and the panel shows it.
pub(crate) fn move_to(server: &Arc<Server>, session: &str, folder: &str) {
    let id = {
        let mut inner = server.projects.inner.lock().unwrap();
        let Some(at) = inner.of(session) else {
            return;
        };
        let member = inner.projects[at].member_mut(session).expect("a member");
        member.worktree = (folder != member.folder).then(|| folder.to_string());
        inner.touch(at, true).0
    };
    server.projects.persist(&id);
    super::engine::changed(server, &id);
}

/// `project_make_worktree` for session `session`: [`made_answer`]. It works
/// in it from its next call on: a thread until it removes it, the
/// orchestrator also until its run ends. The orchestrator makes none while a
/// thread works: that is no short task with nothing else going on.
pub fn make(server: &Arc<Server>, session: &str, input: &Value) -> Result<Value, String> {
    let (repo, branch) = asked(input)?;
    let now = working(server, session)?;
    if !now.thread && now.threads_at_work {
        return Err(THREAD_AT_WORK.into());
    }
    let home = home()?;
    let made = make_at(&home, &now.cwd, &repo, &branch)?;
    move_to(server, session, &made.folder);
    Ok(made_answer(&home, &now.cwd, &repo, &made))
}

/// `project_remove_worktree` for session `session`. Only when it removed the
/// one it works in does it move: a thread to the repository's own folder,
/// from its next call on; the orchestrator to its own, which is never the
/// person's copy.
pub fn remove(server: &Arc<Server>, session: &str, input: &Value) -> Result<(), String> {
    let folder = input["folder"]
        .as_str()
        .filter(|folder| !folder.is_empty())
        .ok_or("projects: `folder` is the worktree's folder")?;
    let now = working(server, session)?;
    let repo = remove_at(&home()?, &now.cwd, folder)?;
    if now.cwd.is_dir() {
        return Ok(());
    }
    move_to(server, session, if now.thread { &repo } else { &now.own });
    Ok(())
}

/// The tools whose relative `path` means one in the worktree.
const PATH_TOOLS: [&str; 6] = ["read", "edit", "write", "grep", "find", "ls"];

/// The arguments to change of call `tool` with `input` of `member`, when its
/// record has a worktree: a command starts there, in front or in the
/// background, and a relative path of a file
/// tool means one in it. None: the call goes as it is.
///
/// A command runs whole in the worktree or not at all: the move is a line of
/// its own before it, so several lines, a here-document, a trailing comment
/// or a `&` stay as they were, and a worktree gone stops it before it runs
/// anywhere else. A path that is absolute, or in the home (`~`), is the
/// agent's own.
pub fn moved_input(member: &Member, tool: &str, input: &Value) -> Option<Value> {
    let folder = member.worktree.as_deref()?;
    if matches!(tool, "bash" | "bash_background" | "monitor") {
        let command = input["command"].as_str()?;
        return Some(
            json!({"command": format!("cd -- {} || exit 1\n{command}", shell_quoted(folder))}),
        );
    }
    if !PATH_TOOLS.contains(&tool) {
        return None;
    }
    let path = input["path"].as_str().unwrap_or(".");
    if Path::new(path).is_absolute() || path == "~" || path.starts_with("~/") {
        return None;
    }
    let joined = Path::new(folder).join(path);
    Some(json!({"path": joined.display().to_string()}))
}

/// `text` in single quotes for a POSIX shell.
fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(all(test, unix))]
#[path = "tests/worktrees.rs"]
mod git_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn member(worktree: Option<&str>) -> Member {
        let mut member = Member::new("t", "/repo", "local", "Fix", 0);
        member.worktree = worktree.map(str::to_string);
        member
    }

    /// What `command` becomes in a thread working in `folder`.
    /// A command in the background runs where one in front does.
    #[test]
    fn a_background_command_starts_in_the_worktree_too() {
        let member = member(Some("/w/fix"));
        for tool in ["bash_background", "monitor"] {
            let input = json!({"command": "npm test", "label": "Tests"});
            let moved = moved_input(&member, tool, &input).expect(tool);
            assert_eq!(
                moved,
                json!({"command": "cd -- '/w/fix' || exit 1\nnpm test"}),
                "{tool}"
            );
        }
    }

    fn moved_bash(folder: &str, command: &str) -> String {
        let moved = moved_input(&member(Some(folder)), "bash", &json!({"command": command}));
        moved.unwrap()["command"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_thread_without_a_worktree_works_as_it_is() {
        let member = member(None);
        for (tool, input) in [
            ("bash", json!({"command": "ls"})),
            ("read", json!({"path": "src/a.rs"})),
            ("ls", json!({})),
        ] {
            assert_eq!(moved_input(&member, tool, &input), None, "{tool}");
        }
    }

    #[test]
    fn a_relative_path_means_one_in_the_worktree_and_any_other_stays() {
        let (folder, absolute) = if cfg!(windows) {
            (
                r"C:\w\it's an ñandú",
                r"C:\Windows\System32\drivers\etc\hosts",
            )
        } else {
            ("/w/it's an ñandú", "/etc/hosts")
        };
        let member = member(Some(folder));
        let sep = std::path::MAIN_SEPARATOR;
        let path = |tool: &str, input: Value| {
            moved_input(&member, tool, &input).map(|moved| moved["path"].clone())
        };
        assert_eq!(
            path("read", json!({"path": "src/a \"b\" é.rs"})),
            Some(json!(format!("{folder}{sep}src/a \"b\" é.rs")))
        );
        let current = Some(json!(format!("{folder}{sep}.")));
        assert_eq!(path("grep", json!({"pattern": "x"})), current);
        assert_eq!(path("ls", json!({})), current);
        // An absolute path it names, and one in its home, are its own.
        assert_eq!(path("read", json!({"path": absolute})), None);
        assert_eq!(path("edit", json!({"path": "~/notes.md"})), None);
        assert_eq!(path("write", json!({"path": "~"})), None);
        assert_eq!(
            moved_input(&member, "web_search", &json!({"query": "x"})),
            None
        );
    }

    #[test]
    fn a_command_runs_whole_in_the_worktree_or_not_at_all() {
        let folder = "/w/it's an ñandú";
        let quoted = "'/w/it'\\''s an ñandú'";
        for command in [
            "ls",
            "ls # a comment at the end",
            "npm test &",
            "make build\nmake test",
            "cat <<'EOF' > notes.md\nline one\nEOF\ngit add notes.md",
            "cd sub && ls",
        ] {
            assert_eq!(
                moved_bash(folder, command),
                format!("cd -- {quoted} || exit 1\n{command}"),
                "{command:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_moved_command_never_runs_elsewhere() {
        let base = std::env::temp_dir().join(format!(
            "gss-moved-{}-{}",
            std::process::id(),
            crate::saved::new_id()
        ));
        let worktree = base.join("it's a \"work\" tree ñ");
        std::fs::create_dir_all(&worktree).unwrap();
        let run = |command: &str| {
            let moved = moved_bash(worktree.to_str().unwrap(), command);
            let output = std::process::Command::new("sh")
                .arg("-c")
                .arg(&moved)
                .current_dir(&base)
                .output()
                .unwrap();
            (
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
            )
        };
        let here = worktree.canonicalize().unwrap().display().to_string();
        let (ran, printed) = run("pwd -P\ntouch made # and a comment");
        assert!(ran);
        assert_eq!(printed.trim(), here);
        assert!(worktree.join("made").is_file(), "made in the worktree");
        let (_, printed) = run("cat <<'EOF'\n$HOME stays\nEOF\npwd -P &\nwait");
        assert_eq!(printed, format!("$HOME stays\n{here}\n"));
        // Deleted by hand: nothing runs, least of all in the folder it left.
        std::fs::remove_dir_all(&worktree).unwrap();
        let (ran, printed) = run("touch lost\npwd");
        assert!(!ran);
        assert_eq!(printed, "");
        assert!(!base.join("lost").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
