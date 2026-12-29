import "@fontsource-variable/ubuntu-sans/wght.css";
import "../../../../design-system/tokens.css";
import "./style.css";

import { chooseFolder, onDrop, stackPhotos, type Picture, type Progress, type Report } from "./engine.ts";
import { text } from "./text.ts";
import { element, folderIcon, starTrails } from "./elements.ts";
import { Night, type Choices } from "./night.ts";
import { Noticed } from "./noticed.ts";
import { TimeLine } from "./time-line.ts";
import { Viewer } from "./viewer.ts";

const chooseButton = element("button", { className: "main large" }, folderIcon(), text.choose);
const welcome = element(
  "main",
  { id: "welcome" },
  starTrails(),
  element(
    "div",
    { className: "middle" },
    element("h1", {}, text.name),
    element("p", { className: "promise" }, text.promise),
    element("div", { id: "drop" }, element("h2", {}, text.drop), chooseButton, element("p", {}, text.privacy)),
  ),
);

const name = element("h1", {});
const notes = element("p", { className: "notes" });
const zoom = element("output", {});
const wholeButton = element("button", {}, text.wholePicture);
const at100Button = element("button", {}, text.at100);
const openButton = element("button", {}, folderIcon(), text.open);
const surround = element("div", { className: "surround" });
const stackButton = element("button", { className: "main" }, text.stackAgain);
const changed = element("section", { className: "changed", hidden: true }, element("p", {}, text.changed), stackButton);
const timeLine = new TimeLine({ onSelect: (place) => noticed.selected(place), onChange: showChoices });
const noticed = new Noticed({
  go: (place) => timeLine.select(place),
  setUsed(photos, isWanted) {
    for (const photo of photos) shown?.night.setUsed(photo, isWanted);
    timeLine.update();
    showChoices();
  },
});
const panel = element("aside", {}, changed, noticed.element);
const picture = element(
  "main",
  { id: "picture", hidden: true },
  element("header", {}, name, notes, zoom, wholeButton, at100Button, openButton),
  surround,
  panel,
  timeLine.element,
);

const workTitle = element("h2", {});
const workStep = element("p", {});
const workNote = element("p", { hidden: true }, text.waitForThisOne);
const workBar = element("progress", {});
const work = element("section", { id: "work", hidden: true }, workTitle, workBar, workStep, workNote);
work.setAttribute("aria-live", "polite");

const troubleText = element("p", {});
const closeButton = element("button", {}, text.close);
const trouble = element("section", { id: "trouble", hidden: true }, troubleText, closeButton);
troubleText.setAttribute("role", "alert");

let viewer: Viewer | null = null;
let working = false;
/** What the window shows. */
let shown: { folder: string; night: Night; report: Report } | null = null;
/** Nothing may start another stack while one is running. */
const buttonsForStacks = [chooseButton, openButton, stackButton];

for (const button of [chooseButton, openButton]) {
  button.addEventListener("click", async () => {
    try {
      const folder = await chooseFolder();
      if (folder !== null) await open(folder);
    } catch (reason) {
      say(String(reason));
    }
  });
}
stackButton.addEventListener("click", () => {
  if (shown) void stack(shown.folder, shown.night.choices);
});
wholeButton.addEventListener("click", () => viewer?.showWhole());
at100Button.addEventListener("click", () => viewer?.showAt100());
closeButton.addEventListener("click", () => (trouble.hidden = true));

const listening = onDrop(
  (isOver) => document.body.classList.toggle("dropping", isOver),
  ([folder, ...others]) => {
    if (folder === undefined || others.length > 0) say(text.dropOneFolder);
    else void open(folder);
  },
);
// The page only asks for a folder once it can take one.
void listening
  .catch((reason) => say(String(reason)))
  .finally(() => document.body.append(welcome, picture, element("div", { id: "messages" }, trouble, work)));

const open = (folder: string) => stack(folder, { leave_out: [], bring_back: [] });

async function stack(folder: string, choices: Choices) {
  if (working) {
    workNote.hidden = false;
    return;
  }
  const folderName = folder.split(/[/\\]/).findLast((part) => part !== "") ?? folder;
  trouble.hidden = true;
  workTitle.textContent = text.stacking(folderName);
  showProgress({ step: "looking", frames_done: 0, frames: 0 });
  workNote.hidden = true;
  setWorking(true);
  work.hidden = false;
  try {
    const { picture, report } = await stackPhotos({ photos: folder, ...choices }, showProgress);
    show(folder, folderName, picture, report, choices);
  } catch (reason) {
    say(String(reason));
  } finally {
    setWorking(false);
    work.hidden = true;
  }
}

function setWorking(isWorking: boolean) {
  working = isWorking;
  for (const button of buttonsForStacks) button.disabled = isWorking;
  timeLine.lock(isWorking);
  noticed.lock(isWorking);
}

function showProgress({ step, frames_done, frames }: Progress) {
  const isLooking = step === "looking";
  if (isLooking && frames_done === 0) workStep.textContent = text.gettingReady;
  else if (isLooking) workStep.textContent = text.framesLookedAt(frames_done, frames);
  else if (frames_done < frames) workStep.textContent = text.framesStacked(frames_done, frames);
  else workStep.textContent = text.finishing;
  // Both steps take about as long, so each is half of the bar.
  workBar.max = Math.max(2 * frames, 1);
  workBar.value = isLooking ? frames_done : frames + frames_done;
}

function show(folder: string, folderName: string, stacked: Picture, report: Report, choices: Choices) {
  viewer?.close();
  welcome.hidden = true;
  picture.hidden = false;
  name.textContent = name.title = folderName;
  notes.textContent = text.frames(report.frames_used.length, report.time_line.length);
  const night = new Night(report, choices);
  // After another stack of the same photos, the user is still where they were.
  const selected = shown?.folder === folder ? timeLine.selected?.file : undefined;
  shown = { folder, night, report };
  timeLine.show(night, Math.max(night.photos.findIndex(({ file }) => file === selected), 0));
  showChoices();
  viewer = new Viewer(surround, stacked, text.picture(folderName), (now, whole) => {
    zoom.textContent = text.zoom(now);
    wholeButton.setAttribute("aria-pressed", String(whole));
    at100Button.setAttribute("aria-pressed", String(now === 1));
  });
}

/** Shows what follows from the user's choices around the time line. */
function showChoices() {
  if (!shown) return;
  noticed.show(shown.night, shown.report);
  changed.hidden = !shown.night.isChanged;
}

/** Shows what went wrong. The engine's messages start in lower case. */
function say(message: string) {
  troubleText.textContent = message.charAt(0).toUpperCase() + message.slice(1);
  trouble.hidden = false;
}
