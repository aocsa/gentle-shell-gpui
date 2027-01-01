//! A change as git writes it, told file by file, to be read. What is copied and
//! approved stays the patch itself: this only decides what is drawn.

/// A file starts folded past this many changed lines.
pub const FOLDED: usize = 400;

/// What happened to a file as a whole. A mode is said when it is not a plain
/// file's.
#[derive(Debug, PartialEq)]
pub enum What<'a> {
    New(Option<&'a str>),
    Deleted(Option<&'a str>),
    RenamedFrom(&'a str),
    CopiedFrom(&'a str),
}

/// One file of a change.
#[derive(Debug, Default, PartialEq)]
pub struct File<'a> {
    /// Empty for what comes before the first file, or a patch without files.
    pub path: &'a str,
    pub what: Vec<What<'a>>,
    /// The lines that are shown: its hunks, and whatever else says something.
    pub rows: Vec<&'a str>,
    pub added: usize,
    pub removed: usize,
}

/// `patch` file by file. Only git's own lines about a file are left out of its
/// rows: the two that name it, its index and what `what` says.
pub fn files(patch: &str) -> Vec<File<'_>> {
    let mut files: Vec<File> = vec![];
    // Inside a file git names, and past the start of its first hunk.
    let (mut named, mut hunk) = (false, false);
    for row in patch.lines() {
        if let Some(names) = row.strip_prefix("diff --git ") {
            files.push(File {
                path: path(names),
                ..File::default()
            });
            (named, hunk) = (true, false);
            continue;
        }
        if files.is_empty() {
            files.push(File::default());
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        hunk |= row.starts_with("@@");
        if named && !hunk && about(file, row) {
            continue;
        }
        file.added += usize::from(row.starts_with('+'));
        file.removed += usize::from(row.starts_with('-'));
        file.rows.push(row);
    }
    files
}

/// The path of a `diff --git` line, both of whose names are most often the
/// same; a rename says its own further down.
fn path(names: &str) -> &str {
    let half = names.len().saturating_sub(5) / 2;
    let same = names.get(2..2 + half).filter(|path| {
        names
            .strip_prefix("a/")
            .and_then(|rest| rest.strip_prefix(path))
            == Some(&format!(" b/{path}"))
    });
    let after = || names.rsplit_once(" b/").map(|(_, after)| after);
    same.or_else(after).unwrap_or(names)
}

/// Takes one of git's lines about `file` as what it says; `false` for any other
/// line, which shows.
fn about<'a>(file: &mut File<'a>, row: &'a str) -> bool {
    let after = |start: &str| row.strip_prefix(start);
    let unusual = |mode: &'a str| (mode != "100644").then_some(mode);
    if let Some(mode) = after("new file mode ") {
        file.what.push(What::New(unusual(mode)));
    } else if let Some(mode) = after("deleted file mode ") {
        file.what.push(What::Deleted(unusual(mode)));
    } else if let Some(from) = after("rename from ") {
        file.what.push(What::RenamedFrom(from));
    } else if let Some(from) = after("copy from ") {
        file.what.push(What::CopiedFrom(from));
    } else if let Some(to) = after("rename to ").or_else(|| after("copy to ")) {
        file.path = to;
    } else if let Some(to) = after("+++ b/") {
        file.path = to.trim_end_matches('\t');
    } else {
        return [
            "index ",
            "similarity index ",
            "dissimilarity index ",
            "--- a/",
            "--- \"a/",
            "--- /dev/null",
            "+++ \"b/",
            "+++ /dev/null",
        ]
        .iter()
        .any(|start| row.starts_with(start));
    }
    true
}

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
