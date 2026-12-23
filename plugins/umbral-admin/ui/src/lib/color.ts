/**
 * Design tokens are `oklch(...)` strings; ApexCharts shades and blends colours itself and needs hex. These are the
 * conversions, as pure functions (OKLCH → OKLab → linear sRGB → sRGB), so no canvas is needed to read a token.
 */

const clamp01 = (n: number) => Math.min(1, Math.max(0, n));
const toByte = (n: number) => Math.round(clamp01(n) * 255);
const gamma = (linear: number) => (linear <= 0.0031308 ? 12.92 * linear : 1.055 * Math.pow(linear, 1 / 2.4) - 0.055);
const hex2 = (n: number) => toByte(n).toString(16).padStart(2, "0");

export type Rgb = [number, number, number];

/** `oklch(0.575 0.163 256)` (or with %, `/ alpha`, `deg`) to sRGB bytes; `null` if it is not an oklch colour. */
export function parseOklch(css: string): Rgb | null {
  const match = /^oklch\(\s*([\d.]+)(%?)\s+([\d.]+)\s+([\d.]+)(?:deg)?\s*(?:\/\s*[\d.]+%?\s*)?\)$/i.exec(css.trim());
  if (!match) return null;
  const l = Number(match[1]) / (match[2] ? 100 : 1);
  const c = Number(match[3]);
  const h = (Number(match[4]) * Math.PI) / 180;
  const a = c * Math.cos(h);
  const b = c * Math.sin(h);
  // OKLab to linear sRGB (Björn Ottosson's matrices).
  const l_ = l + 0.3963377774 * a + 0.2158037573 * b;
  const m_ = l - 0.1055613458 * a - 0.0638541728 * b;
  const s_ = l - 0.0894841775 * a - 1.291485548 * b;
  const [l3, m3, s3] = [l_ ** 3, m_ ** 3, s_ ** 3];
  const r = 4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3;
  const g = -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3;
  const bl = -0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3;
  return [toByte(gamma(r)), toByte(gamma(g)), toByte(gamma(bl))];
}

/** `#rgb`, `#rrggbb` or `rgb(r, g, b)` to bytes. */
export function parseSimple(css: string): Rgb | null {
  const value = css.trim();
  const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(value);
  if (short) return short.slice(1, 4).map((d) => parseInt(d + d, 16)) as Rgb;
  const long = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value);
  if (long) return long.slice(1, 4).map((d) => parseInt(d, 16)) as Rgb;
  const rgb = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)/i.exec(value);
  return rgb ? ([Number(rgb[1]), Number(rgb[2]), Number(rgb[3])] as Rgb) : null;
}

export const toHex = ([r, g, b]: Rgb) => `#${hex2(r / 255)}${hex2(g / 255)}${hex2(b / 255)}`;

/** Any colour a token can hold, as hex; `fallback` (mid grey) when it is something else, rather than throwing. */
export function cssToHex(css: string, fallback = "#888888"): string {
  const rgb = parseOklch(css) ?? parseSimple(css);
  return rgb ? toHex(rgb) : fallback;
}

/** `t` of the way from `a` to `b` (0 = a, 1 = b), per channel. */
export function mixHex(a: string, b: string, t: number): string {
  const from = parseSimple(a) ?? ([136, 136, 136] as Rgb);
  const to = parseSimple(b) ?? ([136, 136, 136] as Rgb);
  return toHex(from.map((value, i) => value + ((to[i] ?? value) - value) * t) as Rgb);
}
