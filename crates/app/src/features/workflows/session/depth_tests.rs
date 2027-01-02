//! How deep the conversations' own Markdown parser goes on the stack of the
//! worker the view parses on, one child process for each case: an overflow
//! ends the process. The child reads its case from its input.
use gpui_kit::base::text::editor_host::parse_markdown;
use std::io::{Read as _, Write as _};
use std::process::{Command, Stdio};
use std::sync::Arc;

/// GPUI uses the Windows thread pool. Test with the default MSVC reserve
/// of 1 MiB, even though the app requests 8 MiB. Keep the smaller dispatch
/// worker budget on Unix.
const WORKER: usize = if cfg!(windows) {
    1024 * 1024
} else {
    512 * 1024
};

/// Markdown `n` levels deep in each way it nests.
fn shape(kind: &str, n: usize) -> String {
    let times = |part: &str| part.repeat(n);
    let around = |open: &str, close: &str| format!("{}x{}", times(open), times(close));
    let pairs = |n: usize| format!("{}x{}", "*a ".repeat(n), " a*".repeat(n));
    // One item a line, each under the one before.
    let under = |mark: &str, width: usize| -> String {
        (0..n)
            .map(|at| format!("{}{mark}a\n", " ".repeat(at * width)))
            .collect()
    };
    let body = match kind {
        "quotes" => format!("{} x", times(">")),
        "bullets" => format!("{}x", times("- ")),
        "listed" => under("- ", 2),
        "numbered" => under("1. ", 3),
        "tasks" => under("- [x] ", 2),
        // The strong words are the last level.
        "items with text" => (1..n)
            .map(|at| {
                let indent = " ".repeat((at - 1) * 2);
                format!("{indent}- **a** `b`\n\n{indent}  c [d](e)\n\n")
            })
            .collect(),
        "emphasis" => pairs(n),
        "underscores" => around("_a ", " a_"),
        "strong" => around("**a ", " a**"),
        "strikes" => around("~~a ", " a~~"),
        "footnotes" => format!("x[^a]\n\n{}x", times("[^a]: ")),
        "math" => format!("${}$", pairs(n)),
        "table" => format!("|h|\n|-|\n|{}|", pairs(n)),
        "heading" => format!("## {}", pairs(n)),
        "quoted lists" => {
            let marks = (0..n).map(|at| if at % 2 == 0 { "> " } else { "- " });
            marks.collect::<String>() + "x"
        }
        "everything" => {
            let third = n / 3;
            format!(
                "{}{}{}",
                "> ".repeat(third),
                "- ".repeat(third),
                pairs(n - 2 * third)
            )
        }
        "quoted table" => {
            let quotes = "> ".repeat(n / 2);
            format!("{quotes}|h|\n{quotes}|-|\n{quotes}|{}|", pairs(n - n / 2))
        }
        _ => panic!("no shape {kind}"),
    };
    format!("# T\n\n{body}\n")
}

const KINDS: [&str; 17] = [
    "quotes",
    "bullets",
    "listed",
    "numbered",
    "tasks",
    "items with text",
    "emphasis",
    "underscores",
    "strong",
    "strikes",
    "footnotes",
    "math",
    "table",
    "heading",
    "quoted lists",
    "everything",
    "quoted table",
];

/// Which of `texts` overflow a stack of `stack` bytes when the view's parser
/// reads them. One child process goes through them until one ends it.
fn overflowing(texts: &[String], stack: usize) -> Vec<usize> {
    let child = module_path!().split_once("::").unwrap().1;
    let (mut from, mut over) = (0, vec![]);
    while from < texts.len() {
        let mut run = Command::new(std::env::current_exe().unwrap())
            .args([
                &format!("{child}::parse_in_a_child"),
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // No text here holds a NUL: the view is never given one.
        let input = format!("{stack}\0{}", texts[from..].join("\0"));
        let mut stdin = run.stdin.take().unwrap();
        let feed = std::thread::spawn(move || _ = stdin.write_all(input.as_bytes()));
        let run = run.wait_with_output().unwrap();
        feed.join().unwrap();
        let parsed = String::from_utf8_lossy(&run.stdout)
            .matches("parsed-one")
            .count();
        if run.status.success() {
            assert_eq!(parsed, texts.len() - from, "the child ran them all");
            break;
        }
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(said.contains("overflowed its stack"), "{said}");
        over.push(from + parsed);
        from += parsed + 1;
    }
    over
}

/// Whether `text` is parsed, and its tree dropped, on a worker's stack.
fn parses_on_a_worker(text: &str) -> bool {
    overflowing(&[text.to_owned()], WORKER).is_empty()
}

#[test]
#[ignore = "run by the tests here, in a process of its own"]
fn parse_in_a_child() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let Some((stack, texts)) = input.split_once('\0') else {
        return;
    };
    for text in texts.split('\0').map(str::to_owned) {
        std::thread::Builder::new()
            .stack_size(stack.parse().unwrap())
            .spawn(move || {
                let blocks = parse_markdown(&text, Arc::default()).unwrap();
                // The view keeps a copy and compares against it.
                let kept = blocks.clone();
                assert!(kept == blocks);
            })
            .unwrap()
            .join()
            .unwrap();
        println!("parsed-one");
    }
}

/// Prints, for each kind, the deepest text that fits and the first that does not.
#[test]
#[ignore = "a measurement, run by hand"]
fn measure_the_depth_each_kind_overflows_at() {
    for kind in KINDS {
        let survives = |depth| parses_on_a_worker(&shape(kind, depth));
        let (mut fits, mut over) = (1, 2);
        while over < 4096 && survives(over) {
            (fits, over) = (over, over * 2);
        }
        while over - fits > 1 {
            let middle = (fits + over) / 2;
            match survives(middle) {
                true => fits = middle,
                false => over = middle,
            }
        }
        println!("{kind}: deepest that fits {fits}, first that overflows {over}");
    }
}

use super::super::document::whole;
use super::*;
use gentle_core::workflows::document::{head, markdown_literal};
use gentle_core::workflows::nesting::MAX_NESTING;

/// Image shapes whose nesting is inside what an image holds.
fn imaged(n: usize) -> [String; 3] {
    let (open, close) = ("*a ".repeat(n), "*".repeat(n));
    [r"![\](  ", "![[a](x) ", "![`](` "]
        .map(|start| format!("# t\n\n{start}{open}x{close}][r]\n\n[r]: /u\n"))
}

#[test]
fn the_limit_keeps_a_threefold_margin_on_a_worker() {
    for kind in KINDS {
        let shown = markdown_literal(&shape(kind, MAX_NESTING));
        let shown = shown.unwrap_or_else(|| panic!("{kind} at the limit is a document"));
        assert!(parses_on_a_worker(&shown), "{kind}");
        assert!(
            parses_on_a_worker(&shape(kind, 3 * MAX_NESTING)),
            "{kind}: less than three times the limit fits"
        );
        assert_eq!(
            markdown_literal(&shape(kind, MAX_NESTING + 1)),
            None,
            "{kind}"
        );
    }
}

#[test]
fn what_an_image_holds_never_overflows_the_view() {
    for levels in [1_000, 3_900] {
        for (n, text) in imaged(levels).iter().enumerate() {
            if let Some(shown) = markdown_literal(text) {
                assert!(parses_on_a_worker(&shown), "{n} {levels}");
            }
        }
    }
}

/// The deepest document of each kind is laid out on a stack the size of the
/// main thread's.
#[test]
fn every_kind_at_the_limit_lays_out_on_the_main_threads_stack() {
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(|| {
            let mut cx = TestAppContext::single();
            let service = serve(gate());
            let (_, cx) = open(&mut cx);
            for (n, kind) in KINDS.into_iter().enumerate() {
                service.borrow_mut().run = edit(gate(), |run| {
                    run["seq"] = json!(n + 4);
                    run["artifacts"] = json!({"plan":shape(kind, MAX_NESTING)});
                });
                settle(cx);
                assert!(cx.debug_bounds("output-doc-plan").is_some(), "{kind}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The rest of a long text is read with what its start defines, or it could
/// nest where the whole never did.
#[gpui_kit::test]
fn showing_all_of_a_long_text_reads_it_whole(cx: &mut TestAppContext) {
    let long = format!(
        "[r]: /u\n\n# T\n\n{}{}",
        "[*a ][r]\n".repeat(1_500),
        "[ a*][r]\n".repeat(1_500)
    );
    let service = serve(edit(gate(), |run| {
        run["artifacts"] = json!({"plan":long});
    }));
    let (_, cx) = open(cx);
    shown(cx, &["output-doc-plan"]);
    click(cx, "output-more-plan");
    shown(cx, &["output-doc-plan"]);
    assert!(sent(&service).is_empty());
}

const OPEN: &[&str] = &[
    "> ",
    ">",
    "- ",
    "* ",
    "+ ",
    "1. ",
    "[^a]: ",
    "  ",
    "    ",
    "*a ",
    "_a ",
    "**a ",
    "*",
    "_",
    "~~a ",
    "~a ",
    "[",
    "![",
    "*(",
    "<a>",
    "<b>",
    "<!--",
    "<div>",
    "$",
    "`",
    "\\",
    "# ",
    "|",
    "www.a.com ",
    "[a ",
    "[^*",
    "![a](",
    "[*a ][r]\n",
];
const CLOSE: &[&str] = &[
    " a*",
    " a_",
    " a**",
    "*",
    "_",
    " a~~",
    " a~",
    "](x)",
    "]",
    "][r]",
    ")*",
    "</a>",
    "-->",
    "</div>",
    "$",
    "`",
    "|",
    "",
    "[ a*][r]\n",
];
const PRE: &[&str] = &[
    "",
    "",
    "# t\n\n",
    "\u{feff}",
    "p\n2. # y ",
    "|a|b|c|\n|-|-|-|\n|`|",
    "|a|\n|-|\n|",
    "![",
    "![[a](x) ",
    "![\\](  ",
    "![`](` ",
    "![$](a)$ ",
    "[^1]\n\n[^1]: ",
    "$$\n```\n$$\n\n",
    "```\n```\n",
    "<!--\n",
    "<div>\n\n",
    "$a ",
    "- - ",
    "> <!--\n> ",
    "[r]: /u\n\n",
];
const MID: &[&str] = &[
    "x", " x ", "\n", "\n\n", "](x)", "](y)", "[a](x)", "$", "`", "](", "-->", "\n> ", "\n  ",
];
const SUF: &[&str] = &[
    "",
    "",
    "][r]\n\n[r]: /u\n",
    "](y)",
    "|`|\n",
    "|\n",
    "]\n\n[a]: /u\n",
    "$",
    "\n\n```",
    "\n[r]: /u",
];

/// A text of repeated openings and closings, from the verifier's search.
fn random(next: &mut impl FnMut(usize) -> usize) -> String {
    let unit = |next: &mut dyn FnMut(usize) -> usize, set: &[&str]| {
        (0..1 + next(3))
            .map(|_| set[next(set.len())])
            .collect::<String>()
    };
    // Around the limit as often as far past it.
    let times = match next(4) {
        0 | 1 => 2 + next(40),
        2 => 66 + next(140),
        _ => 400 + next(3_500),
    };
    let open = unit(next, OPEN);
    let close = if next(3) == 0 {
        String::new()
    } else {
        unit(next, CLOSE)
    };
    let second = if next(3) == 0 {
        unit(next, OPEN)
    } else {
        String::new()
    };
    let (start, middle, end) = (
        PRE[next(PRE.len())],
        MID[next(MID.len())],
        SUF[next(SUF.len())],
    );
    if next(5) == 0 {
        // One opening a line, each further in.
        let item = ["- ", "1. ", "> ", "* "][next(4)];
        let mut text = start.to_owned();
        for n in 0..times.min(150) {
            if item == "> " {
                text += &">".repeat(n + 1);
                text.push(' ');
            } else {
                text += &" ".repeat(n * item.len());
                text += item;
            }
            text += &open;
            text.push('\n');
        }
        text + end
    } else {
        format!(
            "{start}{second}{}{middle}{}{end}",
            open.repeat(times),
            close.repeat(times)
        )
    }
}

#[test]
#[ignore = "a random search, run by hand"]
fn random_documents_the_view_is_given_never_overflow_a_worker() {
    let (mut cases, mut accepted, mut given) = (0, 0, vec![]);
    let mut slowest = std::time::Duration::ZERO;
    for seed in 1u64..=4 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        for _ in 0..1_500 {
            let text = random(&mut next);
            if text.len() > 64_000 {
                continue;
            }
            cases += 1;
            let at = std::time::Instant::now();
            let shown = markdown_literal(&text);
            slowest = slowest.max(at.elapsed());
            let Some(shown) = shown else {
                continue;
            };
            accepted += 1;
            // Exactly what the view gets: all of it, and the folded start.
            given.push(whole(&shown).to_string());
            if let Some((head, _)) = head(&shown) {
                given.push(whole(head).to_string());
            }
        }
    }
    let images = given
        .iter()
        .filter(|text| text.contains("!\\[") || text.contains("\\!\\["))
        .count();
    let worker = overflowing(&given, WORKER);
    let third = overflowing(&given, WORKER / 3);
    println!(
        "cases={cases} accepted={accepted} parsed={} with_written_images={images} \
         overflow_at_{}KiB={} overflow_at_{}KiB={} slowest={slowest:?}",
        given.len(),
        WORKER / 1024,
        worker.len(),
        WORKER / 3 / 1024,
        third.len()
    );
    for &n in worker.iter().chain(&third).take(5) {
        println!("{:?}", &given[n][..given[n].len().min(300)]);
    }
    assert!(worker.is_empty());
}
