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

/** A photo that isn't in the stack, and why. */
export type LeftOutFrame = { file: string } & (
  | { reason: "same_frame"; /** The one that is used. */ as: string }
  | { reason: "other_camera" | "maybe_other_camera" }
);

/** The parts of the engine's report that the page uses. */
export interface Report {
  frames_used: string[];
  order: { sure: boolean };
  frames_left_out: LeftOutFrame[];
  files_ignored: string[];
  cameras: { name: string; tested: boolean }[];
  graphics_card_trouble: string | null;
}

export interface Opened {
  picture: Picture;
  report: Report;
}

/** Asks for a folder. `null` if the user closes the dialog without choosing one. */
export const chooseFolder = () => invoke<string | null>("choose_folder");

/** Stacks a folder of photos. If that isn't possible, the promise is rejected with the reason as text. */
export const openFolder = (folder: string, onProgress: (progress: Progress) => void) =>
  invoke<Opened>("open_folder", { folder, progress: new Channel(onProgress) });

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
