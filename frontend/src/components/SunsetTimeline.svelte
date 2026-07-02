<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { dashboard } from '../lib/dashboard.svelte';
  import {
    debounce,
    formatClock,
    interpolateBrightness,
    timelineCurvePath,
    timelineFillPath,
    timelineX,
    timelineY,
  } from '../lib/helpers';

  let graphEl: HTMLDivElement;
  let dragging = false;

  const data = $derived(dashboard.timeline);
  const curve = $derived<[number, number][]>(data?.brightness_curve ?? []);

  const displayBrightness = $derived(
    dashboard.overrideMode && dashboard.overrideValue != null
      ? dashboard.overrideValue
      : (data?.current_brightness ?? 0),
  );
  const overrideActive = $derived(dashboard.overrideMode && dashboard.overrideValue != null);

  const commit = debounce((b: number) => dashboard.commitOverride(b), 200);

  function fractionFromEvent(clientX: number): number {
    const rect = graphEl.getBoundingClientRect();
    return Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
  }

  function onPointerDown(e: PointerEvent) {
    if (!dashboard.overrideMode) return;
    e.preventDefault();
    dragging = true;
    graphEl.setPointerCapture(e.pointerId);
    applyDrag(e.clientX);
  }

  function onPointerMove(e: PointerEvent) {
    if (!dragging) return;
    applyDrag(e.clientX);
  }

  function onPointerUp() {
    dragging = false;
  }

  function applyDrag(clientX: number) {
    const fraction = fractionFromEvent(clientX);
    const brightness = interpolateBrightness(fraction, curve);
    dashboard.overrideValue = brightness;
    commit(brightness);
  }

  let interval: ReturnType<typeof setInterval> | undefined;
  onMount(() => {
    dashboard.refreshTimeline();
    interval = setInterval(() => dashboard.refreshTimeline(), 60_000);
  });
  onDestroy(() => {
    if (interval) clearInterval(interval);
  });
</script>

<div class="sunset-timeline active" data-testid="sunset-timeline">
  <div class="timeline-header">
    <div class="timeline-title">
      🌅 SUNSET MODE ACTIVE
      <button
        class="btn-edit-override"
        class:active={dashboard.overrideMode}
        title="Manual override"
        onclick={() => dashboard.toggleOverrideMode()}
      >
        ✏️
      </button>
    </div>
    <div class="timeline-current">
      <div class="timeline-stats">
        <div class="timeline-brightness" data-testid="timeline-brightness">{displayBrightness}%</div>
        <div class="timeline-time">
          {data ? formatClock(data.current_hour, data.current_minute) : '--:--'}
        </div>
      </div>
    </div>
  </div>
  <div
    class="timeline-graph"
    class:override-mode={dashboard.overrideMode}
    role="slider"
    tabindex="0"
    aria-label="Sunset brightness override"
    aria-valuemin="0"
    aria-valuemax="100"
    aria-valuenow={displayBrightness}
    bind:this={graphEl}
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
  >
    <svg class="timeline-svg" viewBox="0 0 800 120" preserveAspectRatio="none">
      <line class="timeline-grid-line" x1="0" y1="30" x2="800" y2="30" />
      <line class="timeline-grid-line" x1="0" y1="60" x2="800" y2="60" />
      <line class="timeline-grid-line" x1="0" y1="90" x2="800" y2="90" />
      <text class="timeline-label" x="5" y="115">00:00</text>
      <text class="timeline-label" x="200" y="115">06:00</text>
      <text class="timeline-label" x="400" y="115">12:00</text>
      <text class="timeline-label" x="600" y="115">18:00</text>
      <text class="timeline-label" x="795" y="115" text-anchor="end">24:00</text>

      {#if data}
        <path class="timeline-fill" d={timelineFillPath(curve)} />
        <path class="timeline-curve" d={timelineCurvePath(curve)} />

        <text
          class="timeline-sun-marker"
          x={timelineX(data.sunrise_hour + data.sunrise_minute / 60)}
          y="15"
          text-anchor="middle"
          font-size="12"
          fill="#FFA726">☀️</text>
        <text
          class="timeline-sun-marker"
          x={timelineX(data.sunset_hour + data.sunset_minute / 60)}
          y="15"
          text-anchor="middle"
          font-size="12"
          fill="#FF6F00">🌙</text>

        <line
          class="timeline-marker-line"
          x1={timelineX(data.current_hour + data.current_minute / 60)}
          y1="10"
          x2={timelineX(data.current_hour + data.current_minute / 60)}
          y2="100" />
        <circle
          class="timeline-marker"
          class:override={overrideActive}
          cx={timelineX(data.current_hour + data.current_minute / 60)}
          cy={timelineY(data.current_brightness)}
          r="5" />

        {#if overrideActive && dashboard.overrideValue != null}
          <line
            class="timeline-marker-line override"
            x1="0"
            y1={timelineY(dashboard.overrideValue)}
            x2="800"
            y2={timelineY(dashboard.overrideValue)}
            stroke-dasharray="6 3" />
          <text
            class="override-label"
            x="795"
            y={timelineY(dashboard.overrideValue) - 4}
            text-anchor="end">{dashboard.overrideValue}%</text>
        {/if}
      {/if}
    </svg>
  </div>
</div>
