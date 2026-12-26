use super::nesting::{MAX_NESTING, nests_too_deep};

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
        ("runs", around("*", "*")),
        ("brackets", around("[", "]")),
        ("links", around("[", "](u)")),
        ("images", around("![", "](u)")),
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
        (
            "closed in brackets",
            format!("{}x{}", times("*a [b*] "), times(" a*")),
        ),
    ]
}

#[test]
fn every_way_to_nest_is_measured() {
    for levels in [MAX_NESTING + 1, 2_000, 15_000] {
        for (shape, text) in nested(levels) {
            assert!(nests_too_deep(&text), "{shape} {levels}");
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
        "[a]: /u \"\n```\n\"\n\n",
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
    ("formula", "**a $$`$$ b**. ` ", " c**"),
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
