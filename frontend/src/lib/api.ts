import type {
  Device,
  DeviceState,
  RawDeviceState,
  StatesResponse,
  SunsetStatus,
  TimelineData,
} from './types';
import { normalizeState } from './helpers';

/** POST a form-encoded body, matching the current dashboard endpoints. */
async function postForm(path: string, params: Record<string, string>): Promise<string> {
  const body = new URLSearchParams(params).toString();
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body,
  });
  const text = await response.text();
  if (!response.ok) {
    throw new Error(text || `${response.status} ${response.statusText}`);
  }
  return text;
}

async function getJson<T>(path: string): Promise<T> {
  const response = await fetch(path);
  if (!response.ok) {
    throw new Error(`${response.status} ${response.statusText}`);
  }
  return (await response.json()) as T;
}

export async function fetchDevices(): Promise<Device[]> {
  return getJson<Device[]>('/get-devices');
}

export async function fetchStates(): Promise<Record<string, DeviceState>> {
  const raw = await getJson<StatesResponse>('/get-states');
  const out: Record<string, DeviceState> = {};
  for (const [host, state] of Object.entries(raw)) {
    out[host] = normalizeState(state as RawDeviceState);
  }
  return out;
}

export async function fetchLocks(): Promise<string[]> {
  return getJson<string[]>('/get-locks');
}

export async function fetchSelections(): Promise<string[]> {
  return getJson<string[]>('/get-selections');
}

export async function fetchSunsetStatus(): Promise<SunsetStatus> {
  return getJson<SunsetStatus>('/sunset-status');
}

export async function fetchTimeline(): Promise<TimelineData> {
  return getJson<TimelineData>('/sunset-timeline');
}

export function control(host: string, deviceType: string, action: 'on' | 'off'): Promise<string> {
  return postForm('/control', { host, device_type: deviceType, action });
}

export function controlAll(action: 'on' | 'off'): Promise<string> {
  return postForm('/control-all', { action });
}

export function setBrightnessAll(brightness: number): Promise<string> {
  return postForm('/set-brightness-all', { brightness: String(brightness) });
}

export function setColorAll(colorTemp: number, hue: number, saturation: number, brightness: number): Promise<string> {
  return postForm('/set-color-all', {
    color_temp: String(colorTemp),
    hue: String(hue),
    saturation: String(saturation),
    brightness: String(brightness),
  });
}

export async function toggleLock(host: string): Promise<boolean> {
  const text = await postForm('/toggle-lock', { host });
  return JSON.parse(text).locked as boolean;
}

export async function toggleSelect(host: string): Promise<boolean> {
  const text = await postForm('/toggle-select', { host });
  return JSON.parse(text).selected as boolean;
}

export async function setSunsetOverride(brightness: number | null): Promise<number | null> {
  const params: Record<string, string> = brightness == null ? { clear: 'true' } : { brightness: String(brightness) };
  const text = await postForm('/sunset-override', params);
  return JSON.parse(text).override as number | null;
}

export function toggleSunset(enable: boolean): Promise<string> {
  return postForm('/sunset-toggle', { enable: String(enable) });
}
