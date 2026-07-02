<script lang="ts">
  import { dashboard } from '../lib/dashboard.svelte';
  import { stateLabel } from '../lib/helpers';
  import type { Device } from '../lib/types';

  let { device }: { device: Device } = $props();

  const state = $derived(dashboard.states[device.host]);
  const isLocked = $derived(dashboard.locked.has(device.host));
  const isSelected = $derived(dashboard.selected.has(device.host));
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
    <button class="btn-on" onclick={() => dashboard.control(device, 'on')}>On</button>
    <button class="btn-off" onclick={() => dashboard.control(device, 'off')}>Off</button>
  </div>
</div>
