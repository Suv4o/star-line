import { expect, test, type Page } from "@playwright/test";
import type { Report } from "../src/engine.ts";
import { file, reportOn, type Happened } from "./nights.ts";
import { positions, StandInEngine } from "./stand-in-engine.ts";

const picture = { width: 900, height: 600, paint: positions };
const testShot = { reason: "test_shot" } as const;
const strayFrame = { reason: "stray_frame" } as const;

async function open(page: Page, report: Partial<Report>) {
  const engine = await StandInEngine.start(page);
  await engine.show({ ...picture, report: { photos_are_raw: true, ...report } });
  return engine;
}

const noticed = (page: Page) => page.getByRole("region", { name: "What the app noticed" });
const lines = (page: Page) => noticed(page).getByRole("listitem");
const lineWith = (page: Page, words: string) => lines(page).filter({ hasText: words });
const frame = (page: Page, number: number) => page.getByRole("option").nth(number - 1);
const details = (page: Page) => page.getByRole("region", { name: "Selected frame" });

test("everything that was noticed is there in plain words, and a click goes to the frame", async ({ page }) => {
  await open(
    page,
    reportOn(60, {
      leftOut: {
        1: testShot,
        2: testShot,
        8: { reason: "same_frame", as: file(7) },
        9: { reason: "other_camera" },
        11: { reason: "maybe_other_camera" },
        59: strayFrame,
        60: strayFrame,
      },
      pauses: { 20: 45, 30: 900 },
      missing: { 25: 2, 30: 1 },
      eitherOfThem: [40],
      newSettings: [45, 50],
      newClock: [55],
    }),
  );

  for (const [words, target] of [
    ["2 test shots left out", 1],
    ["2 frames left out that aren't part of the sequence", 59],
    ["1 duplicate left out", 8],
    ["1 frame from another camera left out", 9],
    ["1 frame left out that may be from another camera", 11],
    ["2 pauses, the longest 15 min", 20],
    ["3 frames are missing", 25],
    ["At 1 place, the camera paused or frames are missing", 40],
    ["The settings were changed twice", 45],
    ["The camera's clock was changed once", 55],
  ] as const) {
    await frame(page, 4).click();
    await lineWith(page, words).getByRole("button").first().click();
    await expect(frame(page, target), words).toHaveAttribute("aria-selected", "true");
    await expect(details(page)).toContainText(`Frame ${target} of 60`);
  }
  await expect(lines(page)).toHaveCount(10);
});

test("only the pauses that show in the picture are counted, and that follows the user's choices", async ({ page }) => {
  await open(page, reportOn(60, { leftOut: { 1: testShot, 2: testShot, 60: strayFrame }, pauses: { 2: 100, 3: 90, 20: 45, 59: 40, 60: 30_000 }, newClock: [2] }));
  await expect(lineWith(page, "2 pauses, the longest 45 s")).toBeVisible();
  await expect(lineWith(page, "clock was changed")).toHaveCount(0);

  await frame(page, 2).click();
  await page.getByRole("button", { name: "Use this frame" }).click();
  await expect(lineWith(page, "3 pauses, the longest 1 min 30 s")).toBeVisible();
  await expect(lineWith(page, "clock was changed")).toHaveCount(0);

  await frame(page, 1).click();
  await page.getByRole("button", { name: "Use this frame" }).click();
  await expect(lineWith(page, "4 pauses, the longest 1 min 40 s")).toBeVisible();
  await expect(lineWith(page, "clock was changed once")).toBeVisible();
});

for (const [name, happened, words, target] of [
  ["one bump", { bumps: { 20: 8.63 } }, "The camera was bumped once. That moved the picture by 8.6 pixels", 20],
  ["several bumps", { bumps: { 20: 2.04, 40: 8.63, 45: 1.2 } }, "The camera was bumped 3 times. That moved the picture by up to 8.6 pixels", 20],
  ["slow movement", { drifts: [[10, 50, 3.96]] }, "The camera moved slowly. That moved the picture by 4 pixels", 10],
  ["slow movement before and after a bump", { bumps: { 30: 5 }, drifts: [[2, 29, 1.25], [30, 60, 3.04]] }, "The camera moved slowly. That moved the picture by up to 3 pixels", 2],
] as const) {
  test(`${name} is there in plain words, with what was done about it`, async ({ page }) => {
    await open(page, reportOn(60, happened as unknown as Happened));

    await expect(lineWith(page, words)).toContainText("The frames are straightened, and the edge that isn't in all of them is cut off.");
    await lineWith(page, words).getByRole("button").first().click();
    await expect(frame(page, target)).toHaveAttribute("aria-selected", "true");
  });
}

test("a bump doesn't count if the frames on one side of it are left out", async ({ page }) => {
  await open(page, reportOn(60, { leftOut: { 1: testShot, 2: testShot }, bumps: { 3: 9, 20: 2 } }));

  await expect(lineWith(page, "The camera was bumped once. That moved the picture by 2 pixels")).toBeVisible();
});

test("a slow movement doesn't count if all of its frames are left out", async ({ page }) => {
  await open(page, reportOn(60, { leftOut: { 1: testShot, 2: testShot }, drifts: [[1, 2, 9], [20, 30, 2]] }));

  await expect(lineWith(page, "The camera moved slowly. That moved the picture by 2 pixels")).toBeVisible();
});

test("a frame that was cut short isn't called a settings change", async ({ page }) => {
  await open(page, reportOn(60, { newSettings: [20], cutShort: [40, 60] }));

  await expect(lineWith(page, "The settings were changed once")).toBeVisible();
  const line = lineWith(page, "2 frames were cut short").getByRole("button");
  for (const number of [40, 60]) {
    await line.click();
    await expect(details(page)).toContainText(`Frame ${number} of 60`);
    await expect(details(page)).toContainText("Cut short");
  }
  await expect(page.locator(".line .settings")).toHaveCount(1);

  await page.getByRole("button", { name: "Leave out" }).click();
  await expect(lineWith(page, "1 frame was cut short")).toBeVisible();
});

test("without any frames in the picture, nothing that happened between them is counted", async ({ page }) => {
  const night = { leftOut: Object.fromEntries(Array.from({ length: 11 }, (_, place) => [place + 1, testShot])), pauses: { 5: 100 }, newSettings: [7], newClock: [9] };
  await open(page, reportOn(12, night));
  await frame(page, 12).click();
  await page.getByRole("button", { name: "Leave out" }).click();

  for (const words of ["1 pause", "settings were changed", "clock was changed"]) await expect(lineWith(page, words)).toHaveCount(0);
});

test("photos that can't all be used have no button for that", async ({ page }) => {
  const from = { reason: "other_camera" } as const;
  await open(page, reportOn(12, { leftOut: { 3: { reason: "same_frame", as: file(2) }, 5: from, 6: from } }));

  await expect(lineWith(page, "1 duplicate left out")).toBeVisible();
  await expect(lineWith(page, "2 frames from another camera left out")).toBeVisible();
  await expect(lines(page).getByRole("button", { name: /^Use/ })).toHaveCount(0);
});

test("a line goes through all of its frames, and says at which it is", async ({ page }) => {
  await open(page, reportOn(60, { pauses: { 20: 45, 30: 900, 50: 60 } }));
  const line = lineWith(page, "3 pauses").getByRole("button");

  for (const [number, at] of [
    [20, "1 of 3"],
    [30, "2 of 3"],
    [50, "3 of 3"],
    [20, "1 of 3"],
  ] as const) {
    await line.click();
    await expect(details(page)).toContainText(`Frame ${number} of 60`);
    await expect(line).toContainText(at);
  }
  // From anywhere else on the time line, it goes to the next one.
  await frame(page, 35).click();
  await expect(line).not.toContainText("of 3");
  await line.click();
  await expect(details(page)).toContainText("Frame 50 of 60");
});

test("one click uses all test shots, and another leaves them out again", async ({ page }) => {
  const engine = await open(page, reportOn(12, { leftOut: { 1: testShot, 2: testShot, 12: strayFrame } }));

  await lineWith(page, "test shots").getByRole("button", { name: "Use them" }).click();
  await expect(frame(page, 1)).toHaveAccessibleName("Frame 1, DSC_0001.NEF");
  await expect(frame(page, 2)).toHaveAccessibleName("Frame 2, DSC_0002.NEF");
  await expect(frame(page, 12)).toHaveAccessibleName(/left out/);
  await expect(lineWith(page, "2 test shots brought back by you")).toBeVisible();

  await lineWith(page, "test shots").getByRole("button", { name: "Leave them out" }).click();
  await expect(lineWith(page, "2 test shots left out")).toBeVisible();
  await expect(page.getByRole("button", { name: "Stack again" })).toBeHidden();

  await lineWith(page, "part of the sequence").getByRole("button", { name: "Use it" }).click();
  await page.getByRole("button", { name: "Stack again" }).click();
  expect((await engine.projects()).at(-1)).toMatchObject({ leave_out: [], bring_back: [file(12)] });
  await expect(lineWith(page, "test shots").getByRole("button", { name: "Use them" })).toBeDisabled();
});

test("the list follows the user's choices", async ({ page }) => {
  await open(page, reportOn(12, { leftOut: { 1: testShot, 2: testShot } }));

  await page.getByRole("button", { name: "Use this frame" }).click();
  await expect(lineWith(page, "1 test shot left out")).toBeVisible();
  await expect(lineWith(page, "1 test shot brought back by you")).toBeVisible();
  await frame(page, 6).click();
  await page.getByRole("button", { name: "Leave out", exact: true }).click();
  await frame(page, 9).dblclick();
  await lineWith(page, "2 frames left out by you").getByRole("button").first().click();
  await expect(details(page)).toContainText("Frame 6 of 12");
});

test("what isn't about a single frame is there too", async ({ page }) => {
  const others = Array.from({ length: 12 }, (_, number) => `DSC_${number}.JPG`);
  await open(page, {
    ...reportOn(12),
    order: { sure: false },
    files_ignored: others,
    cameras: [
      { name: "Nikon D800", tested: true },
      { name: "Canon EOS 6D", tested: false },
    ],
    graphics_card_trouble: "the card has too little memory",
  });

  await expect(lineWith(page, "The order of the frames isn't certain")).toBeVisible();
  await expect(lineWith(page, "Canon EOS 6D isn't tested yet")).toBeVisible();
  await expect(lineWith(page, "Nikon D800")).toHaveCount(0);
  await expect(lineWith(page, "12 files not used")).toContainText("DSC_0.JPG, DSC_1.JPG, DSC_2.JPG and 9 more");
  await expect(lineWith(page, "12 files not used")).toHaveAttribute("title", others.join("\n"));
  await expect(lineWith(page, "Stacked without the graphics card")).toContainText("the card has too little memory");
  // There is nowhere to go to.
  await expect(lines(page).getByRole("button")).toHaveCount(0);
});

test("if nobody can tell whether the camera moved, that is there too", async ({ page }) => {
  await open(page, { ...reportOn(12), camera_movement: null });

  await expect(lineWith(page, "Nobody can tell whether the camera moved")).toContainText("All frames stay as they are");
});

test("TIFF and JPEG photos come with a note about their limits", async ({ page }) => {
  const note = "keep less of the stars' light and colour than RAW files";
  const engine = await open(page, { ...reportOn(12), photos_are_raw: false });
  await expect(lineWith(page, note)).toBeVisible();

  await engine.drop("/photos/raw");
  await engine.finish({ ...picture, report: { ...reportOn(12), photos_are_raw: true } });
  await expect(page.getByRole("heading", { name: "raw" })).toBeVisible();
  await expect(noticed(page)).toContainText("Nothing unusual.");
  await expect(lines(page)).toHaveCount(0);
});
