import { describe, expect, it } from 'vitest';
import {
  colorName,
  formatClock,
  hexToHsl,
  interpolateBrightness,
  normalizeState,
  stateLabel,
  timelineCurvePath,
  timelineX,
  timelineY,
} from './helpers';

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

describe('hexToHsl', () => {
  it('converts primaries', () => {
    expect(hexToHsl('#ff0000')).toEqual({ h: 0, s: 100, l: 50 });
    expect(hexToHsl('#00ff00')).toEqual({ h: 120, s: 100, l: 50 });
    expect(hexToHsl('#0000ff')).toEqual({ h: 240, s: 100, l: 50 });
    expect(hexToHsl('#ffffff')).toEqual({ h: 0, s: 0, l: 100 });
  });
});

describe('colorName', () => {
  it('names greys and extremes', () => {
    expect(colorName(0, 0, 5)).toBe('Black');
    expect(colorName(0, 0, 100)).toBe('White');
    expect(colorName(0, 0, 50)).toBe('Gray');
  });

  it('names hues with lightness prefixes', () => {
    expect(colorName(0, 100, 50)).toBe('Red');
    expect(colorName(240, 100, 50)).toBe('Indigo');
    expect(colorName(120, 100, 20)).toBe('Dark Green');
    expect(colorName(120, 100, 80)).toBe('Light Green');
  });
});

describe('timeline geometry', () => {
  it('maps hours and brightness into the viewBox', () => {
    expect(timelineX(0)).toBe(0);
    expect(timelineX(12)).toBe(400);
    expect(timelineX(24)).toBe(800);
    // brightness 100 -> top of graph (padTop), 0 -> baseline (height-padBottom)
    expect(timelineY(100)).toBe(10);
    expect(timelineY(0)).toBe(100);
  });

  it('builds a curve path', () => {
    expect(
      timelineCurvePath([
        [0, 0],
        [12, 100],
      ]),
    ).toBe('M 0 100 L 400 10');
  });
});

describe('interpolateBrightness', () => {
  const curve: [number, number][] = [
    [0, 0],
    [12, 100],
    [24, 0],
  ];
  it('interpolates within a segment', () => {
    expect(interpolateBrightness(0.25, curve)).toBe(50); // hour 6 -> half of 0..100
    expect(interpolateBrightness(0.5, curve)).toBe(100); // hour 12 -> peak
  });
  it('falls back to the last point past the end', () => {
    expect(interpolateBrightness(1, curve)).toBe(0);
  });
});
