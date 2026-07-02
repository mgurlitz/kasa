import { chromium } from '@playwright/test';

const devices = [
  { name: 'Desk', host: '192.168.1.10:9999', device_type: 'bulb', state: { is_on: true, brightness: 65 }, locked: false, selected: false },
  { name: 'Ceiling', host: '192.168.1.11:5577', device_type: 'dimmer', state: { is_on: true, brightness: 40 }, locked: false, selected: false },
  { name: 'Fan', host: '192.168.1.12:9999', device_type: 'plug', state: { is_on: false, brightness: null }, locked: false, selected: false },
  { name: 'Lamp', host: '192.168.1.13:9999', device_type: 'bulb', state: { is_on: false, brightness: 100 }, locked: true, selected: false },
];

const url = process.env.SCREENSHOT_URL || 'http://127.0.0.1:5173/';
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH });
const page = await browser.newPage({ viewport: { width: 900, height: 800 }, deviceScaleFactor: 2 });
await page.route('**/api/devices', (r) => r.fulfill({ json: devices }));
await page.route('**/api/sunset', (r) => r.fulfill({ json: { enabled: false, override: null } }));
await page.goto(url);
await page.getByText('Desk').waitFor();
await page.waitForTimeout(300);
await page.screenshot({ path: 'kasa-ui.png' });
await browser.close();
console.log('wrote kasa-ui.png');
