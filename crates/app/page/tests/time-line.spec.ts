import { expect, test, type Locator, type Page } from "@playwright/test";
import { file, reportOn, type Happened } from "./nights.ts";
import { photograph } from "./screen.ts";
import { positions, StandInEngine } from "./stand-in-engine.ts";

const picture = { width: 900, height: 600, paint: positions };
const testShot = { reason: "test_shot" } as const;
const strayFrame = { reason: "stray_frame" } as const;

/** Opens a night with so many photos. */
async function open(page: Page, photos: number, happened: Happened = {}) {
  const engine = await StandInEngine.start(page);
  await engine.show({ ...picture, report: reportOn(photos, happened) });
  return engine;
}

const line = (page: Page) => page.getByRole("listbox", { name: "Time line" });
const frames = (page: Page) => line(page).getByRole("option");
const selected = (page: Page) => line(page).getByRole("option", { selected: true });
const details = (page: Page) => page.getByRole("region", { name: "Selected frame" });

for (const [width, photos] of [
  [1280, 7],
  [1280, 264],
  [640, 264],
  [1280, 1500],
] as const) {
  test(`the whole night is on the time line: ${photos} frames in a window ${width} wide`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await open(page, photos, { pauses: { 3: 600 } });

    await expect(frames(page)).toHaveCount(photos);
    const [first, second, last] = await Promise.all([frames(page).first(), frames(page).nth(1), frames(page).last()].map((frame) => frame.boundingBox()));
    expect(first!.x).toBeGreaterThanOrEqual(0);
    expect(second!.x).toBeGreaterThan(first!.x);
    expect(last!.x + last!.width).toBeLessThanOrEqual(width);
    // Every one of them can be clicked. If they are narrower than a point of the screen, the keys go to the one meant.
    await page.mouse.click(last!.x + last!.width / 2, last!.y + last!.height / 2);
    if (last!.width < 1) await page.keyboard.press("ArrowRight");
    await expect(details(page)).toContainText(`Frame ${photos} of ${photos}`);
  });
}

for (const width of [1280, 640]) {
  test(`many pauses leave room for the frames in a window ${width} wide`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    const pauses = Object.fromEntries(Array.from({ length: 200 }, (_, place) => [place + 2, 40]));
    await open(page, 264, { pauses, missing: { 50: 1, 51: 1 }, newSettings: [60], newClock: [70] });

    const widths = await frames(page).evaluateAll((frames) => frames.map((frame) => frame.getBoundingClientRect().width));
    const whole = (await line(page).boundingBox())!.width;
    expect(Math.min(...widths)).toBeGreaterThan((0.7 * whole) / 264);
    await expect(line(page).locator(".pause")).toHaveCount(200);
    const last = (await frames(page).last().boundingBox())!;
    expect(last.x + last.width).toBeLessThanOrEqual(width);
  });
}

test("a frame on the time line says what it is", async ({ page }) => {
  await open(page, 12, { leftOut: { 1: testShot, 12: strayFrame }, pauses: { 2: 189 } });

  // Without a click it is the first one.
  await expect(selected(page)).toHaveAccessibleName(/DSC_0001/);
  await frames(page).nth(1).click();

  await expect(selected(page)).toHaveAccessibleName(/DSC_0002/);
  for (const said of ["Frame 2 of 12", "DSC_0002.NEF", "2026-08-12 22:00:32", "30 s", "f/2.8", "ISO 1600", "After a pause of 3 min 9 s"]) {
    await expect(details(page)).toContainText(said);
  }
  await frames(page).nth(0).click();
  await expect(details(page)).toContainText("Left out: a test shot");
  await frames(page).nth(11).click();
  await expect(details(page)).toContainText("Left out: not part of the sequence");
});

test("what a photo doesn't say about itself is not made up", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  const report = reportOn(3);
  Object.assign(report.time_line![0]!, { taken: null, exposure_seconds: null, aperture: null, iso: null });
  Object.assign(report.time_line![1]!, { exposure_seconds: 0.004, aperture: 11, iso: null });
  Object.assign(report.time_line![2]!, { exposure_seconds: 2.2 });
  await engine.show({ ...picture, report });

  await expect(details(page).locator("p").first()).toHaveText("Frame 1 of 3 · DSC_0001.NEF");
  await frames(page).nth(1).click();
  await expect(details(page).locator("p").first()).toHaveText("Frame 2 of 3 · DSC_0002.NEF · 2026-08-12 22:00:32 · 1/250 s · f/11");
  await frames(page).nth(2).click();
  await expect(details(page)).toContainText("2.2 s · f/2.8 · ISO 1600");
});

test("only as many marks as there is no room for become narrower, also when the window does", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 700 });
  await open(page, 100, { pauses: Object.fromEntries(Array.from({ length: 15 }, (_, place) => [5 * place + 5, 40])), newSettings: [90] });
  const widthOf = (mark: string) => line(page).locator(mark).first().evaluate((mark) => mark.getBoundingClientRect().width);
  expect(await widthOf(".pause")).toBeCloseTo(14, 0);
  expect(await widthOf(".settings")).toBeCloseTo(9, 0);

  await page.setViewportSize({ width: 640, height: 700 });
  await expect.poll(() => widthOf(".pause")).toBeLessThan(11);
  await page.setViewportSize({ width: 1280, height: 700 });
  await expect.poll(() => widthOf(".pause")).toBeCloseTo(14, 0);
});

for (const [marks, what] of [
  [2, "a few signs"],
  [50, "signs that are close together"],
] as const) {
  test(`${what} are whole, and in the middle of their marks`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 700 });
    await open(page, 264, { newSettings: Array.from({ length: marks }, (_, place) => 5 * place + 5) });

    const box = (await line(page).boundingBox())!;
    const mark = (await line(page).locator(".settings").nth(1).boundingBox())!;
    const middle = mark.x + mark.width / 2 - box.x;
    const screen = await photograph(page, ".line");
    const isWhite = (x: number, y: number) => screen.at(x, y).every((colour) => colour > 235);
    let [left, right] = [0, 0];
    for (let y = 8; y < 16; y++) {
      for (let x = Math.round(middle) - 6; x < Math.round(middle) + 6; x++) {
        if (!isWhite(x, y)) continue;
        if (x + 0.5 < middle - 0.5) left += 1;
        if (x + 0.5 > middle + 0.5) right += 1;
      }
    }
    expect(left, "points of the sign on the left").toBeGreaterThan(12);
    expect(right / left, "points on the right, compared with the left").toBeGreaterThan(0.85);
    expect(right / left, "points on the right, compared with the left").toBeLessThan(1.18);
  });
}

test("pauses, missing frames, settings changes and left-out frames are marked where they are", async ({ page }) => {
  await open(page, 40, {
    leftOut: { 1: testShot, 2: testShot, 40: strayFrame },
    pauses: { 10: 45, 20: 900 },
    missing: { 15: 2, 20: 1 },
    eitherOfThem: [25],
    newSettings: [30],
    newClock: [35],
  });

  const right = async (number: number) => {
    const box = (await frames(page).nth(number - 1).boundingBox())!;
    return box.x + box.width;
  };
  const isBefore = async (mark: string, number: number, nth = 0) => {
    const box = (await line(page).locator(mark).nth(nth).boundingBox())!;
    const middle = box.x + box.width / 2;
    expect(middle, `${mark} before frame ${number}`).toBeGreaterThanOrEqual((await right(number - 1)) - 1);
    expect(middle, `${mark} before frame ${number}`).toBeLessThanOrEqual((await frames(page).nth(number - 1).boundingBox())!.x + 1);
  };
  await isBefore(".pause", 10);
  await isBefore(".missing", 15);
  await isBefore(".pause", 20, 1);
  await isBefore(".missing", 20, 1);
  await isBefore(".pause", 25, 2);
  await isBefore(".settings", 30);
  await isBefore(".clock", 35);
  await expect(line(page).locator(".pause")).toHaveCount(3);
  await expect(line(page).locator(".missing")).toHaveCount(2);

  await expect(frames(page).nth(0)).toHaveAccessibleName("Frame 1, DSC_0001.NEF, left out: a test shot");
  await expect(frames(page).nth(4)).toHaveAccessibleName("Frame 5, DSC_0005.NEF");
  // A frame that is left out can be told from the others without seeing colours.
  const height = (number: number) => frames(page).nth(number - 1).evaluate((frame) => parseFloat(getComputedStyle(frame, "::before").height));
  expect(await height(1)).toBeLessThan(0.7 * (await height(5)));

  const key = page.getByRole("list", { name: "What the marks mean" });
  await expect(key.getByRole("listitem")).toHaveText(["used", "left out", "pause", "missing", "new settings", "clock changed"]);
  for (const [number, said] of [
    [10, "After a pause of 45 s"],
    [15, "2 frames are missing before it"],
    [20, "After a pause of 15 min. 1 frame is missing before it"],
    [25, "Before it, the camera paused or frames are missing"],
    [30, "First frame with new settings"],
    [35, "Before it, the camera's clock was changed"],
  ] as const) {
    await frames(page).nth(number - 1).click();
    await expect(details(page)).toContainText(said);
  }
});

test("the time line shows where the camera was bumped, and where it moved slowly", async ({ page }) => {
  await open(page, 40, { bumps: { 12: 8.63 }, drifts: [[20, 30, 3.04]], leftOut: { 27: strayFrame } });

  const box = async (at: Locator) => (await at.boundingBox())!;
  const bump = await box(line(page).locator(".bump"));
  const middle = bump.x + bump.width / 2;
  const before = await box(frames(page).nth(10));
  expect(middle).toBeGreaterThanOrEqual(before.x + before.width - 1);
  expect(middle).toBeLessThanOrEqual((await box(frames(page).nth(11))).x + 1);

  // The line below the frames goes from the first one that moved to the last, without those that aren't in the picture.
  const screen = await photograph(page, ".line");
  const { x: left, height } = await box(line(page));
  const isUnderlined = async (number: number) => {
    const { x, width } = await box(frames(page).nth(number - 1));
    const [red, green, blue] = screen.at(Math.round(x + width / 2 - left), Math.round(height) - 1);
    const above = screen.at(Math.round(x + width / 2 - left), Math.round(height) - 3);
    return Math.min(red, green, blue) > 200 && Math.max(...above) < 100;
  };
  for (const [number, isSlow] of [[19, false], [20, true], [25, true], [27, false], [30, true], [31, false]] as const) {
    expect(await isUnderlined(number), `frame ${number}`).toBe(isSlow);
  }

  await expect(page.getByRole("list", { name: "What the marks mean" }).getByRole("listitem")).toHaveText(["used", "left out", "camera bumped", "camera moving slowly"]);
  await frames(page).nth(11).click();
  await expect(details(page)).toContainText("Before it, the camera was bumped, and the picture moved by up to 8.6 pixels");
  await frames(page).nth(24).click();
  await expect(details(page)).toContainText("Used. The camera was moving slowly");
  await frames(page).nth(34).click();
  await expect(details(page)).not.toContainText("camera");
});

test("nothing on the time line is about the camera if nobody can tell whether it moved", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show({ ...picture, report: { ...reportOn(12), camera_movement: null } });

  await expect(frames(page)).toHaveCount(12);
  await expect(page.getByRole("list", { name: "What the marks mean" }).getByRole("listitem")).toHaveText(["used"]);
});

test("frames that are too narrow for gaps between them make an even band", async ({ page }) => {
  const gap = () =>
    frames(page)
      .nth(9)
      .evaluate((frame) => frame.getBoundingClientRect().width - parseFloat(getComputedStyle(frame, "::before").width));
  await open(page, 264);
  await expect.poll(gap).toBeGreaterThan(0.9);

  await page.setViewportSize({ width: 640, height: 480 });
  await expect.poll(gap).toBeLessThan(0.1);
});

test("the time line says when the night began and when it ended", async ({ page }) => {
  await open(page, 264);

  await expect(page.locator(".scale > span")).toHaveText(["22:00", "00:20"]);
});

test("frames are missing where the camera counted on, also if the photos have no time", async ({ page }) => {
  const report = reportOn(12);
  report.breaks = [{ between: [file(5), file(6)], missing_frames: 2, pause_seconds: null }];
  const engine = await StandInEngine.start(page);
  await engine.show({ ...picture, report });

  await frames(page).nth(5).click();
  await expect(details(page)).toContainText("2 frames are missing before it");
  await expect(line(page).locator(".missing")).toHaveCount(1);
  await expect(line(page).locator(".pause")).toHaveCount(0);
});

test("only the marks that are there are explained", async ({ page }) => {
  await open(page, 12);

  await expect(page.getByRole("list", { name: "What the marks mean" }).getByRole("listitem")).toHaveText(["used"]);
});

test("the time line can be used with the keyboard and by dragging", async ({ page }) => {
  await open(page, 100, { leftOut: { 1: testShot } });

  await line(page).focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(details(page)).toContainText("Frame 3 of 100");
  await page.keyboard.press("ArrowLeft");
  await expect(details(page)).toContainText("Frame 2 of 100");
  await page.keyboard.press("PageDown");
  await expect(details(page)).toContainText("Frame 12 of 100");
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowRight");
  await expect(details(page)).toContainText("Frame 100 of 100");
  await page.keyboard.press("Home");
  await expect(details(page)).toContainText("Frame 1 of 100");

  const middle = async (number: number) => {
    const box = (await frames(page).nth(number - 1).boundingBox())!;
    return [box.x + box.width / 2, box.y + box.height / 2] as const;
  };
  await page.mouse.move(...(await middle(20)));
  await page.mouse.down();
  await expect(details(page)).toContainText("Frame 20 of 100");
  const [x, y] = await middle(60);
  // Nobody stays exactly on the line.
  await page.mouse.move(x, y - 60, { steps: 3 });
  await expect(details(page)).toContainText("Frame 60 of 100");
  await page.mouse.up();
  await page.mouse.move(...(await middle(80)));
  await expect(details(page)).toContainText("Frame 60 of 100");
});

test("the time line of the next folder starts afresh", async ({ page }) => {
  const engine = await open(page, 100);
  await frames(page).nth(70).click();

  await engine.drop("/photos/second");
  await engine.finish({ ...picture, report: reportOn(9) });

  await expect(frames(page)).toHaveCount(9);
  await expect(details(page)).toContainText(`Frame 1 of 9 · ${file(1)}`);
});
