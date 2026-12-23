import type { Report } from "../src/engine.ts";

/** What the engine reported for `made-up-sequences`' default night, with fewer frames. */
export const recordedReport: Report = {
  frames_used: ["frame-0001.tif", "frame-0002.tif", "frame-0003.tif"],
  order: { sure: true },
  frames_left_out: [],
  files_ignored: [],
  cameras: [],
  graphics_card_trouble: null,
};
