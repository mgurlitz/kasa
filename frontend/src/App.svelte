<script lang="ts">
  import { onMount } from 'svelte';
  import { control, fetchDevices, fetchStates } from './lib/api';
  import { stateLabel } from './lib/helpers';
  import type { Device, DeviceState } from './lib/types';

  let devices = $state<Device[]>([]);
  let states = $state<Record<string, DeviceState>>({});
  let error = $state<string | null>(null);
  let loading = $state(true);

  async function refreshStates() {
    try {
      states = await fetchStates();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  onMount(() => {
    void (async () => {
      try {
        devices = await fetchDevices();
        await refreshStates();
      } catch (err) {
        error = err instanceof Error ? err.message : String(err);
      } finally {
        loading = false;
      }
    })();
    const timer = setInterval(refreshStates, 30_000);
    return () => clearInterval(timer);
  });

  async function onControl(device: Device, action: 'on' | 'off') {
    try {
      await control(device.host, device.device_type, action);
      await refreshStates();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }
</script>

<div class="wrap">
  <h1>Kasa Dashboard</h1>

  {#if loading}
    <p class="muted">Loading devices…</p>
  {:else if error}
    <p class="device-state off" data-testid="error">{error}</p>
  {/if}

  <div class="device-grid">
    {#each devices as device (device.host)}
      {@const state = states[device.host]}
      <div class="device-card" data-testid="device-card" data-host={device.host}>
        <div class="device-type">{device.device_type}</div>
        <div class="device-name">{device.name}</div>
        <div
          class="device-state {state ? (state.isOn ? 'on' : 'off') : ''}"
          data-testid="device-state"
        >
          {stateLabel(state)}
        </div>
        <div class="btn-group">
          <button onclick={() => onControl(device, 'on')}>On</button>
          <button onclick={() => onControl(device, 'off')}>Off</button>
        </div>
      </div>
    {/each}
  </div>
</div>
