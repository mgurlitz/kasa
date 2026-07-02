<script lang="ts">
  import { dashboard } from '../lib/dashboard.svelte';
  import { colorName, debounce, hexToHsl } from '../lib/helpers';
  import SunsetTimeline from './SunsetTimeline.svelte';

  const colorPresets: { cls: string; label: string; args: [number, number, number, number] }[] = [
    { cls: 'btn-color-yellow', label: 'Yellow', args: [0, 348, 60, 50] },
    { cls: 'btn-color-red', label: 'Red', args: [0, 354, 96, 52] },
    { cls: 'btn-color-white', label: 'White', args: [0, 0, 0, 100] },
    { cls: 'btn-color-blue', label: 'Blue', args: [0, 240, 100, 50] },
    { cls: 'btn-color-green', label: 'Green', args: [0, 120, 100, 50] },
    { cls: 'btn-color-purple', label: 'Purple', args: [0, 270, 100, 50] },
    { cls: 'btn-color-orange', label: 'Orange', args: [0, 30, 100, 50] },
  ];
  const brightnessPresets = [1, 25, 50, 75, 100];

  let sliderValue = $state(dashboard.brightness);
  $effect(() => {
    sliderValue = dashboard.brightness;
  });

  let customHex = $state('#ffffff');
  let customTitle = $state('Custom color');

  const applyCustom = debounce((hex: string) => {
    const hsl = hexToHsl(hex);
    dashboard.setColorPreset(0, hsl.h, hsl.s, hsl.l);
  }, 300);

  function onCustomInput(hex: string) {
    customHex = hex;
    const hsl = hexToHsl(hex);
    customTitle = colorName(hsl.h, hsl.s, hsl.l);
    applyCustom(hex);
  }
</script>

<div class="all-controls">
  <div class="controls-layout">
    <div class="vertical-buttons">
      <button class="btn-on" onclick={() => dashboard.controlAll('on')}>All On</button>
      <button class="btn-off" onclick={() => dashboard.controlAll('off')}>All Off</button>
      {#if !dashboard.sunsetEnabled}
        <button class="btn-sunset-on" onclick={() => dashboard.toggleSunset(true)}>Sunset On</button>
      {:else}
        <button class="btn-sunset-off" onclick={() => dashboard.toggleSunset(false)}>Sunset Off</button>
      {/if}
    </div>

    <div class="slider-section">
      {#if dashboard.showTimeline}
        <SunsetTimeline />
      {:else}
        <div class="brightness-controls">
          <h3>Brightness</h3>
          <div class="slider-container">
            <div class="slider-wrapper">
              <input
                type="range"
                class="brightness-slider"
                min="1"
                max="100"
                bind:value={sliderValue}
                oninput={(e) => (sliderValue = Number(e.currentTarget.value))}
                onchange={(e) => dashboard.setBrightnessAll(Number(e.currentTarget.value))}
                data-testid="brightness-slider"
              />
              <span class="brightness-value" data-testid="brightness-value">{sliderValue}%</span>
            </div>
          </div>
        </div>

        <div class="preset-buttons">
          {#each brightnessPresets as p (p)}
            <button class="btn-preset" onclick={() => dashboard.setBrightnessAll(p)}>{p}%</button>
          {/each}
        </div>

        <div class="color-presets">
          <div class="color-preset-buttons">
            {#each colorPresets as preset (preset.label)}
              <button
                class="btn-color-preset {preset.cls}"
                title={preset.label}
                onclick={() => dashboard.setColorPreset(...preset.args)}
              >
                <span class="btn-text">{preset.label}</span>
              </button>
            {/each}
            <label class="btn-color-custom" title={customTitle} style="background: {customHex}">
              <input
                type="color"
                bind:value={customHex}
                oninput={(e) => onCustomInput(e.currentTarget.value)}
              />
            </label>
          </div>
        </div>
      {/if}
    </div>
  </div>
</div>
