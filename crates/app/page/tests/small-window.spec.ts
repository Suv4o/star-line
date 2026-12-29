import { expect, test, type Locator } from "@playwright/test";
import { reportOn } from "./nights.ts";
import { positions, StandInEngine } from "./stand-in-engine.ts";

// The smallest that the window can be (`minWidth` and `minHeight` in `tauri.conf.json`).
test.use({ viewport: { width: 640, height: 480 } });

const picture = { width: 900, height: 600, paint: positions };
const box = async (element: Locator) => (await element.boundingBox())!;

test("a long folder name leaves room for the number of frames, and can be read in full", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  const name = "The night with the long name by the lake below the mountain with the two old telescopes";

  await engine.drop(`/photos/${name}`);
  await engine.finish({ ...picture, report: reportOn(264, { leftOut: { 1: { reason: "test_shot" } } }) });
  await page.locator("canvas[data-sharp=true]").waitFor();

  const heading = page.getByRole("heading", { name });
  await expect(heading).toHaveAttribute("title", name);
  expect((await box(heading)).width).toBeGreaterThan(80);
  await expect(page.getByText("263 of 264 frames")).toBeInViewport({ ratio: 1 });
  const open = await box(page.getByRole("button", { name: "Open…" }));
  expect(open.x + open.width).toBeLessThanOrEqual(640);
});

test("everything has its place, and the picture most of it", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ ...picture, report: reportOn(264, { leftOut: { 1: { reason: "test_shot" } }, pauses: { 9: 45 }, missing: { 40: 1 }, newSettings: [90], newClock: [120] }) });

  const [area, panel, line] = await Promise.all([".surround", "aside", "footer"].map((part) => box(page.locator(part))));
  expect([area!.width, area!.height]).toEqual([420, 320]);
  expect(panel!.x + panel!.width).toBe(640);
  expect(panel!.y + panel!.height).toBeLessThanOrEqual(line!.y);
  expect(line!.y + line!.height).toBe(480);
  // What the marks mean, down to the last one.
  const key = await box(page.getByText("clock changed", { exact: true }));
  const end = await box(page.locator(".scale > span").last());
  expect(key.x + key.width).toBeLessThan(end.x);
  expect(end.x + end.width).toBeLessThanOrEqual(640);
});

test("a long list can be scrolled, and the button for the next stack stays in reach", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  const cameras = Array.from({ length: 9 }, (_, number) => ({ name: `Canon EOS ${number}D`, tested: false }));
  await engine.show({ ...picture, report: { ...reportOn(20), cameras } });
  await page.getByRole("button", { name: "Leave out", exact: true }).click();

  await page.getByText("Canon EOS 8D").scrollIntoViewIfNeeded();
  await expect(page.getByText("Canon EOS 8D")).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("button", { name: "Stack again" })).toBeInViewport({ ratio: 1 });
});

test("a long message stays inside the window, and can be closed", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.drop("/photos/night");
  await engine.fail(`can't read ${"/photos of the night".repeat(60)}/3.tif: the file is cut off`);

  const message = await box(page.locator("#trouble"));
  expect(message.y).toBeGreaterThanOrEqual(0);
  expect(message.y + message.height).toBeLessThanOrEqual(480);
  await page.getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("alert")).toBeHidden();
});

test("a message during a stack doesn't cover how far the stack is", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.drop("/photos/night");
  await engine.progress("stacking", 66, 264);
  await engine.drop("/photos/night/1.tif", "/photos/night/2.tif");

  await expect(page.getByRole("alert")).toBeVisible();
  const [message, work] = [await box(page.locator("#trouble")), await box(page.locator("#work"))];
  const apart = message.y + message.height <= work.y || work.y + work.height <= message.y;
  expect(apart, JSON.stringify({ message, work })).toBe(true);
  expect(Math.min(message.y, work.y)).toBeGreaterThanOrEqual(0);
});
