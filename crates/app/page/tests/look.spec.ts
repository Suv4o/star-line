import { expect, test } from "@playwright/test";
import { positions, StandInEngine } from "./stand-in-engine.ts";

test("the look follows the design system", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  // White on this deeper coral has a contrast of 4.51:1.
  const choose = page.getByRole("button", { name: "Choose a folder…" });
  await expect(choose).toHaveCSS("background-color", "rgb(210, 69, 60)");
  await expect(choose).toHaveCSS("color", "rgb(255, 255, 255)");

  await engine.show({ width: 900, height: 600, paint: positions });
  await expect(page.locator(".surround")).toHaveCSS("background-color", "rgb(31, 31, 31)");
});

test("the font comes with the app, also for Cyrillic and Greek names, and nothing comes from the web", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", (request) => requests.push(new URL(request.url()).host));
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 900, height: 600, paint: positions });

  const loaded = await page.evaluate(async () => {
    const fonts = await Promise.all(["Star", "ă", "Охрид", "Άθως"].map((name) => document.fonts.load("16px 'Ubuntu Sans Variable'", name)));
    return fonts.map((faces) => faces.length > 0 && faces.every((face) => face.status === "loaded"));
  });
  expect(loaded).toEqual([true, true, true, true]);
  await expect(page.locator("body")).toHaveCSS("font-family", /^"?Ubuntu Sans Variable/);
  expect([...new Set(requests)].sort()).toEqual(["localhost:4173", "tile.localhost"]);
});
