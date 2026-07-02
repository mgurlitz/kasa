import { expect, test } from '@playwright/test';

const devices = [
  { name: 'Desk', host: '192.168.1.10:9999', device_type: 'bulb' },
  { name: 'Fan', host: '192.168.1.12:9999', device_type: 'plug' },
];

const states = {
  '192.168.1.10:9999': { Bulb: { is_on: true, brightness: 50 } },
  '192.168.1.12:9999': { Plug: { is_on: false } },
};

test('renders devices and their states from the mocked API', async ({ page }) => {
  await page.route('**/get-devices', (route) => route.fulfill({ json: devices }));
  await page.route('**/get-states', (route) => route.fulfill({ json: states }));

  await page.goto('/');

  const cards = page.getByTestId('device-card');
  await expect(cards).toHaveCount(2);

  const desk = cards.filter({ hasText: 'Desk' });
  await expect(desk.getByTestId('device-state')).toHaveText('On · 50%');

  const fan = cards.filter({ hasText: 'Fan' });
  await expect(fan.getByTestId('device-state')).toHaveText('Off');
});

test('control button posts to /control and refreshes', async ({ page }) => {
  await page.route('**/get-devices', (route) => route.fulfill({ json: devices }));
  await page.route('**/get-states', (route) => route.fulfill({ json: states }));

  let controlBody = '';
  await page.route('**/control', (route) => {
    controlBody = route.request().postData() ?? '';
    return route.fulfill({ body: 'OK' });
  });

  await page.goto('/');
  const desk = page.getByTestId('device-card').filter({ hasText: 'Desk' });
  await desk.getByRole('button', { name: 'Off' }).click();

  await expect.poll(() => controlBody).toContain('action=off');
  expect(controlBody).toContain('host=192.168.1.10');
});
