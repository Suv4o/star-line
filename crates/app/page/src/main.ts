import "@fontsource-variable/ubuntu-sans/wght.css";
import "../../../../design-system/tokens.css";
import "./style.css";

import { chooseFolder, onDrop, openFolder, type LeftOutFrame, type Opened, type Progress, type Report } from "./engine.ts";
import { text } from "./text.ts";
import { element, folderIcon, starTrails } from "./elements.ts";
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
const picture = element(
  "main",
  { id: "picture", hidden: true },
  element("header", {}, name, notes, zoom, wholeButton, at100Button, openButton),
  surround,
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

async function open(folder: string) {
  if (working) {
    workNote.hidden = false;
    return;
  }
  working = true;
  const folderName = folder.split(/[/\\]/).findLast((part) => part !== "") ?? folder;
  trouble.hidden = true;
  workTitle.textContent = text.stacking(folderName);
  showProgress({ step: "looking", frames_done: 0, frames: 0 });
  workNote.hidden = true;
  for (const button of [chooseButton, openButton]) button.disabled = true;
  work.hidden = false;
  try {
    show(folderName, await openFolder(folder, showProgress));
  } catch (reason) {
    say(String(reason));
  } finally {
    working = false;
    work.hidden = true;
    for (const button of [chooseButton, openButton]) button.disabled = false;
  }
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

function show(folderName: string, opened: Opened) {
  viewer?.close();
  welcome.hidden = true;
  picture.hidden = false;
  name.textContent = name.title = folderName;
  notes.replaceChildren(...notesOn(opened.report));
  notes.title = [...notes.children].map((note) => note.textContent).join(" · ");
  viewer = new Viewer(surround, opened.picture, text.picture(folderName), (now, whole) => {
    zoom.textContent = text.zoom(now);
    wholeButton.setAttribute("aria-pressed", String(whole));
    at100Button.setAttribute("aria-pressed", String(now === 1));
  });
}

/** What the user has to know about the stack. The full list of what the engine noticed comes later. */
function notesOn(report: Report): HTMLElement[] {
  const { frames_used, order, frames_left_out, files_ignored, cameras, graphics_card_trouble } = report;
  const notes = [element("span", {}, text.frames(frames_used.length))];
  if (!order.sure) notes.push(element("span", {}, text.orderNotCertain));
  if (frames_left_out.length > 0) {
    const reasons = frames_left_out.map(reasonFor).join("\n");
    notes.push(element("span", { title: reasons }, text.framesLeftOut(frames_left_out.length)));
  }
  if (files_ignored.length > 0) {
    notes.push(element("span", { title: files_ignored.join("\n") }, text.filesNotUsed(files_ignored.length)));
  }
  for (const camera of cameras) {
    if (!camera.tested) notes.push(element("span", {}, text.notTestedYet(camera.name)));
  }
  if (graphics_card_trouble !== null) {
    notes.push(element("span", { title: graphics_card_trouble }, text.withoutGraphicsCard));
  }
  return notes;
}

function reasonFor(frame: LeftOutFrame): string {
  switch (frame.reason) {
    case "same_frame":
      return text.sameFrame(frame.file, frame.as);
    case "other_camera":
      return text.otherCamera(frame.file);
    case "maybe_other_camera":
      return text.maybeOtherCamera(frame.file);
  }
}

/** Shows what went wrong. The engine's messages start in lower case. */
function say(message: string) {
  troubleText.textContent = message.charAt(0).toUpperCase() + message.slice(1);
  trouble.hidden = false;
}
