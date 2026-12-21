# Localize Hopon

Hopon's signup widget can display any language you supply. English and German are bundled. To add a language, publish a JSON file on your website or embed the same JSON on the page. One compiled widget can serve all your languages. The original v0.1.0 widget only supports English, so replace that JavaScript file with the one from the [v0.2.0 widget archive](https://github.com/rocco/hopon/releases/download/v0.2.0/hopon-widget.tar.gz) or a newer build. The existing API works unchanged.

## Start with a translation file

1. Copy [the complete French example](translations.example.json) to `/assets/hopon-translations.json` on your website. Use it as written for French or change the language tags and translate the values. Keep the message keys unchanged.
2. Add the form below. Use your own API URL and privacy page. If your page already has `<html lang="fr-CH">`, the form can inherit the language.
3. Load the widget script once. Verify the email label, button, privacy link and validation message before sending a test signup.

```html
<div data-newsletter-signup
     lang="fr-CH"
     data-api-url="https://newsletter.example.com"
     data-translations="/assets/hopon-translations.json"
     data-privacy-url="/confidentialite"
     data-unavailable-text="Formulaire indisponible. Veuillez réessayer plus tard.">
</div>
<script defer src="/assets/newsletter-widget.js"></script>
```

Serve both the HTML page and JSON file as UTF-8. Declare `<meta charset="utf-8">` early in the page head. Serve the JSON directly from the website's own origin, without redirects or authentication. If you use a content security policy, include `'self'` in `connect-src` alongside the API origin. Forms with the same `data-translations` value share one request. Use a versioned URL or refresh your cache when publishing edits.

## Embed translations directly in HTML

For a single page, use a non-executable JSON script with a unique ID. Reference its ID with a leading `#`. This example illustrates partial translations. For production, translate all 15 messages using the [complete example](translations.example.json).

```html
<script type="application/json" id="newsletter-copy">
{
  "es": {
    "emailLabel": "Correo electrónico",
    "submitLabel": "Suscribirme"
  },
  "es-MX": {
    "submitLabel": "Quiero suscribirme"
  },
  "ar": {
    "emailLabel": "البريد الإلكتروني",
    "submitLabel": "اشتراك"
  }
}
</script>
<div data-newsletter-signup lang="es-MX"
     data-translations="#newsletter-copy"
     data-api-url="https://newsletter.example.com"></div>
<div data-newsletter-signup lang="ar" dir="rtl"
     data-translations="#newsletter-copy"
     data-api-url="https://newsletter.example.com"></div>
<script defer src="/assets/newsletter-widget.js"></script>
```

Set `dir="rtl"` on the form container or a parent for right-to-left languages. Use valid JSON with double quotes and no trailing commas. If generating inline JSON, use your framework's HTML-safe JSON serializer so a literal closing script tag cannot terminate the block. Keep all translations public and free of credentials.

## How Hopon chooses the wording

Hopon reads the closest HTML `lang` on the form container or its ancestors at initialization. Use hyphenated language tags such as `pt-BR`, `de-CH` or `zh-Hant-TW`. Tag matching is case-insensitive. There is no automatic translation service.

For each message, the first available value wins in this order.

1. The form's individual HTML attribute, such as `data-submit-label`.
2. The exact catalog entry, for example `zh-Hant-TW`.
3. Progressively broader entries, first `zh-Hant`, then `zh`. A catalog can also override bundled German or English strings.
4. The bundled language if available, otherwise English. Missing or invalid HTML language tags default to English.

Remove any hardcoded English `data-consent-text` from earlier examples if you want translated consent wording. The widget uses plain text for labels and messages. Unknown keys, invalid locale entries, blank catalog strings and non-string message values are ignored. A missing file, invalid JSON or missing script element leaves that form unavailable. Use `data-unavailable-text` for an error message that works even when the file cannot load.

Turnstile handles its own challenge text. Hopon sends the two-letter base language where available and otherwise requests automatic language selection. Cloudflare determines which languages it supports. Changing `lang` or the JSON after mounting does not update an existing form. Use a page reload when switching languages.

## Message reference

| JSON key | Per-form HTML override | When it appears |
| --- | --- | --- |
| `emailLabel` | `data-email-label` | Email input label |
| `consentText` | `data-consent-text` | Consent statement |
| `privacyLabel` | `data-privacy-label` | Link shown with `data-privacy-url` |
| `submitLabel` | `data-submit-label` | Submit button |
| `loadingText` | `data-loading-text` | Loading Turnstile |
| `expiredText` | `data-expired-text` | Expired challenge |
| `verificationErrorText` | `data-verification-error-text` | Verification failed or unavailable |
| `verificationTimeoutText` | `data-verification-timeout-text` | Challenge timed out |
| `submittingText` | `data-submitting-text` | Waiting for the API |
| `successText` | `data-success-text` | Signup request accepted |
| `invalidEmailText` | `data-invalid-email-text` | Browser or API rejected the address |
| `rateLimitText` | `data-rate-limit-text` | Too many requests |
| `errorText` | `data-error-text` | Network or other signup failure |
| `timeoutText` | `data-timeout-text` | Signup request timed out |
| `unavailableText` | `data-unavailable-text` | Initialization failed or signup unavailable |

Keep the success message conditional. The API deliberately hides whether an address is already subscribed. When consent wording changes, update the instance's `CONSENT_VERSION` and retain a record of the text used for each language.

## Translate the email and link pages

Widget language applies to the embedded form. Hopon does not store a subscriber locale or send one to the API. All recipients of one instance receive the same configured email and link pages, even if the website has multiple languages.

- In the private instance configuration, translate `CONFIRMATION_SUBJECT` and point `CONFIRMATION_TEMPLATE_HTML` and `CONFIRMATION_TEMPLATE_TEXT` at translated files. Preserve the confirmation URL in both.
- Translate the six files selected by `PAGE_TEMPLATE_DIR`, including the return link and the language attribute in `page.html`. Keep template variables, form actions and hidden tokens intact.
- [Validate and recreate the API](deployment.md#configuration-and-templates). Test a new email, confirmation and unsubscribe. Existing queued mail keeps its original wording.

## Contributing a bundled language

For a translation shared by all installations, add a complete `Messages` dictionary to `widget/src/messages.ts` and register its canonical language tag in `builtins`. Add browser coverage in `widget/tests/browser/signup.spec.ts` and follow the [development checks](../README.md#checks-and-production-builds). Website-specific translations can stay entirely on the host website.
