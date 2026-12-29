import type { Page } from "@playwright/test";
import type { Colour } from "./stand-in-engine.ts";

/** What a part of the screen shows, point by point. */
export interface Screen {
  width: number;
  height: number;
  /** Red, green, blue and opacity, row by row. */
  points: Uint8Array;
  at(x: number, y: number): Colour;
}

/** Photographs a part of the page, in the points of the screen and not in CSS pixels. Without `part`, it is the area around the picture. */
export async function photograph(page: Page, part = ".surround"): Promise<Screen> {
  // The page draws what has just happened before the next picture of the screen.
  await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
  // Cut out here, because a browser would move the edges of an area that isn't on whole points.
  const png = (await page.screenshot()).toString("base64");
  // The browser reads its own photo, so no library is needed for that.
  const { width, height, points } = await page.evaluate(async ({ png, part }) => {
    const bytes = Uint8Array.from(atob(png), (letter) => letter.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes]), { colorSpaceConversion: "none" });
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d")!;
    context.drawImage(image, 0, 0);
    const area = document.querySelector(part)!.getBoundingClientRect();
    const [left, top, right, bottom] = [area.left, area.top, area.right, area.bottom].map((edge) => Math.round(edge * devicePixelRatio));
    const [width, height] = [right! - left!, bottom! - top!];
    const { data } = context.getImageData(left!, top!, width, height);
    let letters = "";
    for (let at = 0; at < data.length; at += 0x8000) letters += String.fromCharCode(...data.subarray(at, at + 0x8000));
    return { width, height, points: btoa(letters) };
  }, { png, part });
  const values = Buffer.from(points, "base64");
  return { width, height, points: values, at: (x, y) => [...values.subarray((y * width + x) * 4, (y * width + x) * 4 + 3)] as Colour };
}
