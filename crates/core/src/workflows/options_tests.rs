use super::options::{Offer, asked};

fn offer(text: &str, recommended: bool) -> Offer {
    Offer {
        text: text.into(),
        recommended,
    }
}

#[test]
fn options_inside_a_sentence_are_listed_after_the_question() {
    let found = asked(
        "How should the reader handle old files? (a) Read both formats for one release \
         (recommended); (b) migrate them on start; (c) ignore them.",
    )
    .unwrap();
    assert_eq!(found.question, "How should the reader handle old files?");
    assert_eq!(
        found.options,
        [
            offer("Read both formats for one release", true),
            offer("migrate them on start", false),
            offer("ignore them", false),
        ]
    );
}

#[test]
fn options_that_start_lines_are_listed() {
    let found = asked(
        "Which store?\n\na) SQLite, one file,\n   kept beside the runs\nb) flat files — recommended\n",
    )
    .unwrap();
    assert_eq!(found.question, "Which store?");
    assert_eq!(
        found.options,
        [
            offer("SQLite, one file,\n   kept beside the runs", false),
            offer("flat files", true),
        ]
    );
}

#[test]
fn conjunctions_marks_and_parentheses_stay_where_they_belong() {
    let found = asked(
        "Pick one: (a) keep it (the old (v1) reader, see (b) below), or (b) drop it (Recommended).",
    )
    .unwrap();
    assert_eq!(found.question, "Pick one:");
    assert_eq!(
        found.options,
        [
            offer("keep it (the old (v1) reader, see (b) below)", false),
            offer("drop it", true),
        ]
    );
    let spanish = asked("¿Cuál? (a) la primera (recomendada); o (b) la segunda; o").unwrap();
    assert_eq!(spanish.options[0], offer("la primera", true));
    assert_eq!(spanish.options[1], offer("la segunda", false));
    // A reason stays with its option; being said not to be is no recommendation.
    let why =
        asked("Which? (a) x (recommended because it is small); (b) y, not recommended").unwrap();
    assert_eq!(
        why.options[0],
        offer("x (recommended because it is small)", true)
    );
    assert_eq!(why.options[1], offer("y, not recommended", false));
}

#[test]
fn code_is_not_read_for_options() {
    let found = asked("What does `f (a) (b) x` return? (a) `g (c) y`; (b) nothing").unwrap();
    assert_eq!(found.question, "What does `f (a) (b) x` return?");
    assert_eq!(found.options[0], offer("`g (c) y`", false));
    let fenced = "Which?\n```\na) not one\n```\na) this\nb) that";
    assert_eq!(asked(fenced).unwrap().options.len(), 2);
}

#[test]
fn anything_ambiguous_is_left_as_written() {
    for text in [
        // A question without options.
        "Which formats should the reader accept?",
        "",
        // A single one, or not starting at a.
        "Keep it? (a) yes",
        "Keep it? (b) yes; (c) no",
        // Out of order, repeated or skipping one.
        "Which? (b) second; (a) first",
        "Which? (a) x; (b) y; (a) z",
        "Which? (a) x; (c) z",
        "Which? (a) x; (b) y; (d) z",
        // A mention of options, not the options.
        "Should we take (a) or (b)?",
        "Is it (a) or the other one, (b)?",
        // Nothing asks before them.
        "(a) x; (b) y",
        "a) x\nb) y",
        // Text goes on under the last one, or options have sentences of
        // their own: where the last one ends is not certain.
        "Which?\na) x\nb) y\n\nAnd why?",
        "Which? (a) Keep it. It is small; (b) drop it. Old files break.",
        "Which? (a) x; (b) y\n\nThanks.",
        // Both forms together, or unclosed parentheses.
        "Which? (a) x\nb) y",
        "Which (of these? (a) x; (b) y",
        // Only calls, inside code or not.
        "Why does `(a) x (b) y` fail?",
        "Call f(a) then g(b)?",
    ] {
        assert_eq!(asked(text), None, "{text:?}");
    }
}

#[test]
fn an_enumeration_inside_a_sentence_is_not_a_choice() {
    for text in [
        "Should the cache, given (a) memory limits and (b) restart cost, persist to disk?",
        "Do you want me to (a) add the flag and (b) update the docs?",
    ] {
        assert_eq!(asked(text), None, "{text:?}");
    }
    // Options follow what was asked: after a stop, or on a line of their own.
    for before in [
        "Which store?",
        "Pick one:",
        "Pick one.",
        "**Which?**",
        "Stores\n",
    ] {
        let text = format!("{before} (a) SQLite; (b) flat files");
        assert_eq!(asked(&text).map(|a| a.options.len()), Some(2), "{text:?}");
    }
}

/// What follows the question mark is about the whole question.
#[test]
fn a_remark_after_the_options_goes_with_the_question() {
    let found = asked(
        "When should it run: (a) on every write, (b) only past a limit, or (c) when called? \
         The repository has no scheduler.",
    )
    .unwrap();
    assert_eq!(
        found.question,
        "When should it run:\n\nThe repository has no scheduler."
    );
    assert_eq!(
        found.options,
        [
            offer("on every write", false),
            offer("only past a limit", false),
            offer("when called", false),
        ]
    );
}

#[test]
fn an_option_recommended_against_has_no_mark() {
    let found =
        asked("Which? (a) SQLite (recommended against); (b) flat files (recommended)").unwrap();
    assert_eq!(
        found.options,
        [
            offer("SQLite (recommended against)", false),
            offer("flat files", true),
        ]
    );
}

/// How the planner really asks: a remark after the last option.
#[test]
fn a_sentence_after_the_last_option_goes_with_the_question() {
    let found = asked(
        "How should each block be labelled? (a) A header line `file PATH` (recommended); (b) \
         `==> PATH <==` headers in the style of `head`; (c) another layout, please give an \
         example. A single-file run stays exactly as it is today.",
    )
    .unwrap();
    assert_eq!(
        found.question,
        "How should each block be labelled?\n\nA single-file run stays exactly as it is today."
    );
    assert_eq!(
        found.options,
        [
            offer("A header line `file PATH`", true),
            offer("`==> PATH <==` headers in the style of `head`", false),
            offer("another layout, please give an example", false),
        ]
    );
    // An abbreviation ends nothing.
    let found = asked("Which? (a) files; (b) a server, e.g. Postgres").unwrap();
    assert_eq!(found.options[1], offer("a server, e.g. Postgres", false));
    let found = asked("Which? (a) x; (b) y. I would take (a) here.").unwrap();
    assert_eq!(found.question, "Which?\n\nI would take (a) here.");
    assert_eq!(found.options, [offer("x", false), offer("y", false)]);
}

#[test]
fn an_option_may_name_another_one() {
    let found = asked(
        "What shape should it have? (a) One object: {\"files\": [{\"file\": \"a.txt\"}]} \
         (recommended); (b) a flat object for a single file and the shape in (a) for several; \
         (c) one object per line.",
    )
    .unwrap();
    assert_eq!(found.question, "What shape should it have?");
    assert_eq!(
        found.options,
        [
            offer("One object: {\"files\": [{\"file\": \"a.txt\"}]}", true),
            offer(
                "a flat object for a single file and the shape in (a) for several",
                false
            ),
            offer("one object per line", false),
        ]
    );
}
