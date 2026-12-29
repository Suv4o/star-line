// Stands in for the engine and for Tauri around the page, so that the real page runs in an ordinary browser.
// `crates/app/tests/start_up.rs` checks the page with the real ones.

import type { Page } from "@playwright/test";
import type { Progress, Project, Report } from "../src/engine.ts";
import { recordedReport } from "./recorded-report.ts";

export type Colour = [red: number, green: number, blue: number];

/** Draws the points of one tile. `x` and `y` count from the top left of the copy that the tile is from. */
export type Paint = (x: number, y: number, tile: { copy: number; column: number; row: number }) => Colour;

/** The colour says which point of the picture it is, up to 4096 × 4096. */
export const positions: Paint = (x, y) => [x & 255, y & 255, (x >> 8) | ((y >> 8) << 4)];
export const positionOf = ([red, green, blue]: Colour) => ({
  x: red | ((blue & 15) << 8),
  y: green | ((blue >> 4) << 8),
});

export interface StandInPicture {
  width: number;
  height: number;
  paint: Paint;
  report?: Partial<Report>;
}

/** What the window's graphics card is like. The page can only find out by asking the browser. */
export type GraphicsCard = "a card" | "none" | { name: string };

interface InPage {
  calls: { command: string; project?: Project }[];
  chosen: string | null;
  dialogTrouble: string | null;
  moveToScreen(density: number): void;
  tell(event: string, payload: unknown): void;
  progress(progress: Progress): void;
  answer(result: { opened?: unknown; trouble?: string }): void;
}

declare global {
  interface Window {
    standIn: InPage;
    /** How many milliseconds it takes until the page is told about drops. */
    listenAfter?: number;
  }
}

export class StandInEngine {
  /** The tiles that the page asked for, as picture/copy/column/row. */
  readonly tiles: string[] = [];
  /** Whether the engine has no tiles to give. */
  outOfTiles = false;
  private pictures: StandInPicture[] = [];
  private page: Page;

  // Written out, because Node can't run the short way in photograph.ts.
  private constructor(page: Page) {
    this.page = page;
  }

  static async start(page: Page, graphicsCard: GraphicsCard = "a card"): Promise<StandInEngine> {
    const engine = new StandInEngine(page);
    await page.addInitScript(standInForTauri);
    await page.addInitScript(standInForGraphicsCard, graphicsCard);
    await page.route("http://tile.localhost/**", async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1);
      engine.tiles.push(name);
      const body = engine.outOfTiles ? null : engine.tile(name);
      const headers = { "access-control-allow-origin": "*" };
      await route.fulfill(body ? { body, headers } : { status: 404, headers });
    });
    await page.goto("/");
    return engine;
  }

  /** Drops files or folders on the window. */
  async drop(...paths: string[]) {
    await this.tell("tauri://drag-drop", { paths, position: { x: 10, y: 10 } });
  }

  async tell(event: string, payload: unknown = {}) {
    await this.page.evaluate(([event, payload]) => window.standIn.tell(event, payload), [event, payload] as const);
  }

  async progress(step: Progress["step"], frames_done: number, frames: number) {
    await this.page.evaluate((progress) => window.standIn.progress(progress), { step, frames_done, frames });
  }

  /** The stack is done. */
  async finish(picture: StandInPicture) {
    this.pictures.push(picture);
    const opened = {
      picture: { number: this.pictures.length, tile_size: 512, sizes: sizes(picture) },
      report: { ...recordedReport, ...picture.report },
    };
    await this.page.evaluate((opened) => window.standIn.answer({ opened }), opened);
  }

  async fail(trouble: string) {
    await this.page.evaluate((trouble) => window.standIn.answer({ trouble }), trouble);
  }

  /** Drops a folder and shows this picture as its stack. */
  async show(picture: StandInPicture) {
    await this.drop("/photos/night");
    await this.finish(picture);
    await this.page.locator("canvas[data-sharp=true]").waitFor();
  }

  async willChoose(folder: string | null) {
    await this.page.evaluate((folder) => {
      window.standIn.chosen = folder;
    }, folder);
  }

  /** The dialog for choosing a folder doesn't work. */
  async dialogFails(trouble: string) {
    await this.page.evaluate((trouble) => {
      window.standIn.dialogTrouble = trouble;
    }, trouble);
  }

  /**
   * The window is now on a screen with so many points to a CSS pixel. Like Safari's engine, this only tells those who
   * ask for it: the page keeps its size.
   */
  async moveToScreen(density: number) {
    await this.page.evaluate((density) => window.standIn.moveToScreen(density), density);
  }

  /** What the engine was asked to stack. */
  async projects(): Promise<Project[]> {
    const calls = await this.page.evaluate(() => window.standIn.calls);
    return calls.flatMap(({ command, project }) => (command === "stack_photos" && project ? [project] : []));
  }

  /** The folders that it was asked to stack. */
  async opened(): Promise<string[]> {
    return (await this.projects()).map(({ photos }) => photos);
  }

  private tile(name: string): Buffer | null {
    const [number, copy, column, row] = name.split("/").map(Number) as [number, number, number, number];
    const picture = this.pictures[number - 1];
    const size = picture && sizes(picture)[copy];
    if (!size) return null;
    const [left, top] = [column * 512, row * 512];
    const [width, height] = [Math.min(512, size[0] - left), Math.min(512, size[1] - top)];
    if (width <= 0 || height <= 0) return null;
    const points = Buffer.alloc(width * height * 4, 255);
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        points.set(picture.paint(left + x, top + y, { copy, column, row }), (y * width + x) * 4);
      }
    }
    return points;
  }
}

/** The sizes of a picture and its smaller copies, as the engine makes them. */
function sizes({ width, height }: StandInPicture): [number, number][] {
  const sizes: [number, number][] = [[width, height]];
  while (Math.max(width, height) > 512) {
    [width, height] = [Math.ceil(width / 2), Math.ceil(height / 2)];
    sizes.push([width, height]);
  }
  return sizes;
}

/** Runs in the page before its own scripts, in place of what Tauri puts there. */
function standInForTauri() {
  const callbacks = new Map<number, (message: unknown) => void>();
  const listeners = new Map<string, number[]>();
  let next = 1;
  let answer: InPage["answer"] = () => {
    throw new Error("the page hasn't opened a folder");
  };
  let progress = { id: 0, index: 0 };

  const densityQueries: MediaQueryList[] = [];
  const matchMedia = window.matchMedia.bind(window);
  window.matchMedia = (query) => {
    const list = matchMedia(query);
    if (query.includes("resolution")) densityQueries.push(list);
    return list;
  };

  window.standIn = {
    calls: [],
    chosen: null,
    dialogTrouble: null,
    moveToScreen(density) {
      Object.defineProperty(window, "devicePixelRatio", { value: density, configurable: true });
      for (const query of densityQueries.splice(0)) query.dispatchEvent(new Event("change"));
    },
    tell(event, payload) {
      for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
    },
    progress(message) {
      callbacks.get(progress.id)?.({ message, index: progress.index++ });
    },
    answer: (result) => answer(result),
  };

  const commands: Record<string, (options: any) => unknown> = {
    choose_folder: () => (window.standIn.dialogTrouble === null ? window.standIn.chosen : Promise.reject(window.standIn.dialogTrouble)),
    stack_photos: (options) =>
      new Promise((resolve, reject) => {
        progress = { id: options.progress.id, index: 0 };
        answer = ({ opened, trouble }) => (trouble === undefined ? resolve(opened) : reject(trouble));
      }),
    async "plugin:event|listen"({ event, handler }) {
      if (window.listenAfter) await new Promise((later) => setTimeout(later, window.listenAfter));
      listeners.set(event, [...(listeners.get(event) ?? []), handler]);
      return handler;
    },
  };

  Object.assign(window, {
    __TAURI_INTERNALS__: {
      metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
      transformCallback(callback: (message: unknown) => void) {
        callbacks.set(next, callback);
        return next++;
      },
      unregisterCallback: (id: number) => callbacks.delete(id),
      convertFileSrc: (path: string, protocol: string) => `http://${protocol}.localhost/${encodeURIComponent(path)}`,
      async invoke(command: string, options: { project?: Project }) {
        const run = commands[command];
        if (!run) throw new Error(`the stand-in engine doesn't know ${command}`);
        window.standIn.calls.push({ command, project: options?.project });
        return run(options);
      },
    },
  });
}

/** Makes the browser report this graphics card, whatever the computer that runs the test has. */
function standInForGraphicsCard(card: GraphicsCard) {
  const original = HTMLCanvasElement.prototype.getContext as (type: string, options?: object) => any;
  HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, type: string, options?: any) {
    if (!type.startsWith("webgl")) return original.call(this, type, options);
    if (card === "none" && options?.failIfMajorPerformanceCaveat) return null;
    return original.call(this, type, { ...options, failIfMajorPerformanceCaveat: false });
  } as typeof HTMLCanvasElement.prototype.getContext;

  const name = typeof card === "object" ? card.name : "Made-up Graphics 3000";
  const getParameter = WebGL2RenderingContext.prototype.getParameter;
  WebGL2RenderingContext.prototype.getParameter = function (what) {
    const unmaskedRenderer = 0x9246;
    return what === unmaskedRenderer || what === this.RENDERER ? name : getParameter.call(this, what);
  };
}
