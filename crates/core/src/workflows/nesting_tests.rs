use super::nesting::{MAX_BYTES, MAX_NESTING, nests_too_deep};

/// Each way the parser recurses, `levels` deep.
fn nested(levels: usize) -> Vec<(&'static str, String)> {
    let times = |part: &str| part.repeat(levels);
    let around = |open: &str, close: &str| format!("{}x{}", times(open), times(close));
    vec![
        ("quotes", format!("{} x", times(">"))),
        ("spaced quotes", format!("{}x", times("> "))),
        ("bullets", format!("{}x", times("- "))),
        ("stars as bullets", format!("{}x", times("* "))),
        ("numbers", format!("{}x", times("1. "))),
        (
            "quotes and lists",
            format!("{}x", "> - ".repeat(levels.div_ceil(2))),
        ),
        ("footnotes", format!("{}x", times("[^a]: "))),
        (
            "indented lists",
            (0..levels)
                .map(|n| format!("{}- x\n", "  ".repeat(n)))
                .collect(),
        ),
        ("emphasis", around("*a ", " a*")),
        ("underscores", around("_a ", " a_")),
        ("strong", around("**a ", " a**")),
        ("strikes", around("~a ", " a~")),
        ("runs", around("**", "**")),
        ("images", around("![", "](u)")),
        (
            "emphasis in an image",
            format!("![{}x{}](u)", times("*a "), times(" a*")),
        ),
        (
            "emphasis in a formula",
            format!("${}x{}$", times("*a "), times(" a*")),
        ),
        ("html", format!("{}x", times("<div>"))),
        (
            "over lines",
            format!("{}x{}", times("*a\n"), times(" a*\n")),
        ),
        (
            "after a marker alone",
            format!("{}x{}", times("*a\n*\n"), times(" a*")),
        ),
        (
            "after an ordered line",
            format!("{}x{}", times("*a\n2. "), times(" a*")),
        ),
        (
            "after an indented item",
            format!("{}x{}", times("*a\n    - "), times(" a*")),
        ),
        (
            "closed in code",
            format!("{}x{}", times("*a `b*` "), times(" a*")),
        ),
        (
            "closed in a formula",
            format!("{}x{}", times("*a $b*$ "), times(" a*")),
        ),
        (
            "closed in an address",
            format!("{}x{}", times("*a [b](c*) "), times(" a*")),
        ),
    ]
}

#[test]
fn every_way_to_nest_is_measured() {
    for levels in [MAX_NESTING + 1, 2_000] {
        for (shape, text) in nested(levels) {
            assert!(nests_too_deep(&text), "{shape} {levels}");
        }
    }
    for (shape, text) in nested(15_000) {
        if ["quotes", "bullets", "numbers", "emphasis"].contains(&shape) {
            assert!(nests_too_deep(&text), "{shape} 15000");
        }
    }
}

#[test]
fn the_last_safe_level_is_still_markdown() {
    for shape in ["> ", "- "] {
        let text = |levels: usize| format!("{}x", shape.repeat(levels));
        assert!(!nests_too_deep(&text(MAX_NESTING)), "{shape}");
        assert!(nests_too_deep(&text(MAX_NESTING + 1)), "{shape}");
    }
}

/// Markup that only looks like a fence hides nothing after it.
#[test]
fn what_may_not_be_a_fence_hides_nothing() {
    let deep = format!("{} x", ">".repeat(2_000));
    for start in [
        "<div>\n```\n\n",
        "<!--\n\n```\n-->\n",
        "$$\n```\n$$\n",
        "- item\n  ```\n",
        " ```\ncode\n```\n",
        "  ~~~*\n\n~~~\n",
        "- x\n  ```\n```\ncode\n```\n",
        "``` a`b\n",
    ] {
        assert!(nests_too_deep(&format!("{start}{deep}")), "{start:?}");
    }
}

#[test]
fn ordinary_documents_are_markdown() {
    let code = format!(
        "```python\n{}```\n\n~~~\n{}\n~~~\n",
        "def f(**kwargs):\n    x = a[*b\n".repeat(200),
        ">".repeat(500),
    );
    for text in [
        "**bold** *italic* ~~gone~~ _also_ ".repeat(200),
        "- **Label**: `a*b` and `**/*.rs` in [docs](https://x.dev/a_b) (**see** *this*).\n"
            .repeat(200),
        "1. **`client.cpp`** keeps snake_case_names, a * b and 2 > 1.\n".repeat(200),
        "Costs $5 and $10; use Vec<T> -> Option<T> [1] [ ].\n".repeat(200),
        "> **Note:** quoted **strong**\n>\n".repeat(200),
        "## A **heading** with `code`\n".repeat(200),
        "| a | b |\n|---|---|\n".to_owned() + &"| **x** | `y` |\n".repeat(200),
        code,
        "- one\n  - two\n    - three\n      - four\n".repeat(100),
        "```\nfn a() {}\n```\n".to_owned() + &"\n        indented code\n".repeat(100),
    ] {
        assert!(!nests_too_deep(&text), "{}", &text[..text.len().min(80)]);
    }
}

/// Each once hid its closing mark from the scan, or ended a block the parser
/// kept open. Repeated, they build real depth.
const HIDDEN: &[(&str, &str, &str)] = &[
    ("html comment", "**a <!-- > b**. --> ", " c**"),
    ("link title", "**a [x](u \") b**. \") ", " c**"),
    ("escape after an address", "*a http://x.y/\\*b ", " c*"),
    ("no-break space closer", "*a\u{a0}* ", " c*"),
    ("no-break space line", "*a\n\u{a0}\n", " c*"),
    ("tab before a heading", "*a\n\t# b\n", " c*"),
];

#[test]
fn a_mark_the_parser_does_not_take_as_closing_hides_nothing() {
    for (what, open, close) in HIDDEN {
        let text = format!("{}x{}", open.repeat(200), close.repeat(200));
        assert!(nests_too_deep(&text), "{what}");
    }
}

/// Marks that the parser never puts one inside another.
#[test]
fn what_the_parser_does_not_nest_is_markdown() {
    let around =
        |open: &str, close: &str| format!("{}x{}", open.repeat(2_000), close.repeat(2_000));
    for (what, text) in [
        ("brackets", around("[", "]")),
        ("links", around("[", "](u)")),
        ("closed in brackets", around("*a [b*] ", " a*")),
        (
            "a run of stars",
            format!("{}x{}", "*".repeat(100), "*".repeat(100)),
        ),
        // Where the deep part is code or a formula to the parser.
        (
            "code after a definition",
            format!("[a]: /u \"\n```\n\"\n\n{} x", ">".repeat(2_000)),
        ),
        (
            "code after a comment in a list",
            format!("- <!--\n```\n-->\n\n{}x", "- ".repeat(2_000)),
        ),
        (
            "closed around a formula",
            format!("{}x{}", "**a $$`$$ b**. ` ".repeat(200), " c**".repeat(200)),
        ),
    ] {
        assert!(!nests_too_deep(&text), "{what}");
    }
}

/// Each once passed as shallow and ended the app.
#[test]
fn text_a_reading_of_the_marks_takes_for_shallow_is_measured() {
    let quotes = ">".repeat(3_000);
    let emphasis = format!("{}x{}", "*a ".repeat(2_000), " a*".repeat(2_000));
    for (what, text) in [
        ("a table", format!("|a|b|c|\n|-|-|-|\n|`|{emphasis}|`|\n")),
        (
            "a byte order mark",
            format!("\u{feff}$$\n```\n$$\n\n{quotes} x"),
        ),
        (
            "a number inside a paragraph",
            format!("{}x{}", "*a\n2. # y\n".repeat(2_000), " a*".repeat(2_000)),
        ),
        (
            "a list in a comment",
            format!("<!--\n- ```\n-->\n{}x", "1. ".repeat(2_000)),
        ),
        (
            "comments between list items",
            format!("+ <!-- a -->\n  - <!--\n-->\n{}x", "+ ".repeat(2_000)),
        ),
    ] {
        assert!(nests_too_deep(&text), "{what}");
    }
}

#[test]
fn a_text_over_the_size_limit_shows_as_written() {
    let text = "word ".repeat(MAX_BYTES / 5);
    assert!(text.len() <= MAX_BYTES && !nests_too_deep(&text));
    assert!(nests_too_deep(&format!("{text}word word")));
}

#[test]
fn a_text_the_parser_panics_on_counts_as_too_deep() {
    let text = format!("{}\n\n+ <!--\n2. ", "*a* ".repeat(40));
    assert!(nests_too_deep(&text));
}

#[test]
fn a_long_plan_is_markdown() {
    let step = "## Step: move the *reader*\n\n\
        1. Read `crates/core/src/lib.rs` and [the notes](https://x.dev/a_b).\n\
        2. Keep **every** call site:\n   - `open`\n   - ~~`close`~~\n\n\
        > Note: run the checks before and after.\n\n\
        | File | Change |\n|---|---|\n| `a.rs` | *new* |\n\n\
        ![diagram](docs/a_b.png) costs $5 and $10.\n\n\
        ```rust\nfn main() {}\n```\n\n";
    assert!(!nests_too_deep(&step.repeat(200)));
}
