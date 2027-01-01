use super::*;

#[test]
fn each_file_keeps_its_hunks_and_says_what_happened_to_it() {
    let patch = "diff --git a/src/a b.rs b/src/a b.rs\nindex 1..2 100644\n--- a/src/a b.rs\t\n\
+++ b/src/a b.rs\t\n@@ -1,3 +1,3 @@\n context\n--- old note\n+++ new note\n\\ No newline at end of file\n\
diff --git a/new.sh b/new.sh\nnew file mode 100755\nindex 0..1\n--- /dev/null\n+++ b/new.sh\n\
@@ -0,0 +1 @@\n+run\ndiff --git a/old b/moved\nsimilarity index 90%\nrename from old\nrename to moved\n\
diff --git a/gone b/gone\ndeleted file mode 100644\nindex 4..0\nBinary files a/gone and /dev/null differ\n\
diff --git a/tool b/tool\nold mode 100644\nnew mode 100755\n";
    let found = files(patch);
    assert_eq!(
        found[0],
        File {
            path: "src/a b.rs",
            what: vec![],
            rows: vec![
                "@@ -1,3 +1,3 @@",
                " context",
                "--- old note",
                "+++ new note",
                "\\ No newline at end of file"
            ],
            added: 1,
            removed: 1,
        }
    );
    assert_eq!(found[1].path, "new.sh");
    assert_eq!(found[1].what, [What::New(Some("100755"))]);
    assert_eq!((found[1].added, found[1].removed), (1, 0));
    assert_eq!(found[2].path, "moved");
    assert_eq!(found[2].what, [What::RenamedFrom("old")]);
    assert!(found[2].rows.is_empty());
    assert_eq!(found[3].path, "gone");
    assert_eq!(found[3].what, [What::Deleted(None)]);
    assert_eq!(found[3].rows, ["Binary files a/gone and /dev/null differ"]);
    // A change of mode alone is read as git writes it.
    assert_eq!(found[4].path, "tool");
    assert_eq!(found[4].rows, ["old mode 100644", "new mode 100755"]);
    assert_eq!(found.len(), 5);
}

#[test]
fn a_patch_without_files_and_what_precedes_them_show_as_written() {
    assert_eq!(files("+good\n-bad\n")[0].rows, ["+good", "-bad"]);
    let found = files("secrets withheld: .env\ndiff --git a/a b/a\n+x\n");
    assert_eq!(found[0].path, "");
    assert_eq!(found[0].rows, ["secrets withheld: .env"]);
    assert_eq!((found[1].path, found[1].added), ("a", 1));
    assert!(files("").is_empty());
}
