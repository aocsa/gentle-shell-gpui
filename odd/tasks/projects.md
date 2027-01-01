# Projects: an orchestrator that runs threads
Branch `feat/projects` from `main` edca178c · reference: pi-roam-projects v0.9.1 (`2cbbdaa`) on Pi Roam 1.12.0
Validation: A/B tests against the original decide completeness. One review, at the end.

## Specs
S1. "We want to replicate this feature into gentle-shell-gpui project in a new branch in my fork."
S2. "Review how Pi-roam works and how pi-roam-projects pluging works then create a plan to replicate this project featue  into  gentle-shell-gpui." · "create a plan in a html document"
S3. "To validate the features completeness,   we want you to install pi-roam configure the project plugin then run A/B test with different cases so that we are sure that i'ts feature complete"
S4. "only do one final review at the end. our main validation process will be by running A/B tests."
S5. The feature to match: "projects with an orchestrator that splits work into threads" · https://github.com/benvinegar/pi-roam-projects

## Tasks
Plan with slices, rules, limits and A/B cases: `docs/projects-plan.html`. Source of truth for behaviour: the plugin at `2cbbdaa`.
T1 · S2 · map Pi Roam, the plugin and GPUI · explorers · done
T2 · S3 · isolated Pi Roam 1.12.0 with the plugin installed and pinned · parent · done
T3 · S2 · plan as an HTML document · parent · done
T4 · S1,S5 · slice 1, rules: `crates/core/src/projects/`, pure functions checked with the plugin's own test tables · worker · in progress
T5 · S1,S5 · slice 2, engine in `gentle-shell-server`: saved projects, threads, reports once, restart · pending
T6 · S1,S5 · slice 3, agent tools, role prompt, news · pending
T7 · S1,S5 · slice 4, worktrees · pending
T8 · S1,S5 · slice 5, sidebar section and Threads tab · pending
T9 · S1,S5 · slice 6, Context tab and custom views · pending
T10 · S1,S5 · slice 7, pull requests · pending
T11 · S1,S5 · slice 8, machines · pending
T12 · S3,S4 · A/B harness: one scripted model for both sides, same actions, compared traces, screenshots · parent · pending
T13 · S3,S4 · run all 38 cases, close every gap, report in `docs/projects-ab.html` · pending
T14 · S4 · the one final review · pending

## Log
L1. "review this project which replicates a claude code project feature using Pi Roam. This project is a Pi Roam plugin: projects with an orchestrator that splits work into threads https://github.com/benvinegar/pi-roam-projects We want to replicate this feature into gentle-shell-gpui project in a new branch in my fork. Review how Pi-roam works and how pi-roam-projects pluging works then create a plan to replicate this project featue  into  gentle-shell-gpui. To validate the features completeness,   we want you to install pi-roam configure the project plugin then run A/B test with different cases so that we are sure that i'ts feature complete"
L2. "create a plan in a html document"
L3. "only do one final review at the end. our main validation process will be by running A/B tests. To validate the features completeness, we want you to install pi-roam configure the project plugin then run A/B test with different cases so that we are sure that i'ts feature complete"
L4. Reference set up under /tmp/roam: Node 26.15.1, Pi Roam 1.12.0, Chromium 161. The original's own non-browser tests: 101 of 101 pass.
L5. Browser tests of the original: 22 of 25 pass, 3 skipped (they need SSH to a second machine).
L6. Design: the engine lives in the server, threads are full sessions, tools come from one Pi extension that the server answers over stdio. A server refuses launch options from another machine (`CHOOSES_START`); we keep that rule, so each server carries the Projects tools itself.
L7. Pi Roam states no licence: run it, copy nothing from it. The plugin is MIT: its agent wording and test tables may be ported with credit.
