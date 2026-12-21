import { messagesFor, signupError } from './messages';
import styles from './widget.css?inline';

interface Turnstile {
  render(container: HTMLElement, options: {
    sitekey: string;
    language: string;
    action: string;
    callback: (token: string) => void;
    'expired-callback': () => void;
    'error-callback': () => void;
    'timeout-callback': () => void;
  }): string;
  reset(id: string): void;
}

declare global {
  interface Window { turnstile?: Turnstile; }
}

let turnstileReady: Promise<Turnstile> | undefined;
const styleNonce = document.currentScript instanceof HTMLScriptElement ? document.currentScript.nonce : '';

function loadTurnstile(): Promise<Turnstile> {
  if (window.turnstile) return Promise.resolve(window.turnstile);
  if (turnstileReady) return turnstileReady;
  turnstileReady = new Promise((resolve, reject) => {
    const source = 'https://challenges.cloudflare.com/turnstile/v0/api.js';
    let script = document.querySelector<HTMLScriptElement>(`script[src^="${source}"]`);
    if (!script) {
      script = document.createElement('script');
      script.src = `${source}?render=explicit`;
      script.async = true;
      script.defer = true;
      script.nonce = styleNonce;
      document.head.append(script);
    }
    const timeout = window.setTimeout(() => {
      clearInterval(poll);
      reject(new Error('Verification could not be loaded. Please reload the page.'));
    }, 15_000);
    const poll = window.setInterval(() => {
      if (window.turnstile) {
        clearInterval(poll);
        clearTimeout(timeout);
        resolve(window.turnstile);
      }
    }, 50);
    script.addEventListener('error', () => {
      clearInterval(poll);
      clearTimeout(timeout);
      reject(new Error('Verification could not be loaded. Please reload the page.'));
    }, { once: true });
  });
  return turnstileReady;
}

let counter = 0;

async function publicSiteKey(api: URL): Promise<string> {
  const response = await fetch(new URL('/v1/widget-config', api), {
    credentials: 'omit', signal: AbortSignal.timeout(10000),
  });
  if (!response.ok) throw new Error('Cannot load widget configuration.');
  const config = await response.json();
  if (typeof config?.turnstileSiteKey !== 'string' || !config.turnstileSiteKey) {
    throw new Error('Missing public Turnstile site key.');
  }
  return config.turnstileSiteKey;
}

async function mount(container: HTMLElement): Promise<void> {
  if (container.dataset.hoponMounted) return;
  container.dataset.hoponMounted = 'true';
  container.classList.add('hopon-signup');
  const { messages, language, localize } = messagesFor(container);
  const status = document.createElement('p');
  status.className = 'hopon-status';
  status.setAttribute('role', 'status');
  status.setAttribute('aria-live', 'polite');
  try {
    await localize();
    const apiUrl = new URL(container.dataset.apiUrl ?? '');
    const local = ['localhost', '127.0.0.1', '[::1]'].includes(apiUrl.hostname);
    if (apiUrl.username || apiUrl.password || apiUrl.search || apiUrl.hash || apiUrl.pathname !== '/' ||
      (apiUrl.protocol !== 'https:' && !(apiUrl.protocol === 'http:' && local))) {
      throw new Error('data-api-url must be an HTTPS origin (HTTP loopback is allowed for development).');
    }
    const sitekey = container.dataset.turnstileSiteKey || await publicSiteKey(apiUrl);

    const id = `hopon-email-${++counter}`;
    const form = document.createElement('form');
    const label = document.createElement('label');
    label.htmlFor = id;
    label.textContent = messages.emailLabel;
    const input = document.createElement('input');
    input.id = id;
    input.name = 'email';
    input.type = 'email';
    input.autocomplete = 'email';
    input.required = true;
    input.maxLength = 254;
    input.addEventListener('invalid', () => input.setCustomValidity(messages.invalidEmailText));
    input.addEventListener('input', () => input.setCustomValidity(''));
    const consent = document.createElement('p');
    consent.className = 'hopon-consent';
    consent.textContent = messages.consentText;
    if (container.dataset.privacyUrl) {
      const privacy = new URL(container.dataset.privacyUrl, location.href);
      if (!['http:', 'https:'].includes(privacy.protocol)) throw new Error('Invalid data-privacy-url.');
      const link = document.createElement('a');
      link.href = privacy.href;
      link.textContent = messages.privacyLabel;
      consent.append(' ', link);
    }
    const challenge = document.createElement('div');
    const button = document.createElement('button');
    button.type = 'submit';
    button.textContent = messages.submitLabel;
    button.disabled = true;
    form.append(label, input, consent, challenge, button, status);
    container.append(form);
    status.textContent = messages.loadingText;
    const turnstile = await loadTurnstile();
    let token: string | undefined;
    let busy = false;
    let hasResult = false;
    const reset = (message: string) => {
      token = undefined;
      hasResult = false;
      button.disabled = true;
      if (!busy) status.textContent = message;
    };
    const widgetId = turnstile.render(challenge, {
      sitekey,
      language,
      action: 'newsletter_signup',
      callback(value) {
        token = value;
        button.disabled = busy;
        if (!busy && !hasResult) status.textContent = '';
      },
      'expired-callback': () => reset(messages.expiredText),
      'error-callback': () => reset(messages.verificationErrorText),
      'timeout-callback': () => reset(messages.verificationTimeoutText),
    });

    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      if (busy || !token || !form.reportValidity()) return;
      busy = true;
      hasResult = true;
      button.disabled = true;
      input.disabled = true;
      form.setAttribute('aria-busy', 'true');
      status.textContent = messages.submittingText;
      const abort = new AbortController();
      const timeout = setTimeout(() => abort.abort(), 15_000);
      try {
        const response = await fetch(new URL('/v1/subscriptions', apiUrl), {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          credentials: 'omit',
          body: JSON.stringify({ email: input.value.trim(), turnstileToken: token }),
          signal: abort.signal,
        });
        if (!response.ok) {
          // A reverse proxy may return HTML or no body for a rate limit.
          const result = response.status === 429 ? null : await response.json();
          status.textContent = signupError(messages, response.status, result?.error?.code);
          return;
        }
        // A proxy's HTML fallback page must not look like a successful signup.
        if (response.status !== 202) {
          status.textContent = messages.errorText;
          return;
        }
        status.textContent = messages.successText;
        input.value = '';
      } catch {
        status.textContent = abort.signal.aborted ? messages.timeoutText : messages.errorText;
      } finally {
        clearTimeout(timeout);
        busy = false;
        token = undefined;
        input.disabled = false;
        form.removeAttribute('aria-busy');
        // Tokens are single-use, including when the API rejects the request.
        turnstile.reset(widgetId);
      }
    });
  } catch (error) {
    console.error('Hopon widget:', error);
    status.textContent = messages.unavailableText;
    container.append(status);
  }
}

function initialize(): void {
  if (!document.querySelector('[data-hopon-styles]')) {
    const style = document.createElement('style');
    style.dataset.hoponStyles = '';
    style.nonce = styleNonce;
    style.textContent = styles;
    document.head.append(style);
  }
  document.querySelectorAll<HTMLElement>('[data-newsletter-signup]').forEach(container => { void mount(container); });
}

if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', initialize, { once: true });
else initialize();
