# Contributing to Star Line

Thanks for helping. Star Line is in research and design, and there is no app code yet. The tech stack, licence, `CODING_STANDARDS.md` and issue tracker arrive as the plan settles; sections marked *pending* fill in then. Until a licence is in `LICENSE` we can't merge code, but issues, ideas and offers of test sequences are welcome now.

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

- Specs and tickets live in the issue tracker (*pending*: GitHub Issues once the repo is public).
- Claude Code also has a built-in `/code-review`. In this project, code review means `/mattpocock-skills:code-review`.

## Set up

1. Install the skills, with one install method per agent (installing two ways gives you every skill twice).
   - Claude Code (updates itself):

     ```bash
     claude plugin install mattpocock-skills@claude-plugins-official
     ```

   - Codex, GitHub Copilot, Gemini CLI and other agents: follow the [skills README](https://github.com/mattpocock/skills#installation-30-second-setup).
2. After cloning, turn on the repo's git hooks, which block RAW files and anything over 5 MB:

   ```bash
   git config core.hooksPath .githooks
   ```

3. Build and run the tests: *pending* (comes with the tech stack).

## Test images

Star Line is developed against real star-trail sequences: hundreds of RAW frames from one night.

- Put each sequence in its own folder under one parent folder, and point `STAR_LINE_TEST_DATA` at the parent:

  ```bash
  export STAR_LINE_TEST_DATA="$HOME/star-trail-sequences"
  ```

  Tests that need frames skip cleanly when it is unset.
- Your own sequences are ideal, especially from camera brands we can't test yet (so far: Nikon NEF and DNG).
- A public starter set, published as a download with checksums, is *pending*.
- RAW files never go in git. They're large, and they carry camera serial numbers and sometimes GPS locations.

## Branches, commits and pull requests

- **Branches:** from `main`, named `<type>/<ticket>-<slug>`, for example `feat/12-gap-filling`.
- **Commits:** [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`), one logical change each, written in the imperative. Commits written by an agent keep its `Co-Authored-By` trailer.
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
- Small JPEGs only, with EXIF and GPS stripped (for example `exiftool -all= crop.jpg`).

## Code style

*Pending*: once the stack is chosen, `CODING_STANDARDS.md` holds the rules and code review checks them. Until then:

- Name things with the words in `GLOSSARY.md`.
- Match the code around you.
- Test behaviour through public interfaces rather than implementation details.
- Keep processing local; a cloud feature is optional and off until the user turns it on.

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

*Pending*: being chosen. Contributions will be accepted under the project licence once it is in `LICENSE`.
