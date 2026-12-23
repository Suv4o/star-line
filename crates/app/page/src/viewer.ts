import { fetchTile, type Address, type Picture } from "./engine.ts";
import { canvasPainter, choosePainter, type Colour, type Painter, type Place, type Tile } from "./painters.ts";
import { View } from "./view.ts";

/** How many tiles are fetched at once. */
const FETCH_AT_ONCE = 8;

/** How many tiles are kept, a megabyte each. More if the window needs more than half of them. */
const KEEP = 128;

/**
 * For how many milliseconds every picture of the screen is drawn after a movement. Drawing only once the next
 * movement has arrived misses a picture whenever it arrives a little late.
 */
const KEEP_DRAWING = 200;

/** From this zoom on, the points of the picture show as squares. */
const SHOW_POINTS_FROM = 2;

interface Stored {
  /** `null` while it is being fetched. */
  tile: Tile | null;
  copy: number;
  /** When it was drawn last. */
  drawn: number;
}

/** Shows a picture in an element, and lets the user move it and zoom. */
export class Viewer {
  private painter: Painter;
  private view: View;
  private tiles = new Map<string, Stored>();
  /** Tiles that didn't come. They are asked for again once per movement. */
  private missing = new Set<string>();
  private fetching = 0;
  private drawings = 0;
  private scheduled = false;
  private closed = false;
  private told: { sharp?: boolean; zoom?: number; whole?: boolean } = {};
  /** Until when every picture of the screen is drawn. */
  private movingUntil = 0;
  /** Points of the screen for each CSS pixel. */
  private density = 1;
  private readonly resizes = new ResizeObserver(() => this.schedule());
  private readonly closing = new AbortController();

  /** `onZoom` is told every time the zoom has changed. */
  constructor(
    private readonly element: HTMLElement,
    private readonly picture: Picture,
    private readonly label: string,
    private readonly onZoom: (zoom: number, whole: boolean) => void,
  ) {
    this.view = new View(...picture.sizes[0]!);
    this.painter = choosePainter(() => this.useCanvas());
    this.placeCanvas();
    this.listen();
    this.resizes.observe(element);
    this.watchDensity();
  }

  showWhole() {
    this.view.showWhole();
    this.moved();
  }

  showAt100() {
    this.view.zoomTo(1);
    this.moved();
  }

  close() {
    this.closed = true;
    this.closing.abort();
    this.resizes.disconnect();
    this.forgetTiles();
    this.painter.canvas.remove();
    this.painter.close();
  }

  /** The graphics card has stopped working, and its tiles are gone with it. */
  private useCanvas() {
    if (this.closed || this.painter.name === "canvas") return;
    this.tiles.clear();
    this.painter.canvas.remove();
    this.painter = canvasPainter();
    this.placeCanvas();
    this.schedule();
  }

  private placeCanvas() {
    const { canvas, name } = this.painter;
    canvas.dataset.drawnWith = name;
    this.told = {};
    canvas.setAttribute("role", "img");
    canvas.setAttribute("aria-label", this.label);
    this.element.prepend(canvas);
  }

  /** The user has moved the picture, and will probably move it further. */
  private moved() {
    if (performance.now() > this.movingUntil) this.missing.clear();
    this.movingUntil = performance.now() + KEEP_DRAWING;
    this.schedule();
  }

  /** Draws before the screen shows its next picture. Nothing is drawn while nothing changes. */
  private schedule() {
    if (this.scheduled || this.closed) return;
    this.scheduled = true;
    requestAnimationFrame(() => {
      this.scheduled = false;
      if (this.closed) return;
      this.draw();
      if (performance.now() < this.movingUntil) this.schedule();
    });
  }

  private draw() {
    this.fitCanvas();
    this.drawings++;
    const wanted = this.visibleTiles(this.copyFor(this.view.zoom), 0);
    const ready = this.ready(wanted);
    const sharp = ready.length === wanted.length;
    // Under tiles that are still on their way lies the smallest copy, which is fetched first and always kept.
    const smallest = this.visibleTiles(this.picture.sizes.length - 1, 0);
    const drawn = sharp ? ready : [...this.ready(smallest), ...ready];
    this.painter.draw(drawn, this.surround(), this.view.zoom < SHOW_POINTS_FROM);
    this.tell(sharp);

    this.fetch([...smallest, ...wanted]);
    this.fetch(this.visibleTiles(this.copyFor(this.view.zoom), 1));
    this.forgetOldTiles(wanted.length);
  }

  /** Tells only what has changed. Otherwise the browser would draw the page around the picture again each time. */
  private tell(sharp: boolean) {
    const { zoom, whole } = this.view;
    if (sharp !== this.told.sharp) this.painter.canvas.dataset.sharp = String(sharp);
    if (zoom !== this.told.zoom || whole !== this.told.whole) this.onZoom(zoom, whole);
    this.told = { sharp, zoom, whole };
  }

  /** Draws again once the window is on a screen with finer or coarser points. Its size in CSS pixels stays the same. */
  private watchDensity() {
    const redraw = () => {
      this.schedule();
      this.watchDensity();
    };
    const sameDensity = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
    sameDensity.addEventListener("change", redraw, { once: true, signal: this.closing.signal });
  }

  /** Gives the canvas exactly as many points as the screen has there. */
  private fitCanvas() {
    this.density = devicePixelRatio;
    const { canvas } = this.painter;
    const { left, top, right, bottom } = this.element.getBoundingClientRect();
    // The browser starts the element on a whole point of the screen, wherever its edge would be.
    const [firstX, firstY] = [Math.round(left * this.density), Math.round(top * this.density)];
    const width = Math.max(1, Math.round(right * this.density) - firstX);
    const height = Math.max(1, Math.round(bottom * this.density) - firstY);
    if (canvas.width !== width || canvas.height !== height) {
      [canvas.width, canvas.height] = [width, height];
      canvas.style.width = `${width / this.density}px`;
      canvas.style.height = `${height / this.density}px`;
    }
    this.view.resize(width, height);
  }

  private surround(): Colour {
    const colour = getComputedStyle(this.element).backgroundColor.match(/\d+/g) ?? [];
    return [Number(colour[0]), Number(colour[1]), Number(colour[2])];
  }

  /** The smallest copy that still has a point for every point of the screen. */
  private copyFor(zoom: number) {
    const copy = Math.floor(Math.log2(1 / zoom) + 1e-6);
    return Math.min(Math.max(copy, 0), this.picture.sizes.length - 1);
  }

  /** The tiles of a copy that can be seen, and `margin` more on every side, from the middle outwards. */
  private visibleTiles(copy: number, margin: number): Address[] {
    const size = this.picture.tile_size * 2 ** copy;
    const [width, height] = this.picture.sizes[0]!;
    const { left, right, top, bottom } = this.view.visible;
    const span = (from: number, to: number, length: number) => {
      const first = Math.max(0, Math.floor(from / size) - margin);
      const last = Math.min(Math.ceil(length / size) - 1, Math.ceil(to / size) - 1 + margin);
      return Array.from({ length: Math.max(0, last - first + 1) }, (_, index) => first + index);
    };
    const middle = [(left + right) / 2 / size - 0.5, (top + bottom) / 2 / size - 0.5] as const;
    const distance = ({ column, row }: Address) => Math.hypot(column - middle[0], row - middle[1]);
    return span(top, bottom, height)
      .flatMap((row) => span(left, right, width).map((column) => ({ copy, column, row })))
      .sort((a, b) => distance(a) - distance(b));
  }

  private ready(addresses: Address[]): [Tile, Place][] {
    return addresses.flatMap((address) => {
      const stored = this.tiles.get(key(address));
      if (!stored?.tile) return [];
      stored.drawn = this.drawings;
      return [[stored.tile, this.place(address)] as [Tile, Place]];
    });
  }

  private place({ copy, column, row }: Address): Place {
    const { tile_size: size, sizes } = this.picture;
    const scale = 2 ** copy;
    const [width, height] = sizes[0]!;
    const [left, top] = [column * size * scale, row * size * scale];
    const right = Math.min(left + size * scale, width);
    const bottom = Math.min(top + size * scale, height);
    const [tileWidth, tileHeight] = this.tileSize({ copy, column, row });
    return {
      left: this.view.left(left),
      top: this.view.top(top),
      width: this.view.left(right) - this.view.left(left),
      height: this.view.top(bottom) - this.view.top(top),
      shareX: (right - left) / scale / tileWidth,
      shareY: (bottom - top) / scale / tileHeight,
    };
  }

  private tileSize({ copy, column, row }: Address): [number, number] {
    const { tile_size: size, sizes } = this.picture;
    const [width, height] = sizes[copy]!;
    return [Math.min(size, width - column * size), Math.min(size, height - row * size)];
  }

  private fetch(addresses: Address[]) {
    for (const address of addresses) {
      if (this.fetching >= FETCH_AT_ONCE) return;
      const name = key(address);
      if (!this.tiles.has(name) && !this.missing.has(name)) void this.fetchOne(address);
    }
  }

  private async fetchOne(address: Address) {
    const { painter, tiles } = this;
    const stored: Stored = { tile: null, copy: address.copy, drawn: this.drawings };
    tiles.set(key(address), stored);
    this.fetching++;
    try {
      const points = await fetchTile(this.picture.number, address);
      const tile = await painter.load(points, ...this.tileSize(address));
      if (tiles.get(key(address)) === stored && painter === this.painter && !this.closed) stored.tile = tile;
      else painter.free(tile);
      this.schedule();
    } catch (reason) {
      tiles.delete(key(address));
      this.missing.add(key(address));
      console.error(reason);
    } finally {
      this.fetching--;
    }
  }

  private forgetOldTiles(visible: number) {
    const tooMany = this.tiles.size - Math.max(KEEP, visible * 2);
    if (tooMany <= 0) return;
    const smallest = this.picture.sizes.length - 1;
    const old = [...this.tiles]
      .filter(([, { tile, copy, drawn }]) => tile && copy !== smallest && drawn < this.drawings)
      .sort(([, a], [, b]) => a.drawn - b.drawn);
    for (const [name, { tile }] of old.slice(0, tooMany)) {
      this.painter.free(tile!);
      this.tiles.delete(name);
    }
  }

  private forgetTiles() {
    for (const { tile } of this.tiles.values()) if (tile) this.painter.free(tile);
    this.tiles.clear();
  }

  private listen() {
    const { element } = this;
    const options = { signal: this.closing.signal, passive: false };
    /** The point of the screen under the mouse, counted from the corner of the picture's area. */
    const at = ({ clientX, clientY }: MouseEvent) => {
      const { left, top } = element.getBoundingClientRect();
      return [(clientX - left) * this.density, (clientY - top) * this.density] as const;
    };
    const zoomTo = (zoom: number, event: MouseEvent) => {
      this.view.zoomTo(zoom, ...at(event));
      this.moved();
    };
    const move = (right: number, down: number) => {
      this.view.move(right * this.density, down * this.density);
      this.moved();
    };

    let held: { x: number; y: number } | null = null;
    element.addEventListener(
      "pointerdown",
      (event) => {
        if (event.button !== 0) return;
        element.setPointerCapture(event.pointerId);
        element.classList.add("held");
        held = { x: event.clientX, y: event.clientY };
      },
      options,
    );
    element.addEventListener(
      "pointermove",
      (event) => {
        if (!held) return;
        move(held.x - event.clientX, held.y - event.clientY);
        held = { x: event.clientX, y: event.clientY };
      },
      options,
    );
    for (const end of ["pointerup", "pointercancel"] as const) {
      element.addEventListener(
        end,
        () => {
          held = null;
          element.classList.remove("held");
        },
        options,
      );
    }
    element.addEventListener("dblclick", (event) => (this.view.whole ? zoomTo(1, event) : this.showWhole()), options);
    element.addEventListener(
      "wheel",
      (event) => {
        event.preventDefault();
        // Browsers report a pinch on a touchpad as a wheel with the control key.
        if (event.ctrlKey) zoomTo(this.view.zoom * Math.exp(-event.deltaY / 100), event);
        else move(event.deltaX, event.deltaY);
      },
      options,
    );
    // Safari's engine has its own events for a pinch.
    let zoomBefore = 1;
    const onPinch = (type: string, act: (event: MouseEvent & { scale: number }) => void) =>
      element.addEventListener(
        type,
        (event) => {
          event.preventDefault();
          act(event as MouseEvent & { scale: number });
        },
        options,
      );
    onPinch("gesturestart", () => (zoomBefore = this.view.zoom));
    onPinch("gesturechange", (event) => zoomTo(zoomBefore * event.scale, event));
  }
}

const key = ({ copy, column, row }: Address) => `${copy}/${column}/${row}`;
