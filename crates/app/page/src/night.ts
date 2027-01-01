import type { CameraMove, PhotoTaken, Project, Reason, Report } from "./engine.ts";

/** A photo on the time line. */
export interface Photo extends PhotoTaken {
  /** What happened between the photo before it and this one. */
  before: Step;
  /** Whether somebody stopped it, or started it by hand. Its exposure is shorter than those around it. */
  isCutShort: boolean;
  /** The slow movement of the camera that this frame is part of. */
  drift: CameraMove | null;
}

export interface Step {
  /** For how many seconds the camera paused, or 0. */
  pause: number;
  missing: number;
  /** Whether the camera paused or frames are missing, and nobody knows which. */
  isEither: boolean;
  hasNewSettings: boolean;
  hasNewClock: boolean;
  /** By how many pixels the picture moved because somebody bumped into the camera, or 0. */
  bump: number;
}

/** What didn't happen on most steps. */
const nothing: Step = { pause: 0, missing: 0, isEither: false, hasNewSettings: false, hasNewClock: false, bump: 0 };

/** The names of the photos that the user has decided about. */
export type Choices = Omit<Project, "photos">;

/**
 * The photos of one folder, and which of them the user wants in the picture. What a choice means is there twice: the
 * engine has the same rules in `sequence.rs`.
 */
export class Night {
  /** In the order they were taken. */
  readonly photos: Photo[];
  private readonly inPicture: Set<string>;
  private readonly leaveOut: Set<string>;
  private readonly bringBack: Set<string>;
  /** The photos that show the same frame, by the name of the one that counts. */
  private readonly same = new Map<string, Photo[]>();

  /** The report is on the stack that was made with these choices. */
  constructor(report: Report, choices: Choices) {
    this.inPicture = new Set(report.frames_used);
    this.leaveOut = new Set(choices.leave_out);
    this.bringBack = new Set(choices.bring_back);

    const cutShort = new Set(report.settings_changes.map((change) => change.cut_short));
    this.photos = report.time_line.map((photo) => ({ ...photo, before: { ...nothing }, isCutShort: cutShort.has(photo.file), drift: null }));
    for (const photo of this.photos) {
      const same = this.same.get(original(photo));
      if (same) same.push(photo);
      else this.same.set(original(photo), [photo]);
    }

    const places = new Map(this.photos.map(({ file }, place) => [file, place]));
    const before = ({ between: [, after] }: { between: [string, string] }) => this.photos[places.get(after)!]!.before;
    for (const one of report.breaks) {
      const step = before(one);
      step.pause = one.pause_seconds ?? 0;
      step.missing = one.missing_frames ?? 0;
      step.isEither = one.missing_frames === null;
    }
    for (const change of report.settings_changes) before(change).hasNewSettings = change.cut_short === null;
    for (const change of report.clock_changes) before(change).hasNewClock = true;
    for (const move of report.camera_movement?.moves ?? []) {
      const [first, last] = move.between.map((file) => places.get(file)!) as [number, number];
      if (move.kind === "bump") before(move).bump = move.pixels;
      else for (const photo of this.photos.slice(first, last + 1)) photo.drift = move;
    }
  }

  /** What the engine has to be told. */
  get choices(): Choices {
    return { leave_out: [...this.leaveOut], bring_back: [...this.bringBack] };
  }

  /** Whether the picture was made with other photos. */
  get isChanged(): boolean {
    return this.photos.some((photo) => this.isUsed(photo) !== this.inPicture.has(photo.file));
  }

  /** Follows the engine: of photos that show the same, those that were brought back take the place of the others. */
  isUsed(photo: Photo): boolean {
    const isBroughtBack = this.same.get(original(photo))!.some(({ file }) => this.bringBack.has(file));
    if (isBroughtBack) return this.bringBack.has(photo.file);
    return photo.automatic === null && !this.leaveOut.has(photo.file);
  }

  /** What happened before each photo. Before the first frame that is used and after the last one, nothing shows in the picture. */
  get stepsInPicture(): Step[] {
    const first = this.photos.findIndex((photo) => this.isUsed(photo));
    const last = this.photos.findLastIndex((photo) => this.isUsed(photo));
    return this.photos.map(({ before }, place) => (first >= 0 && place > first && place <= last ? before : nothing));
  }

  /** Why a photo isn't used, or `null` if it is. */
  leftOut(photo: Photo): Reason | null {
    if (this.isUsed(photo)) return null;
    const instead = this.same.get(original(photo))!.find((other) => this.isUsed(other));
    if (instead) return { reason: "same_frame", as: instead.file };
    return photo.automatic ?? { reason: "your_choice" };
  }

  /** Two cameras are never mixed. */
  canBeUsed(photo: Photo): boolean {
    const counts = this.photos.find(({ file }) => file === original(photo))!;
    return counts.automatic?.reason !== "other_camera";
  }

  setUsed(photo: Photo, isWanted: boolean) {
    const same = this.same.get(original(photo))!;
    if (isWanted) {
      for (const { file } of same) {
        this.bringBack.delete(file);
        this.leaveOut.delete(file);
      }
      if (!this.isUsed(photo)) this.bringBack.add(photo.file);
    } else {
      this.bringBack.delete(photo.file);
      // Nor do they want the one that shows the same, and would now take its place.
      for (const one of same) if (this.isUsed(one)) this.leaveOut.add(one.file);
    }
  }
}

/** The name of the photo that counts, of all that show the same frame. */
const original = ({ file, automatic }: Photo) => (automatic?.reason === "same_frame" ? automatic.as : file);
