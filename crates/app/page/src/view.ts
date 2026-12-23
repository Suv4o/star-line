/** The most that a picture can be enlarged. */
const MOST_ZOOM = 8;

/**
 * Which part of a picture the window shows. Zoom 1 is 100%: one point of the picture on one point of the screen.
 * Every length is in points of the screen, unless it says otherwise.
 */
export class View {
  zoom = 1;
  /** Whether the whole picture is shown, also after the window changes its size. */
  whole = true;
  /** The point of the picture in the middle of the window. */
  private x: number;
  private y: number;
  private width = 1;
  private height = 1;

  constructor(
    private readonly pictureWidth: number,
    private readonly pictureHeight: number,
  ) {
    this.x = pictureWidth / 2;
    this.y = pictureHeight / 2;
  }

  /** The zoom at which the whole picture fits. A small picture isn't enlarged for that. */
  private get wholeZoom() {
    return Math.min(this.width / this.pictureWidth, this.height / this.pictureHeight, 1);
  }

  /** The window has another size. */
  resize(width: number, height: number) {
    [this.width, this.height] = [width, height];
    if (this.whole) this.showWhole();
    else this.zoomTo(this.zoom);
  }

  showWhole() {
    this.zoomTo(this.wholeZoom);
  }

  move(right: number, down: number) {
    this.x += right / this.zoom;
    this.y += down / this.zoom;
    this.stayInside();
  }

  /** Zooms, and keeps the point of the picture that is at `x` and `y` where it is. */
  zoomTo(zoom: number, x = this.width / 2, y = this.height / 2) {
    const [right, down] = [x - this.width / 2, y - this.height / 2];
    const before = this.zoom;
    this.whole = zoom <= this.wholeZoom;
    this.zoom = Math.min(Math.max(zoom, this.wholeZoom), MOST_ZOOM);
    this.x += right / before - right / this.zoom;
    this.y += down / before - down / this.zoom;
    this.stayInside();
  }

  /** Where a column of the picture starts. It is always a whole point, so tiles meet without a seam. */
  left(column: number) {
    return Math.round(this.width / 2 - this.x * this.zoom) + Math.round(column * this.zoom);
  }

  /** Where a row of the picture starts. */
  top(row: number) {
    return Math.round(this.height / 2 - this.y * this.zoom) + Math.round(row * this.zoom);
  }

  /** The part of the picture that can be seen, in points of the picture. */
  get visible() {
    const [x, y] = [this.width / 2 / this.zoom, this.height / 2 / this.zoom];
    return { left: this.x - x, right: this.x + x, top: this.y - y, bottom: this.y + y };
  }

  /** Leaves nothing empty beside a picture that is larger than the window, and centres a smaller one. */
  private stayInside() {
    const inside = (middle: number, picture: number, window: number) => {
      const half = window / 2 / this.zoom;
      return half * 2 >= picture ? picture / 2 : Math.min(Math.max(middle, half), picture - half);
    };
    this.x = inside(this.x, this.pictureWidth, this.width);
    this.y = inside(this.y, this.pictureHeight, this.height);
  }
}
