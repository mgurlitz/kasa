<script lang="ts">
  import { dashboard } from '../lib/dashboard.svelte';
</script>

{#if dashboard.statusKind}
  <div class="status {dashboard.statusKind}" data-testid="status">
    {dashboard.statusText}
  </div>
{/if}
