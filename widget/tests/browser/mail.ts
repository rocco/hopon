import { expect, type APIRequestContext } from '@playwright/test';

export async function confirmationEmail(request: APIRequestContext, email: string): Promise<string> {
  let confirmation = '';
  await expect.poll(async () => {
    const response = await request.get('http://localhost:8025/api/v1/messages');
    const listing = await response.json() as { messages: { ID: string; To: { Address: string }[] }[] };
    const message = listing.messages.find(message => message.To.some(to => to.Address === email));
    if (!message) return false;
    const detail = await (await request.get(`http://localhost:8025/api/v1/message/${message.ID}`)).json() as { Text: string };
    confirmation = detail.Text.match(/http:\/\/localhost:8080\/confirm\?token=[a-f0-9]+/)?.[0] ?? '';
    return Boolean(confirmation);
  }, { timeout: 15_000 }).toBe(true);
  return confirmation;
}
