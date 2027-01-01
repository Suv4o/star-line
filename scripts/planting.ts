// Plants mistakes in copies of the repo, one at a time, and lists those that the tests don't notice.
// `scripts/plant-mistakes.sh` starts it, and says how to use it.

import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";

const home = resolve(import.meta.dirname, "..");
const planted = join(home, "target/planted");
const page = "crates/app/page";
const atOnce = Number(process.env.AT_ONCE ?? 1);

interface Mistake {
  /** Named by their files, without the ending. `file::name` is a single test in it, or several. */
  tests: string[];
  file: string;
  line: number;
  /** Where the old text starts in the file. */
  from: number;
  old: string;
  new: string;
  about: string;
}

type Outcome = "noticed" | "not noticed" | "not finished" | "not built";

const stop = (trouble: string): never => {
  console.error(trouble);
  process.exit(2);
};
const lineAt = (text: string, at: number) => text.slice(0, at).split("\n").length;

/** Reads a list of mistakes. If one of them can't be planted, nothing is, and the user hears about all of them. */
function readList(file: string): Mistake[] {
  const parts: { tests: string[]; file: string; at: number; old: string[]; new: string[] }[] = [];
  const troubles: string[] = [];
  for (const [place, line] of readFileSync(file, "utf8").split(/\r?\n/).entries()) {
    const last = parts.at(-1);
    if (line.startsWith("-") && last) {
      if (last.new.length) troubles.push(`line ${place + 1}: each mistake needs a line of its own with its tests and its file`);
      last.old.push(line.slice(1));
    } else if (line.startsWith("+") && last) last.new.push(line.slice(1));
    else if (line.trim() && !line.startsWith("#")) {
      const [tests, name, ...more] = line.trim().split(/\s+/);
      if (!tests || !name || more.length || /^[-+]/.test(line)) troubles.push(`line ${place + 1} should name the tests and the file: ${line}`);
      else parts.push({ tests: tests.split(","), file: name, at: place + 1, old: [], new: [] });
    }
  }
  const mistakes = parts.map((part) => {
    const [old, other] = [part.old.join("\n"), part.new.join("\n")];
    const about = `${short(old)} → ${other ? short(other) : "nothing"}`;
    const mistake = { tests: part.tests, file: part.file, line: 0, from: 0, old, new: other, about };
    const trouble = (what: string) => troubles.push(`line ${part.at}: ${what}`);
    const unfit = troublesWith(part.tests, part.file);
    unfit.forEach(trouble);
    if (!existsSync(join(home, part.file))) return mistake;
    if (!old) trouble("it doesn't say what to replace, in a line that starts with -");
    else if (old === other) trouble("it changes nothing");
    else {
      const text = readFileSync(join(home, part.file), "utf8");
      const times = text.split(old).length - 1;
      if (times !== 1) trouble(`${part.file} has this ${times} times instead of once: ${short(old)}`);
      mistake.from = text.indexOf(old);
      mistake.line = lineAt(text, mistake.from);
    }
    return mistake;
  });
  if (!parts.length) troubles.push("it has no mistakes");
  if (troubles.length) stop(`Nothing was planted, because of ${file}:\n${troubles.join("\n")}`);
  return mistakes;
}

/** Each number of each constant in these Rust files, half as large and twice as large. */
function numbersIn(tests: string[], files: string[]) {
  const mistakes: Mistake[] = [];
  for (const file of files) {
    const text = readFileSync(join(home, file), "utf8");
    for (const { 0: whole, 1: name, 2: value = "", index: at } of text.matchAll(/^ *(?:pub(?:\(\w+\))? )?const ([A-Z][A-Z0-9_]*): .*? =\s([^;]*);/gm)) {
      const start = at + whole.length - 1 - value.length;
      for (const { 0: old, index } of value.matchAll(/(?<!\w|(?<!\.)\.)(0x[\dA-Fa-f_]+|\d[\d_]*(\.\d[\d_]*)?(e-?\d+)?)(?!\w|\.(?!\.))/g)) {
        const number = Number(old.replaceAll("_", ""));
        const isWhole = /^0x|^[\d_]+$/.test(old);
        const others = isWhole ? [Math.floor(number / 2), Math.max(1, number * 2)] : [number / 2, number * 2];
        for (const other of others.filter((other) => other !== number)) {
          const written = isWhole ? `${other}` : other.toString().replace(/^\d+$/, "$&.0");
          const from = start + index;
          mistakes.push({ tests, file, line: lineAt(text, from), from, old, new: written, about: `${name}: ${old} → ${written}` });
        }
      }
    }
  }
  return mistakes;
}

const short = (text: string) => {
  const line = text.trim().replace(/\s+/g, " ");
  return line.length > 70 ? `${line.slice(0, 69)}…` : line;
};

/** The file of some tests, and the name of the ones to run, if it isn't all of them. */
function partsOf(tests: string) {
  const [file = "", ...name] = tests.split("::");
  return { file, name: name.join("::") };
}

/** Whether tests are those of the page or of the engine, or `null` if there is no file with this name. */
function kindOfTests(tests: string) {
  const { file } = partsOf(tests);
  if (existsSync(join(home, page, `tests/${file}.spec.ts`))) return "page";
  return existsSync(join(home, `crates/cli/tests/${file}.rs`)) ? "engine" : null;
}

/** What the tests are built from. They would never see a mistake in another file, and it would look unnoticed. */
const SEEN_BY = {
  page: ["src/", "tests/", "index.html", "vite.config.ts", "../../../design-system/tokens.css"].map((path) => join(page, path)),
  engine: ["crates/cli/", "crates/engine/", "crates/libraw/", "crates/made-up-sequences/", join(page, "tests/choices.json")],
};
/** A file with tests of its own, and their name. */
const TESTS = /^crates\/(?:cli\/tests|app\/page\/tests)\/([^/]+?)(?:\.spec\.ts|\.rs)$/;

/** Why these tests can't be tried on a mistake in this file. */
function troublesWith(tests: string[], file: string) {
  const troubles = existsSync(join(home, file)) ? [] : [`there is no file ${file}`];
  const path = relative(home, resolve(home, file)).replaceAll("\\", "/");
  for (const one of tests) {
    const kind = kindOfTests(one);
    const { file: name, name: single } = partsOf(one);
    if (one.includes("::") && kind !== "page" && !/^\w+(::\w+)*$/.test(single)) troubles.push(`${one} isn't the name of a test`);
    if (kind === "page" && one.includes("::")) troubles.push(`the page's tests only run as whole files: ${name}`);
    else if (!kind) troubles.push(`there are no tests called ${name}`);
    else if (!SEEN_BY[kind].some((seen) => path.startsWith(seen.replaceAll("\\", "/"))) || (TESTS.exec(path)?.[1] ?? name) !== name) {
      troubles.push(`the tests called ${name} are for the ${kind} and never see ${file}`);
    }
    if (name === "real_sequences" && !single && !hasSequences()) troubles.push(`${name} tests nothing: STAR_LINE_TEST_DATA doesn't name a folder with sequences`);
  }
  return troubles;
}

function hasSequences() {
  const folder = process.env.STAR_LINE_TEST_DATA;
  return !!folder && existsSync(folder) && readdirSync(folder, { withFileTypes: true }).some((entry) => entry.isDirectory());
}

/** Makes a copy the same as the repo, with everything that isn't committed. What was built in it stays. */
function bringUpToDate(copy: string) {
  const listed = execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], { cwd: home, encoding: "utf8", maxBuffer: 1e9 });
  const files = listed.split("\0").filter((file) => file && existsSync(join(home, file)));
  const list = `${copy}.json`;
  const before: string[] = existsSync(list) ? JSON.parse(readFileSync(list, "utf8")) : [];
  mkdirSync(copy, { recursive: true });
  writeFileSync(list, JSON.stringify([...new Set([...before, ...files])]));
  for (const file of before) if (!files.includes(file)) rmSync(join(copy, file), { force: true });
  for (const file of files) {
    const [from, to] = [join(home, file), join(copy, file)];
    // Only what differs, so that only that is compiled again.
    if (existsSync(to) && readFileSync(to).equals(readFileSync(from))) continue;
    mkdirSync(dirname(to), { recursive: true });
    copyFileSync(from, to);
  }
  writeFileSync(list, JSON.stringify(files));
  const packages = join(copy, page, "node_modules");
  if (existsSync(join(home, page, "node_modules")) && !existsSync(packages)) symlinkSync(join(home, page, "node_modules"), packages, "junction");
}

function isRunning(program: number) {
  try {
    return process.kill(program, 0);
  } catch {
    return false;
  }
}

const running = new Set<ChildProcess>();
const end = (child: ChildProcess) => {
  try {
    // With everything that it has started, such as a browser. On Windows, that goes on until it is done.
    if (process.platform === "win32") child.kill();
    else process.kill(-child.pid!, "SIGKILL");
  } catch {
    // It has ended by itself.
  }
};
process.on("exit", () => running.forEach(end));
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => process.exit(1));

/** Runs a command and returns whether it succeeded, or "late" if it takes longer than that many seconds. */
function run(command: string, { cwd, seconds, said }: { cwd: string; seconds: number; said: string[] }) {
  return new Promise<boolean | "late">((done) => {
    const child = spawn(command, { cwd, shell: true, detached: process.platform !== "win32" });
    running.add(child);
    let isLate = false;
    const clock = setTimeout(() => {
      isLate = true;
      end(child);
    }, seconds * 1000);
    for (const stream of [child.stdout, child.stderr]) stream.on("data", (some) => said.push(String(some)));
    child.on("close", (code) => {
      clearTimeout(clock);
      running.delete(child);
      done(isLate ? "late" : code === 0);
    });
  });
}

/** The full names of the tests that `file::name` stands for. */
const chosen = new Map<string, string[]>();

/** Finds the tests that `file::name` stands for: those with exactly this name, or else all with it in their names. */
async function choose(tests: string, copy: string) {
  const { file, name } = partsOf(tests);
  const list = async (which: string) => {
    const said: string[] = [];
    await run(`cargo test --quiet --locked --package star-line-cli --test ${file} -- --list ${which}`, { cwd: copy, seconds: LONG, said });
    return [...said.join("").matchAll(/^(\S+): test$/gm)].map(([, found]) => found!);
  };
  const [all, ignored] = [await list(""), await list("--ignored")];
  const exact = all.filter((one) => `::${one}`.endsWith(`::${name}`));
  const found = (exact.length ? exact : all.filter((one) => one.includes(name))).filter((one) => !ignored.includes(one));
  // Without a test, every mistake would look unnoticed.
  if (!found.length) stop(`Nothing was planted, because no test runs that is called ${tests}.`);
  console.log(`${tests} runs ${found.join(", ")}`);
  chosen.set(tests, found);
}

/** The commands that build and run these tests in a copy. */
function commandsFor(tests: string[], number: number) {
  const copy = join(planted, `${number}`);
  const [engine, inPage] = [tests.filter((name) => kindOfTests(name) === "engine"), tests.filter((name) => kindOfTests(name) === "page")];
  const cargo = (names: string[]) => `cargo test --quiet --locked --package star-line-cli ${names.map((name) => `--test ${partsOf(name).file}`).join(" ")}`;
  const whole = engine.filter((name) => !partsOf(name).name);
  // Each in a run of its own, because a name counts for all files of a run.
  const single = engine.filter((name) => partsOf(name).name).map((name) => `${cargo([name])} -- --show-output --exact ${chosen.get(name)?.join(" ")}`);
  // Some tests fail now and then on a busy computer. A mistake makes them fail each time, and one such test is enough.
  const playwright = `npx playwright test --retries 2 --max-failures 1 ${inPage.map((name) => `tests/${name}.spec.ts`).join(" ")}`;
  return [
    ...[...(whole.length ? [cargo(whole)] : []), ...single].map((run) => ({ cwd: copy, build: `${cargo(engine)} --no-run`, run })),
    ...(inPage.length ? [{ cwd: join(copy, page), build: "npm run --silent types && npm run --silent build", run: playwright }] : []),
  ];
}

const LONG = 1800; // seconds, for what only has to end at some time

/** Whether these tests can be built in a copy as it is now. */
async function builds(number: number, tests: string[], said: string[]) {
  for (const { cwd, build } of commandsFor(tests, number)) {
    if ((await run(build, { cwd, seconds: LONG, said })) !== true) return false;
  }
  return true;
}

/** Whether the tests notice what is in a copy now. */
async function test(number: number, tests: string[], seconds: number, said: string[]): Promise<Outcome> {
  if (!(await builds(number, tests, said))) return "not built";
  for (const { cwd, run: command } of commandsFor(tests, number)) {
    const passed = await run(command, { cwd, seconds, said });
    if (passed !== true) return passed === "late" ? "not finished" : "noticed";
  }
  return "not noticed";
}

const [what, first = "", ...files] = process.argv.slice(2);
if (what !== "list") {
  const troubles = files.flatMap((file) => (file.endsWith(".rs") ? troublesWith(first.split(","), file) : [`mistakes in ${file} need a list`]));
  if (first.includes("::")) troubles.push("single tests, with ::, need a list");
  if (troubles.length) stop(`Nothing was planted:\n${[...new Set(troubles)].join("\n")}`);
}
if (what === "check") process.exit();
const mistakes = what === "list" ? readList(first) : numbersIn(first.split(","), files);
if (!mistakes.length) {
  console.log("There are no constants with a number in these files.");
  process.exit();
}
if (mistakes.some(({ tests }) => tests.some((name) => kindOfTests(name) === "page")) && !existsSync(join(home, page, "node_modules"))) {
  stop(`The page's packages aren't there yet. In ${page}, run: npm ci`);
}

// Without a graphics card, its tests are skipped, and nothing would notice a mistake there.
if (mistakes.some(({ file }) => /graphics_card|\.wgsl$/.test(file))) process.env.STAR_LINE_NEEDS_GRAPHICS_CARD = "1";

// Two at the same time would change each other's copies.
const lockFile = join(planted, "running");
if (existsSync(lockFile) && isRunning(Number(readFileSync(lockFile, "utf8")))) stop("Somebody is planting mistakes in this repo already. Wait for that to end.");
mkdirSync(planted, { recursive: true });
writeFileSync(lockFile, `${process.pid}`);
process.on("exit", () => rmSync(lockFile, { force: true }));

const copies = Array.from({ length: Math.min(atOnce, mistakes.length) }, (_, place) => place + 1);
for (const number of copies) bringUpToDate(join(planted, `${number}`));
const logs = join(planted, "said");
rmSync(logs, { recursive: true, force: true });
mkdirSync(logs);

/** Goes through some work in all copies at the same time. */
const inCopies = <T>(work: T[], go: (one: T, copy: number) => Promise<void>) =>
  Promise.all(
    copies.map(async (copy) => {
      for (let one = work.shift(); one !== undefined; one = work.shift()) await go(one, copy);
    }),
  );

// Without a mistake, the tests have to pass, or everything would look noticed. Each of them runs once for that.
const all = [...new Set(mistakes.flatMap(({ tests }) => tests))];
// The first time, building takes a minute or two for each copy.
await Promise.all(
  copies.map(async (copy) => {
    const said: string[] = [];
    if (!(await builds(copy, all, said))) stop(`Without a mistake, this can't be built:\n${said.join("")}`);
  }),
);
for (const tests of all) if (partsOf(tests).name) await choose(tests, join(planted, "1"));
/** How many seconds each file with tests, or each single test, takes. */
const lengths = new Map<string, number>();
await inCopies([...all], async (name, copy) => {
  const said: string[] = [];
  const started = Date.now();
  if ((await test(copy, [name], LONG, said)) !== "not noticed") stop(`Without a mistake, these tests have to pass, and they don't: ${name}\n${said.join("")}`);
  // A test that skips itself passes, and every mistake would look unnoticed.
  const skipped = partsOf(name).name && /^skipped: .*/m.exec(said.join(""));
  if (skipped) stop(`Nothing was planted, because ${name} tests nothing here. It says: ${skipped[0]}`);
  lengths.set(name, (Date.now() - started) / 1000);
});
const lengthOf = ({ tests }: Mistake) => tests.reduce((sum, name) => sum + lengths.get(name)!, 0);
const seconds = mistakes.reduce((sum, mistake) => sum + lengthOf(mistake) + 10, 0); // with building
console.log(`${mistakes.length} mistakes, about ${Math.ceil(seconds / copies.length / 60)} minutes.`);

const results: Record<Outcome, string[]> = { "not noticed": [], "not finished": [], "not built": [], noticed: [] };
await inCopies([...mistakes.entries()], async ([place, mistake], copy) => {
  const file = join(planted, `${copy}`, mistake.file);
  const text = readFileSync(file, "utf8");
  const said: string[] = [];
  writeFileSync(file, text.slice(0, mistake.from) + mistake.new + text.slice(mistake.from + mistake.old.length));
  // With less time, slow tests would never get to the one that notices the mistake.
  const result = await test(copy, mistake.tests, lengthOf(mistake) * 3 + 30, said);
  writeFileSync(file, text);
  // The same mistake can be there once for each single test.
  const by = mistake.tests.some((name) => partsOf(name).name) ? `  by ${mistake.tests.join(",")}` : "";
  const line = `${mistake.file}:${mistake.line}: ${mistake.about}${by}`;
  const log = `${place + 1}.txt`;
  writeFileSync(join(logs, log), `${line}\n${result}\n\n${said.join("")}`);
  results[result].push(`${line}  (${log})`);
  console.log(`${result.padEnd(12)} ${line}`);
});

for (const [outcome, about] of [
  ["not built", "Couldn't be built, so nobody knows whether a test notices them:"],
  ["not finished", "Not finished in time, so nobody knows whether a test notices them:"],
] as const) {
  if (results[outcome].length) console.log([about, ...results[outcome]].join("\n"));
}
console.log(`Noticed: ${results.noticed.length}. Not noticed: ${results["not noticed"].length}. What the tests said is in target/planted/said.`);
for (const line of results["not noticed"]) console.log(line);
