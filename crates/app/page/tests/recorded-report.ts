import type { Report } from "../src/engine.ts";

/** What the engine reported for `made-up-sequences`' default night, with fewer frames. */
export const recordedReport: Report = {
  frames_used: ["frame-0001.tif", "frame-0002.tif", "frame-0003.tif"],
  order: { sure: true },
  time_line: [
    { file: "frame-0001.tif", taken: "2024-01-10 20:00:00", exposure_seconds: 298, aperture: null, iso: null, automatic: null },
    { file: "frame-0002.tif", taken: "2024-01-10 20:05:00", exposure_seconds: 298, aperture: null, iso: null, automatic: null },
    { file: "frame-0003.tif", taken: "2024-01-10 20:10:00", exposure_seconds: 298, aperture: null, iso: null, automatic: null },
  ],
  photos_are_raw: false,
  breaks: [],
  settings_changes: [],
  clock_changes: [],
  camera_movement: { moves: [] },
  files_ignored: [],
  cameras: [],
  graphics_card_trouble: null,
};
