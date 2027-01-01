import { element } from "./elements.ts";
import type { Reason, Report } from "./engine.ts";
import type { Night, Photo, Step } from "./night.ts";
import { text } from "./text.ts";

/** Something that the engine found, in one line. */
interface Line {
  words: string;
  more?: string;
  title?: string;
  /** Where on the time line it is about. Clicking the line goes from one to the next. */
  places?: number[];
  /** What another button does with all of these photos. */
  change?: { photos: Photo[]; isUse: boolean };
}

interface Actions {
  /** Selects a photo on the time line. */
  go(place: number): void;
  /** Uses photos or leaves them out. */
  setUsed(photos: Photo[], isWanted: boolean): void;
}

/** "What the app noticed": a list in plain words, next to the picture. */
export class Noticed {
  private readonly list = element("ul", {});
  private readonly nothing = element("p", {}, text.nothingUnusual);
  readonly element = element("section", { className: "noticed", ariaLabel: text.noticed }, element("h2", {}, text.noticed), this.list, this.nothing);
  private lines: { places: number[]; at: HTMLElement }[] = [];
  private changes: HTMLButtonElement[] = [];
  private place = 0;
  private isLocked = false;

  constructor(private readonly actions: Actions) {}

  show(night: Night, report: Report) {
    const buttons = () => [...this.list.querySelectorAll("button")];
    const focused = buttons().findIndex((button) => button === document.activeElement);
    this.lines = [];
    this.changes = [];
    const lines = linesOn(night, report);
    this.list.replaceChildren(...lines.map((line) => this.draw(line)));
    this.nothing.hidden = lines.length > 0;
    this.selected(this.place);
    this.lock(this.isLocked);
    // The keyboard stays where it was, although the button is a new one.
    if (focused >= 0) buttons()[focused]?.focus();
  }

  /** The user is now at this place on the time line. */
  selected(place: number) {
    this.place = place;
    for (const { places, at } of this.lines) {
      const number = places.indexOf(place) + 1;
      at.textContent = number > 0 && places.length > 1 ? text.of(number, places.length) : "";
    }
  }

  lock(isLocked: boolean) {
    this.isLocked = isLocked;
    for (const button of this.changes) button.disabled = isLocked;
  }

  private draw({ words, more, title, places, change }: Line): HTMLLIElement {
    const contents = [element("span", {}, words), ...(more ? [element("small", {}, more)] : [])];
    const line = element("li", { title: title ?? "" });
    if (places) {
      const at = element("output", {});
      const button = element("button", { className: "to-frame" }, element("div", {}, ...contents), at);
      // The next place after the one that is selected, or the first.
      button.addEventListener("click", () => this.actions.go(places.find((place) => place > this.place) ?? places[0]!));
      this.lines.push({ places, at });
      line.append(button);
    } else {
      line.append(element("div", {}, ...contents));
    }
    if (change) {
      const { photos, isUse } = change;
      const button = element("button", { className: "small" }, text.changeAll(photos.length, isUse));
      button.addEventListener("click", () => this.actions.setUsed(photos, isUse));
      this.changes.push(button);
      line.append(button);
    }
    return line;
  }
}

function linesOn(night: Night, report: Report): Line[] {
  const { photos } = night;
  const lines: Line[] = [];
  if (!report.order.sure) lines.push({ words: text.orderNotCertain, more: text.checkTheOrder });

  const placesOf = (some: Photo[]) => some.map((photo) => photos.indexOf(photo));
  for (const kind of Object.keys(text.leftOutKinds) as Reason["reason"][]) {
    const words = text.leftOutKinds[kind];
    // Of photos that show the same, only one can take the place of the others.
    const isOneByOne = kind === "same_frame";
    const leftOut = photos.filter((photo) => night.leftOut(photo)?.reason === kind);
    if (leftOut.length > 0) {
      const canChange = !isOneByOne && leftOut.every((photo) => night.canBeUsed(photo));
      const change = canChange ? { photos: leftOut, isUse: true } : undefined;
      lines.push({ words: words.leftOut(leftOut.length), more: words.more, places: placesOf(leftOut), change });
    }
    const broughtBack = photos.filter((photo) => photo.automatic?.reason === kind && night.isUsed(photo));
    if (broughtBack.length > 0) {
      const change = isOneByOne ? undefined : { photos: broughtBack, isUse: false };
      lines.push({ words: text.broughtBack(words.name(broughtBack.length)), places: placesOf(broughtBack), change });
    }
  }

  const steps = night.stepsInPicture;
  const where = (is: (step: Step) => boolean) => steps.flatMap((step, place) => (is(step) ? [place] : []));
  const add = (places: number[], words: (places: number) => string, more?: string) => {
    if (places.length > 0) lines.push({ words: words(places.length), more, places });
  };
  const missing = steps.reduce((sum, step) => sum + step.missing, 0);
  add(where((step) => step.pause > 0), (places) => text.pauses(places, Math.max(...steps.map((step) => step.pause))));
  add(where((step) => step.missing > 0), () => text.missingFrames(missing));
  add(where((step) => step.isEither), text.pausesOrMissingFrames);
  add(where((step) => step.hasNewSettings), text.settingsChanged, text.evenedOut);
  add(placesOf(photos.filter((photo) => photo.isCutShort && night.isUsed(photo))), text.cutShort, text.evenedOut);
  add(where((step) => step.hasNewClock), text.clockChanged);
  add(where((step) => step.bump > 0), (places) => text.bumped(places, Math.max(...steps.map((step) => step.bump))), text.straightened);
  const drifts = [...new Set(photos.flatMap((photo) => (photo.drift && night.isUsed(photo) ? [photo.drift] : [])))];
  const starts = drifts.map((drift) => photos.findIndex((photo) => photo.drift === drift && night.isUsed(photo)));
  add(starts, (places) => text.movedSlowly(places, Math.max(...drifts.map(({ pixels }) => pixels))), text.straightened);
  if (report.camera_movement === null) lines.push({ words: text.movementUnknown, more: text.staysAsItIs });

  const { files_ignored, cameras, graphics_card_trouble } = report;
  if (files_ignored.length > 0) {
    lines.push({ words: text.filesNotUsed(files_ignored.length), more: text.someOf(files_ignored), title: files_ignored.join("\n") });
  }
  if (!report.photos_are_raw) lines.push({ words: text.notRaw, more: text.limitsOfFinishedPhotos });
  for (const { name, tested } of cameras) {
    if (!tested) lines.push({ words: text.notTestedYet(name), more: text.reportWhatLooksWrong });
  }
  if (graphics_card_trouble !== null) lines.push({ words: text.withoutGraphicsCard, more: text.onlySlower(graphics_card_trouble) });
  return lines;
}
