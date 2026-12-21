const english = {
  emailLabel: 'Email address',
  consentText: 'Sign up to receive our newsletter. You can unsubscribe at any time.',
  privacyLabel: 'Privacy policy',
  submitLabel: 'Subscribe',
  loadingText: 'Loading verification…',
  expiredText: 'Verification expired. Please complete it again.',
  verificationErrorText: 'Verification failed. Please try again or reload the page.',
  verificationTimeoutText: 'Verification timed out. Please try again.',
  submittingText: 'Submitting…',
  successText: 'If confirmation is needed, you’ll receive an email shortly.',
  invalidEmailText: 'Please enter a valid email address.',
  rateLimitText: 'Please wait before trying again.',
  errorText: 'Signup failed. Please try again.',
  timeoutText: 'The request timed out. Please try again.',
  unavailableText: 'The signup form is unavailable. Please try again later.',
};

type Messages = typeof english;

const german: Messages = {
  emailLabel: 'E-Mail-Adresse',
  consentText: 'Melden Sie sich für unseren Newsletter an. Sie können sich jederzeit wieder abmelden.',
  privacyLabel: 'Datenschutzerklärung',
  submitLabel: 'Anmelden',
  loadingText: 'Sicherheitsprüfung wird geladen…',
  expiredText: 'Bitte wiederholen Sie die abgelaufene Sicherheitsprüfung.',
  verificationErrorText: 'Die Sicherheitsprüfung ist fehlgeschlagen. Bitte versuchen Sie es erneut oder laden Sie die Seite neu.',
  verificationTimeoutText: 'Die Sicherheitsprüfung hat zu lange gedauert. Bitte versuchen Sie es erneut.',
  submittingText: 'Anmeldung wird gesendet…',
  successText: 'Falls eine Bestätigung erforderlich ist, erhalten Sie in Kürze eine E-Mail.',
  invalidEmailText: 'Bitte geben Sie eine gültige E-Mail-Adresse ein.',
  rateLimitText: 'Bitte warten Sie einen Moment und versuchen Sie es dann erneut.',
  errorText: 'Die Anmeldung ist fehlgeschlagen. Bitte versuchen Sie es erneut.',
  timeoutText: 'Die Anfrage hat zu lange gedauert. Bitte versuchen Sie es erneut.',
  unavailableText: 'Das Anmeldeformular ist derzeit nicht verfügbar. Bitte versuchen Sie es später erneut.',
};

const builtins = new Map<string, Messages>([['en', english], ['de', german]]);
const keys = Object.keys(english) as (keyof Messages)[];
type Catalog = Map<string, Partial<Messages>>;

function localeName(tag: string): string {
  try {
    return new Intl.Locale(tag.trim()).baseName;
  } catch {
    return '';
  }
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function parseCatalog(data: unknown): Catalog {
  if (!isObject(data)) throw new Error('Expected a JSON object of Hopon translations.');
  const catalog: Catalog = new Map();
  for (const [tag, entry] of Object.entries(data)) {
    const name = localeName(tag);
    if (!name || !isObject(entry)) continue;
    const strings: Partial<Messages> = {};
    for (const key of keys) {
      const value = entry[key];
      if (typeof value === 'string' && value.trim()) strings[key] = value;
    }
    catalog.set(name, strings);
  }
  return catalog;
}

const catalogs = new Map<string, Promise<Catalog>>();

async function loadCatalog(source: string): Promise<Catalog> {
  if (source.startsWith('#')) {
    const element = document.getElementById(source.slice(1));
    if (!(element instanceof HTMLScriptElement) || element.type !== 'application/json') {
      throw new Error('Missing Hopon translation JSON script.');
    }
    return parseCatalog(JSON.parse(element.textContent ?? ''));
  }
  const url = new URL(source, location.href);
  if (url.origin !== location.origin || !['http:', 'https:'].includes(url.protocol)) {
    throw new Error('Hopon translation files must be hosted on the website origin.');
  }
  const response = await fetch(url, {
    credentials: 'omit', redirect: 'error', signal: AbortSignal.timeout(10000),
  });
  if (!response.ok) throw new Error('Cannot load Hopon translations.');
  return parseCatalog(await response.json());
}

export function messagesFor(container: HTMLElement) {
  const locale = localeName(container.closest('[lang]')?.getAttribute('lang') ?? '');
  const parts = locale.split('-');
  const base = parts[0];
  const language = /^[a-z]{2}$/.test(base) ? base : 'auto';
  const messages = { ...english };
  const source = container.dataset.translations;
  const apply = (catalog?: Catalog) => {
    // Apply broad translations first, then script and region variants.
    let tag = '';
    for (const part of parts) {
      tag = tag ? tag + '-' + part : part;
      Object.assign(messages, builtins.get(tag), catalog?.get(tag));
    }
    for (const key of keys) {
      messages[key] = container.dataset[key] ?? messages[key];
    }
  };
  apply();
  async function localize() {
    if (!source) return;
    let loading = catalogs.get(source);
    if (!loading) {
      loading = loadCatalog(source);
      catalogs.set(source, loading);
    }
    apply(await loading);
  }
  return { messages, language, localize };
}

export function signupError(messages: Messages, status: number, code: unknown): string {
  switch (code) {
    case 'invalid_email': return messages.invalidEmailText;
    case 'verification_failed':
    case 'verification_unavailable': return messages.verificationErrorText;
    case 'rate_limited': return messages.rateLimitText;
    case 'origin_not_allowed':
    case 'temporarily_unavailable': return messages.unavailableText;
    default: return status === 429 ? messages.rateLimitText : messages.errorText;
  }
}
