# Contributing to Star Line

Thanks for helping. Star Line is in development, with no release yet. The main decisions are in `docs/adr/`, and the rules for code are in [CODING_STANDARDS.md](CODING_STANDARDS.md). Issues, ideas and offers of test sequences are welcome.

## How we work

Everyone, maintainers included, follows the same loop, built on [Matt Pocock's skills](https://github.com/mattpocock/skills) for coding agents:

`/grill-with-docs` → `/to-spec` → `/to-tickets` → `/implement` → `/mattpocock-skills:code-review` → `/retro`

| Step | Command | What comes out |
|---|---|---|
| Grill | `/grill-with-docs` | An interview that stress-tests the idea, one round of questions at a time, until nothing is left assumed. New terms go into `GLOSSARY.md`; decisions that are hard to reverse become ADRs in `docs/adr/`. |
| Spec | `/to-spec` | A spec: problem, solution, user stories, implementation decisions, testing decisions, out of scope. |
| Tickets | `/to-tickets` | Thin vertical slices, each demoable on its own, each listing the tickets that block it. |
| Implement | `/implement` | One ticket built test-first where it fits, reviewed and committed. |
| Review | `/mattpocock-skills:code-review` | Two reviews of the diff, side by side: against our standards, and against the spec. |
| Retro | `/retro` | Suggested changes to our docs, checks and standards, so the next run goes better. |

Outside the loop, `/research` writes a note that cites a primary source for every claim, and `/prototype` builds throwaway code that answers one question, on a branch that never merges.

- Specs and tickets live in [GitHub Issues](https://github.com/Suv4o/star-line/issues).
- Claude Code also has a built-in `/code-review`. In this project, code review means `/mattpocock-skills:code-review`.

## Set up

1. Install the skills, with one install method per agent (installing two ways gives you every skill twice).
   - Claude Code (updates itself):

     ```bash
     claude plugin install mattpocock-skills@claude-plugins-official
     ```

   - Codex, GitHub Copilot, Gemini CLI and other agents: follow the [skills README](https://github.com/mattpocock/skills#installation-30-second-setup).
2. After cloning, turn on the repo's git hooks, which block RAW files, anything over 5 MB, pictures with EXIF and commit messages without one of our types:

   ```bash
   git config core.hooksPath .githooks
   ```

   To keep some words out of everything you push, such as where your photos were taken, list them in a file outside the repo, one per line, and name that file:

   ```bash
   git config star-line.private-words path/to/words.txt
   ```

3. Install Rust with [rustup](https://rustup.rs). It reads `rust-toolchain.toml` and fetches what the project needs the first time you build.
4. LibRaw, which reads RAW files, is C++ and is compiled along with the rest, so you need a C++ compiler too: Xcode's command-line tools on macOS (`xcode-select --install`), the C++ build tools for Visual Studio on Windows, or `g++` on Linux.
5. For the window, install [Node](https://nodejs.org) 24 or newer. On Linux it also needs WebKitGTK (`libwebkit2gtk-4.1-dev` on Debian and Ubuntu). Then get the page's packages and the browsers it is tested in:

   ```bash
   cd crates/app/page && npm ci && npx playwright install chromium webkit
   ```

   Without this you can still work on the engine and the command: plain `cargo` commands leave the window out.

## Build and test

```bash
cargo test
```

The tests run the real `star-line` command on made-up sequences: known stars turning around a known pole. They need no photos, and CI runs them on macOS, Windows and Linux, and starts the window there too. Before you push, run everything CI checks except the licences, and your [real sequences](#test-images) if you have any:

```bash
scripts/check.sh
```

Its last line says whether everything passed, and what was skipped. Lines with `only just` name values of real sequences that passed close to their limit, so look at them after a change to the picture. On Windows, run it in Git Bash.

To open the window, run this in `crates/app/page`. It builds the page first:

```bash
npm start
```

After changing only the page, `npm test` there checks it in the browser engines that the window has on each system. A stand-in answers in place of the real engine. `cargo test -p star-line-app` starts the real app for a few seconds, drops made-up nights on it and compares what the window shows with what the engine writes. It uses the page as it was built last (`npm run build`), and doesn't compile if the page's source has changed since then. It needs an unlocked screen, because systems don't draw a window that nobody can see. On Linux it is skipped without a screen, unless `STAR_LINE_NEEDS_WINDOW` is set, as it is in CI.

To try the command, stack a folder of RAW, TIFF or JPEG photos:

```bash
cargo run --release -- stack path/to/photos --out target/results
```

`target/results` then holds the picture (`stack.tif`, 16 bits per colour) and what the engine did (`report.json`). Earlier results there are replaced. Nothing is ever written to the photo folder. If the folder has RAW files, only those are used. TIFF and JPEG photos are read as sRGB; other colour profiles and their rotation tag are ignored for now.

The graphics card does the work if there is one, and otherwise the processor. To choose, add `--on graphics-card` or `--on processor`. Both give the same picture, and a test compares them. It is skipped on a computer without a graphics card, unless `STAR_LINE_NEEDS_GRAPHICS_CARD` is set, as it is in CI. There a stand-in made of software counts too: Mesa's lavapipe on Linux (`mesa-vulkan-drivers`) and WARP, which is part of Windows.

From the stars in the frames, the engine also works out the [sky model](GLOSSARY.md#trails). To check it by eye, add `--draw-paths`. `paths.tif` is then the same picture with green dashed lines where the model says that stars went. They should lie on the trails.

After changing how it is worked out, compare it with `main` on random nights with moved cameras, wrong clocks, clouds and more. The script lists every night with a wrong step that the report doesn't mention:

```bash
scripts/random-nights.sh sky all 10 main
```

Where the sky ends, the [skyline](GLOSSARY.md#picture) separates it from the foreground, which is an average of all dark frames. To check it by eye, add `--draw-skyline`. `skyline.tif` is then the same picture with the foreground tinted red.

After changing how the land is found or averaged, compare that with `main` too, on random nights with masts, trees, windows, lamps, headlights, dusk and more. The script lists every night where the skyline is in the wrong place, where the sky or the foreground has the wrong light, or where trails are missing. It doesn't see noise, lines up to 3 points thick, very small windows that are closed, a skyline up to 3 points beside its place, or light and colours that are off by less than about a third in the sky or a quarter in the foreground, and in a night with a large known fault it can miss a new small one:

```bash
scripts/random-nights.sh land all 10 main
```

After changing how the [short gaps](GLOSSARY.md#trails) between frames are closed, compare that with `main` too, on random nights with gaps of all widths, branches, noise, satellites and photos without exposure times. The script lists every night with joins that are too dark, too bright or of another colour, with trails that are off in the frames too, with light of trails in front of branches, with specks that neither the sky nor a photo has, or without a sky model. A night with too little to look at is listed too. It doesn't see:

- trails that are very faint, close to another one or cut off to white, that hardly move, or that have another star right behind the first
- gaps at the picture's edge, or closer to land, branches and lights than the width of the widest gap and 5 pixels
- a few open joins in the whole picture, or a single trail that has only a few joins
- light or colours that are off by up to an eighth at the joins, or by up to a seventh in all trails
- faint light in front of branches: of faint trails, less than 2% of all of it, or on a single branch with few bright trails behind it
- specks that are faint, within 2 pixels of a trail, or within 3 of a light, and how wide the trails are

```bash
scripts/random-nights.sh gaps all 10 main
```

After changing how the engine follows a [camera that moved](GLOSSARY.md#camera-movement), compare that with `main` too, on random nights with bumps, tripods that sink, long lenses, fisheyes, pauses, clouds, dusk and lights on the land, and on some in which the camera stands still. The script lists every night in which a frame is still off by more than about a pixel, is turned although it hardly moved, or in which the report says that nobody can tell although there is enough land and the camera wasn't turned very far. It goes by what the report says, not by the picture:

```bash
scripts/random-nights.sh moves all 10 main
```

All four searches fail if a night is worse than with the older version.

No photos at hand? Draw a made-up night first and stack that:

```bash
cargo run --release -p made-up-sequences --example write -- target/made-up-night
```

To see what the app makes of a certain night, write its times and settings down as a list, and name the list after the folder. `crates/made-up-sequences/nights/eventful.csv` is one, with everything that the time line marks, apart from a camera that moved. The top of `crates/made-up-sequences/src/listed.rs` says what can be in a list, and the top of `examples/write.rs` there how to draw hundreds of photos in a moment.

Instead of a folder, the command also takes a project file. A relative path in it counts from the file itself:

```json
{ "version": 1, "photos": "path/to/photos", "leave_out": ["DSC_0042.NEF"], "bring_back": ["DSC_0001.NEF"] }
```

Test shots, stray frames and duplicates are [left out](GLOSSARY.md#photos) by themselves, each with its reason in the report. `leave_out` and `bring_back` name the photos that somebody has decided about, and they always win. Both can be missing.

With `--plain`, or `"plain": true` in the project, you get a plain stack to compare with. If the camera moved, add `--straighten`, or `"straighten": true`, so that the two show everything at the same place.

To test a new effect, such as hot pixels or a bumped tripod, add it to `crates/made-up-sequences`. The top of its `src/lib.rs` says where each kind of effect goes.

### Photos of the window

These draw a night with everything that the time line marks, apart from a camera that moved, stack it and photograph the page, in a window as large as the real one and in the smallest:

```bash
cargo run --release -p made-up-sequences --example write -- target/eventful crates/made-up-sequences/nights/eventful.csv
```

```bash
cargo run --release -- stack target/eventful --out target/eventful-results
```

```bash
npm --prefix crates/app/page run photograph -- target/eventful-results target/photos
```

The photos show the page in the browser engine that the window has on macOS and Linux, and need no screen. Without the two folders, the command says how to choose a size and a frame. For a camera that moved, take a random night: `KEEP=target/moved scripts/random-nights.sh moves bumps 1` keeps the photos of one. The real window, with the real engine behind it, is what `npm start` opens.

## Test images

Star Line is developed against real star-trail sequences: hundreds of RAW frames from one night.

- Put each sequence in its own folder under one parent folder, and point `STAR_LINE_TEST_DATA` at the parent:

  ```bash
  export STAR_LINE_TEST_DATA="$HOME/star-trail-sequences"
  ```

  The tests stack every sequence of TIFF or JPEG frames, and a few frames from each sequence of NEF or DNG files. The RAW frames are stacked on the graphics card and on the processor, and the pictures compared. To check the sky model, they work it out twice for each sequence, from two stretches of 17 frames. To check that no trail gets lost, they stack every sequence as a whole, compare it with its plain stack, and allow at most 0.05% of the light of bright trails to be missing from the sky, and 0.3% to be hidden behind the foreground, such as by leaves that move. In the same stacks, they check the joins of many bright trails: the middle one has to keep at least 90% of its brightness there and 80% of each colour, and may be at most 0.3 pixels wider. To check the order, they also stack every fourth frame of each sequence under a random name. For that, keep the names that the camera gave the files, and let them sort in the order the frames were taken.
- Your own sequences are ideal, especially from camera brands we can't test yet (so far: Nikon NEF and DNG).
- A public starter set, published as a download with checksums, is *pending*.
- RAW files never go in git. They're large, and they carry camera serial numbers and sometimes GPS locations.

## LibRaw

`crates/libraw/LibRaw` holds the source of [LibRaw](https://www.libraw.org) 0.22.3, exactly as published, without the parts we don't build. We use it only to unpack RAW files: black level, white balance, colour and demosaicing are in `crates/engine`. To move to a newer release, replace the files and folders that are there with the ones of the same name from the release, and change the number above. `build.rs` corrects one line of LibRaw in a copy, and the build stops if that line has changed: check whether the new release still needs it.

## Branches, commits and pull requests

- **Branches:** from `main`, named `<type>/<ticket>-<slug>`, for example `feat/12-gap-filling`.
- **Commits:** [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`), one logical change each, written in the imperative. Commits written by an agent keep its `Co-Authored-By` trailer.
- **Sign-off:** commit with `git commit -s`. The `Signed-off-by` line it adds says you have the right to share the code under our licence (the [Developer Certificate of Origin](https://developercertificate.org/)). There is no contract to sign.
- **Pull requests:** one ticket per PR, linked to its ticket. The body follows the [`pr` skill](https://github.com/mattpocock/skills/blob/main/skills/engineering/pr/SKILL.md)'s template:
  - **Summary:** the smallest sketch that shows the change (pseudocode, call tree or file tree).
  - **Evidence:** before and after.
  - **Merge Danger:** a one-way or two-way door, and the blast radius.

### Before/after output for image processing

Any PR that changes image processing includes before/after output from the test images:

- The full result before and after, downscaled, plus the same 100% crops from both: the trails, the foreground, and any problem areas.
- Which sequence and frames were used, and with what settings.
- What you saw, in a sentence or two: what changed, what stayed the same, and anything that now looks wrong.
- Processing time before and after, if it changed.
- Small JPEGs only, with EXIF and GPS stripped (`jpegtran -copy none -outfile clean.jpg crop.jpg`, or `exiftool -all= crop.jpg`). The pre-commit hook blocks others.
- Photographers decide which of their photos to publish. A coding agent prepares the pictures, asks which ones may be published, and attaches those when it opens the PR (`gh pr create --attach`). Pictures of made-up sequences are free to use.

## Code style

[CODING_STANDARDS.md](CODING_STANDARDS.md) holds the rules, and code review checks them.

## Without a coding agent

Each skill is a Markdown file of instructions ([skills on GitHub](https://github.com/mattpocock/skills/tree/main/skills)). You can contribute by reading them and doing the same steps yourself:

| Step | By hand |
|---|---|
| Grill | Open an issue describing the idea, then answer the maintainers' questions until nothing is left assumed. Add new terms to `GLOSSARY.md`. Propose an ADR in `docs/adr/` for a decision that is hard to reverse, surprising without context, and the result of a real trade-off. |
| Spec | Write the spec in the issue: problem, solution, user stories, implementation decisions, testing decisions, out of scope. |
| Tickets | Split the spec into thin end-to-end slices, each demoable on its own, and note which slices block which. |
| Implement | Take an unblocked ticket. Write a failing test, make it pass, and repeat. Render the output and compare it with the input frames and the previous version. |
| Review | Read your diff against `CODING_STANDARDS.md` and against the spec, then open the PR with its before/after output. |
| Retro | Note in the PR what would have made the work easier: a missing doc, check or rule. |
| Research | Write a Markdown note that cites a primary source for each claim. |
| Prototype | On a throwaway branch, build the smallest thing that answers one question, and record the answer in the issue. |

## Licence

Star Line is licensed under [GPL-3.0-or-later](LICENSE), and contributions are accepted under the same licence. Code, models, fonts and data you add must allow shipping with a GPL-3.0 app: GPL-2.0-only code and non-commercial model weights, for example, don't.
