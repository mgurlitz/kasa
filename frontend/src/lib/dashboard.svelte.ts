import { SvelteSet } from 'svelte/reactivity';
import * as api from './api';
import type { Device, DeviceKind, DeviceState, SunsetStatus, TimelineData } from './types';

type StatusKind = 'success' | 'error' | 'loading' | null;

function affected(devices: Device[], selected: Set<string>): Device[] {
  if (selected.size === 0) return devices;
  return devices.filter((d) => selected.has(d.host));
}

class Dashboard {
  devices = $state<Device[]>([]);
  states = $state<Record<string, DeviceState>>({});
  locked = new SvelteSet<string>();
  selected = new SvelteSet<string>();

  sunsetEnabled = $state(false);
  overrideMode = $state(false);
  overrideValue = $state<number | null>(null);

  brightness = $state(50);
  timeline = $state<TimelineData | null>(null);

  loading = $state(true);
  statusText = $state('');
  statusKind = $state<StatusKind>(null);

  // In-flight tracking so controls can show spinners / disable themselves.
  busyHosts = new SvelteSet<string>();
  globalBusy = $state(false);
  sunsetBusy = $state<'on' | 'off' | null>(null);

  #statusTimer: ReturnType<typeof setTimeout> | undefined;

  setStatus(text: string, kind: StatusKind, autoHide = false) {
    this.statusText = text;
    this.statusKind = kind;
    if (this.#statusTimer) clearTimeout(this.#statusTimer);
    if (autoHide) {
      this.#statusTimer = setTimeout(() => {
        this.statusKind = null;
      }, 2000);
    }
  }

  async init() {
    try {
      this.devices = await api.fetchDevices();
      await Promise.all([
        this.refreshStates(),
        this.refreshSunsetStatus(),
        this.refreshLocks(),
        this.refreshSelections(),
      ]);
    } catch (err) {
      this.setStatus(errText(err), 'error');
    } finally {
      this.loading = false;
    }
  }

  async refreshStates() {
    this.states = await api.fetchStates();
  }

  async refreshLocks() {
    const hosts = await api.fetchLocks();
    this.locked.clear();
    for (const h of hosts) this.locked.add(h);
  }

  async refreshSelections() {
    const hosts = await api.fetchSelections();
    this.selected.clear();
    for (const h of hosts) this.selected.add(h);
  }

  async refreshSunsetStatus() {
    const data: SunsetStatus = await api.fetchSunsetStatus();
    this.sunsetEnabled = data.enabled;
    if (data.override != null) {
      this.overrideValue = data.override;
      this.overrideMode = true;
    }
  }

  #kindOf(host: string): DeviceKind {
    const dev = this.devices.find((d) => d.host === host);
    return dev?.device_type ?? 'bulb';
  }

  #applyOnOff(host: string, isOn: boolean) {
    const kind = this.#kindOf(host);
    const prev = this.states[host];
    const brightness = kind === 'plug' ? null : (prev?.brightness ?? 0);
    this.states[host] = { kind, isOn, brightness };
  }

  #applyBrightness(host: string, brightness: number) {
    const kind = this.#kindOf(host);
    if (kind === 'plug') return;
    const prev = this.states[host];
    this.states[host] = { kind, isOn: prev?.isOn ?? true, brightness };
  }

  async control(device: Device, action: 'on' | 'off') {
    this.busyHosts.add(device.host);
    this.setStatus(`Sending ${action} command...`, 'loading');
    try {
      await api.control(device.host, device.device_type, action);
      this.#applyOnOff(device.host, action === 'on');
      this.setStatus(`${action.toUpperCase()} sent successfully`, 'success', true);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    } finally {
      this.busyHosts.delete(device.host);
    }
  }

  async controlAll(action: 'on' | 'off') {
    this.globalBusy = true;
    this.setStatus(`Sending ${action} to all devices...`, 'loading');
    try {
      await api.controlAll(action);
      for (const d of affected(this.devices, this.selected)) {
        this.#applyOnOff(d.host, action === 'on');
      }
      this.setStatus(`All devices ${action.toUpperCase()} sent successfully`, 'success', true);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    } finally {
      this.globalBusy = false;
    }
  }

  async setBrightnessAll(brightness: number) {
    this.brightness = brightness;
    this.globalBusy = true;
    this.setStatus(`Setting brightness to ${brightness}% for all bulbs/dimmers...`, 'loading');
    try {
      await api.setBrightnessAll(brightness);
      for (const d of affected(this.devices, this.selected)) {
        this.#applyBrightness(d.host, brightness);
      }
      this.setStatus(`Brightness set to ${brightness}%`, 'success', true);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    } finally {
      this.globalBusy = false;
    }
  }

  async setColorPreset(colorTemp: number, hue: number, saturation: number, brightness: number) {
    this.globalBusy = true;
    this.setStatus('Setting color preset for all bulbs...', 'loading');
    try {
      await api.setColorAll(colorTemp, hue, saturation, brightness);
      this.brightness = brightness;
      for (const d of affected(this.devices, this.selected)) {
        if (d.device_type !== 'bulb') continue;
        this.#applyBrightness(d.host, brightness);
      }
      this.setStatus('Color preset applied to all bulbs', 'success', true);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    } finally {
      this.globalBusy = false;
    }
  }

  async toggleLock(host: string) {
    try {
      const locked = await api.toggleLock(host);
      if (locked) this.locked.add(host);
      else this.locked.delete(host);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    }
  }

  async toggleSelect(host: string) {
    try {
      const selected = await api.toggleSelect(host);
      if (selected) this.selected.add(host);
      else this.selected.delete(host);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    }
  }

  async toggleSunset(enable: boolean) {
    this.sunsetBusy = enable ? 'on' : 'off';
    this.setStatus(`Turning Sunset ${enable ? 'ON' : 'OFF'}...`, 'loading');
    try {
      await api.toggleSunset(enable);
      this.sunsetEnabled = enable;
      if (!enable) {
        this.overrideMode = false;
        this.overrideValue = null;
      }
      this.setStatus(`Sunset turned ${enable ? 'ON' : 'OFF'}`, 'success', true);
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    } finally {
      this.sunsetBusy = null;
    }
  }

  async refreshTimeline() {
    try {
      this.timeline = await api.fetchTimeline();
    } catch (err) {
      this.setStatus(errText(err), 'error', true);
    }
  }

  toggleOverrideMode() {
    this.overrideMode = !this.overrideMode;
    if (!this.overrideMode) {
      void api.setSunsetOverride(null);
      this.overrideValue = null;
    }
  }

  setOverride(brightness: number) {
    this.overrideValue = brightness;
    void api.setSunsetOverride(brightness);
  }

  /** Commit an override value to the backend without touching local state
   *  (used by the timeline drag, which updates `overrideValue` live). */
  commitOverride(brightness: number) {
    void api.setSunsetOverride(brightness);
  }

  /** True when the timeline should be shown instead of manual controls. */
  get showTimeline(): boolean {
    return this.sunsetEnabled && this.selected.size === 0;
  }
}

function errText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export const dashboard = new Dashboard();
