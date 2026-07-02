export type DeviceKind = 'bulb' | 'plug' | 'dimmer';

export interface Device {
  name: string;
  host: string;
  device_type: DeviceKind;
}

/** Normalized, flat device state the UI renders. */
export interface DeviceState {
  kind: DeviceKind;
  isOn: boolean;
  brightness: number | null;
}

// ---- Wire types (JSON API under /api) ----

export interface ApiStateView {
  is_on: boolean;
  brightness: number | null;
}

export interface ApiDevice {
  name: string;
  host: string;
  device_type: DeviceKind;
  state: ApiStateView | null;
  locked: boolean;
  selected: boolean;
}

export interface SunsetStatus {
  enabled: boolean;
  override: number | null;
}

export interface TimelineData {
  current_brightness: number;
  current_hour: number;
  current_minute: number;
  sunrise_hour: number;
  sunrise_minute: number;
  sunset_hour: number;
  sunset_minute: number;
  brightness_curve: [number, number][];
}
