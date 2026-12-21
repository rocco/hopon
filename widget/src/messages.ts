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

const translations: Record<string, Messages> = { en: english, de: german };

export function messagesFor(container: HTMLElement) {
  const lang = container.closest('[lang]')?.getAttribute('lang')?.trim().toLowerCase().split('-')[0];
  const language = lang && /^[a-z]{2}$/.test(lang) ? lang : 'auto';
  const messages = { ...(translations[language] ?? english) };
  for (const key of Object.keys(messages) as (keyof Messages)[]) {
    messages[key] = container.dataset[key] ?? messages[key];
  }
  return { messages, language };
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
