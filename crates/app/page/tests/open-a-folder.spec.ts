import { expect, test } from "@playwright/test";
import { positions, StandInEngine } from "./stand-in-engine.ts";

const picture = { width: 900, height: 600, paint: positions };

test("a dropped folder is stacked and shown", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await expect(page.getByRole("heading", { name: "Star Line" })).toBeVisible();

  await engine.drop("/photos/Пелистер 2022");

  expect(await engine.opened()).toEqual(["/photos/Пелистер 2022"]);
  await expect(page.getByText("Stacking Пелистер 2022")).toBeVisible();
  await engine.progress("looking", 0, 264);
  await expect(page.getByText("Getting ready")).toBeVisible();
  await engine.progress("looking", 66, 264);
  await expect(page.getByText("66 of 264 frames looked at")).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveJSProperty("position", 0.125);
  await engine.progress("stacking", 0, 264);
  await expect(page.getByText("0 of 264 frames stacked")).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveJSProperty("position", 0.5);
  await engine.progress("stacking", 66, 264);
  await expect(page.getByText("66 of 264 frames stacked")).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveJSProperty("position", 0.625);
  await engine.progress("stacking", 264, 264);
  await expect(page.getByText("Finishing the picture")).toBeVisible();

  await engine.finish({ ...picture, report: { frames_used: Array(264).fill("1.tif") } });

  await expect(page.locator("canvas[data-sharp=true]")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Пелистер 2022", exact: true })).toBeVisible();
  await expect(page.getByText("264 frames", { exact: true })).toBeVisible();
  await expect(page.getByRole("progressbar")).toBeHidden();
  await expect(page.getByRole("heading", { name: "Star Line" })).toBeHidden();
});

test("the page only asks for a folder once it can take one", async ({ page }) => {
  await page.addInitScript(() => {
    window.listenAfter = 700;
  });
  await StandInEngine.start(page);
  await page.waitForTimeout(300);
  await expect(page.getByText("Drop a folder of photos here")).toHaveCount(0);

  await expect(page.getByText("Drop a folder of photos here")).toBeVisible();
});

test("a folder can be chosen with the button, on Windows too", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  const choose = page.getByRole("button", { name: "Choose a folder…" });

  await engine.willChoose(null);
  await choose.click();
  await expect(choose).toBeEnabled();
  expect(await engine.opened()).toEqual([]);

  await engine.willChoose("C:\\Photos\\night one");
  await choose.click();
  await expect(page.getByText("Stacking night one")).toBeVisible();
  expect(await engine.opened()).toEqual(["C:\\Photos\\night one"]);
});

test("a dialog that doesn't open is explained", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.dialogFails("the system has no dialog for folders");
  await page.getByRole("button", { name: "Choose a folder…" }).click();

  await expect(page.getByRole("alert")).toHaveText("The system has no dialog for folders");
});

test("what went wrong is said, and another folder can be tried", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.drop("/photos/night");
  await engine.fail("can't read /photos/night/3.tif: the file is cut off");
  await expect(page.getByRole("alert")).toHaveText("Can't read /photos/night/3.tif: the file is cut off");

  await engine.drop("/photos/another");
  await expect(page.getByRole("alert")).toBeHidden();
  await engine.finish(picture);
  await expect(page.locator("canvas[data-sharp=true]")).toBeVisible();
});

test("only one thing can be dropped at a time", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.drop("/photos/night/1.tif", "/photos/night/2.tif");

  await expect(page.getByRole("alert")).toHaveText("Drop one folder: the one that holds the photos.");
  expect(await engine.opened()).toEqual([]);
});

test("the window shows that a folder can be dropped", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  const outline = () => page.evaluate(() => getComputedStyle(document.querySelector("#drop")!).borderColor);
  const before = await outline();

  await engine.tell("tauri://drag-enter", { paths: ["/photos/night"], position: { x: 1, y: 1 } });
  expect(await outline()).not.toBe(before);
  await engine.tell("tauri://drag-leave");
  expect(await outline()).toBe(before);
});

test("a second folder waits until the first is done, and its picture replaces the first", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show(picture);

  await engine.drop("/photos/second");
  await expect(page.getByText("Stacking second")).toBeVisible();
  await expect(page.locator("canvas")).toBeVisible();
  await engine.drop("/photos/third");
  await expect(page.getByText("Drop the next folder when this one is done.")).toBeVisible();
  expect(await engine.opened()).toEqual(["/photos/night", "/photos/second"]);
  await expect(page.getByRole("button", { name: "Open…" })).toBeDisabled();

  engine.tiles.length = 0;
  await engine.finish({ ...picture, report: { frames_used: ["only.tif"] } });
  await expect(page.getByText("1 frame", { exact: true })).toBeVisible();
  await expect(page.locator("canvas[data-sharp=true]")).toBeVisible();
  expect(engine.tiles.length).toBeGreaterThan(0);
  expect(engine.tiles.filter((tile) => !tile.startsWith("2/"))).toEqual([]);
});

test("a folder that can't be stacked leaves the picture there", async ({ page }) => {
  const engine = await StandInEngine.start(page);
  await engine.show(picture);

  await engine.drop("/photos/empty");
  await engine.fail("there are no RAW, TIFF or JPEG photos in /photos/empty");

  await expect(page.getByRole("alert")).toHaveText("There are no RAW, TIFF or JPEG photos in /photos/empty");
  await expect(page.locator("canvas")).toBeVisible();
  await page.getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("alert")).toBeHidden();
});

test("nothing that the engine left out or couldn't do stays unsaid", async ({ page }) => {
  const engine = await StandInEngine.start(page);

  await engine.show({
    ...picture,
    report: {
      order: { sure: false },
      frames_left_out: [
        { file: "DSC_0007 copy.NEF", reason: "same_frame", as: "DSC_0007.NEF" },
        { file: "IMG_0412.CR2", reason: "other_camera" },
        { file: "IMG_0413.CR2", reason: "maybe_other_camera" },
      ],
      files_ignored: ["DSC_0001.JPG", "notes.txt"],
      cameras: [
        { name: "Nikon D800", tested: true },
        { name: "Canon EOS 6D", tested: false },
      ],
      graphics_card_trouble: "the card has too little memory",
    },
  });

  await expect(page.getByText("The order isn't certain")).toBeVisible();
  await expect(page.getByText("3 frames left out")).toHaveAttribute(
    "title",
    "DSC_0007 copy.NEF: shows the same as DSC_0007.NEF\n" +
      "IMG_0412.CR2: taken by another camera\n" +
      "IMG_0413.CR2: may be from another camera",
  );
  await expect(page.getByText("2 files not used")).toHaveAttribute("title", "DSC_0001.JPG\nnotes.txt");
  await expect(page.getByText("Canon EOS 6D: not tested yet")).toBeVisible();
  await expect(page.getByText("Nikon D800")).toBeHidden();
  await expect(page.getByText("Stacked without the graphics card")).toHaveAttribute(
    "title",
    "the card has too little memory",
  );
});
