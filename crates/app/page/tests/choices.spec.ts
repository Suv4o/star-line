import { expect, test, type Page } from "@playwright/test";
import { type Project, type Reason, type Report } from "../src/engine.ts";
import { text } from "../src/text.ts";
import recorded from "./choices.json" with { type: "json" };
import { file, reportOn, type Happened } from "./nights.ts";
import { positions, StandInEngine } from "./stand-in-engine.ts";

const picture = { width: 900, height: 600, paint: positions };
const testShot = { reason: "test_shot" } as const;
const yourChoice = { reason: "your_choice" } as const;

async function open(page: Page, photos: number, happened: Happened = {}) {
  const engine = await StandInEngine.start(page);
  await engine.show({ ...picture, report: reportOn(photos, happened) });
  return engine;
}

const frame = (page: Page, number: number) => page.getByRole("option").nth(number - 1);
const details = (page: Page) => page.getByRole("region", { name: "Selected frame" });
const leaveOut = (page: Page) => page.getByRole("button", { name: "Leave out", exact: true });
const use = (page: Page) => page.getByRole("button", { name: "Use this frame" });
const stackAgain = (page: Page) => page.getByRole("button", { name: "Stack again" });

test("one click leaves a frame out or brings it back, and the next stack follows", async ({ page }) => {
  const engine = await open(page, 12, { leftOut: { 1: testShot } });
  await expect(page.getByText("11 of 12 frames", { exact: true })).toBeVisible();
  await expect(stackAgain(page)).toBeHidden();

  await frame(page, 5).click();
  await leaveOut(page).click();
  await expect(frame(page, 5)).toHaveAccessibleName("Frame 5, DSC_0005.NEF, left out: by you");
  await expect(details(page)).toContainText("Left out: by you");
  await expect(page.getByText("The picture doesn't show your changes yet.")).toBeVisible();
  // What was changed back needs no stack.
  await use(page).click();
  await expect(frame(page, 5)).toHaveAccessibleName("Frame 5, DSC_0005.NEF");
  await expect(stackAgain(page)).toBeHidden();

  await leaveOut(page).click();
  await frame(page, 1).click();
  await use(page).click();
  await expect(frame(page, 1)).toHaveAccessibleName("Frame 1, DSC_0001.NEF");
  await expect(details(page)).toContainText("Brought back by you (a test shot)");
  await stackAgain(page).click();

  expect((await engine.projects()).at(-1)).toEqual({ photos: "/photos/night", leave_out: [file(5)], bring_back: [file(1)] });
  await expect(page.getByText("Stacking night")).toBeVisible();
  await engine.finish({ ...picture, report: reportOn(12, { leftOut: { 5: yourChoice }, broughtBack: { 1: testShot } }) });

  // The picture is up to date, and the user is still at the same frame.
  await expect(stackAgain(page)).toBeHidden();
  await expect(details(page)).toContainText("Frame 1 of 12");
  await expect(details(page)).toContainText("Brought back by you (a test shot)");
  await frame(page, 5).click();
  await use(page).click();
  await stackAgain(page).click();
  expect((await engine.projects()).at(-1)).toEqual({ photos: "/photos/night", leave_out: [], bring_back: [file(1)] });
});

test("Enter, the space bar and a double-click change a frame too", async ({ page }) => {
  await open(page, 12);

  await frame(page, 3).click();
  await page.keyboard.press("Enter");
  await expect(frame(page, 3)).toHaveAccessibleName(/left out: by you/);
  await page.keyboard.press("Space");
  await expect(frame(page, 3)).toHaveAccessibleName("Frame 3, DSC_0003.NEF");
  await frame(page, 7).dblclick();
  await expect(frame(page, 7)).toHaveAccessibleName(/left out: by you/);
  // Holding a key down doesn't go back and forth.
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await expect(frame(page, 7)).toHaveAccessibleName("Frame 7, DSC_0007.NEF");
});

test("whoever leaves out a duplicate doesn't get the other one instead", async ({ page }) => {
  const same = { reason: "same_frame", as: file(4) } as const;
  const engine = await open(page, 8, { leftOut: { 5: same } });

  await frame(page, 5).click();
  await use(page).click();
  await leaveOut(page).click();
  await expect(frame(page, 4)).toHaveAccessibleName("Frame 4, DSC_0004.NEF, left out: by you");
  await expect(frame(page, 5)).toHaveAccessibleName("Frame 5, DSC_0005.NEF, left out: shows the same as DSC_0004.NEF");
  await stackAgain(page).click();
  expect((await engine.projects()).at(-1)).toMatchObject({ leave_out: [file(4)], bring_back: [] });
  await engine.finish({ ...picture, report: reportOn(8, { leftOut: { 4: { reason: "your_choice" }, 5: same } }) });

  await use(page).click();
  await expect(frame(page, 5)).toHaveAccessibleName("Frame 5, DSC_0005.NEF");
  await stackAgain(page).click();
  expect((await engine.projects()).at(-1)).toMatchObject({ leave_out: [], bring_back: [file(5)] });
});

test("of photos that show the same, the one that the user chooses is used", async ({ page }) => {
  const same = { reason: "same_frame", as: file(4) } as const;
  const engine = await open(page, 8, { leftOut: { 5: same, 6: same } });

  await frame(page, 6).click();
  await use(page).click();
  await expect(frame(page, 4)).toHaveAccessibleName("Frame 4, DSC_0004.NEF, left out: shows the same as DSC_0006.NEF");
  await expect(frame(page, 5)).toHaveAccessibleName("Frame 5, DSC_0005.NEF, left out: shows the same as DSC_0006.NEF");
  await expect(frame(page, 6)).toHaveAccessibleName("Frame 6, DSC_0006.NEF");
  await stackAgain(page).click();
  expect((await engine.projects()).at(-1)).toMatchObject({ leave_out: [], bring_back: [file(6)] });

  // The first one is still the one that is used without a choice.
  const withTheLast = { ...reportOn(8, { leftOut: { 5: same, 6: same } }), frames_used: [1, 2, 3, 6, 7, 8].map(file) };
  await engine.finish({ ...picture, report: withTheLast });
  await expect(stackAgain(page)).toBeHidden();
  await frame(page, 4).click();
  await use(page).click();
  await expect(frame(page, 4)).toHaveAccessibleName("Frame 4, DSC_0004.NEF");
  await expect(frame(page, 6)).toHaveAccessibleName("Frame 6, DSC_0006.NEF, left out: shows the same as DSC_0004.NEF");
  await stackAgain(page).click();
  expect((await engine.projects()).at(-1)).toMatchObject({ leave_out: [], bring_back: [] });
  await engine.finish({ ...picture, report: reportOn(8, { leftOut: { 5: same, 6: same } }) });

  // Without the one that counts, none of them is used.
  await frame(page, 4).click();
  await leaveOut(page).click();
  await expect(frame(page, 4)).toHaveAccessibleName(/left out: by you/);
  await expect(frame(page, 5)).toHaveAccessibleName(/left out: shows the same as DSC_0004/);
});

test("a photo from another camera can't be mixed in, but one that may be from it can", async ({ page }) => {
  const duplicate = { reason: "same_frame", as: file(2) } as const;
  await open(page, 9, { leftOut: { 2: { reason: "other_camera" }, 3: { reason: "maybe_other_camera" }, 4: duplicate } });

  await frame(page, 4).click();
  await expect(use(page)).toBeDisabled();

  await frame(page, 2).click();
  await expect(use(page)).toBeDisabled();
  await expect(details(page)).toContainText("Left out: taken by another camera. Photos of two cameras can't be in one picture");
  await page.getByRole("listbox").press("Enter");
  await expect(frame(page, 2)).toHaveAccessibleName(/left out: taken by another camera/);

  await frame(page, 3).click();
  await use(page).click();
  await expect(details(page)).toContainText("Brought back by you (may be from another camera)");
});

test("choices wait for a running stack, and outlive one that fails", async ({ page }) => {
  const engine = await open(page, 12);
  await frame(page, 5).click();
  await leaveOut(page).click();

  await stackAgain(page).click();
  await expect(use(page)).toBeDisabled();
  await page.getByRole("listbox").press("Enter");
  await expect(frame(page, 5)).toHaveAccessibleName(/left out: by you/);
  await expect(stackAgain(page)).toBeDisabled();
  await frame(page, 6).click();
  await expect(details(page)).toContainText("Frame 6 of 12");
  await engine.fail("can't read /photos/night/DSC_0009.NEF: the file is cut off");

  await expect(page.getByRole("alert")).toBeVisible();
  await expect(frame(page, 5)).toHaveAccessibleName(/left out: by you/);
  await expect(leaveOut(page)).toBeEnabled();
  await stackAgain(page).click();
  expect((await engine.projects()).at(-1)).toMatchObject({ leave_out: [file(5)], bring_back: [] });
});

test("choices belong to their folder", async ({ page }) => {
  const engine = await open(page, 12);
  await frame(page, 5).click();
  await leaveOut(page).click();

  await engine.drop("/photos/second");
  expect((await engine.projects()).at(-1)).toEqual({ photos: "/photos/second", leave_out: [], bring_back: [] });
  await engine.finish({ ...picture, report: reportOn(12) });

  await expect(frame(page, 5)).toHaveAccessibleName("Frame 5, DSC_0005.NEF");
  await expect(stackAgain(page)).toBeHidden();
  // Its photos only have the same names.
  await expect(details(page)).toContainText("Frame 1 of 12");
});

/** What the engine really reports for one folder and these choices. `left_out.rs` checks that it still does. */
const cases = recorded as unknown as (Omit<Project, "photos"> & {
  report: Report & { frames_left_out: ({ file: string } & Reason)[] };
})[];

for (const { leave_out, bring_back, report } of cases) {
  test(`the page follows choices like the engine: without ${leave_out.join(", ") || "none"}, with ${bring_back.join(", ") || "none"} brought back`, async ({ page }) => {
    const engine = await StandInEngine.start(page);
    await engine.show({ ...picture, report: cases[0]!.report });
    const frames = page.getByRole("listbox", { name: "Time line" }).getByRole("option");
    const choose = async (name: string, button: string) => {
      const place = report.time_line.findIndex((photo) => photo.file === name);
      await page.getByRole("listbox", { name: "Time line" }).press("Home");
      for (let step = 0; step < place; step++) await page.keyboard.press("ArrowRight");
      await page.getByRole("button", { name: button, exact: true }).click();
    };
    for (const name of leave_out) await choose(name, "Leave out");
    for (const name of bring_back) await choose(name, "Use this frame");

    const reasons = new Map<string, Reason>(report.frames_left_out.map((photo) => [photo.file, photo]));
    const said = report.time_line.map((photo, place) => text.onTimeLine(place + 1, photo.file, reasons.get(photo.file) ?? null));
    const onPage = () => frames.evaluateAll((frames) => frames.map((frame) => frame.ariaLabel));
    expect(await onPage()).toEqual(said);

    // After the stack, the page and the engine still agree.
    if (leave_out.length + bring_back.length === 0) return;
    await page.getByRole("button", { name: "Stack again" }).click();
    const { photos: _, ...choices } = (await engine.projects()).at(-1)!;
    expect(choices).toEqual({ leave_out, bring_back });
    await engine.finish({ ...picture, report });
    await expect(page.getByRole("button", { name: "Stack again" })).toBeHidden();
    expect(await onPage()).toEqual(said);
  });
}
