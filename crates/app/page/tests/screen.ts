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

/** Photographs the area around the picture, in the points of the screen and not in CSS pixels. */
export async function photograph(page: Page): Promise<Screen> {
  const area = (await page.locator(".surround").boundingBox())!;
  const png = (await page.screenshot({ clip: area })).toString("base64");
  // The browser reads its own photo, so no library is needed for that.
  const { width, height, points } = await page.evaluate(async (png) => {
    const bytes = Uint8Array.from(atob(png), (letter) => letter.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes]), { colorSpaceConversion: "none" });
    const context = new OffscreenCanvas(image.width, image.height).getContext("2d")!;
    context.drawImage(image, 0, 0);
    const { data } = context.getImageData(0, 0, image.width, image.height);
    let letters = "";
    for (let at = 0; at < data.length; at += 0x8000) letters += String.fromCharCode(...data.subarray(at, at + 0x8000));
    return { width: image.width, height: image.height, points: btoa(letters) };
  }, png);
  const values = Buffer.from(points, "base64");
  return { width, height, points: values, at: (x, y) => [...values.subarray((y * width + x) * 4, (y * width + x) * 4 + 3)] as Colour };
}
