import { chromium } from '@playwright/test';

const devices = [
  { name: 'Desk', host: '192.168.1.10:9999', device_type: 'bulb' },
  { name: 'Ceiling', host: '192.168.1.11:5577', device_type: 'dimmer' },
  { name: 'Fan', host: '192.168.1.12:9999', device_type: 'plug' },
  { name: 'Lamp', host: '192.168.1.13:9999', device_type: 'bulb' },
];
const states = {
  '192.168.1.10:9999': { Bulb: { is_on: true, brightness: 65 } },
  '192.168.1.11:5577': { Dimmer: { is_on: true, brightness: 40 } },
  '192.168.1.12:9999': { Plug: { is_on: false } },
  '192.168.1.13:9999': { Bulb: { is_on: false, brightness: 100 } },
};

const url = process.env.SCREENSHOT_URL || 'http://127.0.0.1:5173/';
const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH });
const page = await browser.newPage({ viewport: { width: 900, height: 800 }, deviceScaleFactor: 2 });
await page.route('**/get-devices', (r) => r.fulfill({ json: devices }));
await page.route('**/get-states', (r) => r.fulfill({ json: states }));
await page.route('**/get-locks', (r) => r.fulfill({ json: ['192.168.1.13:9999'] }));
await page.route('**/get-selections', (r) => r.fulfill({ json: [] }));
await page.route('**/sunset-status', (r) => r.fulfill({ json: { enabled: false, override: null } }));
await page.goto(url);
await page.getByText('Desk').waitFor();
await page.waitForTimeout(300);
await page.screenshot({ path: 'kasa-ui.png' });
await browser.close();
console.log('wrote kasa-ui.png');
