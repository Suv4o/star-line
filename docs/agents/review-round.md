# The review round

How a change gets from "it works" to "ready to merge". Go through the steps in order. Each one ends with what has to be true before the next.

## 1. Before the first review

- Run all of `scripts/check.sh`, with the real sequences if you have some.
- Run `scripts/red-first.sh main`. Sharpen each test that it lists until it fails there, or say in the PR what it guards.
- After a change to a rule that judges photos by how they were taken, such as which ones are left out, what counts as a pause or in what order they come, have a fresh agent list the habits of other photographers and cameras that the rule could get wrong. Tell it what the rule is for, but not how it works. Each habit becomes a kind of random night, as in `crates/cli/tests/left_out.rs`.
- After a change that can reach the sky, the trails or the land in a picture, run `scripts/random-nights.sh sky all 10 main`, `land all 10 main`, `gaps all 10 main` and `moves all 10 main`.
- After a change to how stars are found, how the sky is measured, or how the land is found and averaged, also stack every real night that you have with `main` and with the change, and look at the places that differ the most. Some faults show only there.
- Judge each of those places by the picture, before you look for its cause. Light that shows now and doesn't with `main` is a fault, whatever it comes from: ships, cars and clouds don't belong between the trails.

**Done when** every check passes, each test that `scripts/red-first.sh` lists is sharpened or explained, each habit on the list has a random night or a reason why it can't happen, and each random night that is worse and each place that looks worse is fixed or [may stay](#what-may-stay).

## 2. The first review

- Invoke `mattpocock-skills:code-review`. Give the reviewers the pictures of the real nights, if step 1 asked for them.
- Have the spec reviewer run the command and try to break each acceptance criterion.
- Then have it plant one mistake for each criterion, in the engine and in the page, and report every mistake that the tests don't notice. `scripts/plant-mistakes.sh` plants a list of them, each in a copy of the repo. For the engine it also finds mistakes by itself: run it on the files that the change touches.

**Done when** each criterion was tried, and each planted mistake is reported as noticed or not.

## 3. Fix the findings

- Fixes are new commits, so that the next reviewer can see them alone. Until step 5, reviewers judge only the code, not the commits.
- When a review finds a second fault of the same kind, write down the rule that both break. Test that rule with random made-up input before you fix single cases: for the sky model, the land, the short gaps and the camera movement with `scripts/random-nights.sh`, to which you add a kind of night that has the fault, and for anything else as `a_wrong_order_is_never_called_certain` does.
- A test for a fix has to fail without the fix. In the engine, `scripts/red-first.sh <last reviewed commit>` shows that. In the page, and for a test that should notice a planted mistake, plant the fault with `scripts/plant-mistakes.sh`, which also runs single tests of the engine.
- A condition that changes nothing in any of your nights can still hold back a fault that is rare and large. Before you take one out, look up the commit that brought it in, and draw nights as bad as those that it was written for. Name it in the commit message, and ask the next reviewer to try what it was for.
- Do step 1 again for the fixes, and compare with the last reviewed commit too, not only with `main`. The real sequences can wait until step 5: without `STAR_LINE_TEST_DATA`, `scripts/check.sh` skips them.

**Done when** each finding is fixed or [may stay](#what-may-stay), each new test has failed without its fix or on its mistake, and step 1 is done again, apart from the real sequences.

## 4. Review the fixes

- If the fixes change what the app does, have a reviewer try to break them: `git diff <last reviewed commit>`. Have it plant again the list of mistakes that went unnoticed, and give it the new pictures of the real nights. Then go back to step 3.
- After two such reviews, show the user what they found and let them decide whether to go on.

**Done when** every acceptance criterion holds, and either no fix that changes what the app does is left without a review, or the user has decided to stop. Findings of the last review are then fixed or [may stay](#what-may-stay).

## 5. Tidy up

In this order, because the first two change the commits:

1. Tidy the commits, without changing the code.
2. Have one reviewer read the commits and their messages, in a copy of the repo. Wait for its report, then correct what it finds yourself. Only then start the next step: once a commit changes, tests that ran before count for nothing.
3. Run the Rust tests on every commit. The window's tests need the page of the same commit:

   ```bash
   git rebase --exec '(cd crates/app/page && npm ci --silent && npm run --silent build) && cargo test --workspace' main
   ```

4. Run all of `scripts/check.sh` on the last commit. Include the real sequences if the code has changed since they passed.

- If a check fails here, its fix goes through steps 3 and 4 of the round, like any other, and this step starts again.
- If the code changes after the last review, the PR names those commits and says that nobody reviewed them.

**Done when** all of this is true for the last commit in the PR.

## What may stay

- **A fault that `main` has too, and that is no worse now,** can stay as a known limit. It gets a line in the PR and, for the sky, the land, the short gaps and the camera movement, a kind of night in `kinds.rs` that has it.
- **A fault that is new, or worse than with `main`,** stays only if the user decides so. Ask when a few nights get worse and many better, or when only rarer nights show the fault. Show how it looks and how rare it is, and what gets better in return, on their own photos if any of them shows it. If none does, say so. Then it is a known limit too.
