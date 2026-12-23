import { fetchTile, type Picture } from "./engine.ts";
import { canvasPainter, choosePainter, type Colour, type Painter, type Place, type Tile } from "./painters.ts";
import { View } from "./view.ts";

/** How many tiles are fetched at once. */
const FETCH_AT_ONCE = 8;

/** How many tiles are kept, a megabyte each. More if the window needs more than half of them. */
const KEEP = 128;

/** From this zoom on, the points of the picture show as squares. */
const SHOW_POINTS_FROM = 2;

interface Stored {
  /** `null` while it is being fetched. */
  tile: Tile | null;
  copy: number;
  /** When it was drawn last. */
  drawn: number;
}

interface Name {
  copy: number;
  column: number;
  row: number;
}

/** Shows a picture in an element, and lets the user move it and zoom. */
export class Viewer {
  private painter: Painter;
  private view: View;
  private tiles = new Map<string, Stored>();
  private fetching = 0;
  private drawings = 0;
  private scheduled = false;
  private closed = false;
  /** Points of the screen for each CSS pixel. */
  private density = 1;
  private readonly resizes = new ResizeObserver(() => this.schedule());
  private readonly closing = new AbortController();

  /** `onZoom` is told every time the zoom may have changed. */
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
  }

  showWhole() {
    this.view.zoomTo(0);
    this.schedule();
  }

  showFullSize() {
    this.view.zoomTo(1);
    this.schedule();
  }

  close() {
    this.closed = true;
    this.closing.abort();
    this.resizes.disconnect();
    this.forgetTiles();
    this.painter.canvas.remove();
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
    canvas.setAttribute("role", "img");
    canvas.setAttribute("aria-label", this.label);
    this.element.prepend(canvas);
  }

  /** Draws before the screen shows its next picture. Nothing is drawn while nothing changes. */
  private schedule() {
    if (this.scheduled || this.closed) return;
    this.scheduled = true;
    requestAnimationFrame(() => {
      this.scheduled = false;
      if (!this.closed) this.draw();
    });
  }

  private draw() {
    this.fitCanvas();
    this.drawings++;
    const wanted = this.visibleTiles(this.copyFor(this.view.zoom), 0);
    const ready = this.ready(wanted);
    const sharp = ready.length === wanted.length;
    // Under tiles that are still on their way lies the smallest copy, which is always there.
    const smallest = this.visibleTiles(this.picture.sizes.length - 1, 0);
    const drawn = sharp ? ready : [...this.ready(smallest), ...ready];
    this.painter.draw(drawn, this.background(), this.view.zoom < SHOW_POINTS_FROM);
    this.painter.canvas.dataset.sharp = String(sharp);
    this.onZoom(this.view.zoom, this.view.whole);

    this.fetch([...smallest, ...wanted]);
    this.fetch(this.visibleTiles(this.copyFor(this.view.zoom), 1));
    this.forgetOldTiles(wanted.length);
  }

  /** Gives the canvas exactly as many points as the screen has there. */
  private fitCanvas() {
    this.density = devicePixelRatio;
    const { canvas } = this.painter;
    const { width: cssWidth, height: cssHeight } = this.element.getBoundingClientRect();
    const width = Math.max(1, Math.round(cssWidth * this.density));
    const height = Math.max(1, Math.round(cssHeight * this.density));
    if (canvas.width !== width || canvas.height !== height) {
      [canvas.width, canvas.height] = [width, height];
      canvas.style.width = `${width / this.density}px`;
      canvas.style.height = `${height / this.density}px`;
    }
    this.view.resize(width, height);
  }

  private background(): Colour {
    const colour = getComputedStyle(this.element).backgroundColor.match(/\d+/g) ?? [];
    return [Number(colour[0]), Number(colour[1]), Number(colour[2])];
  }

  /** The smallest copy that still has a point for every point of the screen. */
  private copyFor(zoom: number) {
    const copy = Math.floor(Math.log2(1 / zoom) + 1e-6);
    return Math.min(Math.max(copy, 0), this.picture.sizes.length - 1);
  }

  /** The tiles of a copy that can be seen, and `margin` more on every side, from the middle outwards. */
  private visibleTiles(copy: number, margin: number): Name[] {
    const size = this.picture.tile_size * 2 ** copy;
    const [width, height] = this.picture.sizes[0]!;
    const { left, right, top, bottom } = this.view.visible;
    const span = (from: number, to: number, length: number) => {
      const first = Math.max(0, Math.floor(from / size) - margin);
      const last = Math.min(Math.ceil(length / size) - 1, Math.ceil(to / size) - 1 + margin);
      return Array.from({ length: Math.max(0, last - first + 1) }, (_, index) => first + index);
    };
    const middle = [(left + right) / 2 / size - 0.5, (top + bottom) / 2 / size - 0.5] as const;
    const distance = ({ column, row }: Name) => Math.hypot(column - middle[0], row - middle[1]);
    return span(top, bottom, height)
      .flatMap((row) => span(left, right, width).map((column) => ({ copy, column, row })))
      .sort((a, b) => distance(a) - distance(b));
  }

  private ready(names: Name[]): [Tile, Place][] {
    return names.flatMap((name) => {
      const stored = this.tiles.get(key(name));
      if (!stored?.tile) return [];
      stored.drawn = this.drawings;
      return [[stored.tile, this.place(name)] as [Tile, Place]];
    });
  }

  private place({ copy, column, row }: Name): Place {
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

  private tileSize({ copy, column, row }: Name): [number, number] {
    const { tile_size: size, sizes } = this.picture;
    const [width, height] = sizes[copy]!;
    return [Math.min(size, width - column * size), Math.min(size, height - row * size)];
  }

  private fetch(names: Name[]) {
    for (const name of names) {
      if (this.fetching >= FETCH_AT_ONCE) return;
      if (!this.tiles.has(key(name))) void this.fetchOne(name);
    }
  }

  private async fetchOne(name: Name) {
    const { painter, tiles } = this;
    const stored: Stored = { tile: null, copy: name.copy, drawn: this.drawings };
    tiles.set(key(name), stored);
    this.fetching++;
    try {
      const points = await fetchTile(this.picture.number, name.copy, name.column, name.row);
      const tile = await painter.load(points, ...this.tileSize(name));
      if (tiles.get(key(name)) === stored && painter === this.painter && !this.closed) stored.tile = tile;
      else painter.free(tile);
      this.schedule();
    } catch (reason) {
      // It is asked for again when the picture moves. Drawing now would ask all the time.
      tiles.delete(key(name));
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
      this.schedule();
    };
    const move = (right: number, down: number) => {
      this.view.move(right * this.density, down * this.density);
      this.schedule();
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
    element.addEventListener("dblclick", (event) => zoomTo(this.view.whole ? 1 : 0, event), options);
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

const key = ({ copy, column, row }: Name) => `${copy}/${column}/${row}`;
