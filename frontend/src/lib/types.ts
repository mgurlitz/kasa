export type DeviceKind = 'bulb' | 'plug' | 'dimmer';

export interface Device {
  name: string;
  host: string;
  device_type: DeviceKind;
}

// The backend serializes DeviceState as an externally-tagged enum, e.g.
//   { "Bulb": { "is_on": true, "brightness": 50 } }
//   { "Plug": { "is_on": false } }
//   { "Dimmer": { "is_on": true, "brightness": 30 } }
export type RawDeviceState =
  | { Bulb: { is_on: boolean; brightness: number } }
  | { Plug: { is_on: boolean } }
  | { Dimmer: { is_on: boolean; brightness: number } };

export type StatesResponse = Record<string, RawDeviceState>;

// Normalized, flat shape the UI actually renders.
export interface DeviceState {
  kind: DeviceKind;
  isOn: boolean;
  brightness: number | null;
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
