<script lang="ts">
  import { dashboard } from '../lib/dashboard.svelte';
  import { stateLabel } from '../lib/helpers';
  import type { Device } from '../lib/types';

  let { device }: { device: Device } = $props();

  const state = $derived(dashboard.states[device.host]);
  const isLocked = $derived(dashboard.locked.has(device.host));
  const isSelected = $derived(dashboard.selected.has(device.host));
  const busy = $derived(dashboard.busyHosts.has(device.host));
  const stateClass = $derived(state ? (state.isOn ? 'on' : 'off') : 'unknown');
</script>

<div
  class="device-card"
  class:locked={isLocked}
  class:selected={isSelected}
  data-testid="device-card"
  data-host={device.host}
  data-device-type={device.device_type}
>
  <button
    class="btn-select"
    class:selected={isSelected}
    data-select-btn
    onclick={() => dashboard.toggleSelect(device.host)}
  >
    Select
  </button>
  <button
    class="btn-lock"
    class:locked={isLocked}
    data-lock-btn
    onclick={() => dashboard.toggleLock(device.host)}
  >
    Lock
  </button>
  <div class="lock-badge" data-lock-badge>Locked</div>
  <div class="device-type">{device.device_type === 'plug' ? 'Plug' : device.device_type === 'dimmer' ? 'Dimmer' : 'Bulb'}</div>
  <div class="device-name">{device.name}</div>
  <div class="device-state {stateClass}" data-testid="device-state" data-state-display>
    {stateLabel(state)}
  </div>
  <div class="btn-group">
    <button
      class="btn-on"
      class:loading={busy}
      disabled={busy}
      onclick={() => dashboard.control(device, 'on')}
    >
      <span class="spinner"></span><span class="btn-text">On</span>
    </button>
    <button
      class="btn-off"
      class:loading={busy}
      disabled={busy}
      onclick={() => dashboard.control(device, 'off')}
    >
      <span class="spinner"></span><span class="btn-text">Off</span>
    </button>
  </div>
</div>
