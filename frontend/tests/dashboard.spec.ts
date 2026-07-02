import { expect, test, type Page } from '@playwright/test';

const devices = [
  { name: 'Desk', host: '192.168.1.10:9999', device_type: 'bulb' },
  { name: 'Ceiling', host: '192.168.1.11:9999', device_type: 'dimmer' },
  { name: 'Fan', host: '192.168.1.12:9999', device_type: 'plug' },
];

const states = {
  '192.168.1.10:9999': { Bulb: { is_on: true, brightness: 50 } },
  '192.168.1.11:9999': { Dimmer: { is_on: false, brightness: 30 } },
  '192.168.1.12:9999': { Plug: { is_on: false } },
};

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
  locks?: string[];
  selections?: string[];
}

async function mockApi(page: Page, opts: MockOptions = {}) {
  const captured: { control?: string; controlAll?: string; brightness?: string; color?: string; sunset?: string } = {};
  await page.route('**/get-devices', (r) => r.fulfill({ json: devices }));
  await page.route('**/get-states', (r) => r.fulfill({ json: states }));
  await page.route('**/get-locks', (r) => r.fulfill({ json: opts.locks ?? [] }));
  await page.route('**/get-selections', (r) => r.fulfill({ json: opts.selections ?? [] }));
  await page.route('**/sunset-status', (r) =>
    r.fulfill({ json: { enabled: opts.sunsetEnabled ?? false, override: opts.override ?? null } }),
  );
  await page.route('**/sunset-timeline', (r) => r.fulfill({ json: timeline }));
  await page.route('**/control', (r) => {
    captured.control = r.request().postData() ?? '';
    return r.fulfill({ body: 'OK' });
  });
  await page.route('**/control-all', (r) => {
    captured.controlAll = r.request().postData() ?? '';
    return r.fulfill({ body: 'OK' });
  });
  await page.route('**/set-brightness-all', (r) => {
    captured.brightness = r.request().postData() ?? '';
    return r.fulfill({ body: 'OK' });
  });
  await page.route('**/set-color-all', (r) => {
    captured.color = r.request().postData() ?? '';
    return r.fulfill({ body: 'OK' });
  });
  await page.route('**/toggle-lock', (r) => {
    const host = new URLSearchParams(r.request().postData() ?? '').get('host') ?? '';
    const locked = !(opts.locks ?? []).includes(host);
    return r.fulfill({ json: { locked } });
  });
  await page.route('**/toggle-select', (r) => {
    const host = new URLSearchParams(r.request().postData() ?? '').get('host') ?? '';
    const selected = !(opts.selections ?? []).includes(host);
    return r.fulfill({ json: { selected } });
  });
  await page.route('**/sunset-toggle', (r) => {
    captured.sunset = r.request().postData() ?? '';
    return r.fulfill({ body: 'OK' });
  });
  await page.route('**/sunset-override', (r) => r.fulfill({ json: { override: null } }));
  return captured;
}

test('renders devices and their normalized states', async ({ page }) => {
  await mockApi(page);
  await page.goto('/');

  const cards = page.getByTestId('device-card');
  await expect(cards).toHaveCount(3);
  await expect(cards.filter({ hasText: 'Desk' }).getByTestId('device-state')).toHaveText('On · 50%');
  await expect(cards.filter({ hasText: 'Ceiling' }).getByTestId('device-state')).toHaveText('Off · 30%');
  await expect(cards.filter({ hasText: 'Fan' }).getByTestId('device-state')).toHaveText('Off');
});

test('per-device on/off posts and optimistically updates', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  const fan = page.getByTestId('device-card').filter({ hasText: 'Fan' });
  await fan.getByRole('button', { name: 'On', exact: true }).click();

  await expect.poll(() => captured.control).toContain('action=on');
  expect(captured.control).toContain('device_type=plug');
  await expect(fan.getByTestId('device-state')).toHaveText('On');
});

test('all on affects every device when none selected', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await page.getByRole('button', { name: 'All On' }).click();
  await expect.poll(() => captured.controlAll).toContain('action=on');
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

  await expect.poll(() => captured.brightness).toContain('brightness=75');
  await expect(page.getByTestId('brightness-value')).toHaveText('75%');
});

test('brightness preset sends the preset value', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await page.getByRole('button', { name: '25%' }).click();
  await expect.poll(() => captured.brightness).toContain('brightness=25');
});

test('color preset posts hue/saturation/brightness', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await page.getByRole('button', { name: 'Blue' }).click();
  await expect.poll(() => captured.color).toContain('hue=240');
  expect(captured.color).toContain('saturation=100');
  expect(captured.color).toContain('brightness=50');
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

test('sunset off shows the Sunset On button; enabling swaps controls', async ({ page }) => {
  const captured = await mockApi(page);
  await page.goto('/');

  await expect(page.getByRole('button', { name: 'Sunset On' })).toBeVisible();
  await page.getByRole('button', { name: 'Sunset On' }).click();

  await expect.poll(() => captured.sunset).toContain('enable=true');
  // With no selection, enabling sunset shows the timeline and hides manual controls.
  await expect(page.getByTestId('sunset-timeline')).toBeVisible();
  await expect(page.getByTestId('brightness-slider')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Sunset Off' })).toBeVisible();
});

test('sunset enabled with a selection keeps manual controls visible', async ({ page }) => {
  await mockApi(page, { sunsetEnabled: true, selections: ['192.168.1.10:9999'] });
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
  // Hold the control response open so we can observe the loading state.
  let release: () => void = () => {};
  await page.route('**/control', async (r) => {
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    return r.fulfill({ body: 'OK' });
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
