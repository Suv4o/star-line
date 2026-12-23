// Two ways of drawing tiles: with the graphics card, and without one.

/** A tile, ready to be drawn. */
export type Tile = WebGLTexture | ImageBitmap;

/** Where a tile goes, in whole points of the screen. */
export interface Place {
  left: number;
  top: number;
  width: number;
  height: number;
  /** How much of the tile is drawn. Less than 1 if its last column or row reaches over the picture's edge. */
  shareX: number;
  shareY: number;
}

export interface Painter {
  readonly name: "webgl" | "canvas";
  readonly canvas: HTMLCanvasElement;
  load(points: Uint8ClampedArray<ArrayBuffer>, width: number, height: number): Tile | Promise<Tile>;
  free(tile: Tile): void;
  /** Gives back all memory now. The browser would keep it for as long as it likes. */
  close(): void;
  /** Draws tiles over each other, on an empty surround. `smooth` blends points that are enlarged or reduced. */
  draw(tiles: [Tile, Place][], surround: Colour, smooth: boolean): void;
}

/** Red, green and blue, from 0 to 255. */
export type Colour = [number, number, number];

/** Picks the graphics card if there is one. `onLost` is called if it stops working later. */
export function choosePainter(onLost: () => void): Painter {
  return webGlPainter(onLost) ?? canvasPainter();
}

export function canvasPainter(): Painter {
  const canvas = document.createElement("canvas");
  const context = canvas.getContext("2d", { alpha: false })!;
  return {
    name: "canvas",
    canvas,
    load: (points, width, height) => createImageBitmap(new ImageData(points, width, height)),
    free: (tile) => (tile as ImageBitmap).close(),
    close: () => ([canvas.width, canvas.height] = [0, 0]),
    draw(tiles, surround, smooth) {
      context.fillStyle = `rgb(${surround})`;
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.imageSmoothingEnabled = smooth;
      for (const [tile, { left, top, width, height, shareX, shareY }] of tiles) {
        const image = tile as ImageBitmap;
        context.drawImage(image, 0, 0, image.width * shareX, image.height * shareY, left, top, width, height);
      }
    },
  };
}

/** Software that stands in for a graphics card. It draws slower than a plain canvas. */
const MADE_OF_SOFTWARE = /swiftshader|llvmpipe|softpipe|lavapipe|software|basic render/i;

const CORNERS = `#version 300 es
uniform vec4 place;
uniform vec2 share;
uniform vec2 size;
out vec2 point;
void main() {
  vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  point = corner * share;
  vec2 position = (place.xy + corner * place.zw) / size * 2.0 - 1.0;
  gl_Position = vec4(position.x, -position.y, 0.0, 1.0);
}`;

const POINTS = `#version 300 es
precision highp float;
uniform sampler2D tile;
in vec2 point;
out vec4 colour;
void main() {
  colour = texture(tile, point);
}`;

function webGlPainter(onLost: () => void): Painter | null {
  const canvas = document.createElement("canvas");
  const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, failIfMajorPerformanceCaveat: true });
  if (!gl || MADE_OF_SOFTWARE.test(rendererName(gl))) return null;

  const program = gl.createProgram();
  for (const [type, source] of [
    [gl.VERTEX_SHADER, CORNERS],
    [gl.FRAGMENT_SHADER, POINTS],
  ] as const) {
    const shader = gl.createShader(type)!;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.error("the graphics card can't draw tiles", gl.getProgramInfoLog(program));
    return null;
  }
  gl.useProgram(program);
  gl.bindVertexArray(gl.createVertexArray());
  const [place, share, size] = ["place", "share", "size"].map((name) => gl.getUniformLocation(program, name));
  canvas.addEventListener("webglcontextlost", onLost);

  return {
    name: "webgl",
    canvas,
    load(points, width, height) {
      const texture = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(points.buffer));
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      return texture;
    },
    free: (tile) => gl.deleteTexture(tile as WebGLTexture),
    close: () => gl.getExtension("WEBGL_lose_context")?.loseContext(),
    draw(tiles, [red, green, blue], smooth) {
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.clearColor(red / 255, green / 255, blue / 255, 1);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.uniform2f(size!, canvas.width, canvas.height);
      const filter = smooth ? gl.LINEAR : gl.NEAREST;
      for (const [tile, { left, top, width, height, shareX, shareY }] of tiles) {
        gl.bindTexture(gl.TEXTURE_2D, tile as WebGLTexture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
        gl.uniform4f(place!, left, top, width, height);
        gl.uniform2f(share!, shareX, shareY);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      }
    },
  };
}

function rendererName(gl: WebGL2RenderingContext): string {
  const names = gl.getExtension("WEBGL_debug_renderer_info");
  return String(gl.getParameter(names ? names.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
}
