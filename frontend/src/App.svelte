<script lang="ts">
  import { onMount } from 'svelte';
  import DeviceCard from './components/DeviceCard.svelte';
  import GlobalControls from './components/GlobalControls.svelte';
  import StatusToast from './components/StatusToast.svelte';
  import { dashboard } from './lib/dashboard.svelte';

  onMount(() => {
    dashboard.init();
  });
</script>

<div class="wrap">
  <h1>Kasa Dashboard</h1>

  <GlobalControls />

  {#if dashboard.loading}
    <p class="muted">Loading devices…</p>
  {/if}

  <div class="device-grid">
    {#each dashboard.devices as device (device.host)}
      <DeviceCard {device} />
    {/each}
  </div>

  <StatusToast />
</div>
