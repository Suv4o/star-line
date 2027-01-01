import type { Break, Reason, Report } from "../src/engine.ts";

/** What happened in a made-up night. Frames count from 1, and what is said about a step is about the one before that frame. */
export interface Happened {
  leftOut?: Record<number, Reason>;
  broughtBack?: Record<number, Reason>;
  pauses?: Record<number, number>;
  missing?: Record<number, number>;
  /** Without a shutter count, nobody knows whether the camera paused or frames are missing. */
  eitherOfThem?: number[];
  newSettings?: number[];
  /** These frames have a shorter exposure than those around them. */
  cutShort?: number[];
  newClock?: number[];
  /** By how many pixels the picture moved when somebody bumped into the camera before a frame. */
  bumps?: Record<number, number>;
  /** From which frame to which one the camera moved slowly, and by how many pixels. */
  drifts?: [first: number, last: number, pixels: number][];
}

export const file = (number: number) => `DSC_${String(number).padStart(4, "0")}.NEF`;

/** What the engine would report for a night with so many photos. */
export function reportOn(photos: number, happened: Happened = {}): Partial<Report> {
  const { leftOut = {}, broughtBack = {}, pauses = {}, missing = {}, eitherOfThem = [], newSettings = [], cutShort = [], newClock = [], bumps = {}, drifts = [] } = happened;
  const numbers = Array.from({ length: photos }, (_, place) => place + 1);
  const between = (number: number): [string, string] => [file(number - 1), file(number)];
  const start = Date.UTC(2026, 7, 12, 22);
  const steps: [number, Omit<Break, "between">][] = [
    ...Object.entries(pauses).map(([number, seconds]) => [+number, { pause_seconds: seconds, missing_frames: missing[+number] ?? 0 }] as [number, Omit<Break, "between">]),
    ...Object.entries(missing).filter(([number]) => !(+number in pauses)).map(([number, frames]) => [+number, { pause_seconds: 0, missing_frames: frames }] as [number, Omit<Break, "between">]),
    ...eitherOfThem.map((number) => [number, { pause_seconds: null, missing_frames: null }] as [number, Omit<Break, "between">]),
  ];
  // The page finds out by itself which photos the user left out.
  const automatic = (number: number) => {
    const reason = leftOut[number] ?? broughtBack[number] ?? null;
    return reason?.reason === "your_choice" ? null : reason;
  };
  return {
    frames_used: numbers.filter((number) => !(number in leftOut)).map(file),
    time_line: numbers.map((number) => ({
      file: file(number),
      taken: new Date(start + (number - 1) * 32_000).toISOString().slice(0, 19).replace("T", " "),
      exposure_seconds: 30,
      aperture: 2.8,
      iso: 1600,
      automatic: automatic(number),
    })),
    breaks: steps.sort(([one], [other]) => one - other).map(([number, what]) => ({ between: between(number), ...what })),
    settings_changes: [
      ...newSettings.map((number) => ({ between: between(number), cut_short: null })),
      ...cutShort.flatMap((number) => [number, number + 1].filter((next) => next > 1 && next <= photos).map((next) => ({ between: between(next), cut_short: file(number) }))),
    ],
    clock_changes: newClock.map((number) => ({ between: between(number) })),
    camera_movement: {
      moves: [
        ...Object.entries(bumps).map(([number, pixels]) => ({ kind: "bump" as const, between: between(+number), pixels })),
        ...drifts.map(([first, last, pixels]) => ({ kind: "drift" as const, between: [file(first), file(last)] as [string, string], pixels })),
      ],
    },
  };
}
