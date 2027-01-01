// The page's only connection to the engine. The other end is `crates/app/src/lib.rs`.

import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";

export interface Progress {
  /** First the engine looks at every frame, and then it stacks them all. */
  step: "looking" | "stacking";
  frames_done: number;
  frames: number;
}

/** A finished stack. The engine keeps the picture and hands it out in tiles. */
export interface Picture {
  /** Tells it from the pictures before it. */
  number: number;
  /** The width and height of a tile. Those at the right and at the bottom edge can be smaller. */
  tile_size: number;
  /** The width and height of the picture and of its smaller copies, each half as large as the one before. */
  sizes: [width: number, height: number][];
}

/** Why a photo isn't in the stack. */
export type Reason =
  | { reason: "same_frame"; /** The other photo. */ as: string }
  | { reason: "test_shot" | "stray_frame" | "other_camera" | "maybe_other_camera" | "your_choice" };

/** A photo and what it says about itself. */
export interface PhotoTaken {
  file: string;
  /** When the exposure started, by the camera's clock, such as "2026-01-31 22:15:00". */
  taken: string | null;
  exposure_seconds: number | null;
  aperture: number | null;
  iso: number | null;
  /** Why the engine leaves it out by itself, or `null` if it uses it. */
  automatic: Reason | null;
}

/** The names of the photos before and after something that happened. */
type Between = [before: string, after: string];

/** A place where the camera didn't go straight on. What is `null` isn't known. */
export interface Break {
  between: Between;
  missing_frames: number | null;
  pause_seconds: number | null;
}

/** The camera moved by so many pixels where that shows the most: from one frame to the next, or slowly over many. */
export interface CameraMove {
  between: Between;
  pixels: number;
  kind: "bump" | "drift";
}

/** The parts of the engine's report that the page uses. */
export interface Report {
  frames_used: string[];
  order: { sure: boolean };
  /** Every photo in the order it was taken, those that aren't used included. */
  time_line: PhotoTaken[];
  photos_are_raw: boolean;
  breaks: Break[];
  /** `cut_short` is the frame of the two that somebody stopped, or started by hand. Then it is no settings change. */
  settings_changes: { between: Between; cut_short: string | null }[];
  clock_changes: { between: Between }[];
  /** `null` if nobody can tell whether the camera moved. */
  camera_movement: { moves: CameraMove[] } | null;
  files_ignored: string[];
  cameras: { name: string; tested: boolean }[];
  graphics_card_trouble: string | null;
}

export interface Stacked {
  picture: Picture;
  report: Report;
}

/** What to stack: the photos of a folder. The two lists name those that the user has decided about. */
export interface Project {
  photos: string;
  leave_out: string[];
  bring_back: string[];
}

/** Asks for a folder. `null` if the user closes the dialog without choosing one. */
export const chooseFolder = () => invoke<string | null>("choose_folder");

/** Stacks photos. If that isn't possible, the promise is rejected with the reason as text. */
export const stackPhotos = (project: Project, onProgress: (progress: Progress) => void) =>
  invoke<Stacked>("stack_photos", { project, progress: new Channel(onProgress) });

/** Where a tile is in a picture. */
export interface Address {
  /** 0 is the picture itself, and each further one is half as large. */
  copy: number;
  /** Columns and rows count from the top left. */
  column: number;
  row: number;
}

/** The points of one tile, row by row: red, green, blue and opacity. */
export async function fetchTile(picture: number, { copy, column, row }: Address) {
  const answer = await fetch(`${convertFileSrc("", "tile")}${picture}/${copy}/${column}/${row}`);
  if (!answer.ok) throw new Error(`there is no tile ${picture}/${copy}/${column}/${row}`);
  return new Uint8ClampedArray(await answer.arrayBuffer());
}

/** Says when something is held over the window, and what is dropped on it. */
export const onDrop = (over: (isOver: boolean) => void, dropped: (paths: string[]) => void) =>
  getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type !== "over") over(payload.type === "enter");
    if (payload.type === "drop") dropped(payload.paths);
  });
