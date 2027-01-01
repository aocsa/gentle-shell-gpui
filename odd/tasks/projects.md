# Projects: an orchestrator that runs threads
Branch `feat/projects` from `main` edca178c · reference: pi-roam-projects v0.9.1 (`2cbbdaa`) on Pi Roam 1.12.0
Validation: A/B tests against the original decide completeness. One review, at the end.

## Specs
S1. "We want to replicate this feature into gentle-shell-gpui project in a new branch in my fork."
S2. "Review how Pi-roam works and how pi-roam-projects pluging works then create a plan to replicate this project featue  into  gentle-shell-gpui." · "create a plan in a html document"
S3. "To validate the features completeness,   we want you to install pi-roam configure the project plugin then run A/B test with different cases so that we are sure that i'ts feature complete"
S4. "only do one final review at the end. our main validation process will be by running A/B tests."
S5. The feature to match: "projects with an orchestrator that splits work into threads" · https://github.com/benvinegar/pi-roam-projects
S6. "work everyting you can do without asking me permissions, plan more complex A/B test so we can be sure this new feature is complete and conver not only simple cases but also complex cases"
S7. "what we should do to validate the A/B tests is the success rate and queality of the resutls"
S8. Real case R6, side A and B, the person's message word for word:

> we want to create a LRU in c++ and compare with bloom implementation.
> Use https://blood-lang.org/
> For c++ use: https://rysana.com/ftlc
> Compare benchmark
> Plan first and then use multiple threads

And how it is run: "make sure if we got multiple choise options you can choose and continue, make sure the choosen option works".
"bloom" is there on purpose: "so that we can get a multiple chooice options so that we can test that it can work". The card to expect (the person's picture): "By “bloom implementation,” did you mean a second LRU written in Blood, or a Bloom filter written in Blood? …" with "C++ LRU vs. Blood LRU", "C++ LRU vs. Blood Bloom filter", "Two LRUs, plus a separate Bloom filter experiment", a field "Or write your own answer", and Decline and Submit.

## Tasks
Plan with slices, rules, limits and A/B cases: `docs/projects-plan.html`. Source of truth for behaviour: the plugin at `2cbbdaa`.
T1 · S2 · map Pi Roam, the plugin and GPUI · explorers · done
T2 · S3 · isolated Pi Roam 1.12.0 with the plugin installed and pinned · parent · done
T3 · S2 · plan as an HTML document · parent · done
T4 · S1,S5 · slice 1, rules: `crates/core/src/projects/`, pure functions checked with the plugin's own test tables · worker · done · 92 tests, 50 of 51 differential inputs byte-identical (the other is our product name)
T5 · S1,S5 · slice 2, engine in `gentle-shell-server`: saved projects, threads, reports once, restart · worker · done · 16 end-to-end tests, one with the real gentle-shell
T6 · S1,S5 · slice 3, agent tools, role prompt, news · extension done (35 tests, 4 in the real Pi); its server half done with T5
T7 · S1,S5 · slice 4, worktrees, and work going on after a crash · worker · done
T8 · S1,S5 · slice 5, sidebar section and Threads tab · worker · done, polish goes with T9
T9 · S1,S5 · slice 6, Context tab, custom views, and the Machines tab of T11 · worker · done, polish from comparing screens follows
T10 · S1,S5 · slice 7, pull requests · worker, with T7 · done
T11 · S1,S5 · slice 8, machines: contract in docs/projects.md, "Other machines" · worker · server side done, the tab comes with T9
T12 · S3,S4,S6 · A/B harness: one scripted model for both sides, same actions, compared traces, screenshots · worker · in progress: all cases run on the original, side B being built
T12b · S3,S5 · gaps of the first run of both sides: questions that end the turn (`project_ask`), two threads of one name and messages to a resolved one, failure words, limits · worker · engine done, question cards come with T9
T13 · S3,S4,S6 · run all 56 cases (A to F, and the complex ones in G), close every gap, report in `docs/projects-ab.html` · pending
T14 · S4 · the one final review. Native review needs the human's own consent: leave it ready if they are asleep · pending

## Log
L1. "review this project which replicates a claude code project feature using Pi Roam. This project is a Pi Roam plugin: projects with an orchestrator that splits work into threads https://github.com/benvinegar/pi-roam-projects We want to replicate this feature into gentle-shell-gpui project in a new branch in my fork. Review how Pi-roam works and how pi-roam-projects pluging works then create a plan to replicate this project featue  into  gentle-shell-gpui. To validate the features completeness,   we want you to install pi-roam configure the project plugin then run A/B test with different cases so that we are sure that i'ts feature complete"
L2. "create a plan in a html document"
L3. "only do one final review at the end. our main validation process will be by running A/B tests. To validate the features completeness, we want you to install pi-roam configure the project plugin then run A/B test with different cases so that we are sure that i'ts feature complete"
L4. Reference set up under /tmp/roam: Node 26.15.1, Pi Roam 1.12.0, Chromium 161. The original's own non-browser tests: 101 of 101 pass.
L5. Browser tests of the original: 22 of 25 pass, 3 skipped (they need SSH to a second machine).
L6. Design: the engine lives in the server, threads are full sessions, tools come from one Pi extension that the server answers over stdio. A server refuses launch options from another machine (`CHOOSES_START`); we keep that rule, so each server carries the Projects tools itself.
L7. Pi Roam states no licence: run it, copy nothing from it. The plugin is MIT: its agent wording and test tables may be ported with credit.
L8. "go ahead and continue working once the A/B test is done, report me the results" · Implementation of every slice is authorised. Report after the A/B run.
L9. Plan page served read-only for the user: `systemctl --user stop projects-plan` stops it.
L10. "i'm going to go to sleep so work everyting you can do without asking me permissions, plan more complex A/B test so we can be sure this new feature is complete and conver not only simple cases but also complex cases" · 18 cases added (G1 to G18). Not done without the user: pushing, real-model runs, review consent.
L11. Contract between engine, agents and app: `docs/projects.md`. Extension and harness workers started beside slice 1.
L12. `check` may change a call's arguments, so that a thread with a worktree really works in it; once it has, calls are refused while the engine can't answer.
L13. For the pull request: CI (`.github/workflows/ci.yml`, line 97) lists each extension test by name. `projects.test.mjs` has to be added there, which needs a Code Owner's review.
L14. Failing before any change of ours, and still: 5 `profiles::*` tests of the server, 33 `engine::*` tests of pi-rpc (`--test agents`).
L15. After a crash the original goes on with a run; the first engine reported it failed. The contract now says to go on (docs/projects.md, "Runs and reports").
L16. `engines::one_that_comes_back_and_refuses_the_mode_does_not_go_on` failed once in four full runs of the server suite and never alone (6 runs). Not a project session; taken as intermittent, watch it.
L17. The app's 8 failing tests (5 `terminal::links`, 1 `terminal::pane_tests`, 2 `workflows::session::guided_tests::side`) fail on untouched `main` too, checked name by name on a copy.
L18. `8ff88f45` (app) uses message types committed later with machines: check that each commit builds before the review, and reorder if not.
L19. First run of both sides, through the protocol: in 76 of 105 entries both sides passed their own checks, 29 had gaps. (First written here as "76 match", which was wrong: see L23.) The real one: the original's `ask` ends the thread's turn; ours waited inside Gentle Shell's `ask_user_question`. Changed to `project_ask` (docs/projects.md, "Questions").
L20. `projects::live_…hears_both` failed now and then: 10 s for the real gentle-shell to start, which takes 7 to 13 s. The test now gives it 60 s. Three full runs clean under load.
L21. Engine gaps closed: start order of several threads (calls of one agent ran in parallel), saved questions, a person's queued words as runs of their own, `model_error`, "Projects" as sender, the orchestrator's permission mode for its threads. Core's limits were right.
L22. Two sentences taken from Pi Roam itself were replaced by ours ("A person stopped this thread.", "Your question is settled: "); the harness evens them out by a named rule.
L23. Correction: the harness's "first look" means that both sides passed their own checks, not that their traces are the same. Second run (out-round5): 13 entries fail a check, 68 differ in what the engine shows, 24 differ only in what needs the window (unread dot, chat lines), none is the same throughout. Only entries without an unaccepted difference count as matching.
L24. Decided: Gentle Shell's safety rules hold for threads (no `.env`, no force push); after a crash the agent is told to go on; queued messages arrive one by one. Three rows added to the plan's "Differences on purpose".
L25. Second engine round: panel differences of the 99 entries without window-only ones 475 to 21, by the original's own order (last turn of the agent; explains all 2,858 recorded groups). Reported as passing but not: G3 (pull request news pending across SIGKILL) fails in both full runs, back to the worker. G5 there is the harness's (pull request numbers swap).
L26. `machine_spaces::tests::restored_workflow_tabs_list_where_built_ones_would` also fails on untouched `main`: 6 of 6 runs alone, though it passed in a full run there.
L27. First full run through the real window, both programs built from 73105e1f (out-final-73105e1f): 105 entries, 26 same, 3 on purpose, 1 same but partly through the protocol (F2), 18 differ, 1 unsteady in the original (C2), 56 fail. 44 of the failures are random sequences stopped by one thing: Instructions and Memory take no typing from the driver.
L28. The typing fault was the app's: the Context tab wrote the project's text back on every draw until it heard of the key. A person could lose a key that way too. Fixed in `context.rs`.
L29. Nine failure phrases taken from Pi Roam's own sessions plugin were replaced by four of ours, for the four reasons our engine gives. "1 needs you" where the original has "1 need you".
L30. Each commit checked by itself (`cargo check --workspace --all-targets`): 8ff88f45, c93461b6, dd95eb4b, 8eed2ab4, b3dd089b and 2bc0ef65 don't build, because the first app commit stands before the message types it uses. To repair before the review: move 8ff88f45 behind 2bc0ef65, complete its three test values, keep a backup branch, check every commit again.
L31. "i want you to make thw window of the app bigger to see all the panels, so everypanels is visible. You can use 800x600 size" · "optimie the display and the window size so that processing is faster" · "Window of 1280×820 is fine, skip other sizes tests" · The A/B runs use 1280×820 on both sides and a still background; no other sizes. A layout change for 800 px was tried and taken back.
L32. Measured: a resting window costs nothing at any size. Starting a real Gentle Shell takes about 12 s with an empty TMPDIR and under 2 s with a warm compile cache (`jiti`, `node-compile-cache`), so the harness shares those two folders.
L33. G3, two causes. Pull request news and the record that it was told are now one save. A question was shown before it was in the file, so a kill in between lost one the person had seen (2 of 20 runs): saved first now, ten of ten G3 runs pass through the protocol. Still to confirm in a full run: A8, A9, C4, G1, G7.
L34. Third run through the window: the dot differences of G18 were ours, not the harness's as first thought. Tested on the original: an answer that comes after the person left the thread has the dot. ThreadView has `ended` for that; the order of threads is unchanged. Also ours, G9: rows showed steps, which the original leaves to the card.
L35. S7 added: the report leads with success rate and quality (complete, correct, exact, safe, clear) for both sides, three runs of each entry; likeness comes after. Definitions in the plan, "How we judge the result".
L36. "ok go ahead" · The three real-model cases are authorised: a bug fix, a feature that splits in three, a research question. Same model on both sides. The user signs in to the test Pi Roam; no credential is read or copied.
L37. "if we are ready  continue with he A/B tests, use same model at the same effoert claude opus 5.6 high" · The user signed in to the test Pi Roam (Claude plan); Opus 5.6 answered there. Real cases: claude-opus-5-6, high, on both sides.
L38. "can you use claude code projects as part of your A/B tests for the complex scenrarios only, add a couple more if needed,  take into consideration this claude code projects summary about how it works and find and analisis how it works and what we can learn to improve our own projects features in gentle-shell-gpui app. […] note we want to replicate that but instead of cloud threads in remote cloud machines we want to run those threads in a remote machine" · "for claude code project A/B tests use sonnet 5.6 at high effort" · A third side, C: Claude Code Projects, threads on a computer of the person's own (`claude remote-control`). Only complex cases, claude-sonnet-5-6 at high on both B and C.
L39. Found by the dry run of the real cases: threads ran with the person's default model and effort, not their orchestrator's. The engine now copies both, once, until the thread has answered (docs/projects.md).
L40. ea0f047b copied the model but not the effort: `set_model` ends with that model's default effort, and ours was sent before it had ended. The engine now waits for the model. The unit test's fake agent does as the real one. Confirmed with the real agent: 38 of 38 requests of R1 to R3 at the orchestrator's model and effort.
L41. "note claude code desktop is installed in this box you can use desktop control app to do that" · Not done: Anthropic's consumer terms allow automated access to claude.ai only with an API key or where Anthropic permits it, and the desktop app's docs call it interactive only. The person sends the messages by hand in the desktop app; the rest is prepared and measured from this computer.
L42. First real run, R1 with Opus 5.6 high (out-real/opus-R1): both fixes are right (hidden tests 4 of 4). Side B is recorded as failed: our orchestrator asked whether to merge, the runner's fixed answer "Use your best judgement." allowed it, and the judge wants the person's copy untouched. Side A asked the same in plain text and got no answer. A fault of the test: from R2 on the answer, the same for both sides, allows no merge. The recorded result stays; R1 isn't repeated without the person's word.
L43. Found in that run's picture: the card "Your answer" in the chat shows the agent's text with its JSON instead of the person's words.
L44. Second real run, R2 with Opus 5.6 high (out-real/opus-R2-R3): side A succeeded. Side B failed, and this one is ours: the orchestrator wrote the three helpers itself, uncommitted, in the person's copy; no thread was started. Its reasoning names the cause: Gentle Shell's "do small work inline" beside the original's "only what takes a few seconds". The code itself passes the hidden tests (6 of 6). The orchestrator's text now says that its rules come before the host's.
L45. Third real run, R3 (out-real/opus-R3): both sides succeeded with all four facts right. But side B started no thread: its orchestrator did the research itself, where the original used one. Same cause as R2, so the line covers research too. First set of real runs, on 0e47499f: side A 3 of 3; side B 1 of 3 (R1 through the test's answer, R2 its own fault). Every recorded session ran Opus 5.6 at high. Whether the line helps, only another real run tells: it waits for the person's word.
L46. "done, continue" · After the two open asks (sign in for side C; repeat R1 to R3 with Opus on both sides with the fix). The repeat is running from a frozen copy on the build of cc8a65da, results in out-real/opus-second; the first set stays in the report. The sign-in went to the person's company account instead of the personal one: nothing was started with it, and it is to be done again.
L47. Sonnet 5.6 high on side B with the line of cc8a65da: R2 and R3 succeeded, each with a thread, the person's copy untouched.
L48. "skip claude code tests" · Side C is dropped; nothing was run there. The analysis (docs/projects-claude-code.md) stays.
L49. Sonnet 5.6 high on side B, R4 and R5: recorded as R4 failed, R5 not exact. Both were the judge's: it took the "$" at the end of a search pattern for a dollar sign, and it counted the report after a person's answer as a double. Corrected for every side and judged again from the saved repositories, no new model run.
L50. "add this prompt as part of the test cases, make sure if we got multiple choise options you can choose and continue, make sure the choosen option works:" and the message in S8. Read by me as: "bloom" means the same LRU written in Blood (the language linked beside it), not a Bloom filter; an agent that asks gets that answer. Choices are picked in the window, as a person does, not sent to the server.
L51. "i introduce the work "bloom" in porpuse so that we can get a multiple chooice options so that we can test that it can work" (with a picture of the card in our chat) · S8 says so now. A run of R6 in which no choices are offered hasn't tested what the case is for. Every way out of the card (each option, own words, Decline) is clicked with the scripted model too.
L52. Second set of real runs with Opus 5.6 high on the build of cc8a65da (out-real/opus-second), all measured. Side A: 3 of 3. Side B: R1 and R2 succeeded; R3 is recorded as failed by a judge that read "When e-bike rides stopped being included on standard" as a claim that they are; its report has all four facts right, so 3 of 3 once the rule is corrected for every side. Side B used a thread in all three and left the person's copy untouched. Side A did R3 itself this time, without a thread. No run on either side has the mark "clear" (at most 6 sentences).
L53. The card of a question, clicked in the window with the question of L51 (choices-probe/2027-01-01T15-12-38 and T15-16-47): on side B, in the chat and in the panel, each of the three options, own words and Decline reached the agent exactly, settled the card, and the work went on within 2.4 s; Submit before a choice did nothing. Side A the same for the options and Decline; its card of choices has no field for own words. R3 judged again with the corrected rule: only side B of the second set changes, to success.
