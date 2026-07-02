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

/**
 * Build an SVG polyline `points` string for the brightness curve over a
 * 0..24h x-axis and 0..100% y-axis, given a viewBox width/height.
 */
export function timelinePoints(
  curve: [number, number][],
  width: number,
  height: number,
): string {
  return curve
    .map(([hour, pct]) => {
      const x = (hour / 23) * width;
      const y = height - (pct / 100) * height;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(' ');
}

/** Simple trailing debounce. */
export function debounce<A extends unknown[]>(fn: (...args: A) => void, ms: number): (...args: A) => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return (...args: A) => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => fn(...args), ms);
  };
}
