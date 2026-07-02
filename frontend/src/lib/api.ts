import type { ApiDevice, SunsetStatus, TimelineData } from './types';

/** JSON request helper for the /api surface. Throws Error(detail) on failure. */
async function request<T>(method: string, path: string, body?: unknown): Promise<T | undefined> {
  const hasBody = body !== undefined;
  const response = await fetch(path, {
    method,
    headers: hasBody ? { 'Content-Type': 'application/json' } : undefined,
    body: hasBody ? JSON.stringify(body) : undefined,
  });

  if (!response.ok) {
    let detail = `${response.status} ${response.statusText}`;
    try {
      const parsed = await response.json();
      if (parsed && typeof parsed.error === 'string') detail = parsed.error;
    } catch {
      // non-JSON error body; keep status text
    }
    throw new Error(detail);
  }

  if (response.status === 204) return undefined;
  const text = await response.text();
  if (!text) return undefined;
  return JSON.parse(text) as T;
}

const enc = encodeURIComponent;

export function fetchDevices(): Promise<ApiDevice[] | undefined> {
  return request<ApiDevice[]>('GET', '/api/devices');
}

export function fetchSunsetStatus(): Promise<SunsetStatus | undefined> {
  return request<SunsetStatus>('GET', '/api/sunset');
}

export function fetchTimeline(): Promise<TimelineData | undefined> {
  return request<TimelineData>('GET', '/api/sunset/timeline');
}

export function control(host: string, on: boolean): Promise<unknown> {
  return request('POST', `/api/devices/${enc(host)}/power`, { on });
}

export function controlAll(on: boolean): Promise<unknown> {
  return request('POST', '/api/power', { on });
}

export function setBrightnessAll(value: number): Promise<unknown> {
  return request('POST', '/api/brightness', { value });
}

export function setColorAll(hue: number, saturation: number, brightness: number, colorTemp = 0): Promise<unknown> {
  return request('POST', '/api/color', { hue, saturation, brightness, color_temp: colorTemp });
}

export async function setLock(host: string, value: boolean): Promise<boolean> {
  const res = await request<{ locked: boolean }>('POST', `/api/devices/${enc(host)}/lock`, { value });
  return res?.locked ?? value;
}

export async function setSelect(host: string, value: boolean): Promise<boolean> {
  const res = await request<{ selected: boolean }>('POST', `/api/devices/${enc(host)}/select`, { value });
  return res?.selected ?? value;
}

export function setSunset(enabled: boolean): Promise<unknown> {
  return request('POST', '/api/sunset', { enabled });
}

export function setOverride(brightness: number | null): Promise<unknown> {
  return request('PUT', '/api/sunset/override', { brightness });
}
