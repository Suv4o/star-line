import { expect, test, type Locator } from "@playwright/test";
import { positions, StandInEngine } from "./stand-in-engine.ts";

// The smallest that the window can be (`minWidth` and `minHeight` in `tauri.conf.json`).
test.use({ viewport: { width: 640, height: 480 } });

const picture = { width: 900, height: 600, paint: positions };
const box = async (element: Locator) => (await element.boundingBox())!;

test("a long folder name leaves room for what the engine says, and can be read in full", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  const name = "The night with the long name by the lake below the mountain with the two old telescopes";

  await engine.drop(`/photos/${name}`);
  await engine.finish({ ...picture, report: { files_ignored: ["notes.txt"] } });
  await page.locator("canvas[data-sharp=true]").waitFor();

  const heading = page.getByRole("heading", { name });
  await expect(heading).toHaveAttribute("title", name);
  expect((await box(heading)).width).toBeGreaterThan(80);
  expect((await box(page.locator(".notes"))).width).toBeGreaterThan(80);
  const open = await box(page.getByRole("button", { name: "Open…" }));
  expect(open.x + open.width).toBeLessThanOrEqual(640);
});

test("notes that don't fit can be read by pointing at them", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.show({
    ...picture,
    report: {
      files_ignored: ["notes.txt"],
      cameras: [{ name: "Canon EOS 6D Mark II", tested: false }],
      graphics_card_trouble: "the card has too little memory",
    },
  });

  await expect(page.locator(".notes")).toHaveAttribute(
    "title",
    "3 frames · 1 file not used · Canon EOS 6D Mark II: not tested yet · Stacked without the graphics card",
  );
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
