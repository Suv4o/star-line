import { chromium, expect, test, type Page } from "@playwright/test";
import { photograph, type Screen } from "./screen.ts";
import { positionOf, positions, StandInEngine, type Colour, type GraphicsCard, type Paint } from "./stand-in-engine.ts";

const SURROUND: Colour = [31, 31, 31];
const cards: GraphicsCard[] = ["a card", "none"];

/** The size of a window in which the picture has this much room, between the bar, the panel and the time line. */
const windowFor = (width: number, height: number) => ({ width: width + (width + 220 <= 900 ? 220 : 280), height: height + 48 + 112 });

const sharp = (page: Page) => page.locator("canvas[data-sharp=true]").waitFor();
const at100 = async (page: Page) => {
  await page.getByRole("button", { name: "100%" }).click();
  await expect(page.locator("output")).toHaveText("100%");
  await sharp(page);
};

/** Checks that the screen shows the picture point for point, and returns the point in the top left corner. */
function expectPointForPoint(screen: Screen) {
  const corner = positionOf(screen.at(0, 0));
  const tile = { copy: 0, column: 0, row: 0 };
  for (let y = 0; y < screen.height; y += 1) {
    for (let x = 0; x < screen.width; x += 1) {
      const shown = screen.at(x, y);
      const expected = positions(corner.x + x, corner.y + y, tile);
      if (shown.some((value, colour) => value !== expected[colour])) {
        throw new Error(`${x}, ${y} is ${shown} instead of ${expected}, and 0, 0 shows the picture at ${corner.x}, ${corner.y}`);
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
          await at100(page);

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
        // With more points, taking 14 photos is too slow on small computers.
        test.use({ deviceScaleFactor: density, viewport: windowFor(640, 432) });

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

// Playwright's `deviceScaleFactor` blurs what isn't on a whole CSS pixel, and a real screen like this doesn't.
for (const density of [1.1, 1.3, 1.75]) {
  test(`100% is just as exact on a Windows screen scaled to ${Math.round(density * 100)}%`, async ({ baseURL, browserName }) => {
    test.skip(browserName !== "chromium", "only Windows has such screens, and its window is Chromium");
    const browser = await chromium.launch({ args: [`--force-device-scale-factor=${density}`] });
    const page = await browser.newPage({ viewport: null, baseURL });
    const engine = await StandInEngine.start(page);
    await engine.show({ width: 4000, height: 3000, paint: positions });
    expect(await page.evaluate(() => devicePixelRatio)).toBeCloseTo(density);
    await at100(page);
    expectPointForPoint(await photograph(page));
    await browser.close();
  });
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

test("a pinch zooms at that place, in the way Safari's engine reports it", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 3000, paint: positions });
  await at100(page);
  const before = positionOf((await photograph(page)).at(600, 400));

  await page.evaluate(() => {
    const { left, top } = document.querySelector("canvas")!.getBoundingClientRect();
    for (const [type, scale] of [["gesturestart", 1], ["gesturechange", 1.5], ["gesturechange", 2]] as const) {
      const pinch = new Event(type, { bubbles: true, cancelable: true });
      Object.assign(pinch, { scale, clientX: left + 600, clientY: top + 400 });
      document.querySelector("canvas")!.dispatchEvent(pinch);
    }
  });

  await expect(page.locator("output")).toHaveText("200%");
  await sharp(page);
  expect(positionOf((await photograph(page)).at(600, 400))).toEqual(before);
});

test("a picture that was replaced gives the graphics card its memory back", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 900, height: 600, paint: positions });
  const first = await page.evaluateHandle(() => document.querySelector("canvas")!.getContext("webgl2")!);
  expect(await first.evaluate((card) => card.isContextLost())).toBe(false);

  await engine.show({ width: 900, height: 600, paint: positions });

  await expect.poll(() => first.evaluate((card) => card.isContextLost())).toBe(true);
  expect(await page.locator("canvas").getAttribute("data-drawn-with")).toBe("webgl");
});

test("scrolling moves the picture, and it can't be lost", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 3000, height: 2000, paint: positions });
  await at100(page);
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

test("on a screen with finer points, 100% is point for point again", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 3000, paint: positions });
  await at100(page);
  const size = () => page.evaluate(() => [document.querySelector("canvas")!.width, document.querySelector("canvas")!.height]);
  expect(await size()).toEqual([1000, 652]);
  // Until then, tiles from around the edge make the page draw.
  await page.waitForLoadState("networkidle");

  await engine.moveToScreen(2);
  await expect.poll(size).toEqual([2000, 1304]);
  await page.waitForTimeout(500);
  await engine.moveToScreen(1);
  await expect.poll(size).toEqual([1000, 652]);
  await sharp(page);
  expectPointForPoint(await photograph(page));
});

test("a new window size keeps the whole picture whole, and 100% at its place", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 2608, paint: positions });

  await page.setViewportSize(windowFor(800, 652));
  await expect(page.locator("output")).toHaveText("20%");

  await at100(page);
  await page.setViewportSize(windowFor(600, 452));
  await expect.poll(async () => (await photograph(page)).width).toBe(600);
  await sharp(page);
  const { x, y } = expectPointForPoint(await photograph(page));
  expect({ x: x + 300, y: y + 226 }).toEqual({ x: 2000, y: 1304 });
});

test("at 100%, a window that grows until the picture fits shows the whole picture", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await page.setViewportSize(windowFor(640, 432));
  await engine.show({ width: 900, height: 600, paint: positions });
  await at100(page);
  const whole = page.getByRole("button", { name: "Whole picture" });
  await expect(whole).toHaveAttribute("aria-pressed", "false");

  await page.setViewportSize(windowFor(1000, 652));
  await expect(whole).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("output")).toHaveText("100%");
});

test("a tile that doesn't come is asked for again once per movement", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 3000, paint: positions });
  engine.outOfTiles = true;
  const movements = [
    () => page.getByRole("button", { name: "100%" }).click(),
    async () => {
      await page.mouse.move(600, 500);
      for (let step = 0; step < 30; step++) {
        await page.mouse.wheel(4, 2);
        await page.waitForTimeout(16);
      }
    },
  ];

  for (const move of movements) {
    engine.tiles.length = 0;
    await move();
    await page.waitForTimeout(500);
    expect(engine.tiles.length).toBeGreaterThan(0);
    expect(engine.tiles.length).toBe(new Set(engine.tiles).size);
  }

  engine.outOfTiles = false;
  await page.mouse.move(600, 500);
  await page.mouse.wheel(30, 0);
  await sharp(page);
});

test("every picture of the screen is drawn while the picture moves, and none while it rests", async ({ page }) => {
  await page.addInitScript(() => {
    const original = window.requestAnimationFrame.bind(window);
    Object.assign(window, { drawings: 0 });
    window.requestAnimationFrame = (draw) => {
      (window as any).drawings++;
      return original(draw);
    };
  });
  const drawings = () => page.evaluate(() => (window as any).drawings as number);
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 3000, paint: positions });
  await at100(page);
  await page.waitForLoadState("networkidle");
  await page.waitForTimeout(500);

  const before = await drawings();
  await page.mouse.move(600, 500);
  await page.mouse.wheel(1, 0);
  await page.waitForTimeout(400);
  const after = await drawings();
  // The next movement may come a little late, so the page doesn't wait for it.
  expect(after - before).toBeGreaterThan(4);

  await page.waitForTimeout(400);
  expect(await drawings()).toBe(after);
});

test("the bar isn't touched while the picture is dragged", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ width: 4000, height: 3000, paint: positions });
  await at100(page);
  await page.evaluate(() => {
    Object.assign(window, { changes: 0 });
    const count = (changes: MutationRecord[]) => ((window as any).changes += changes.length);
    new MutationObserver(count).observe(document.querySelector("header")!, { attributes: true, childList: true, characterData: true, subtree: true });
  });
  const changes = () => page.evaluate(() => (window as any).changes as number);

  await page.mouse.move(600, 500);
  await page.mouse.down();
  await page.mouse.move(400, 440, { steps: 10 });
  await page.mouse.up();
  await photograph(page);
  expect(await changes()).toBe(0);

  await page.getByRole("button", { name: "Whole picture" }).click();
  await expect(page.getByRole("button", { name: "Whole picture" })).toHaveAttribute("aria-pressed", "true");
  expect(await changes()).toBeGreaterThan(0);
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
    ["none", "canvas"],
    [{ name: "Apple GPU" }, "webgl"],
    [{ name: "Mesa Intel(R) UHD Graphics 620 (KBL GT2)" }, "webgl"],
    [{ name: "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 (0x00002504) Direct3D11 vs_5_0 ps_5_0, D3D11)" }, "webgl"],
    // These are made of software.
    [{ name: "llvmpipe (LLVM 21.1.0, 256 bits)" }, "canvas"],
    [{ name: "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)" }, "canvas"],
    [{ name: "ANGLE (Microsoft, Microsoft Basic Render Driver (0x0000008C) Direct3D11 vs_5_0 ps_5_0, D3D11)" }, "canvas"],
  ] as const) {
    test(`with ${typeof card === "object" ? card.name : card}, the window draws with ${expected}`, async ({ page }) => {
      const engine = await StandInEngine.start(page, card);
      await engine.show(picture);
      expect(await drawnWith(page)).toBe(expected);
    });
  }

  test("when the graphics card stops working", async ({ page }) => {
    const engine = await StandInEngine.start(page);
    await engine.show(picture);
    await at100(page);
    const before = await photograph(page);

    await page.evaluate(() => {
      document.querySelector("canvas")!.getContext("webgl2")!.getExtension("WEBGL_lose_context")!.loseContext();
    });

    await page.locator("canvas[data-drawn-with=canvas][data-sharp=true]").waitFor();
    expect(expectPointForPoint(await photograph(page))).toEqual(positionOf(before.at(0, 0)));
  });
});
