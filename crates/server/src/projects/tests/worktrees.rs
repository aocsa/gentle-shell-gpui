//! A thread's worktree in a real repository: its own folder and branch from
//! the remote's default branch, and no removal while work in it isn't
//! committed. Ported from the original's `test/worktrees.test.ts` (MIT, Ben
//! Vinegar), and awkward repositories besides.

use super::*;
use std::process::Command;

/// A temporary folder with a home of its own, an `origin` repository that
/// moved on after it was cloned as `films`, whose clone has work of its
/// own on another branch; removed when dropped.
struct World {
    base: PathBuf,
}

impl World {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!(
            "gss-git-{}-{}",
            std::process::id(),
            crate::saved::new_id()
        ));
        std::fs::create_dir_all(base.join("home")).unwrap();
        let base = base.canonicalize().unwrap();
        let world = Self { base };
        let origin = world.path("origin");
        world.git(
            &world.base,
            &["init", "-q", "-b", "main", origin.to_str().unwrap()],
        );
        std::fs::write(origin.join("a.txt"), "one\n").unwrap();
        world.git(&origin, &["add", "."]);
        world.git(&origin, &["commit", "-qm", "one"]);
        let repo = world.path("films");
        world.git(
            &world.base,
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                repo.to_str().unwrap(),
            ],
        );
        std::fs::write(origin.join("b.txt"), "two\n").unwrap();
        world.git(&origin, &["add", "."]);
        world.git(&origin, &["commit", "-qm", "two"]);
        world.git(&repo, &["checkout", "-qb", "mine"]);
        std::fs::write(repo.join("a.txt"), "changed\n").unwrap();
        world
    }

    fn path(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn home(&self) -> PathBuf {
        self.path("home")
    }

    fn repo(&self) -> PathBuf {
        self.path("films")
    }

    /// Where worktrees are kept.
    fn kept(&self) -> PathBuf {
        self.home().join(WORKTREES_FOLDER)
    }

    /// What git printed for `args` in `cwd`, with this world's home; fails
    /// when git does.
    fn git(&self, cwd: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "user.name=T", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(cwd)
            .env("HOME", self.home())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG_GLOBAL")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn make(&self, repo: &str, branch: &str) -> Result<Made, String> {
        make_at(&self.home(), &self.base, repo, branch)
    }

    fn remove(&self, folder: &str) -> Result<String, String> {
        remove_at(&self.home(), &self.base, folder)
    }

    fn repo_text(&self) -> String {
        self.repo().display().to_string()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn exists(path: impl AsRef<Path>) -> bool {
    path.as_ref().exists()
}

#[test]
fn starts_from_the_remotes_newest_default_branch_and_leaves_the_repositorys_own_work_alone() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "threads/trailer").unwrap();
    assert_eq!(
        made,
        Made {
            folder: world
                .kept()
                .join("films/threads-trailer")
                .display()
                .to_string(),
            base: "origin/main".into(),
            fresh: true,
        }
    );
    assert!(
        exists(Path::new(&made.folder).join("b.txt")),
        "the newest commit"
    );
    let folder = Path::new(&made.folder);
    assert_eq!(
        world.git(folder, &["branch", "--show-current"]),
        "threads/trailer"
    );
    assert_eq!(world.git(&world.repo(), &["status", "--short"]), "M a.txt");
    let marked = world
        .repo()
        .join(".git/worktrees/threads-trailer")
        .join(WORKTREE_MARK);
    assert!(exists(marked), "marked as made here");
    let again = world
        .make(&world.repo_text(), "threads/trailer")
        .unwrap_err();
    assert!(again.starts_with("projects: "), "{again}");
    assert!(again.contains("already exists"), "{again}");
}

#[test]
fn removes_a_worktree_only_once_its_work_is_committed_and_never_another_folder() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "cut").unwrap();
    let folder = PathBuf::from(&made.folder);
    std::fs::write(folder.join("c.txt"), "three\n").unwrap();
    let refused = world.remove(&made.folder).unwrap_err();
    assert!(
        refused.contains("untracked") || refused.contains("modified"),
        "{refused}"
    );
    world.git(
        &world.repo(),
        &["config", "status.showUntrackedFiles", "no"],
    );
    let refused = world.remove(&made.folder).unwrap_err();
    assert!(
        refused.contains("untracked") || refused.contains("modified"),
        "also where git doesn't show them: {refused}"
    );
    world.git(&folder, &["add", "."]);
    world.git(&folder, &["commit", "-qm", "three"]);
    assert_eq!(
        world.remove(&made.folder),
        Ok(world.repo_text()),
        "back to the repository"
    );
    assert!(!exists(&folder));
    let last = world.git(&world.repo(), &["log", "-1", "--format=%s", "cut"]);
    assert_eq!(last, "three", "the branch stays");
    assert_eq!(
        world.remove(&world.repo_text()),
        Err("projects: not a worktree made here".into())
    );
}

#[test]
fn knows_its_own_worktrees_by_where_they_really_are() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "cut").unwrap();
    let kept = world.kept();
    let theirs = world.path("theirs");
    let beside = kept.join("films/by-hand");
    world.git(
        &world.repo(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "theirs",
            theirs.to_str().unwrap(),
        ],
    );
    world.git(
        &world.repo(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "another",
            beside.to_str().unwrap(),
        ],
    );
    std::os::unix::fs::symlink(&theirs, kept.join("films/link")).unwrap();
    for path in [
        theirs.display().to_string(),
        kept.join("films/link").display().to_string(),
        format!("{}/../../theirs", kept.display()),
        format!("{}/../../../../theirs", made.folder),
        beside.display().to_string(),
    ] {
        let refused = world.remove(&path).unwrap_err();
        assert!(
            refused.contains("not a worktree made here"),
            "{path}: {refused}"
        );
    }
    assert!(exists(&theirs) && exists(&beside));
    // Its own by any path, also from a folder in it, and on another branch
    // than it began with.
    let folder = PathBuf::from(&made.folder);
    std::fs::create_dir(folder.join("node_modules")).unwrap();
    world.git(&folder, &["checkout", "-qb", "recut"]);
    let by_another_way = format!("{}/../cut/node_modules", made.folder);
    assert_eq!(world.remove(&by_another_way), Ok(world.repo_text()));
    assert!(!exists(&folder));
}

#[test]
fn removes_one_made_before_they_were_marked() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "threads/cut").unwrap();
    std::fs::remove_file(
        world
            .repo()
            .join(".git/worktrees/threads-cut")
            .join(WORKTREE_MARK),
    )
    .unwrap();
    assert_eq!(world.remove(&made.folder), Ok(world.repo_text()));
}

#[test]
fn names_the_ignored_files_a_removal_would_lose_but_for_what_is_installed_or_built() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "cut").unwrap();
    let folder = PathBuf::from(&made.folder);
    std::fs::write(
        folder.join(".gitignore"),
        "node_modules\ndist\n.env*\nnotes/\n*.pyc\n",
    )
    .unwrap();
    world.git(&folder, &["add", "."]);
    world.git(&folder, &["commit", "-qm", "ignore"]);
    for made in ["node_modules/a", "app/dist"] {
        std::fs::create_dir_all(folder.join(made)).unwrap();
    }
    std::fs::write(folder.join("node_modules/a/.env"), "").unwrap();
    std::fs::write(folder.join("app/dist/a.js"), "").unwrap();
    std::fs::write(folder.join("a.pyc"), "").unwrap();
    std::fs::create_dir(folder.join("notes")).unwrap();
    std::fs::write(folder.join("notes/plan b.md"), "").unwrap();
    std::fs::write(folder.join(".env.local"), "").unwrap();
    let refused = world.remove(&made.folder).unwrap_err();
    assert_eq!(
        refused,
        "projects: git ignores these files, which would be lost: .env.local, notes/plan b.md. Keep what is needed elsewhere and delete them, then remove the worktree"
    );
    assert!(exists(folder.join(".env.local")));
    std::fs::remove_file(folder.join(".env.local")).unwrap();
    std::fs::remove_dir_all(folder.join("notes")).unwrap();
    assert_eq!(world.remove(&made.folder), Ok(world.repo_text()));
}

#[test]
fn names_at_most_ten_of_them_and_how_many_more() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "many").unwrap();
    let folder = PathBuf::from(&made.folder);
    std::fs::write(folder.join(".gitignore"), "*.key\n").unwrap();
    world.git(&folder, &["add", "."]);
    world.git(&folder, &["commit", "-qm", "ignore"]);
    for n in 0..12 {
        std::fs::write(folder.join(format!("{n:02}.key")), "").unwrap();
    }
    let refused = world.remove(&made.folder).unwrap_err();
    assert!(
        refused.contains(": 00.key, 01.key, 02.key, 03.key, 04.key, 05.key, 06.key, 07.key, 08.key, 09.key and 2 more. Keep"),
        "{refused}"
    );
}

#[test]
fn gives_branches_whose_names_make_the_same_folder_one_each() {
    let world = World::new();
    let made: Vec<Made> = ["threads/cut", "threads-cut", "threads-cut-2"]
        .iter()
        .map(|branch| world.make(&world.repo_text(), branch).unwrap())
        .collect();
    let films = world.kept().join("films");
    let named: Vec<(String, String)> = made
        .iter()
        .map(|one| {
            let folder = Path::new(&one.folder);
            (
                folder.strip_prefix(&films).unwrap().display().to_string(),
                world.git(folder, &["branch", "--show-current"]),
            )
        })
        .collect();
    let expected = [
        ("threads-cut", "threads/cut"),
        ("threads-cut-2", "threads-cut"),
        ("threads-cut-2-2", "threads-cut-2"),
    ]
    .map(|(a, b)| (a.to_string(), b.to_string()));
    assert_eq!(named, expected);
    assert_eq!(world.remove(&made[1].folder), Ok(world.repo_text()));
    assert!(exists(&made[0].folder), "the other stays");
}

/// GitHub, for a test, is a repository next door: `https://github.com/…`
/// addresses are read as the folders `rewrites` names.
fn github_is_next_door(world: &World, rewrites: &[(&Path, &str)]) {
    let config: String = rewrites
        .iter()
        .map(|(folder, address)| {
            format!("[url \"{}\"]\n\tinsteadOf = {address}\n", folder.display())
        })
        .collect();
    std::fs::write(world.home().join(".gitconfig"), config).unwrap();
}

#[test]
fn clones_a_repository_named_by_its_address_once_per_machine() {
    let world = World::new();
    let origin = world.path("origin");
    github_is_next_door(&world, &[(&origin, "https://github.com/acme/films.git")]);
    let first = world
        .make("https://github.com/acme/films.git", "one")
        .unwrap();
    assert_eq!(
        first.folder,
        world.kept().join("acme-films/one").display().to_string()
    );
    assert!(exists(Path::new(&first.folder).join("b.txt")));
    let second = world
        .make("https://github.com/acme/films.git", "two")
        .unwrap();
    assert_eq!(
        world.git(Path::new(&second.folder), &["branch", "--show-current"]),
        "two"
    );
    let clones: Vec<_> = std::fs::read_dir(world.kept().join(".clones"))
        .unwrap()
        .collect();
    assert_eq!(clones.len(), 1, "cloned once");
    for good in [
        "https://github.com/acme/films",
        "git@github.com:acme/films.git",
    ] {
        assert!(is_github_address(good), "{good}");
    }
    for bad in [
        "https://evil.com/a/b",
        "https://github.com/a/b/../c",
        "ext::sh -c x",
    ] {
        assert!(!is_github_address(bad), "{bad}");
    }
}

#[test]
fn never_takes_one_repositorys_clone_for_another_whose_address_makes_the_same_folder() {
    let world = World::new();
    let other = world.path("other");
    world.git(
        &world.base,
        &["init", "-q", "-b", "main", other.to_str().unwrap()],
    );
    std::fs::write(other.join("other.txt"), "other\n").unwrap();
    world.git(&other, &["add", "."]);
    world.git(&other, &["commit", "-qm", "other"]);
    let origin = world.path("origin");
    github_is_next_door(
        &world,
        &[
            (&origin, "https://github.com/acme-films/cut"),
            (&other, "https://github.com/acme/films-cut"),
        ],
    );
    let clones = world.kept().join(".clones");
    let listed = || {
        let mut names: Vec<String> = std::fs::read_dir(&clones)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let first = world
        .make("https://github.com/acme-films/cut", "one")
        .unwrap();
    let second = world
        .make("https://github.com/acme/films-cut", "other")
        .unwrap();
    assert!(exists(Path::new(&first.folder).join("b.txt")));
    assert!(
        exists(Path::new(&second.folder).join("other.txt")),
        "its own code"
    );
    assert!(!exists(Path::new(&second.folder).join("b.txt")));
    assert_eq!(listed(), ["acme-films-cut", "acme-films-cut-2"]);
    // Each finds its own again, however the address and the clone's origin
    // are written.
    let again = world
        .make("git@github.com:Acme/films-cut.git", "two")
        .unwrap();
    assert!(exists(Path::new(&again.folder).join("other.txt")));
    assert_eq!(listed().len(), 2, "none for other capitals");
    let kept_clone = clones.join("acme-films-cut");
    for (n, address) in [
        "git@github.com:acme-films/cut.git",
        "ssh://git@github.com/acme-films/cut.git",
        "https://maya@github.com/acme-films/cut/",
    ]
    .iter()
    .enumerate()
    {
        world.git(&kept_clone, &["remote", "set-url", "origin", address]);
        let rewrite = format!("url.{}.insteadOf", origin.display());
        world.git(&kept_clone, &["config", &rewrite, address]);
        let kept = world
            .make("https://github.com/acme-films/cut", &format!("again-{n}"))
            .unwrap();
        assert!(exists(Path::new(&kept.folder).join("b.txt")), "{address}");
    }
    assert_eq!(listed().len(), 2, "no clone more");
    // A folder there of another host's repository, or of none, is nobody's.
    world.git(
        &kept_clone,
        &[
            "remote",
            "set-url",
            "origin",
            "https://example.com/github.com/acme-films/cut",
        ],
    );
    world.git(
        &clones.join("acme-films-cut-2"),
        &["remote", "remove", "origin"],
    );
    let third = world
        .make("https://github.com/acme-films/cut", "last")
        .unwrap();
    assert!(exists(Path::new(&third.folder).join("b.txt")));
    assert!(exists(clones.join("acme-films-cut-3")));
}

#[test]
fn takes_no_branch_git_or_a_shell_would_read_as_something_else() {
    for good in ["fix-login", "threads/v1.2_x"] {
        assert!(is_branch(good), "{good}");
    }
    for bad in ["-D", "a b", "a;b", "../x", "a//b", "a/"] {
        assert!(!is_branch(bad), "{bad}");
    }
}

// Awkward repositories. Each time the person's copy stays as it was.

/// The person's copy as git shows it: branch, commit and changes.
fn as_it_is(world: &World, repo: &Path) -> String {
    format!(
        "{} {} {}",
        world.git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        world.git(repo, &["rev-parse", "HEAD"]),
        world.git(repo, &["status", "--porcelain", "--untracked-files=all"])
    )
}

#[test]
fn a_repository_with_uncommitted_changes_gives_a_clean_worktree_and_keeps_them() {
    let world = World::new();
    std::fs::write(world.repo().join("new.txt"), "untracked\n").unwrap();
    let before = as_it_is(&world, &world.repo());
    let made = world.make(&world.repo_text(), "clean").unwrap();
    let folder = Path::new(&made.folder);
    assert_eq!(world.git(folder, &["status", "--porcelain"]), "");
    assert_eq!(
        std::fs::read_to_string(folder.join("a.txt")).unwrap(),
        "one\n"
    );
    assert!(!exists(folder.join("new.txt")));
    assert_eq!(as_it_is(&world, &world.repo()), before);
}

#[test]
fn a_repository_without_a_remote_starts_from_its_own_branch_not_fresh() {
    let world = World::new();
    let alone = world.path("alone");
    world.git(
        &world.base,
        &["init", "-q", "-b", "trunk", alone.to_str().unwrap()],
    );
    std::fs::write(alone.join("x.txt"), "x\n").unwrap();
    world.git(&alone, &["add", "."]);
    world.git(&alone, &["commit", "-qm", "x"]);
    let before = as_it_is(&world, &alone);
    let made = world.make(alone.to_str().unwrap(), "feature").unwrap();
    assert_eq!((made.base.as_str(), made.fresh), ("trunk", false));
    assert!(exists(Path::new(&made.folder).join("x.txt")));
    assert_eq!(as_it_is(&world, &alone), before);
}

#[test]
fn a_repository_on_no_branch_still_starts_from_its_remote() {
    let world = World::new();
    let head = world.git(&world.repo(), &["rev-parse", "HEAD"]);
    world.git(&world.repo(), &["checkout", "-q", "--detach", &head]);
    let before = as_it_is(&world, &world.repo());
    let made = world.make(&world.repo_text(), "detached").unwrap();
    assert_eq!(made.base, "origin/main");
    assert!(exists(Path::new(&made.folder).join("b.txt")));
    assert_eq!(as_it_is(&world, &world.repo()), before);
}

#[test]
fn a_branch_that_exists_is_refused_and_left_as_it_was() {
    let world = World::new();
    let before = world.git(&world.repo(), &["rev-parse", "mine"]);
    let refused = world.make(&world.repo_text(), "mine").unwrap_err();
    assert!(refused.contains("already exists"), "{refused}");
    assert_eq!(world.git(&world.repo(), &["rev-parse", "mine"]), before);
    assert!(!exists(world.kept().join("films/mine")), "no folder left");
}

#[test]
fn spaces_and_accents_in_the_path_are_one_folder() {
    let world = World::new();
    let odd = world.path("mis películas 'dos'");
    world.git(
        &world.base,
        &[
            "clone",
            "-q",
            world.path("origin").to_str().unwrap(),
            odd.to_str().unwrap(),
        ],
    );
    let made = world.make(odd.to_str().unwrap(), "uno").unwrap();
    assert_eq!(
        made.folder,
        world
            .kept()
            .join("mis películas 'dos'/uno")
            .display()
            .to_string()
    );
    assert!(exists(Path::new(&made.folder).join("b.txt")));
    assert_eq!(world.remove(&made.folder), Ok(odd.display().to_string()));
}

#[test]
fn a_worktree_deleted_by_hand_is_refused_and_a_new_one_can_be_made() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "gone").unwrap();
    std::fs::remove_dir_all(&made.folder).unwrap();
    let refused = world.remove(&made.folder).unwrap_err();
    assert!(refused.starts_with("projects: "), "{refused}");
    assert!(exists(world.repo()), "the repository stays");
    let again = world.make(&world.repo_text(), "gone-again").unwrap();
    assert!(exists(Path::new(&again.folder).join("b.txt")));
}

// What a new worktree starts from, said at once, so that no turn goes
// to comparing it with the person's copy.

#[test]
fn says_what_the_worktree_starts_from_and_which_uncommitted_changes_it_holds_none_of() {
    let world = World::new();
    std::fs::write(world.repo().join("new.txt"), "untracked\n").unwrap();
    let before = as_it_is(&world, &world.repo());
    let made = world.make(&world.repo_text(), "clean").unwrap();
    let said = made_answer(&world.home(), &world.base, &world.repo_text(), &made);
    let commit = world.git(Path::new(&made.folder), &["rev-parse", "HEAD"]);
    assert_eq!(
        said,
        json!({
            "folder": made.folder,
            "base": "origin/main",
            "commit": commit,
            "fresh": true,
            "copy": world.repo_text(),
            "uncommitted": ["a.txt", "new.txt"],
            "note": format!(
                "It starts clean from origin/main at {}: it holds none of the 2 uncommitted changes in {} (a.txt, new.txt).",
                &commit[..12],
                world.repo_text()
            ),
        })
    );
    assert_eq!(as_it_is(&world, &world.repo()), before, "only looked at");
    // A clean copy says so.
    world.git(&world.repo(), &["checkout", "-q", "--", "a.txt"]);
    std::fs::remove_file(world.repo().join("new.txt")).unwrap();
    let made = world.make(&world.repo_text(), "clean-2").unwrap();
    let said = made_answer(&world.home(), &world.base, &world.repo_text(), &made);
    assert_eq!(said["uncommitted"], json!([]));
    assert!(
        said["note"].as_str().unwrap().ends_with(&format!(
            "; {} has no uncommitted changes.",
            world.repo_text()
        )),
        "{said}"
    );
}

#[test]
fn names_at_most_ten_uncommitted_changes_and_how_many_more() {
    let world = World::new();
    for n in 0..12 {
        std::fs::write(world.repo().join(format!("{n:02}.txt")), "").unwrap();
    }
    let made = world.make(&world.repo_text(), "many").unwrap();
    let said = made_answer(&world.home(), &world.base, &world.repo_text(), &made);
    assert_eq!(said["uncommitted"].as_array().unwrap().len(), 10, "{said}");
    assert_eq!(said["more"], 3, "13 in all: {said}");
    assert!(
        said["note"]
            .as_str()
            .unwrap()
            .contains("none of the 13 uncommitted changes"),
        "{said}"
    );
    assert!(
        said["note"].as_str().unwrap().contains(", and 3 more)."),
        "{said}"
    );
}

#[test]
fn a_repository_named_by_its_address_has_no_copy_of_the_persons_to_tell_of() {
    let world = World::new();
    let origin = world.path("origin");
    github_is_next_door(&world, &[(&origin, "https://github.com/acme/films.git")]);
    let address = "https://github.com/acme/films.git";
    let made = world.make(address, "one").unwrap();
    let said = made_answer(&world.home(), &world.base, address, &made);
    let commit = world.git(Path::new(&made.folder), &["rev-parse", "HEAD"]);
    assert_eq!(said["commit"], commit.as_str());
    assert!(said.get("copy").is_none() && said.get("uncommitted").is_none());
    assert_eq!(
        said["note"],
        format!("It starts clean from origin/main at {}.", &commit[..12])
    );
}

// The orchestrator's `edit` and `write` are refused in a repository
// outside a worktree made here.

#[test]
fn knows_a_file_in_the_persons_copy_from_one_in_a_worktree_made_here_or_in_no_repository() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "mine-too").unwrap();
    let theirs = world.path("theirs");
    world.git(
        &world.repo(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "by-hand",
            theirs.to_str().unwrap(),
        ],
    );
    std::os::unix::fs::symlink(world.repo(), world.path("link")).unwrap();
    for (path, outside) in [
        (world.repo().join("a.txt"), true),
        (world.repo().join("new/folder/plan.md"), true),
        (world.repo().join(".git/config"), true),
        (world.path("link/a.txt"), true),
        (theirs.join("a.txt"), true),
        (Path::new(&made.folder).join("a.txt"), false),
        (Path::new(&made.folder).join("new/b.txt"), false),
        (world.path("notes.md"), false),
        (world.path("pages/index.html"), false),
    ] {
        assert_eq!(in_persons_copy(&path), outside, "{}", path.display());
    }
}

#[test]
fn the_tools_take_a_repository_and_a_branch_as_the_original_does() {
    let good = |repo: &str, branch: &str| asked(&json!({"repo": repo, "branch": branch}));
    assert_eq!(
        good("https://github.com/acme/films", "threads/v1.2_x"),
        Ok((
            "https://github.com/acme/films".into(),
            "threads/v1.2_x".into()
        ))
    );
    assert_eq!(
        good("/home/ana/mis películas", "fix").map(|(repo, _)| repo),
        Ok("/home/ana/mis películas".into())
    );
    assert_eq!(
        good("films", "fix").map(|(repo, _)| repo),
        Ok("films".into()),
        "a folder from where it works"
    );
    for (repo, branch) in [
        ("/r", "año"),
        ("/r", "-D"),
        ("/r", ""),
        ("/r", &"b".repeat(121)),
        ("https://evil.com/a/b", "fix"),
        ("ext::sh -c x", "fix"),
        ("", "fix"),
    ] {
        let refused = good(repo, branch).unwrap_err();
        assert!(
            refused.starts_with("projects: `"),
            "{repo} {branch}: {refused}"
        );
    }
    assert_eq!(
        asked(&json!({"branch": "fix"})),
        Err("projects: `repo` is a folder in the repository or its GitHub address".into())
    );
}

// A path is judged where the tools would write it.
#[test]
fn a_path_through_a_missing_folder_or_a_link_to_nothing_is_judged_where_it_leads() {
    let world = World::new();
    let made = world.make(&world.repo_text(), "leads").unwrap();
    let made = Path::new(&made.folder);
    // `..` undone by its words, as the tools do, though `gone` isn't there.
    let through = made.join("gone/../../../../../films/new.rs");
    assert!(!exists(made.join("gone")));
    assert!(in_persons_copy(&through), "{}", through.display());
    // A link in the worktree to a file not made yet in the person's copy.
    let link = made.join("to-copy.rs");
    std::os::unix::fs::symlink(world.repo().join("brand-new.rs"), &link).unwrap();
    assert!(in_persons_copy(&link));
    // And one to a file not made yet in the worktree.
    let own = made.join("to-own.rs");
    std::os::unix::fs::symlink(made.join("later.rs"), &own).unwrap();
    assert!(!in_persons_copy(&own));
}

/// A clone cut short, as a stop of the server cuts it, is never taken for
/// the repository's: the next call clones it whole.
#[test]
fn a_clone_cut_short_is_never_used() {
    let world = World::new();
    let origin = world.path("origin");
    github_is_next_door(&world, &[(&origin, "https://github.com/acme/films.git")]);
    // The first clone is killed as it writes its branches.
    let hooks = world.path("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("reference-transaction");
    let killed = world.path("killed");
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\n[ -e '{0}' ] && exit 0\n: > '{0}'\nkill -9 $PPID\n",
            killed.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = world.home().join(".gitconfig");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!("[core]\n\thooksPath = {}\n", hooks.display()));
    std::fs::write(&config, text).unwrap();
    assert!(
        world
            .make("https://github.com/acme/films.git", "one")
            .is_err()
    );
    assert!(exists(&killed), "the clone was cut");
    let made = world
        .make("https://github.com/acme/films.git", "two")
        .unwrap();
    assert!(exists(Path::new(&made.folder).join("b.txt")));
}
