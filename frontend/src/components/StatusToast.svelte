<script lang="ts">
  import { fade } from 'svelte/transition';
  import { dashboard } from '../lib/dashboard.svelte';
</script>

{#if dashboard.statusKind}
  <div class="status {dashboard.statusKind}" data-testid="status" transition:fade={{ duration: 150 }}>
    {dashboard.statusText}
  </div>
{/if}
