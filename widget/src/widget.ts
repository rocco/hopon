import styles from './widget.css?inline';

interface Turnstile {
  render(container: HTMLElement, options: {
    sitekey: string;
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
  const status = document.createElement('p');
  status.className = 'hopon-status';
  status.setAttribute('role', 'status');
  status.setAttribute('aria-live', 'polite');
  try {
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
    label.textContent = 'Email address';
    const input = document.createElement('input');
    input.id = id;
    input.name = 'email';
    input.type = 'email';
    input.autocomplete = 'email';
    input.required = true;
    input.maxLength = 254;
    const consent = document.createElement('p');
    consent.className = 'hopon-consent';
    consent.textContent = container.dataset.consentText ?? 'Sign up to receive our newsletter. You can unsubscribe at any time.';
    if (container.dataset.privacyUrl) {
      const privacy = new URL(container.dataset.privacyUrl, location.href);
      if (!['http:', 'https:'].includes(privacy.protocol)) throw new Error('Invalid data-privacy-url.');
      const link = document.createElement('a');
      link.href = privacy.href;
      link.textContent = 'Privacy policy';
      consent.append(' ', link);
    }
    const challenge = document.createElement('div');
    const button = document.createElement('button');
    button.type = 'submit';
    button.textContent = 'Subscribe';
    button.disabled = true;
    form.append(label, input, consent, challenge, button, status);
    container.append(form);
    status.textContent = 'Loading verification…';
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
      action: 'newsletter_signup',
      callback(value) {
        token = value;
        button.disabled = busy;
        if (!busy && !hasResult) status.textContent = '';
      },
      'expired-callback': () => reset('Verification expired. Please complete it again.'),
      'error-callback': () => reset('Verification failed. Please try again or reload the page.'),
      'timeout-callback': () => reset('Verification timed out. Please try again.'),
    });

    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      if (busy || !token || !form.reportValidity()) return;
      busy = true;
      hasResult = true;
      button.disabled = true;
      input.disabled = true;
      form.setAttribute('aria-busy', 'true');
      status.textContent = 'Submitting…';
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
        const result: unknown = await response.json();
        if (!response.ok) {
          const message = typeof result === 'object' && result !== null && 'error' in result
            && typeof result.error === 'object' && result.error !== null && 'message' in result.error
            && typeof result.error.message === 'string' ? result.error.message : 'Signup failed. Please try again.';
          throw new Error(message);
        }
        status.textContent = 'If confirmation is needed, you’ll receive an email shortly.';
        input.value = '';
      } catch (error) {
        status.textContent = error instanceof Error && error.name !== 'AbortError'
          ? error.message : 'The request timed out. Please try again.';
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
    status.textContent = 'The signup form is unavailable. Please try again later.';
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
