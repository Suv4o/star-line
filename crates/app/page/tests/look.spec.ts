import { readdirSync, readFileSync } from "node:fs";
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
  expect([...new Set(requests)].sort()).toEqual([new URL(page.url()).host, "tile.localhost"].sort());
});

test("colours come from the design system", () => {
  const source = new URL("../src/", import.meta.url);
  const written = readdirSync(source, { recursive: true, encoding: "utf8" })
    .filter((file) => /\.(css|ts)$/.test(file))
    .flatMap((file) => {
      const lines = readFileSync(new URL(file.replaceAll("\\", "/"), source), "utf8").split("\n");
      return lines.map((line, index) => `${file}:${index + 1}: ${line.trim()}`);
    })
    // A colour by its numbers. Only see-through black and white, for shadows and highlights, have no name there.
    .filter((line) => /#[0-9a-f]{3,8}\b|\b(rgb|hsl|hwb|lab|lch|oklab|oklch)a?\(\s*[\d.]/i.test(line))
    .filter((line) => !/\brgb\((0 0 0|255 255 255) \/ \d+%\)/.test(line));
  expect(written, "use a colour from design-system/tokens.css").toEqual([]);
});
