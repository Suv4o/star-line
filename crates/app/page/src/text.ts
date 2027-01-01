// Everything the page says, in one place, so that translations can follow. The engine words its own messages.

import type { PhotoTaken, Reason } from "./engine.ts";
import type { Photo, Step } from "./night.ts";

const count = (number: number, one: string, more: string) => `${number} ${number === 1 ? one : more}`;

const times = (number: number) => ["once", "twice"][number - 1] ?? `${number} times`;

/** Up to two digits after the point, and only if they are needed. */
const short = (number: number) => String(Number(number.toFixed(2)));

const pixels = (number: number) => count(Number(number.toFixed(1)), "pixel", "pixels");

function duration(seconds: number): string {
  const whole = Math.round(seconds);
  const parts = [
    [Math.floor(whole / 86_400), "d"],
    [Math.floor(whole / 3600) % 24, "h"],
    [Math.floor(whole / 60) % 60, "min"],
    [whole % 60, "s"],
  ] as const;
  const first = parts.findIndex(([number]) => number > 0);
  const told = parts.slice(Math.max(first, 0), Math.max(first, 0) + 2).filter(([number]) => number > 0);
  return told.map(([number, unit]) => `${number} ${unit}`).join(" ") || "1 s";
}

const exposure = (seconds: number) => (seconds < 0.5 ? `1/${Math.round(1 / seconds)} s` : `${short(seconds)} s`);

function because(leftOut: Reason): string {
  switch (leftOut.reason) {
    case "your_choice":
      return "by you";
    case "test_shot":
      return "a test shot";
    case "stray_frame":
      return "not part of the sequence";
    case "same_frame":
      return `shows the same as ${leftOut.as}`;
    case "other_camera":
      return "taken by another camera";
    case "maybe_other_camera":
      return "may be from another camera";
  }
}

function happenedBefore({ pause, missing, isEither, hasNewSettings, hasNewClock, bump }: Step): string[] {
  const happened = [];
  if (pause > 0) happened.push(`After a pause of ${duration(pause)}`);
  if (missing > 0) happened.push(`${missing === 1 ? "1 frame is" : `${missing} frames are`} missing before it`);
  if (isEither) happened.push("Before it, the camera paused or frames are missing");
  if (hasNewClock) happened.push("Before it, the camera's clock was changed");
  if (hasNewSettings) happened.push("First frame with new settings");
  if (bump > 0) happened.push(`Before it, the camera was bumped, and the picture moved by up to ${pixels(bump)}`);
  return happened;
}

export const text = {
  name: "Star Line",
  promise: "Turn a night of photos into star trails.",
  drop: "Drop a folder of photos here",
  choose: "Choose a folder…",
  privacy: "RAW, TIFF or JPEG. Your photos stay on this computer and are never changed.",
  dropOneFolder: "Drop one folder: the one that holds the photos.",

  stacking: (folder: string) => `Stacking ${folder}`,
  gettingReady: "Getting ready",
  framesLookedAt: (done: number, frames: number) => `${done} of ${frames} frames looked at`,
  framesStacked: (done: number, frames: number) => `${done} of ${frames} frames stacked`,
  finishing: "Finishing the picture",
  waitForThisOne: "Drop the next folder when this one is done.",

  open: "Open…",
  close: "Close",
  wholePicture: "Whole picture",
  at100: "100%",
  zoom: (zoom: number) => `${Math.round(zoom * 100)}%`,
  picture: (folder: string) => `The star trails of ${folder}`,

  timeLine: "Time line",
  selectedFrame: "Selected frame",
  marks: "What the marks mean",
  markNames: {
    frame: "used",
    "left-out": "left out",
    pause: "pause",
    missing: "missing",
    settings: "new settings",
    clock: "clock changed",
    bump: "camera bumped",
    drift: "camera moving slowly",
  },
  onTimeLine: (number: number, file: string, leftOut: Reason | null) =>
    `Frame ${number}, ${file}${leftOut === null ? "" : `, left out: ${because(leftOut)}`}`,
  /** The hour and the minute of a capture time. */
  clock: (taken: string | null) => taken?.slice(11, 16) ?? "",
  frameOf: (number: number, frames: number) => `Frame ${number} of ${frames}`,
  about: ({ file, taken, exposure_seconds, aperture, iso }: PhotoTaken) => {
    const said = [
      file,
      taken,
      exposure_seconds !== null && exposure(exposure_seconds),
      aperture !== null && `f/${short(aperture)}`,
      iso !== null && `ISO ${iso}`,
    ];
    return said.filter(Boolean).join(" · ");
  },
  /** `leftOut` says why it isn't used, or is `null` if it is. */
  stateOf: ({ automatic, before, isCutShort, drift }: Photo, leftOut: Reason | null) => {
    const said = [];
    if (leftOut !== null) said.push(`Left out: ${because(leftOut)}`);
    else said.push(automatic === null ? "Used" : `Brought back by you (${because(automatic)})`);
    if (leftOut?.reason === "other_camera") said.push("Photos of two cameras can't be in one picture");
    if (isCutShort) said.push("Cut short");
    if (drift !== null && leftOut === null) said.push("The camera was moving slowly");
    return [...said, ...happenedBefore(before)].join(". ");
  },
  leaveOut: "Leave out",
  useThis: "Use this frame",
  changed: "The picture doesn't show your changes yet.",
  stackAgain: "Stack again",

  frames: (used: number, all: number) => (used === all ? count(all, "frame", "frames") : `${used} of ${count(all, "frame", "frames")}`),
  noticed: "What the app noticed",
  nothingUnusual: "Nothing unusual.",
  of: (number: number, all: number) => `${number} of ${all}`,
  orderNotCertain: "The order of the frames isn't certain",
  checkTheOrder: "Look through the time line to see whether the names and times fit.",
  leftOutKinds: {
    test_shot: {
      name: (photos: number) => count(photos, "test shot", "test shots"),
      leftOut: (photos: number) => `${count(photos, "test shot", "test shots")} left out`,
      more: "Taken while setting up: with other settings, or with a pause after them.",
    },
    stray_frame: {
      name: (photos: number) => `${count(photos, "frame that isn't", "frames that aren't")} part of the sequence`,
      leftOut: (photos: number) => `${count(photos, "frame left out that isn't", "frames left out that aren't")} part of the sequence`,
      more: "Taken long before or after it, or with other settings once it was over.",
    },
    same_frame: {
      name: (photos: number) => count(photos, "duplicate", "duplicates"),
      leftOut: (photos: number) => `${count(photos, "duplicate", "duplicates")} left out`,
      more: "The same photo is there more than once.",
    },
    other_camera: {
      name: (photos: number) => `${count(photos, "frame", "frames")} from another camera`,
      leftOut: (photos: number) => `${count(photos, "frame", "frames")} from another camera left out`,
      more: "Photos of two cameras can't be in one picture.",
    },
    maybe_other_camera: {
      name: (photos: number) => `${count(photos, "frame", "frames")} that may be from another camera`,
      leftOut: (photos: number) => `${count(photos, "frame", "frames")} left out that may be from another camera`,
      more: "The photos don't say enough about their camera.",
    },
    your_choice: {
      name: (photos: number) => count(photos, "frame", "frames"),
      leftOut: (photos: number) => `${count(photos, "frame", "frames")} left out by you`,
      more: undefined,
    },
  } satisfies Record<Reason["reason"], unknown>,
  broughtBack: (photos: string) => `${photos} brought back by you`,
  changeAll: (photos: number, isUse: boolean) => {
    const them = photos === 1 ? "it" : "them";
    return isUse ? `Use ${them}` : `Leave ${them} out`;
  },
  pauses: (pauses: number, longest: number) =>
    pauses === 1 ? `1 pause of ${duration(longest)}` : `${pauses} pauses, the longest ${duration(longest)}`,
  missingFrames: (frames: number) => (frames === 1 ? "1 frame is missing" : `${frames} frames are missing`),
  pausesOrMissingFrames: (places: number) => `At ${count(places, "place", "places")}, the camera paused or frames are missing`,
  settingsChanged: (changes: number) => `The settings were changed ${times(changes)}`,
  evenedOut: "The brightness of the trails is evened out there.",
  cutShort: (frames: number) => `${count(frames, "frame was", "frames were")} cut short`,
  clockChanged: (changes: number) => `The camera's clock was changed ${times(changes)}`,
  bumped: (bumps: number, most: number) =>
    `The camera was bumped ${times(bumps)}. That moved the picture by ${bumps > 1 ? "up to " : ""}${pixels(most)}`,
  movedSlowly: (places: number, most: number) => `The camera moved slowly. That moved the picture by ${places > 1 ? "up to " : ""}${pixels(most)}`,
  straightened: "The frames are straightened, and the edge that isn't in all of them is cut off.",
  movementUnknown: "Nobody can tell whether the camera moved",
  staysAsItIs: "That takes at least three photos, steady land with no fog in front of it, enough stars, and a camera that didn't turn too far. All frames stay as they are.",
  filesNotUsed: (files: number) => `${count(files, "file", "files")} not used`,
  /** The first few names of many. */
  someOf: (files: string[]) => files.slice(0, 3).join(", ") + (files.length > 3 ? ` and ${files.length - 3} more` : ""),
  notRaw: "The photos are TIFF or JPEG files",
  limitsOfFinishedPhotos:
    "They keep less of the stars' light and colour than RAW files, and their white balance is fixed. If you have the RAW files, use those.",
  notTestedYet: (camera: string) => `${camera} isn't tested yet`,
  reportWhatLooksWrong: "If something looks wrong, please report it.",
  withoutGraphicsCard: "Stacked without the graphics card",
  onlySlower: (reason: string) => `The picture is the same, it only took longer. The reason: ${reason}`,
};
