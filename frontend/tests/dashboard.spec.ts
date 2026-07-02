import { expect, test, type Page } from '@playwright/test';

const apiDevices = [
  { name: 'Desk', host: '192.168.1.10:9999', device_type: 'bulb', state: { is_on: true, brightness: 50 }, locked: false, selected: false },
  { name: 'Ceiling', host: '192.168.1.11:5577', device_type: 'dimmer', state: { is_on: false, brightness: 30 }, locked: false, selected: false },
  { name: 'Fan', host: '192.168.1.12:9999', device_type: 'plug', state: { is_on: false, brightness: null }, locked: false, selected: false },
];

const timeline = {
  current_brightness: 80,
  current_hour: 14,
  current_minute: 30,
  sunrise_hour: 6,
  sunrise_minute: 0,
  sunset_hour: 21,
  sunset_minute: 0,
  brightness_curve: Array.from({ length: 24 }, (_, h) => [h, h >= 6 && h <= 20 ? 100 : 20]),
};

interface MockOptions {
  sunsetEnabled?: boolean;
  override?: number | null;
  locked?: string[];
  selected?: string[];
}

interface Captured {
  power?: unknown;
  brightness?: unknown;
  color?: unknown;
  sunset?: unknown;
  devicePower?: { host: string; body: unknown };
}

async function json(route: import('@playwright/test').Route) {
  return route.request().postDataJSON();
}

async function mockApi(page: Page, opts: MockOptions = {}) {
  const captured: Captured = {};
  const devices = apiDevices.map((d) => ({
    ...d,
    locked: (opts.locked ?? []).includes(d.host),
    selected: (opts.selected ?? []).includes(d.host),
  }));

  await page.route('**/api/devices', (r) => r.fulfill({ json: devices }));
  await page.route('**/api/sunset', (r) => {
    if (r.request().method() === 'GET') {
      return r.fulfill({ json: { enabled: opts.sunsetEnabled ?? false, override: opts.override ?? null } });
    }
    captured.sunset = r.request().postDataJSON();
    return r.fulfill({ status: 204, body: '' });
  });
  await page.route('**/api/sunset/timeline', (r) => r.fulfill({ json: timeline }));
  await page.route('**/api/sunset/override', (r) =>
    r.fulfill({ json: { enabled: opts.sunsetEnabled ?? false, override: r.request().postDataJSON()?.brightness ?? null } }),
  );
  await page.route('**/api/power', async (r) => {
    captured.power = await json(r);
    return r.fulfill({ status: 204, body: '' });
  });
  await page.route('**/api/brightness', async (r) => {
    captured.brightness = await json(r);
    return r.fulfill({ status: 204, body: '' });
  });
  await page.route('**/api/color', async (r) => {
    captured.color = await json(r);
    return r.fulfill({ status: 204, body: '' });
  });
  await page.route('**/api/devices/*/power', async (r) => {
    const m = r.request().url().match(/devices\/([^/]+)\/power/);
    captured.devicePower = { host: decodeURIComponent(m?.[1] ?? ''), body: await json(r) };
    return r.fulfill({ status: 204, body: '' });
  });
  await page.route('**/api/devices/*/lock', async (r) => r.fulfill({ json: { locked: (await json(r)).value } }));
  await page.route('**/api/devices/*/select', async (r) => r.fulfill({ json: { selected: (await json(r)).value } }));
  return captured;
}

test('renders devices and their states', async ({ page }) => {
  await mockApi(page);
  await page.goto('/');

  const cards = page.getByTestId('device-card');
  await expect(cards).toHaveCount(3);
  await expect(cards.filter({ hasText: 'Desk' }).getByTestId('device-state')).toHaveText('On · 50%');
  await expect(cards.filter({ hasText: 'Ceiling' }).getByTestId('device-state')).toHaveText('Off · 30%');
  await expect(cards.filter({ hasText: 'Fan' }).getByTestId('device-state')).toHaveText('Off');
});

test('per-device on/off posts to /api/devices/{host}/power', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  const fan = page.getByTestId('device-card').filter({ hasText: 'Fan' });
  await fan.getByRole('button', { name: 'On', exact: true }).click();

  await expect.poll(() => captured.devicePower?.host).toBe('192.168.1.12:9999');
  expect(captured.devicePower?.body).toEqual({ on: true });
  await expect(fan.getByTestId('device-state')).toHaveText('On');
});

test('all on posts {on:true} to /api/power', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await page.getByRole('button', { name: 'All On' }).click();
  await expect.poll(() => captured.power).toEqual({ on: true });
  for (const name of ['Desk', 'Ceiling', 'Fan']) {
    await expect(
      page.getByTestId('device-card').filter({ hasText: name }).getByTestId('device-state'),
    ).toContainText('On');
  }
});

test('brightness slider commits and updates the value label', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  const slider = page.getByTestId('brightness-slider');
  await slider.fill('75');
  await slider.dispatchEvent('change');

  await expect.poll(() => captured.brightness).toEqual({ value: 75 });
  await expect(page.getByTestId('brightness-value')).toHaveText('75%');
});

test('brightness preset sends the preset value', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await page.getByRole('button', { name: '25%' }).click();
  await expect.poll(() => captured.brightness).toEqual({ value: 25 });
});

test('color preset posts hue/saturation/brightness', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await page.getByRole('button', { name: 'Blue' }).click();
  await expect.poll(() => captured.color).toEqual({ hue: 240, saturation: 100, brightness: 50, color_temp: 0 });
});

test('lock and select toggles reflect on the card', async ({ page }) => {
  await mockApi(page);
  await page.goto('/');

  const desk = page.getByTestId('device-card').filter({ hasText: 'Desk' });
  await desk.locator('[data-lock-btn]').click();
  await expect(desk).toHaveClass(/locked/);

  await desk.locator('[data-select-btn]').click();
  await expect(desk).toHaveClass(/selected/);
});

test('sunset off shows Sunset On; enabling swaps to the timeline', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await expect(page.getByRole('button', { name: 'Sunset On' })).toBeVisible();
  await page.getByRole('button', { name: 'Sunset On' }).click();

  await expect.poll(() => captured.sunset).toEqual({ enabled: true });
  await expect(page.getByTestId('sunset-timeline')).toBeVisible();
  await expect(page.getByTestId('brightness-slider')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Sunset Off' })).toBeVisible();
});

test('sunset enabled with a selection keeps manual controls visible', async ({ page }) => {
  await mockApi(page, { sunsetEnabled: true, selected: ['192.168.1.10:9999'] });
  await page.goto('/');

  await expect(page.getByTestId('brightness-slider')).toBeVisible();
  await expect(page.getByTestId('sunset-timeline')).toHaveCount(0);
});

test('timeline renders current brightness from the timeline endpoint', async ({ page }) => {
  await mockApi(page, { sunsetEnabled: true });
  await page.goto('/');

  await expect(page.getByTestId('sunset-timeline')).toBeVisible();
  await expect(page.getByTestId('timeline-brightness')).toHaveText('80%');
});

test('device buttons disable and spin while a control request is in flight', async ({ page }) => {
  await mockApi(page);
  let release: () => void = () => {};
  await page.route('**/api/devices/*/power', async (r) => {
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    return r.fulfill({ status: 204, body: '' });
  });

  await page.goto('/');
  const desk = page.getByTestId('device-card').filter({ hasText: 'Desk' });
  const onBtn = desk.getByRole('button', { name: 'On', exact: true });
  await onBtn.click();

  await expect(onBtn).toBeDisabled();
  await expect(onBtn).toHaveClass(/loading/);

  release();
  await expect(onBtn).toBeEnabled();
});
