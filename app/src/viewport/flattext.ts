// Labels that lie in the model at their own size (CAD text, #851). Each different line of text is drawn once into a
// shared picture (a sheet), and every label is a rectangle showing its part of one: thousands of them are a few meshes.
import * as THREE from "three";
import type { FlatText } from "../engine";
import { cleanLabel } from "../pluginclean";

export type FlatLabel = { at: [number, number, number]; text: string; flat: FlatText };

/** From one line to the next, in letter heights (core `LINE_STEP`). */
export const LINE_STEP = 5 / 3;
const SHEET = 2048;
const MAX_SHEETS = 6;
/** letter height on a sheet, in pixels, when everything fits; and the least it goes down to */
const SHARP = 44;
const COARSE = 10;
/** the drawings' own face first, so the screen and the sheets match */
const FONT = `Inter, "SketchCraft Fallback", system-ui, sans-serif`;
const CAPITAL = 0.727;

/** One line's place on a sheet: `k` pixels to a letter height, with a margin of `m` letter heights around it. */
export type Tile = { sheet: number; x: number; y: number; w: number; h: number; k: number };
/** room around a line for tails, accents and overhang, in letter heights */
const MARGIN = 0.45;

/**
 * Put lines (their widths in letter heights) on as few sheets as they need, as sharp as fits in `MAX_SHEETS`. What
 * still doesn't fit at the coarsest is left out (undefined).
 */
export function packLines(widths: number[], sharp = SHARP): { tiles: (Tile | undefined)[]; sheets: number } {
  let k = sharp;
  for (;;) {
    const tiles: (Tile | undefined)[] = [];
    const h = Math.ceil((1 + 2 * MARGIN) * k);
    let sheet = 0, x = 0, y = 0;
    let fits = true;
    for (const w of widths) {
      // a line longer than a sheet is drawn less sharp, not cut
      const own = Math.min(k, (SHEET - 2) / (w + 2 * MARGIN));
      const wide = Math.ceil((w + 2 * MARGIN) * own);
      if (x + wide > SHEET) {
        x = 0;
        y += h;
      }
      if (y + h > SHEET) {
        sheet++;
        x = y = 0;
      }
      if (sheet >= MAX_SHEETS) {
        fits = false;
        tiles.push(undefined);
        continue;
      }
      tiles.push({ sheet, x, y, w: wide, h: Math.ceil((1 + 2 * MARGIN) * own), k: own });
      x += wide;
    }
    if (fits || k <= COARSE) return { tiles, sheets: Math.min(sheet + 1, MAX_SHEETS) };
    k = Math.max(COARSE, k * 0.7);
  }
}

/** Where line `i` of `n` starts (the left end of its feet), `width` metres long: the same as core `FlatText::line_start`. */
export function lineStart(at: [number, number, number], f: FlatText, i: number, n: number, width: number): [number, number, number] {
  const [ax, ay] = f.align ?? [0, 0];
  const right = -ax * width;
  const rise = f.height * ((n - 1 - i) * LINE_STEP - ay * (1 + (n - 1) * LINE_STEP));
  return [0, 1, 2].map((c) => at[c] + f.along[c] * right + f.up[c] * rise) as [number, number, number];
}

/** The flat labels of one viewport. The sheets are kept until the labels change, as the model is rebuilt on every edit. */
export class FlatLabels {
  private key = "";
  private meshes: THREE.Mesh[] = [];

  /** The meshes for these labels, `color` as a CSS color. */
  build(labels: FlatLabel[], color: string, clip: THREE.Plane[]): THREE.Mesh[] {
    const key = labels.length ? JSON.stringify([color, labels.map((l) => [l.at, l.text, l.flat])]) : "";
    if (key !== this.key) {
      this.dispose();
      this.key = key;
      if (labels.length) this.meshes = draw(labels, color);
    }
    for (const m of this.meshes) (m.material as THREE.Material).clippingPlanes = clip;
    return this.meshes;
  }

  dispose() {
    for (const m of this.meshes) {
      m.geometry.dispose();
      const mat = m.material as THREE.MeshBasicMaterial;
      mat.map?.dispose();
      mat.dispose();
    }
    this.meshes = [];
    this.key = "";
  }
}

function draw(labels: FlatLabel[], color: string): THREE.Mesh[] {
  const pen = document.createElement("canvas").getContext("2d");
  if (!pen) return [];
  const font = (k: number) => `${k / CAPITAL}px ${FONT}`;
  pen.font = font(100);
  // (words from a file: hidden and direction-turning characters out, as on every label)
  const lines = labels.map((l) => l.text.split("\n").map((s) => cleanLabel(s, 400)));
  const at = new Map<string, number>();
  const widths: number[] = [];
  for (const s of lines.flat()) {
    if (!s || at.has(s)) continue;
    at.set(s, widths.length);
    widths.push(pen.measureText(s).width / 100);
  }
  const { tiles, sheets } = packLines(widths);
  const pages = Array.from({ length: sheets }, (_, n) => {
    const used = tiles.reduce((m, t) => (t?.sheet === n ? Math.max(m, t.y + t.h) : m), 1);
    const canvas = document.createElement("canvas");
    canvas.width = SHEET;
    canvas.height = Math.min(SHEET, used);
    const g = canvas.getContext("2d")!;
    g.fillStyle = color;
    g.textBaseline = "alphabetic";
    return { canvas, g, pos: [] as number[], uv: [] as number[], index: [] as number[] };
  });
  for (const [s, i] of at) {
    const t = tiles[i];
    if (!t) continue;
    const g = pages[t.sheet].g;
    g.font = font(t.k);
    g.fillText(s, t.x + MARGIN * t.k, t.y + (1 + MARGIN) * t.k);
  }
  labels.forEach((l, n) => {
    const f = l.flat;
    lines[n].forEach((s, i) => {
      const id = at.get(s);
      const t = id == null ? undefined : tiles[id];
      if (!t) return;
      const p = pages[t.sheet];
      const o = lineStart(l.at, f, i, lines[n].length, widths[id!] * f.height);
      // the whole tile, in metres from the line's start
      const m = f.height / t.k;
      const [x0, x1] = [-MARGIN * f.height, (t.w - MARGIN * t.k) * m];
      const [y0, y1] = [(1 + MARGIN) * f.height - t.h * m, (1 + MARGIN) * f.height];
      const base = p.pos.length / 3;
      for (const [x, y] of [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]) for (let c = 0; c < 3; c++) p.pos.push(o[c] + f.along[c] * x + f.up[c] * y);
      const [u0, u1] = [t.x / p.canvas.width, (t.x + t.w) / p.canvas.width];
      const [v0, v1] = [1 - (t.y + t.h) / p.canvas.height, 1 - t.y / p.canvas.height];
      p.uv.push(u0, v0, u1, v0, u1, v1, u0, v1);
      p.index.push(base, base + 1, base + 2, base, base + 2, base + 3);
    });
  });
  return pages.filter((p) => p.index.length).map((p) => {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(p.pos, 3));
    geo.setAttribute("uv", new THREE.Float32BufferAttribute(p.uv, 2));
    geo.setIndex(p.index);
    const map = new THREE.CanvasTexture(p.canvas);
    map.colorSpace = THREE.SRGBColorSpace;
    map.anisotropy = 8;
    // on the floor it lies on, not fighting it; a wall in front still hides it
    const mat = new THREE.MeshBasicMaterial({ map, transparent: true, depthWrite: false, side: THREE.DoubleSide, toneMapped: false, polygonOffset: true, polygonOffsetFactor: -4, polygonOffsetUnits: -4 });
    const mesh = new THREE.Mesh(geo, mat);
    mesh.name = "flat-text";
    mesh.renderOrder = 9;
    mesh.raycast = () => {};
    return mesh;
  });
}
