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
          container.dataset.challengeLanguage = options.language;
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

test('rate limiting uses local wording and the widget can retry', async ({ page }) => {
  let count = 0;
  await page.route('**/v1/subscriptions', route => {
    const headers = { 'Access-Control-Allow-Origin': widgetOrigin, 'Access-Control-Allow-Methods': 'POST', 'Access-Control-Allow-Headers': 'content-type' };
    if (route.request().method() === 'OPTIONS') return route.fulfill({ status: 204, headers });
    count += 1;
    if (count === 1) return route.fulfill({ status: 429, headers, contentType: 'text/html', body: '<p>Too many requests</p>' });
    return route.fulfill({ status: 202, headers, json: {} });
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

test('localizes each form and uses plain-text overrides and API error codes', async ({ page }) => {
  await page.route('**/demo.html', route => route.fulfill({
    contentType: 'text/html; charset=utf-8',
    body: `<!doctype html><html lang="de-CH"><body>
      <div id="de" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test"
        data-privacy-url="/privacy" data-submit-label="Jetzt anmelden" data-success-text="Danke &lt;b&gt;!"></div>
      <div id="en" lang="en" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test"></div>
      <script defer src="/newsletter-widget.js"></script></body></html>`,
  }));
  let attempts = 0;
  await page.route('**/v1/subscriptions', route => route.fulfill(++attempts === 1
    ? { status: 400, json: { error: { code: 'invalid_email', message: 'English API message' } } }
    : { status: 202, json: { message: 'Accepted' } }));
  await page.goto('/demo.html');
  const german = page.locator('#de');
  await expect(german.getByRole('link')).toHaveText('Datenschutzerklärung');
  await expect(page.locator('#en').getByRole('button')).toHaveText('Subscribe');
  const submit = german.getByRole('button', { name: 'Jetzt anmelden' });
  await expect(submit).toBeEnabled();
  await expect(german.locator('[data-challenge-language]')).toHaveAttribute('data-challenge-language', 'de');
  const email = german.getByLabel('E-Mail-Adresse');
  await submit.click();
  await expect(email).toHaveJSProperty('validationMessage', 'Bitte geben Sie eine gültige E-Mail-Adresse ein.');
  await email.fill('example@example.com');
  await submit.click();
  await expect(german.getByRole('status')).toHaveText('Bitte geben Sie eine gültige E-Mail-Adresse ein.');
  await submit.click();
  await expect(german.getByRole('status')).toHaveText('Danke <b>!');
  await expect(german.locator('b')).toHaveCount(0);
});

test('shares a translation file and applies regional and per-form overrides independently', async ({ page }) => {
  let loads = 0;
  await page.route('**/translations.json', route => {
    loads++;
    return route.fulfill({ path: '../docs/translations.example.json', contentType: 'application/json' });
  });
  await page.route('**/demo.html', route => route.fulfill({
    contentType: 'text/html; charset=utf-8',
    body: `<!doctype html><html lang="fr"><body>
      <div id="fr" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test"
        data-translations="/translations.json" data-privacy-url="/privacy"></div>
      <div id="ch" lang="FR-ch" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test"
        data-translations="/translations.json" data-privacy-url="/privacy" data-submit-label="Je m’inscris"></div>
      <script defer src="/newsletter-widget.js"></script></body></html>`,
  }));
  await page.route('**/v1/subscriptions', route => route.fulfill({ status: 429, body: '' }));
  await page.goto('/demo.html');
  const swiss = page.locator('#ch');
  await expect(page.locator('#fr').getByRole('button')).toHaveText('S’inscrire');
  await expect(page.locator('#fr').getByRole('link')).toHaveText('Politique de confidentialité');
  await expect(swiss.getByRole('link')).toHaveText('Déclaration de protection des données');
  await expect(swiss.locator('[data-challenge-language]')).toHaveAttribute('data-challenge-language', 'fr');
  await swiss.getByLabel('Adresse e-mail').fill('reader@example.com');
  await swiss.getByRole('button', { name: 'Je m’inscris' }).click();
  await expect(swiss.getByRole('status')).toHaveText('Veuillez patienter avant de réessayer.');
  expect(loads).toBe(1);
});

test('inline catalogs support script tags, RTL, missing translations and invalid entries', async ({ page }) => {
  await page.route('**/demo.html', route => route.fulfill({
    contentType: 'text/html; charset=utf-8',
    body: `<!doctype html><html><body>
      <script type="application/json" id="copy">{
        "zh": {"emailLabel": "电子邮箱"},
        "zh-Hant": {"submitLabel": "訂閱"},
        "ar": {"submitLabel": "اشتراك", "emailLabel": false},
        "bad tag": {"submitLabel": "ignored"}
      }</script>
      <div id="zh" lang="zh-Hant-TW" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test" data-translations="#copy"></div>
      <div id="ar" lang="ar" dir="rtl" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test" data-translations="#copy"></div>
      <div id="es" lang="es" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test" data-translations="#copy"></div>
      <script defer src="/newsletter-widget.js"></script></body></html>`,
  }));
  await page.goto('/demo.html');
  await expect(page.locator('#zh label')).toHaveText('电子邮箱');
  await expect(page.locator('#zh button')).toHaveText('訂閱');
  await expect(page.locator('#ar button')).toHaveText('اشتراك');
  await expect(page.locator('#ar form')).toHaveCSS('direction', 'rtl');
  await expect(page.locator('#ar label')).toHaveText('Email address');
  await expect(page.locator('#es button')).toHaveText('Subscribe');
});

test('a broken catalog only disables the affected form', async ({ page }) => {
  await page.route('**/demo.html', route => route.fulfill({
    contentType: 'text/html; charset=utf-8',
    body: `<!doctype html><html><body>
      <script type="application/json" id="broken">{</script>
      <div id="bad" data-newsletter-signup data-translations="#broken" data-unavailable-text="Indisponible"></div>
      <div id="good" data-newsletter-signup data-api-url="${widgetOrigin}" data-turnstile-site-key="test"></div>
      <script defer src="/newsletter-widget.js"></script></body></html>`,
  }));
  await page.goto('/demo.html');
  await expect(page.locator('#bad').getByRole('status')).toHaveText('Indisponible');
  await expect(page.locator('#bad form')).toHaveCount(0);
  await expect(page.locator('#good button')).toBeEnabled();
});
