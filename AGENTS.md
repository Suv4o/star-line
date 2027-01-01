# Star Line

Star Line is a free, open-source desktop app for macOS, Windows and Linux that turns a sequence of night-sky photos into a star-trail image or video. It is in development: the engine, its command-line tool and a first window are there.

## Where things live

- `crates/engine/`: the Rust library that does all the image work.
- `crates/cli/`: the `star-line` command, a thin layer over the engine. Its tests are the engine's tests.
- `crates/app/`: the window, a thin layer over the engine, in Tauri 2. `page/` is the TypeScript page inside it, and `page/src/engine.ts` its only connection to the engine. `tests/start_up.rs` starts the real app.
- `crates/libraw/`: unpacks RAW files with LibRaw and nothing more. LibRaw's own source, in `crates/libraw/LibRaw/`, is never edited. `build.rs` corrects one line of it in a copy while building.
- `crates/made-up-sequences/`: draws test sequences with a known right answer. Its example `write` also draws a night from a list of times and settings, so no program has to be written for one.
- `scripts/check.sh`: every check in one command. Go by its last line. Lines with `only just` name values of real nights that the next change could take over their limit.
- `scripts/plant-mistakes.sh`: plants mistakes and lists those that no test notices. In the engine it finds them by itself, and it takes a list of your own, for the page too.
- `scripts/random-nights.sh`: draws nights with many faults at once (`sky`), with all kinds of land (`land`), with short gaps of all kinds (`gaps`) or with a camera that moves (`moves`), lists those that come out wrong, and fails if one is worse than with an older version.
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
- Before the first review of a change, and until its PR is ready, follow `docs/agents/review-round.md`. It says what has to pass before each review, what the reviewers try, which faults may stay, and when the round ends.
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
3. Put before/after images in the PR and say what you saw. For the window, photograph a made-up night, because a real one needs its photographer's permission. `CONTRIBUTING.md` has the commands under "Photos of the window". Running code and passing tests back this up; they never replace it.

## Test data and privacy

- Test frames are read in place from the folder in `STAR_LINE_TEST_DATA`.
- RAW files stay out of git (the pre-commit hook blocks them and anything over 5 MB). Images in PRs and docs are small JPEGs with EXIF and GPS stripped.
- Processing is local and offline. Anything that sends images or data to a cloud service is optional and opt-in.
