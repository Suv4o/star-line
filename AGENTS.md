# Star Line

Star Line is a free, open-source desktop app for macOS, Windows and Linux that turns a sequence of night-sky photos into a star-trail image or video. It is in development: the engine, its command-line tool and a first window are there.

## Where things live

- `crates/engine/`: the Rust library that does all the image work.
- `crates/cli/`: the `star-line` command, a thin layer over the engine. Its tests are the engine's tests.
- `crates/app/`: the window, a thin layer over the engine, in Tauri 2. `page/` is the TypeScript page inside it, and `page/src/engine.ts` its only connection to the engine. `tests/start_up.rs` starts the real app.
- `crates/libraw/`: unpacks RAW files with LibRaw and nothing more. LibRaw's own source, in `crates/libraw/LibRaw/`, is never edited. `build.rs` corrects one line of it in a copy while building.
- `crates/made-up-sequences/`: draws test sequences with a known right answer.
- `scripts/check.sh`: every check in one command. Go by its last line.
- `scripts/plant-mistakes.sh`: plants mistakes in the engine and lists those that no test notices.
- `scripts/random-nights.sh`: draws nights with many faults at once (`sky`) or with all kinds of land (`land`), lists those that come out wrong, and fails if one is worse than with an older version.
- `scripts/one-colour.sh`: lists Rust tests that look at a single colour, as far as it can tell from how they are written. `scripts/check.sh` runs it.
- `scripts/red-first.sh`: lists the new tests that pass with an older version too.
- `CODING_STANDARDS.md`: the rules code review checks.
- `CONTRIBUTING.md`: how to build and test, the workflow, test images, and branch/commit/PR conventions.
- `GLOSSARY.md`: the project's words. Use them in code, tickets and PRs.
- `docs/adr/`: decisions and the reasons behind them. Read the ADRs for an area before changing it.
- `design-system/`: colours, gradients and type for the interface, and `tokens.css`, which the page uses.

## Workflow

`/grill-with-docs` → `/to-spec` → `/to-tickets` → `/implement` → `/mattpocock-skills:code-review` → `/retro`; `/research` for investigations, `/prototype` for throwaway POCs.

- Claude Code also has a built-in `/code-review`. Whenever a skill calls for `code-review`, invoke `mattpocock-skills:code-review`.
- Before every review, also one of fixes, all of `scripts/check.sh` passes. Before the first, run `scripts/red-first.sh main` too. Sharpen each test that it lists until it fails there, or say in the PR what it guards.
- In the first review, have the spec reviewer run the command and try to break each acceptance criterion. Then have it plant one mistake for each criterion in a copy of the repo, and report every mistake that `scripts/check.sh` doesn't catch. For the engine, `scripts/plant-mistakes.sh` does most of this by itself: run it on the files that the ticket changes.
- When fixing the review's findings changes what the app does, have a reviewer try to break those fixes too: `git diff <last reviewed commit>`. Have it plant again the mistakes that went unnoticed. After two such reviews, show the user what they found and let them decide whether to go on.
- The round ends when every acceptance criterion holds, every finding is fixed or a known limit, and `scripts/random-nights.sh` finds no night that is worse than with `main` or with the last reviewed commit (`sky all 10` and `land all 10`, for changes that can reach them). A fault that `main` has too can stay as a known limit: a line in the PR and, for the sky and the land, a kind of night in `kinds.rs`. If a few nights get worse and many better, or the branch causes a fault that only rarer nights show, show the user how it looks and how rare it is, and let them decide.
- Fixes during the review are new commits, and reviewers judge only the code. Once the round has ended, tidy the commits once, without changing the code. Then the Rust tests pass on every commit (`git rebase --exec 'cargo test --workspace' main`) and all of `scripts/check.sh` on the last, and one reviewer reads the commits and their messages. If the code changes after the last review, the PR names those commits and says that nobody reviewed them.
- After a change to how stars are found, how the sky is measured, or how the land is found and averaged, stack every real night with the version before it too, and look at the places that differ the most. Give the reviewers those pictures. Some faults show only there.
- When a review finds a second fault of the same kind, write down the rule that both break. Test that rule with random made-up input before you fix single cases: for the sky model and the land with `scripts/random-nights.sh`, to which you add a kind of night that has the fault, and for anything else as `a_wrong_order_is_never_called_certain` does.
- Agent instructions live in `AGENTS.md`; `CLAUDE.md` only imports it. Edit `AGENTS.md`.

## Agent skills

### Issue tracker

GitHub Issues in `Suv4o/star-line`. Pass `--repo Suv4o/star-line` to `gh` so issues land there from a fork too. See `docs/agents/issue-tracker.md`.

### Triage labels

The five defaults, each label named after its role. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and one `docs/adr/`, at the repo root. See `docs/agents/domain.md`.

## Verification

A result is real only once you have looked at its rendered output. For every feature and fix:

1. Render the output and view it: for image processing, the result from the test images, including 100% crops of the trails, the foreground and any problem areas; for the interface, the screens it changes.
2. Compare it with the input frames and with the output from before the change.
3. Put before/after images in the PR and say what you saw. Photograph the window with a made-up night (`cargo run -p made-up-sequences --example write -- target/made-up-night`), because a real one needs its photographer's permission. Running code and passing tests back this up; they never replace it.

## Test data and privacy

- Test frames are read in place from the folder in `STAR_LINE_TEST_DATA`.
- RAW files stay out of git (the pre-commit hook blocks them and anything over 5 MB). Images in PRs and docs are small JPEGs with EXIF and GPS stripped.
- Processing is local and offline. Anything that sends images or data to a cloud service is optional and opt-in.
