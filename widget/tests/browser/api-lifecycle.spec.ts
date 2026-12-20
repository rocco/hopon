import { test, expect } from '@playwright/test';
import { confirmationEmail } from './mail';

test('API and SMTP complete the subscription lifecycle through real HTTP and email', async ({ request }) => {
  const email = `smtp-${Date.now()}@example.com`;
  const signup = await request.post('http://localhost:8080/v1/subscriptions', {
    data: { email, turnstileToken: `browser-valid-${crypto.randomUUID()}` },
  });
  expect(signup.status()).toBe(202);
  const link = await confirmationEmail(request, email);
  const landing = await request.get(link);
  expect(landing.status()).toBe(200);
  expect(landing.headers()['referrer-policy']).toBe('no-referrer');
  const before = await (await request.get('http://127.0.0.1:18081/export')).text();
  expect(before).not.toContain(email);
  const token = new URL(link).searchParams.get('token');
  const confirmed = await request.post('http://localhost:8080/v1/subscriptions/confirm', { data: { token } });
  expect(confirmed.status()).toBe(200);
  const csv = await (await request.get('http://127.0.0.1:18081/export')).text();
  expect(csv).toContain(email);
  const unsubscribeLink = csv.split('\n').find(line => line.startsWith(`${email},`))?.match(/http:\/\/localhost:8080\/unsubscribe\?token=[a-f0-9]+/)?.[0];
  expect(unsubscribeLink).toBeTruthy();
  const unsubscribeToken = new URL(unsubscribeLink!).searchParams.get('token');
  const unsubscribed = await request.post('http://localhost:8080/v1/subscriptions/unsubscribe', { data: { token: unsubscribeToken } });
  expect(unsubscribed.status()).toBe(200);
  const after = await (await request.get('http://127.0.0.1:18081/export')).text();
  expect(after).not.toContain(email);
});
