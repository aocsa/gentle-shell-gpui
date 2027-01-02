use super::document::{markdown_literal, markdown_ready};
use super::nesting::{MAX_BYTES, MAX_NESTING, Ready, nests_too_deep, within};
use std::time::{Duration, Instant};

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
fn what_the_parser_does_not_nest_is_prose() {
    let around =
        |open: &str, close: &str| format!("{}x{}", open.repeat(2_000), close.repeat(2_000));
    for (what, text) in [
        ("brackets", around("[", "]")),
        ("links", around("[", "](u)")),
        ("closed in brackets", around("*a [b*] ", " a*")),
        (
            "a run of stars",
            format!("{}x{}", "*".repeat(40), "*".repeat(40)),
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
fn a_long_plan_is_prose() {
    let step = "## Step: move the *reader*\n\n\
        1. Read `crates/core/src/lib.rs` and [the notes](https://x.dev/a_b).\n\
        2. Keep **every** call site:\n   - `open`\n   - ~~`close`~~\n\n\
        > Note: run the checks before and after.\n\n\
        | File | Change |\n|---|---|\n| `a.rs` | *new* |\n\n\
        ![diagram](docs/a_b.png) costs $5 and $10.\n\n\
        ```rust\nfn main() {}\n```\n\n";
    assert!(markdown_literal(&step.repeat(200)).is_some());
}

/// Each of these once ended the app.
#[test]
fn the_texts_that_ended_the_app_show_as_written() {
    let emphasis = format!("{}x{}", "*a ".repeat(2_000), " a*".repeat(2_000));
    for text in [
        format!("|a|b|c|\n|-|-|-|\n|`|{emphasis}|`|\n"),
        format!("\u{feff}$$\n```\n$$\n\n{} x", ">".repeat(3_000)),
        format!("{}x{}", "*a\n2. # y\n".repeat(2_000), " a*".repeat(2_000)),
    ] {
        assert_eq!(markdown_literal(&text), None, "{}", &text[..40]);
    }
}

/// The text of an image, however it nests, is written over: nothing of it is
/// left to recurse on.
#[test]
fn what_an_image_holds_is_text() {
    for levels in [1_000, 3_900] {
        let (open, close) = ("*a ".repeat(levels), "*".repeat(levels));
        for start in [r"![\](  ", "![[a](x) ", "![`](` "] {
            let text = format!("# t\n\n{start}{open}x{close}][r]\n\n[r]: /u\n");
            if let Some(shown) = markdown_literal(&text) {
                assert!(!nests_too_deep(&shown), "{start} {levels}");
            }
        }
    }
}

#[test]
fn an_image_reads_as_it_was_written() {
    for (written, read) in [
        (
            "See ![a diagram](docs/a.png) here.",
            "See ![a diagram](docs/a.png) here.",
        ),
        ("![one][r]\n\n[r]: /u.png", "![one][r]"),
        ("![two][]\n\n[two]: /u.png", "![two][]"),
        ("![three]\n\n[three]: /u.png", "![three]"),
        ("[![badge](b.png)](https://x.dev)", "![badge](b.png)"),
        ("$ ![in a formula](f.png) $", "$ ![in a formula](f.png) $"),
        ("![<b>](u)", "![<b>](u)"),
        ("> ![over\n> two lines](u)", "![over\ntwo lines](u)"),
        (
            "![a `code` *word*](https://x.dev/a_b)",
            "![a `code` *word*](https://x.dev/a_b)",
        ),
    ] {
        let shown = markdown_literal(written).unwrap_or_else(|| panic!("{written}"));
        let root = markdown::to_mdast(&shown, &markdown::ParseOptions::gfm()).unwrap();
        let first = root.children().and_then(|c| c.first()).unwrap();
        assert_eq!(first.to_string(), read, "{shown}");
        assert!(!format!("{root:?}").contains("Image"), "{shown}");
    }
}

#[test]
fn code_that_looks_like_an_image_is_kept_exactly() {
    for code in [
        "`![a](b)` and ``![c][d]``",
        "```md\n![a](b)\n```\n",
        "~~~\n![a](b)\n~~~\n",
        "Text:\n\n    ![a](b)\n",
        "$$\n![a](b)\n$$\n",
    ] {
        assert_eq!(markdown_literal(code).as_deref(), Some(code), "{code}");
    }
}

#[test]
fn a_long_ordinary_plan_with_images_and_tags_is_a_document() {
    let step = "## Step: move the *reader*\n\n\
        1. Read `src/lib.rs` and [the notes](https://x.dev/a_b).\n\
        2. Keep **every** call site:\n   - `open`\n   - ~~`close`~~\n\n\
        > Note: run the checks before and after.\n\n\
        | File | Change |\n|---|---|\n| `a.rs` | *new* |\n\n\
        ![diagram](docs/a_b.png) costs $5 and $10, a <tag> too.\n\n\
        ```rust\nfn main() {}\n```\n\n";
    let plan = step.repeat(200 * 1024 / step.len());
    assert!(plan.len() > 190 * 1024);
    // The tests beside this one can keep it waiting.
    let ready = loop {
        match markdown_ready(&plan) {
            Ready::NotYet => std::thread::sleep(Duration::from_millis(50)),
            ready => break ready,
        }
    };
    assert!(matches!(ready, Ready::Text(_)));
}

/// On a busy computer an ordinary text can take longer than a person should
/// wait. Nobody waits for it twice, and it is a document once it is read.
#[test]
fn a_text_read_late_is_a_document_when_asked_again() {
    fn late(text: String) -> Option<String> {
        std::thread::sleep(Duration::from_millis(400));
        Some(text)
    }
    let ask = || {
        let (patience, give_up) = (Duration::from_millis(50), Duration::from_secs(60));
        within("read late".into(), late, patience, give_up)
    };
    assert_eq!(ask(), Ready::NotYet);
    let again = Instant::now();
    assert_eq!(ask(), Ready::NotYet);
    assert!(again.elapsed() < Duration::from_millis(40));
    let until = Instant::now() + Duration::from_secs(20);
    let ready = loop {
        match ask() {
            Ready::NotYet if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(20));
            }
            ready => break ready,
        }
    };
    assert_eq!(ready, Ready::Text("read late".into()));
}

#[test]
fn a_text_never_read_in_time_is_given_up_for_good() {
    fn stuck(text: String) -> Option<String> {
        std::thread::sleep(Duration::from_secs(3));
        Some(text)
    }
    let ask = || {
        let short = Duration::from_millis(50);
        within("never read".into(), stuck, short, short)
    };
    assert_eq!(ask(), Ready::AsWritten);
    let again = Instant::now();
    assert_eq!(ask(), Ready::AsWritten);
    assert!(again.elapsed() < Duration::from_millis(40));
}

/// A text that takes longer than a document may is given up once: it is not
/// read again, nor while that reading is still going on.
#[test]
fn a_text_that_takes_too_long_is_given_up_once() {
    let slow = format!("slow {}x{}", "*a ".repeat(15_000), " a*".repeat(15_000));
    let asked = std::time::Instant::now();
    let both: Vec<_> = std::thread::scope(|scope| {
        let ask = || markdown_literal(&slow);
        [scope.spawn(ask), scope.spawn(ask)]
            .into_iter()
            .map(|asked| asked.join().unwrap())
            .collect()
    });
    assert_eq!(both, [None, None]);
    let first = asked.elapsed();
    assert!(first < std::time::Duration::from_millis(1_500), "{first:?}");
    let again = std::time::Instant::now();
    for _ in 0..50 {
        assert_eq!(markdown_literal(&slow), None);
    }
    // Read again, each would take the whole limit: fifty, far past this.
    let again = again.elapsed();
    assert!(again < std::time::Duration::from_secs(5), "{again:?}");
}

#[test]
fn a_text_the_parser_panics_on_is_not_a_document() {
    let text = format!("{}\n\n+ <!--\n2. ", "*a* ".repeat(40));
    assert_eq!(markdown_literal(&text), None);
}
