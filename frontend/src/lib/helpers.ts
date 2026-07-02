import type { DeviceState, RawDeviceState } from './types';

/** Flatten the backend's externally-tagged DeviceState into a flat shape. */
export function normalizeState(raw: RawDeviceState): DeviceState {
  if ('Bulb' in raw) {
    return { kind: 'bulb', isOn: raw.Bulb.is_on, brightness: raw.Bulb.brightness };
  }
  if ('Dimmer' in raw) {
    return { kind: 'dimmer', isOn: raw.Dimmer.is_on, brightness: raw.Dimmer.brightness };
  }
  return { kind: 'plug', isOn: raw.Plug.is_on, brightness: null };
}

/** Human label for a device state display, e.g. "On · 50%" or "Off". */
export function stateLabel(state: DeviceState | undefined): string {
  if (!state) return 'Loading...';
  const onOff = state.isOn ? 'On' : 'Off';
  if (state.brightness != null && state.kind !== 'plug') {
    return `${onOff} · ${state.brightness}%`;
  }
  return onOff;
}

/** Format an hour/minute pair as HH:MM. */
export function formatClock(hour: number, minute: number): string {
  const h = String(hour).padStart(2, '0');
  const m = String(minute).padStart(2, '0');
  return `${h}:${m}`;
}

/** Simple trailing debounce. */
export function debounce<A extends unknown[]>(fn: (...args: A) => void, ms: number): (...args: A) => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return (...args: A) => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => fn(...args), ms);
  };
}

// ---------------------------------------------------------------------------
// Color helpers (ported from the legacy dashboard JS)
// ---------------------------------------------------------------------------

export interface Hsl {
  h: number;
  s: number;
  l: number;
}

export function hexToHsl(hex: string): Hsl {
  const r = parseInt(hex.slice(1, 3), 16) / 255;
  const g = parseInt(hex.slice(3, 5), 16) / 255;
  const b = parseInt(hex.slice(5, 7), 16) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  let h = 0;
  let s = 0;
  const l = (max + min) / 2;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    switch (max) {
      case r:
        h = ((g - b) / d + (g < b ? 6 : 0)) / 6;
        break;
      case g:
        h = ((b - r) / d + 2) / 6;
        break;
      default:
        h = ((r - g) / d + 4) / 6;
        break;
    }
  }
  return { h: Math.round(h * 360), s: Math.round(s * 100), l: Math.round(l * 100) };
}

const COLOR_NAMES: [number, number, number, string][] = [
  [0, 100, 50, 'Red'],
  [15, 100, 50, 'Vermilion'],
  [30, 100, 50, 'Orange'],
  [45, 100, 50, 'Amber'],
  [60, 100, 50, 'Yellow'],
  [75, 80, 50, 'Lime'],
  [120, 100, 35, 'Green'],
  [150, 100, 40, 'Emerald'],
  [170, 100, 40, 'Teal'],
  [180, 100, 40, 'Cyan'],
  [200, 100, 45, 'Sky Blue'],
  [220, 100, 50, 'Blue'],
  [240, 100, 50, 'Indigo'],
  [270, 100, 50, 'Purple'],
  [290, 100, 50, 'Violet'],
  [310, 100, 50, 'Magenta'],
  [330, 100, 50, 'Pink'],
  [345, 100, 50, 'Rose'],
];

export function colorName(h: number, s: number, l: number): string {
  if (l <= 10) return 'Black';
  if (l >= 95) return 'White';
  if (s <= 10) {
    if (l < 30) return 'Dark Gray';
    if (l < 60) return 'Gray';
    return 'Light Gray';
  }
  if (s <= 25) {
    if (l < 40) return 'Dark Gray';
    if (l < 70) return 'Silver';
    return 'Off-White';
  }
  let bestName = COLOR_NAMES[0][3];
  let bestDist = 999;
  for (const [ch, , , name] of COLOR_NAMES) {
    let dh = Math.abs(h - ch);
    if (dh > 180) dh = 360 - dh;
    if (dh < bestDist) {
      bestDist = dh;
      bestName = name;
    }
  }
  if (l < 25) return `Dark ${bestName}`;
  if (l > 75) return `Light ${bestName}`;
  return bestName;
}

// ---------------------------------------------------------------------------
// Timeline geometry (viewBox 800 x 120, top pad 10, bottom pad 20)
// ---------------------------------------------------------------------------

export const TIMELINE = { width: 800, height: 120, padTop: 10, padBottom: 20 } as const;
const GRAPH_H = TIMELINE.height - TIMELINE.padTop - TIMELINE.padBottom;

/** X position for an hour (0..24) across the timeline width. */
export function timelineX(hour: number): number {
  return (hour / 24) * TIMELINE.width;
}

/** Y position for a brightness percentage (0..100). */
export function timelineY(brightness: number): number {
  return TIMELINE.padTop + GRAPH_H - (brightness / 100) * GRAPH_H;
}

/** SVG path `d` for the brightness curve line. */
export function timelineCurvePath(curve: [number, number][]): string {
  return curve
    .map(([hour, bri], i) => `${i === 0 ? 'M' : 'L'} ${timelineX(hour)} ${timelineY(bri)}`)
    .join(' ');
}

/** SVG path `d` for the filled area under the curve. */
export function timelineFillPath(curve: [number, number][]): string {
  if (curve.length === 0) return '';
  const baseline = TIMELINE.height - TIMELINE.padBottom;
  const first = curve[0];
  let d = `M ${timelineX(first[0])} ${baseline}`;
  for (const [hour, bri] of curve) {
    d += ` L ${timelineX(hour)} ${timelineY(bri)}`;
  }
  d += ` L ${TIMELINE.width} ${baseline} Z`;
  return d;
}

/** Interpolate brightness at a fractional position (0..1) along the day. */
export function interpolateBrightness(fraction: number, curve: [number, number][]): number {
  if (!curve || curve.length === 0) return 50;
  const hour = fraction * 24;
  for (let i = 0; i < curve.length - 1; i++) {
    const [h0, b0] = curve[i];
    const [h1, b1] = curve[i + 1];
    if (hour >= h0 && hour <= h1) {
      const t = (hour - h0) / (h1 - h0);
      return Math.round(b0 + t * (b1 - b0));
    }
  }
  return curve[curve.length - 1][1];
}
