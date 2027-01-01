# Coding standards

Code review checks a change against these rules. `cargo fmt` and `cargo clippy` settle formatting and common mistakes, so neither is repeated here.

## Words

- Name things with the words in `GLOSSARY.md`, in code, tests, messages and documents. If a word is missing, add it there first.
- Messages are for photographers: say what went wrong, name the file or folder, and give the reason in plain words.
- Comments say why, or what a caller must know. The code says how.

## Where code goes

- The engine does all the image work and knows nothing about windows or the command line. The command-line tool and the window stay thin.
- The page in the window talks to the engine only through `crates/app/page/src/engine.ts`, and all its words are in `text.ts`. Colours, gradients and the font come from `design-system/tokens.css`.
- The page may load nothing but its own files and tiles. The rules for that (`csp`) and what it may ask Tauri for (`capabilities/`) stay as strict as they can be.
- Inside the engine, light is linear and in 32-bit floating point. Only developing TIFF and JPEG photos, writing the picture and cutting it into tiles deal with the sRGB curve.
- Developing a frame, straightening it, making the night sky, averaging the foreground, keeping the brightest light and closing the gaps are there twice: in Rust for the processor, and in `crates/engine/src/graphics_card.wgsl`, `straighten.wgsl`, `stacking.wgsl` and `short_gaps.wgsl` for the graphics card. Change both together.
- What becomes of a photo after the user has decided about it is there twice as well: in `crates/engine/src/sequence.rs`, and in `crates/app/page/src/night.ts`, because the page shows a choice before the next stack. `crates/app/page/tests/choices.json` has cases that the tests of both go through. Add one for every new rule.
- Frames are streamed. Never keep all of them, in memory or in temporary files: a night has hundreds, and it has to fit a computer with 16 GB.
- The project and the report are versioned JSON. Once a version has been released, a change that older files can't follow gets a new version number.

## Promises to the photographer

- Never write to the photo folder, and open photos only for reading. Check a folder for results with `Project::check_results_folder` first, and replace earlier results rather than writing into them, because they can be links to photos.
- The same project always gives the same picture. The result can't depend on the number of threads, the order files are listed in, or the clock. Between graphics cards and the processor the last digits may differ, but never so that anyone could see it.
- Nothing is dropped silently. If a photo can't be used, stop or report it, with its name and the reason.
- Never write a camera's serial number or a location to a report, a log or a picture.
- Processing stays on the user's computer. A cloud feature is optional and off until the user turns it on.
- Never invent sky ([ADR 0003](docs/adr/0003-no-invented-sky.md)).

## Errors

- The engine returns its own `Error` for anything a file, a folder or a setting can cause. It panics only on a mistake in our own code, with `expect` and the reason it can't happen.
- A damaged file can hold any number. Check what a file says before using it as a size, a position or a divisor.

## Tests

- Test the engine by running the `star-line` command: photos and settings go in, and the picture and the report are checked. Don't test the steps in between, so the inside can change freely.
- Test the page in a browser with the stand-in engine (`crates/app/page/tests/`), and by what the screen shows. Whether the window, the page and the real engine work together is checked by starting the app (`crates/app/tests/start_up.rs`).
- Expected values come from somewhere other than the code under test: a known star position, a number worked out by hand, or the spec.
- A test with random input compares in both directions: nothing that was put in is missing from the result, and nothing is in the result that wasn't put in.
- Prefer made-up sequences, which run anywhere. Tests on real sequences read `STAR_LINE_TEST_DATA` and skip cleanly without it.
- Tests check final colours, not brightness alone. `scripts/one-colour.sh` finds most of those that don't.
- When a change loosens a limit, in a test or in the engine, the pull request says what was measured to justify it. The comment next to the limit says what goes wrong on either side of it. Measured numbers stay out of comments, because the next change makes them wrong.
- A new test that waits for something, such as the window or the page, has passed 20 times in a row while every core was busy. The pull request says so.
- A passing test is not enough for image processing: look at the result too, as `CONTRIBUTING.md` describes.

## Dependencies

- Add one only when it saves real work. CI checks the licences of Rust libraries against `deny.toml`. Check anything else we ship, such as npm packages, fonts, data and C libraries, against [ADR 0001](docs/adr/0001-gpl-3-or-later.md).
- Versions are set once, in the workspace `Cargo.toml` and in the page's `package.json`. `Cargo.lock` and `package-lock.json` are committed.
