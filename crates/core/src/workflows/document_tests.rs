use super::document::*;

#[test]
fn an_agents_words_are_prose_unless_they_are_a_file_data_or_a_diff() {
    for (name, body) in [
        ("research/api.md", "plain words"),
        ("design · NOTES.MARKDOWN", "plain words"),
        (":section0", "## Changes"),
        ("plan", "# Retry once\n\nText"),
        ("plan", "Change `client.cpp` only."),
        ("plan", "Draft text"),
        ("", "one line\nand another, 2 * 3 * 4"),
    ] {
        assert!(is_prose(name, body), "{name}: {body}");
    }
    for (name, body) in [
        // Another kind of file keeps its text, whatever it holds.
        ("prepare · setup.py", "# a comment\n- not a list"),
        ("diagrams/01-a.json", "{\"a\":\"`x`\"}"),
        ("write · main.rs", "fn main() {}"),
        // Data and a diff keep theirs too.
        ("publish", "{\"url\":\"https://example.com/**a**\"}"),
        ("plan", "[\"`a`\"]"),
        ("plan", "diff --git a/x b/x\n- gone\n+ here"),
        ("plan", "--- a/x\n+++ b/x\n- gone"),
    ] {
        assert!(!is_prose(name, body), "{name}: {body}");
    }
}

#[test]
fn a_document_keeps_no_control_or_bidi_character_however_it_is_written() {
    let markdown_literal = |source: &str| super::document::markdown_literal(source).unwrap();
    assert_eq!(markdown_literal("a\u{202e}b\u{1b}c\nd\te"), "a�b�c\nd\te");
    assert_eq!(
        markdown_literal("&#x202E; &#8238; &#X2066; &#27; &#13;"),
        "� � � � �"
    );
    // What stands for an ordinary character stays as written.
    for kept in ["&#65; &amp; &#x41; &#10; &#; &#x; & #5", "&#99999999;"] {
        assert_eq!(markdown_literal(kept), kept);
    }
    // HTML shows as written rather than hiding what it holds.
    let shown = markdown_literal("a <!-- hidden --> <img src=x>");
    assert!(!shown.contains('<') || shown.contains("\\<"), "{shown}");
    assert!(shown.contains("hidden"));
}

#[test]
fn a_text_too_long_to_read_is_not_prepared_for_the_renderer() {
    let long = "<a>".repeat(crate::workflows::nesting::MAX_BYTES / 3 + 1);
    assert_eq!(markdown_literal(&long), None);
}

#[test]
fn a_long_output_folds_at_a_line_and_says_how_much_is_left() {
    assert_eq!(head("short\ntext"), None);
    assert_eq!(head(&"x\n".repeat(HEAD_LINES)), None);
    let long = "x\n".repeat(HEAD_LINES + 3);
    let (shown, left) = head(&long).unwrap();
    assert_eq!(shown, "x\n".repeat(HEAD_LINES));
    assert_eq!(left, 3);
    // Long lines fold by size, and one huge line at a character.
    let wide = format!("{}\n", "é".repeat(1000)).repeat(12);
    let (shown, left) = head(&wide).unwrap();
    assert!(
        shown.len() <= HEAD_BYTES && shown.ends_with('\n'),
        "{}",
        shown.len()
    );
    assert_eq!(shown.lines().count() + left, 12);
    let one = "é".repeat(HEAD_BYTES);
    let (shown, left) = head(&one).unwrap();
    assert!(shown.len() <= HEAD_BYTES && !shown.is_empty());
    assert_eq!(left, 1);
}

#[test]
fn a_label_repeats_its_step_only_as_a_whole_word() {
    for (step, output) in [
        ("Plan", "plan"),
        ("Write the plan", "plan"),
        ("plan-approval", "plan.md"),
        ("Draft", "draft"),
    ] {
        assert!(repeats(step, output), "{step} {output}");
    }
    for (step, output) in [
        ("Check", "plan"),
        ("Planner", "plan"),
        ("Write the plan", "plan · notes.md"),
        ("", ""),
    ] {
        assert!(!repeats(step, output), "{step} {output}");
    }
}

#[test]
fn only_a_parsed_web_or_email_address_is_a_link() {
    for (target, url, host) in [
        (
            "https://example.com/a",
            "https://example.com/a",
            Some("example.com"),
        ),
        (
            "HTTP://Example.com",
            "http://example.com/",
            Some("example.com"),
        ),
        // The host is the one it goes to, not the one it looks like.
        (
            "https://github.com@evil.example/x",
            "https://github.com@evil.example/x",
            Some("evil.example"),
        ),
        ("mailto:team@example.com", "mailto:team@example.com", None),
    ] {
        let link = link(target).unwrap_or_else(|| panic!("{target}"));
        assert_eq!(
            (link.url.as_str(), link.host.as_deref()),
            (url, host),
            "{target}"
        );
    }
    for target in [
        "file:///Applications/Calculator.app",
        " File:///etc/hosts",
        "smb://host/share",
        "ssh://host",
        "x-apple.systempreferences:com.apple.preference",
        "javascript:alert(1)",
        "java\nscript:alert(1)",
        "vscode://file/x",
        "data:text/html,x",
        "docs/plan.md",
        "/etc/hosts",
        r"C:\Windows",
        "//example.com/x",
        "#section",
        "http://",
        "",
    ] {
        assert_eq!(link(target), None, "{target}");
    }
}

#[test]
fn a_look_alike_host_shows_as_what_it_is() {
    let link = link("https://g\u{456}thub.com/").unwrap();
    assert!(link.host.unwrap().starts_with("xn--"), "{}", link.url);
}

#[test]
fn an_empty_value_holds_nothing() {
    for body in [
        "",
        " \n\t",
        "{}",
        " { } \n",
        "[]",
        "null",
        r#"{"files":{}}"#,
        r#"{"files":[]}"#,
    ] {
        assert!(holds_nothing(body), "{body:?}");
    }
    for body in [
        "0",
        "false",
        "words",
        "{",
        r#"{"a":{}}"#,
        "[[]]",
        r#"{"files":{"a.md":""}}"#,
        r#"{"files":{},"summary":"done"}"#,
    ] {
        assert!(!holds_nothing(body), "{body:?}");
    }
}

#[test]
fn a_result_is_named_in_words() {
    for (output, name) in [
        ("additional", "Additional"),
        ("diagram-second-pass", "Diagram second pass"),
        ("architecture.md", "Architecture"),
        ("research/rename-it.md", "Research · rename it"),
        ("prepare · setup.py", "Prepare · setup.py"),
        ("design · NOTES.md", "Design · NOTES"),
        ("diagrams/01-a.json", "diagrams/01-a.json"),
    ] {
        assert_eq!(result_name(output), name);
    }
}

#[test]
fn a_files_header_is_not_part_of_what_is_read() {
    let body = "---\ntitle: Add it\nbase: main\ndraft: false\n---\n\n## Summary\nWords";
    assert_eq!(without_header(body), "## Summary\nWords");
    for whole in [
        "## Summary",
        // A rule and text, not a header.
        "---\nSome words\n---\nmore",
        "---\ntitle: never closed\n",
        "Text\n\n---\na: b\n---\n",
    ] {
        assert_eq!(without_header(whole), whole);
    }
}
