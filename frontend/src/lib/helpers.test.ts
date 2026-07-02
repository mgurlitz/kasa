import { describe, expect, it } from 'vitest';
import { formatClock, normalizeState, stateLabel, timelinePoints } from './helpers';

describe('normalizeState', () => {
  it('flattens a bulb', () => {
    expect(normalizeState({ Bulb: { is_on: true, brightness: 50 } })).toEqual({
      kind: 'bulb',
      isOn: true,
      brightness: 50,
    });
  });

  it('flattens a plug (no brightness)', () => {
    expect(normalizeState({ Plug: { is_on: false } })).toEqual({
      kind: 'plug',
      isOn: false,
      brightness: null,
    });
  });

  it('flattens a dimmer', () => {
    expect(normalizeState({ Dimmer: { is_on: true, brightness: 30 } })).toEqual({
      kind: 'dimmer',
      isOn: true,
      brightness: 30,
    });
  });
});

describe('stateLabel', () => {
  it('shows loading when undefined', () => {
    expect(stateLabel(undefined)).toBe('Loading...');
  });

  it('shows on/off with brightness for bulbs', () => {
    expect(stateLabel({ kind: 'bulb', isOn: true, brightness: 75 })).toBe('On · 75%');
    expect(stateLabel({ kind: 'dimmer', isOn: false, brightness: 10 })).toBe('Off · 10%');
  });

  it('shows plain on/off for plugs', () => {
    expect(stateLabel({ kind: 'plug', isOn: true, brightness: null })).toBe('On');
  });
});

describe('formatClock', () => {
  it('zero-pads', () => {
    expect(formatClock(6, 5)).toBe('06:05');
    expect(formatClock(21, 30)).toBe('21:30');
  });
});

describe('timelinePoints', () => {
  it('maps hour/pct into viewBox coordinates', () => {
    const points = timelinePoints(
      [
        [0, 0],
        [23, 100],
      ],
      100,
      100,
    );
    expect(points).toBe('0.0,100.0 100.0,0.0');
  });
});
