// Everything the page says, in one place, so that translations can follow. The engine words its own messages.

const count = (number: number, one: string, more: string) => `${number} ${number === 1 ? one : more}`;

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

  frames: (frames: number) => count(frames, "frame", "frames"),
  orderNotCertain: "The order isn't certain",
  framesLeftOut: (frames: number) => `${count(frames, "frame", "frames")} left out`,
  sameFrame: (file: string, used: string) => `${file}: shows the same as ${used}`,
  otherCamera: (file: string) => `${file}: taken by another camera`,
  maybeOtherCamera: (file: string) => `${file}: may be from another camera`,
  filesNotUsed: (files: number) => `${count(files, "file", "files")} not used`,
  notTestedYet: (camera: string) => `${camera}: not tested yet`,
  withoutGraphicsCard: "Stacked without the graphics card",
};
