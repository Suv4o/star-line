import { expect, test, type Page } from "@playwright/test";
import { photograph, type Screen } from "./screen.ts";
import { positionOf, positions, StandInEngine, type Colour, type GraphicsCard, type Paint } from "./stand-in-engine.ts";

const SURROUND: Colour = [31, 31, 31];
const cards: GraphicsCard[] = ["a card", "none"];

const sharp = (page: Page) => page.locator("canvas[data-sharp=true]").waitFor();
const fullSize = async (page: Page) => {
  await page.getByRole("button", { name: "100%" }).click();
  await expect(page.locator("output")).toHaveText("100%");
  await sharp(page);
};

/** Checks that the screen shows the picture point for point, and returns the point in the top left corner. */
function expectPointForPoint(screen: Screen) {
  const corner = positionOf(screen.at(0, 0));
  for (let y = 0; y < screen.height; y += 1) {
    for (let x = 0; x < screen.width; x += 1) {
      const shown = positionOf(screen.at(x, y));
      if (shown.x !== corner.x + x || shown.y !== corner.y + y) {
        throw new Error(`${x}, ${y} shows the picture at ${shown.x}, ${shown.y}, and 0, 0 at ${corner.x}, ${corner.y}`);
      }
    }
  }
  return corner;
}

for (const card of cards) {
  test.describe(`with a graphics card: ${card}`, () => {
    for (const density of [1, 1.5, 2]) {
      test.describe(() => {
        test.use({ deviceScaleFactor: density });

        test(`100% shows each point of the picture on one of the screen, ${density} to a CSS pixel`, async ({ page }) => {
          const engine = await StandInEngine.start(page, card);
          await engine.show({ width: 4000, height: 3000, paint: positions });
          await fullSize(page);

          const before = expectPointForPoint(await photograph(page));

          await page.mouse.move(600, 500);
          await page.mouse.down();
          await page.mouse.move(400, 440, { steps: 4 });
          await page.mouse.up();
          await sharp(page);
          const after = expectPointForPoint(await photograph(page));
          expect(after).toEqual({ x: before.x + 200 * density, y: before.y + 60 * density });
        });
      });
    }

    for (const density of [1, 1.25, 2]) {
      test.describe(() => {
        test.use({ deviceScaleFactor: density });

        test(`tiles meet on whole points of the screen at every zoom, ${density} to a CSS pixel`, async ({ page }) => {
          // Every tile has one colour, so a seam or a blurred edge shows as any other colour.
          const paint: Paint = (_x, _y, { copy, column, row }) => [60 + copy * 30, column % 2 ? 90 : 220, row % 2 ? 90 : 220];
          const engine = await StandInEngine.start(page, card);
          await engine.show({ width: 3001, height: 2003, paint });

          const zooms = new Set<string | null>();
          for (let step = 0; step < 14; step++) {
            const { left, right, top, bottom } = pictureOn(await photograph(page));
            expect(right - left).toBeGreaterThan(300);
            expect(bottom - top).toBeGreaterThan(300);
            zooms.add(await page.locator("output").textContent());
            await zoomBy(page, 1.31, 480 + step, 333);
            await sharp(page);
          }
          expect(zooms.size).toBeGreaterThan(10);
        });
      });
    }

    test("the whole picture is in the middle, and the surround around it is dark grey", async ({ page }) => {
      const engine = await StandInEngine.start(page, card);
      await engine.show({ width: 3000, height: 1002, paint: () => [200, 100, 50] });

      const screen = await photograph(page);

      expect([screen.width, screen.height]).toEqual([1000, 652]);
      // 1000 points wide, so 334 high, which leaves 159 above and below.
      expect(edgesIn(screen, 500)).toEqual([159, 493]);
      expect(screen.at(0, 300)).toEqual([200, 100, 50]);
      expect(screen.at(999, 300)).toEqual([200, 100, 50]);
      expect(screen.at(500, 0)).toEqual(SURROUND);
    });

    test("a small picture isn't enlarged", async ({ page }) => {
      const engine = await StandInEngine.start(page, card);
      await engine.show({ width: 320, height: 240, paint: positions });

      const screen = await photograph(page);

      expect(positionOf(screen.at(340, 206))).toEqual({ x: 0, y: 0 });
      expect(positionOf(screen.at(659, 445))).toEqual({ x: 319, y: 239 });
      expect(screen.at(339, 300)).toEqual(SURROUND);
      expect(screen.at(660, 300)).toEqual(SURROUND);
    });

    test("points can be told apart from 200% on", async ({ page }) => {
      const engine = await StandInEngine.start(page, card);
      await engine.show({ width: 2000, height: 1500, paint: (x, y) => ((x + y) % 2 ? [255, 255, 255] : [0, 0, 0]) });
      await zoomBy(page, 100, 500, 300);
      await expect(page.locator("output")).toHaveText("800%");
      await sharp(page);

      const screen = await photograph(page);

      const colours = new Set<string>();
      for (let x = 0; x < screen.width; x++) colours.add(String(screen.at(x, 300)));
      expect([...colours].sort()).toEqual(["0,0,0", "255,255,255"]);
    });
  });
}

/** Pinches on a touchpad, which browsers report as a wheel with the control key. */
async function zoomBy(page: Page, factor: number, x: number, y: number) {
  await page.mouse.move(x, y);
  await page.locator(".surround").dispatchEvent("wheel", {
    deltaY: -100 * Math.log(factor),
    ctrlKey: true,
    clientX: x,
    clientY: y,
    bubbles: true,
    cancelable: true,
  });
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
}

/** Checks that all tiles have only pure colours and no gap between them, and returns where the picture is. */
function pictureOn({ width, height, points }: Screen) {
  let [left, right, top, bottom, inside] = [width, -1, height, -1, 0];
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const at = (y * width + x) * 4;
      const [red, green, blue] = [points[at]!, points[at + 1]!, points[at + 2]!];
      if (red === SURROUND[0] && green === SURROUND[1] && blue === SURROUND[2]) continue;
      const pure = (red - 60) % 30 === 0 && (green === 90 || green === 220) && (blue === 90 || blue === 220);
      if (!pure) throw new Error(`${x}, ${y} is ${[red, green, blue]}, which no tile is`);
      [left, right] = [Math.min(left, x), Math.max(right, x)];
      [top, bottom] = [Math.min(top, y), Math.max(bottom, y)];
      inside++;
    }
  }
  // A gap would be in the colour of the surround.
  expect(inside).toBe((right - left + 1) * (bottom - top + 1));
  return { left, right, top, bottom };
}

/** Where the surround ends and starts again in one column of the screen. */
function edgesIn(screen: Screen, x: number) {
  const isSurround = (y: number) => String(screen.at(x, y)) === String(SURROUND);
  const rows = Array.from({ length: screen.height }, (_, y) => y);
  const first = rows.find((y) => !isSurround(y))!;
  return [first, rows.findLast((y) => !isSurround(y))! + 1];
}

test("a double-click goes to 100% at that place, and back", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 2608, paint: positions });
  // The picture fills the area of 1000 × 652 points at 25%, below the 48 points of the bar.
  await page.mouse.dblclick(250, 48 + 163);
  await sharp(page);

  await expect(page.locator("output")).toHaveText("100%");
  expect(positionOf((await photograph(page)).at(250, 163))).toEqual({ x: 1000, y: 652 });

  await page.mouse.dblclick(700, 500);
  await expect(page.locator("output")).toHaveText("25%");
  await expect(page.getByRole("button", { name: "Whole picture" })).toHaveAttribute("aria-pressed", "true");
});

test("scrolling moves the picture, and it can't be lost", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 3000, height: 2000, paint: positions });
  await fullSize(page);
  const corner = async () => positionOf((await photograph(page)).at(0, 0));
  const before = await corner();
  await page.mouse.move(500, 400);

  await page.mouse.wheel(30, 50);
  await expect.poll(corner).toEqual({ x: before.x + 30, y: before.y + 50 });
  await page.mouse.wheel(-90_000, -90_000);
  await expect.poll(corner).toEqual({ x: 0, y: 0 });
  await page.mouse.wheel(90_000, 90_000);
  await expect.poll(corner).toEqual({ x: 2000, y: 2000 - 652 });
});

test("a new window size keeps the whole picture whole, and 100% at its place", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 2608, paint: positions });

  await page.setViewportSize({ width: 800, height: 700 });
  await expect(page.locator("output")).toHaveText("20%");

  await fullSize(page);
  await page.setViewportSize({ width: 600, height: 500 });
  await expect.poll(async () => (await photograph(page)).width).toBe(600);
  await sharp(page);
  const { x, y } = expectPointForPoint(await photograph(page));
  expect({ x: x + 300, y: y + 226 }).toEqual({ x: 2000, y: 1304 });
});

test("a tile that doesn't come is asked for again when the picture moves, and not all the time", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 3000, paint: positions });

  engine.outOfTiles = true;
  engine.tiles.length = 0;
  await page.getByRole("button", { name: "100%" }).click();
  await expect.poll(() => engine.tiles.length).toBeGreaterThan(0);
  await page.waitForTimeout(500);
  expect(engine.tiles.length).toBeLessThan(20);

  engine.outOfTiles = false;
  await page.mouse.move(600, 500);
  await page.mouse.wheel(30, 0);
  await sharp(page);
});

test("from further away, smaller copies are enough", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 7360, height: 4912, paint: positions });

  // At 13%, the copy at an eighth of the size has 920 × 614 points: two tiles by two.
  const copies = new Set(engine.tiles.map((tile) => tile.split("/")[1]));
  expect([...copies].sort()).toEqual(["2", "4"]);
  expect(engine.tiles.length).toBeLessThan(20);
});

test.describe("the canvas takes over", () => {
  const drawnWith = (page: Page) => page.locator("canvas").getAttribute("data-drawn-with");
  const picture = { width: 1500, height: 1000, paint: positions };

  for (const [card, expected] of [
    ["a card", "webgl"],
    ["none", "canvas"],
    ["made of software", "canvas"],
  ] as const) {
    test(`with ${card}, the window draws with ${expected}`, async ({ page }) => {
      const engine = await StandInEngine.start(page, card);
      await engine.show(picture);
      expect(await drawnWith(page)).toBe(expected);
    });
  }

  test("when the graphics card stops working", async ({ page }) => {
    const engine = await StandInEngine.start(page);
    await engine.show(picture);
    await fullSize(page);
    const before = await photograph(page);

    await page.evaluate(() => {
      document.querySelector("canvas")!.getContext("webgl2")!.getExtension("WEBGL_lose_context")!.loseContext();
    });

    await page.locator("canvas[data-drawn-with=canvas][data-sharp=true]").waitFor();
    expect(expectPointForPoint(await photograph(page))).toEqual(positionOf(before.at(0, 0)));
  });
});
