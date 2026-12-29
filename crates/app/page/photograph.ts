// Photographs the page as it shows a finished stack, in windows of any size, without a screen:
//
//   npm run photograph -- <folder with results> <folder for the photos> [1280x820 640x480 …] [--frame 20]
//
// The results are what `star-line stack` writes: the picture (stack.tif) and the report (report.json). Without a size
// it takes the window's own and its smallest. `--frame 20` clicks on the 20th frame of the time line first. The
// photos are named after the size. A browser stands in for the window, so there is no title bar, and the folder with the
// photos is always called `night`.

import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { webkit } from "@playwright/test";
import settings from "../tauri.conf.json" with { type: "json" };
import { serve } from "./serve.ts";
import { recordedReport } from "./tests/recorded-report.ts";
import { StandInEngine, type StandInPicture } from "./tests/stand-in-engine.ts";

const { positionals, values } = parseArgs({ allowPositionals: true, options: { frame: { type: "string" } } });
const window = settings.app.windows[0]!;
const [results, out, ...sizes] = positionals;
if (!results || !out) {
  console.error(readFileSync(import.meta.filename, "utf8").match(/(^\/\/.*\n)+/m)![0].replaceAll(/^\/\/ ?/gm, ""));
  process.exit(2);
}
if (!sizes.length) sizes.push(`${window.width}x${window.height}`, `${window.minWidth}x${window.minHeight}`);
// npm runs this in the page's folder, wherever it was called.
const from = (folder: string) => resolve(process.env.INIT_CWD ?? ".", folder);

const windows = sizes.map((size) => {
  const [, width, height] = (size.match(/^(\d+)x(\d+)$/) ?? []).map(Number);
  if (!width || !height) throw new Error(`${size} isn't a size, such as 1280x820`);
  return { size, viewport: { width, height } };
});

const picture = readPicture(join(from(results), "stack.tif"));
const report = JSON.parse(readFileSync(join(from(results), "report.json"), "utf8"));
// The stand-in would fill them in with those of its own night.
const missing = Object.keys(recordedReport).filter((key) => !(key in report));
if (missing.length) throw new Error(`the report has no ${missing.join(", ")}. Stack the night again with this version`);
picture.report = report;
mkdirSync(from(out), { recursive: true });

const { address, close } = await serve();
const browser = await webkit.launch();
try {
  for (const { size, viewport } of windows) {
    const page = await browser.newPage({ baseURL: address, viewport });
    const engine = await StandInEngine.start(page);
    await engine.show(picture);
    if (values.frame !== undefined) {
      const frames = await page.getByRole("option").all();
      const frame = frames[Number(values.frame) - 1];
      if (!frame) throw new Error(`there is no frame ${values.frame}, only 1 to ${frames.length}`);
      await frame.click();
    }
    const photo = join(from(out), `${size}.png`);
    await page.screenshot({ path: photo });
    console.log(photo);
    await page.close();
  }
} finally {
  await browser.close();
  await close();
}

/** Reads the engine's TIFF: 16 bits for each colour, and not compressed. */
function readPicture(file: string): StandInPicture {
  const bytes = readFileSync(file);
  const tags = new Map<number, number[]>();
  const start = bytes.readUInt32LE(4);
  for (let entry = start + 2; entry < start + 2 + 12 * bytes.readUInt16LE(start); entry += 12) {
    const [tag, kind, count] = [bytes.readUInt16LE(entry), bytes.readUInt16LE(entry + 2), bytes.readUInt32LE(entry + 4)];
    const size = kind === 3 ? 2 : 4;
    const at = size * count <= 4 ? entry + 8 : bytes.readUInt32LE(entry + 8);
    if (kind === 3 || kind === 4) tags.set(tag, Array.from({ length: count }, (_, place) => bytes.readUIntLE(at + size * place, size)));
  }
  const first = (tag: number) => tags.get(tag)?.[0];
  const [width, height, bits, compression, rows] = [first(256)!, first(257)!, first(258), first(259), first(278)!];
  if (bytes.toString("latin1", 0, 2) !== "II" || bits !== 16 || compression !== 1) throw new Error(`${file} isn't a picture from star-line`);
  const strips = tags.get(273)!;
  const point = (x: number, y: number, colour: number) => bytes.readUInt16LE(strips[Math.floor(y / rows)]! + 6 * ((y % rows) * width + x) + 2 * colour) / 257;
  return {
    width,
    height,
    // The engine makes the smaller copies in linear light. Here an average is close enough.
    paint(x, y, { copy }) {
      const side = 2 ** copy;
      const sum: [number, number, number] = [0, 0, 0];
      let count = 0;
      for (let down = y * side; down < Math.min(height, (y + 1) * side); down++) {
        for (let right = x * side; right < Math.min(width, (x + 1) * side); right++, count++) {
          for (const colour of [0, 1, 2] as const) sum[colour] += point(right, down, colour);
        }
      }
      return [sum[0] / count, sum[1] / count, sum[2] / count];
    },
  };
}
