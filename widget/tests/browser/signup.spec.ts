import { test, expect, type Page } from '@playwright/test';
import { confirmationEmail } from './mail';

const widgetOrigin = `http://localhost:${process.env.HOPON_TEST_WIDGET_PORT ?? '15173'}`;

async function mockTurnstile(page: Page): Promise<void> {
  await page.route('https://challenges.cloudflare.com/turnstile/v0/api.js*', route => route.fulfill({
    contentType: 'text/javascript',
    body: `(() => {
      const widgets = new Map();
      let n = 0;
      window.turnstile = {
        render(container, options) {
          const id = String(++n); widgets.set(id, options);
          queueMicrotask(() => options.callback('browser-valid-' + crypto.randomUUID()));
          return id;
        },
        reset(id) { queueMicrotask(() => widgets.get(id).callback('browser-valid-' + crypto.randomUUID())); }
      };
    })();`,
  }));
}

test.beforeEach(async ({ page }) => { await mockTurnstile(page); });

test('built widget signs up, email confirms only after POST, and unsubscribe works', async ({ page, request }) => {
  const email = `browser-${Date.now()}@example.com`;
  await page.goto('/');
  await page.getByLabel('Email address').fill(email);
  await expect(page.getByRole('button', { name: 'Subscribe' })).toBeEnabled();
  await page.getByRole('button', { name: 'Subscribe' }).click();
  await expect(page.getByRole('status')).toContainText('receive an email shortly');
  const confirmation = await confirmationEmail(request, email);
  await page.goto(confirmation);
  await expect(page.getByRole('heading')).toHaveText('Confirm subscription');
  await page.reload();
  const before = await (await request.get('http://127.0.0.1:18081/export')).text();
  expect(before).not.toContain(email);
  await page.getByRole('button', { name: 'Confirm subscription' }).click();
  await expect(page.getByRole('heading')).toHaveText('Subscription confirmed');
  await page.goto(confirmation);
  await expect(page.getByRole('heading')).toHaveText('Subscription already confirmed');
  await expect(page.getByRole('button', { name: 'Confirm subscription' })).toHaveCount(0);
  const csv = await (await request.get('http://127.0.0.1:18081/export')).text();
  expect(csv).toContain(email);
  const unsubscribe = csv.match(/http:\/\/localhost:8080\/unsubscribe\?token=[a-f0-9]+/)?.[0];
  expect(unsubscribe).toBeTruthy();
  await page.goto(unsubscribe!);
  await expect(page.getByRole('heading')).toContainText(/unsubscribe/i);
  const form = page.locator('form[action="/unsubscribe"]');
  await expect(form).toHaveAttribute('method', 'post');
  await form.getByRole('button', { name: /unsubscribe/i }).click();
  await expect(page.getByRole('heading')).toHaveText('Unsubscribed');
  await page.goto(unsubscribe!);
  await expect(page.getByRole('heading')).toHaveText('Already unsubscribed');
  await expect(page.getByRole('button', { name: 'Unsubscribe' })).toHaveCount(0);
  const after = await (await request.get('http://127.0.0.1:18081/export')).text();
  expect(after).not.toContain(email);
  const token = new URL(confirmation).searchParams.get('token');
  const reused = await request.post('http://localhost:8080/v1/subscriptions/confirm', { data: { token } });
  expect(reused.status()).toBe(400);
});

test('runtime API URL changes requests without rebuilding', async ({ page }) => {
  let received = '';
  await page.route('https://different-api.example/v1/widget-config', route => route.fulfill({
    headers: { 'Access-Control-Allow-Origin': widgetOrigin }, json: { turnstileSiteKey: 'browser-test-site-key' },
  }));
  await page.route('https://different-api.example/v1/subscriptions', async route => {
    if (route.request().method() === 'OPTIONS') {
      await route.fulfill({ status: 204, headers: { 'Access-Control-Allow-Origin': widgetOrigin, 'Access-Control-Allow-Methods': 'POST', 'Access-Control-Allow-Headers': 'content-type' } });
      return;
    }
    received = route.request().postDataJSON().email;
    await route.fulfill({ status: 202, contentType: 'application/json', headers: { 'Access-Control-Allow-Origin': widgetOrigin }, body: '{"message":"Accepted"}' });
  });
  await page.route('**/demo.html', async route => {
    const response = await route.fetch();
    await route.fulfill({ response, body: (await response.text()).replace('http://localhost:8080', 'https://different-api.example') });
  });
  await page.goto('/demo.html');
  await page.getByLabel('Email address').fill('runtime@example.com');
  await page.getByRole('button', { name: 'Subscribe' }).click();
  await expect.poll(() => received).toBe('runtime@example.com');
  await expect(page.getByRole('status')).toContainText('receive an email shortly');
});

test('API errors are shown as text and the widget can retry', async ({ page }) => {
  let count = 0;
  await page.route('**/v1/subscriptions', route => {
    const headers = { 'Access-Control-Allow-Origin': widgetOrigin, 'Access-Control-Allow-Methods': 'POST', 'Access-Control-Allow-Headers': 'content-type' };
    if (route.request().method() === 'OPTIONS') return route.fulfill({ status: 204, headers });
    count += 1;
    return route.fulfill({ status: count === 1 ? 429 : 202, headers, contentType: 'application/json', body: count === 1 ? JSON.stringify({ error: { message: 'Please wait before trying again.' } }) : '{}' });
  });
  await page.goto('/');
  await page.getByLabel('Email address').fill('retry@example.com');
  await page.getByRole('button', { name: 'Subscribe' }).click();
  await expect(page.getByRole('status')).toHaveText('Please wait before trying again.');
  await page.getByRole('button', { name: 'Subscribe' }).click();
  await expect(page.getByRole('status')).toContainText('receive an email shortly');
});

test('missing runtime configuration shows an accessible error', async ({ page }) => {
  await page.route('**/demo.html', async route => {
    const response = await route.fetch();
    await route.fulfill({ response, body: (await response.text()).replace('data-api-url="http://localhost:8080"', '') });
  });
  await page.goto('/demo.html');
  await expect(page.getByRole('status')).toContainText('signup form is unavailable');
});
