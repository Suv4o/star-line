import { element } from "./elements.ts";
import type { Night, Photo } from "./night.ts";
import { text } from "./text.ts";

/** How far the keys for a whole page go. */
const PAGE = 10;

/** All marks together are never wider than this part of the time line. With more, a night with many pauses would hide its frames. */
const MOST_FOR_MARKS = 0.25;

/** Frames narrower than this have no gaps between them. Uneven gaps would look like a pattern in the night. */
const NARROW = 3;

type Mark = "pause" | "missing" | "settings" | "clock" | "bump";

/** Every photo of a night along the bottom of the window. One of them is always selected. */
export class TimeLine {
  readonly element: HTMLElement;
  private readonly line = element("div", { className: "line", tabIndex: 0, role: "listbox", ariaLabel: text.timeLine });
  private readonly about = element("p", {});
  private readonly state = element("p", {});
  private readonly button = element("button", {});
  private readonly key = element("ul", { ariaLabel: text.marks });
  private readonly start = element("span", {});
  private readonly end = element("span", {});
  private night: Night | null = null;
  private frames: HTMLElement[] = [];
  private place = 0;
  private isLocked = false;

  /** `onSelect` is told the place that is selected, and `onChange` when the user has changed which frames are used. */
  constructor(private readonly tell: { onSelect(place: number): void; onChange(): void }) {
    const details = element("section", { className: "details", ariaLabel: text.selectedFrame }, element("div", {}, this.about, this.state), this.button);
    this.about.setAttribute("aria-live", "polite");
    this.state.setAttribute("aria-live", "polite");
    this.element = element("footer", {}, details, this.line, element("div", { className: "scale" }, this.start, this.key, this.end));
    this.listen();
  }

  /** Shows a night with its first photo selected, or with the one at `place`. */
  show(night: Night, place = 0) {
    this.night = night;
    this.place = place;
    this.draw();
  }

  get selected(): Photo | null {
    return this.night?.photos[this.place] ?? null;
  }

  /** During a stack, frames can be looked at but not changed. */
  lock(isLocked: boolean) {
    this.isLocked = isLocked;
    this.describe();
  }

  select(place: number) {
    if (!this.night) return;
    this.frames[this.place]?.setAttribute("aria-selected", "false");
    this.place = Math.min(Math.max(place, 0), this.night.photos.length - 1);
    const frame = this.frames[this.place]!;
    frame.setAttribute("aria-selected", "true");
    this.line.setAttribute("aria-activedescendant", frame.id);
    this.describe();
    this.tell.onSelect(this.place);
  }

  private draw() {
    const { photos } = this.night!;
    this.frames = photos.map((_, place) => {
      const frame = element("div", { id: `frame-${place + 1}`, className: "frame", role: "option" });
      frame.setAttribute("aria-selected", "false");
      return frame;
    });
    this.line.replaceChildren(...photos.flatMap((photo, place) => [...marksBefore(photo).map(draw), this.frames[place]!]));
    this.start.textContent = text.clock(photos[0]!.taken);
    this.end.textContent = text.clock(photos.at(-1)!.taken);
    this.fitFrames();
    this.select(this.place);
    this.update();
  }

  /** Shows which frames are used now. */
  update() {
    const night = this.night!;
    const has = new Set<string>(night.photos.flatMap(marksBefore));
    for (const [place, photo] of night.photos.entries()) {
      const leftOut = night.leftOut(photo);
      const frame = this.frames[place]!;
      frame.classList.toggle("left-out", leftOut !== null);
      const isDrifting = leftOut === null && photo.drift !== null;
      frame.classList.toggle("drift", isDrifting);
      if (isDrifting) has.add("drift");
      frame.ariaLabel = text.onTimeLine(place + 1, photo.file, leftOut);
      has.add(leftOut === null ? "frame" : "left-out");
    }
    const explained = Object.entries(text.markNames).filter(([mark]) => has.has(mark));
    this.key.replaceChildren(
      ...explained.map(([mark, name]) => {
        const sample = element("i", { className: mark === "left-out" || mark === "drift" ? `frame ${mark}` : mark });
        return element("li", {}, sample, name);
      }),
    );
    this.describe();
  }

  /** Makes room for the frames if there are many marks, and leaves no space between frames that are too narrow for it. */
  private fitFrames() {
    const width = this.line.clientWidth;
    this.line.classList.toggle("narrow", width < NARROW * this.frames.length);
    const marks = this.line.querySelectorAll("i");
    this.line.classList.remove("crowded");
    const natural = [...marks].reduce((sum, mark) => sum + mark.offsetWidth, 0);
    this.line.classList.toggle("crowded", natural > MOST_FOR_MARKS * width);
    this.line.style.setProperty("--mark", `${(MOST_FOR_MARKS * width) / marks.length}px`);
  }

  private toggle() {
    const photo = this.selected;
    if (!this.night || !photo || this.isLocked) return;
    const isUsed = this.night.isUsed(photo);
    if (!isUsed && !this.night.canBeUsed(photo)) return;
    this.night.setUsed(photo, !isUsed);
    this.update();
    this.tell.onChange();
  }

  private describe() {
    if (!this.night) return;
    const { photos } = this.night;
    const photo = photos[this.place]!;
    const leftOut = this.night.leftOut(photo);
    this.about.replaceChildren(element("strong", {}, text.frameOf(this.place + 1, photos.length)), ` · ${text.about(photo)}`);
    this.about.title = this.about.textContent!;
    this.state.textContent = text.stateOf(photo, leftOut);
    this.state.title = this.state.textContent;
    this.button.textContent = leftOut === null ? text.leaveOut : text.useThis;
    this.button.disabled = this.isLocked || (leftOut !== null && !this.night.canBeUsed(photo));
  }

  private listen() {
    const resizes = new ResizeObserver(() => this.fitFrames());
    resizes.observe(this.line);
    this.button.addEventListener("click", () => this.toggle());
    this.line.addEventListener("dblclick", () => this.toggle());
    this.line.addEventListener("keydown", (event) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        if (!event.repeat) this.toggle();
        return;
      }
      const places: Record<string, number> = {
        ArrowLeft: this.place - 1,
        ArrowRight: this.place + 1,
        PageUp: this.place - PAGE,
        PageDown: this.place + PAGE,
        Home: 0,
        End: Infinity,
      };
      const place = places[event.key];
      if (place === undefined) return;
      event.preventDefault();
      this.select(place);
    });

    let middles: number[] = [];
    const selectAt = (x: number) => {
      const next = middles.findIndex((middle) => middle >= x);
      const after = next < 0 ? middles.length - 1 : next;
      const isBeforeCloser = after > 0 && x - middles[after - 1]! < middles[after]! - x;
      this.select(isBeforeCloser ? after - 1 : after);
    };
    this.line.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      this.line.setPointerCapture(event.pointerId);
      middles = this.frames.map((frame) => {
        const { left, width } = frame.getBoundingClientRect();
        return left + width / 2;
      });
      selectAt(event.clientX);
    });
    this.line.addEventListener("pointermove", (event) => {
      if (this.line.hasPointerCapture(event.pointerId)) selectAt(event.clientX);
    });
  }
}

/** What is marked in front of a photo, from left to right. */
function marksBefore({ before }: Photo): Mark[] {
  const marks: Mark[] = [];
  if (before.pause > 0 || before.isEither) marks.push("pause");
  if (before.missing > 0) marks.push("missing");
  if (before.hasNewClock) marks.push("clock");
  if (before.hasNewSettings) marks.push("settings");
  if (before.bump > 0) marks.push("bump");
  return marks;
}

const draw = (mark: Mark) => element("i", { className: mark, ariaHidden: "true" });
