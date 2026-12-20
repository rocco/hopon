# Reactivate Amazon SES for confirmation emails

Local Compose deliberately delivers to Mailpit. Use the production Compose file with a private client environment file for real mail. These instructions use the regional SES SMTP interface with IAM-based SMTP credentials.

1. Sign in to the AWS account and select the original SES region. In Account dashboard, check sending is enabled and review any pause or sandbox restrictions. Resolve any account review in AWS before sending. In the sandbox, use verified recipients or the mailbox simulator. Request production access before accepting public signups.
2. Under Verified identities, confirm the sender domain or address is verified in that same region. Check the domain's DKIM records and the configured From address.
3. In SMTP settings, copy the regional endpoint. Retrieve the existing SMTP username and password from private storage or provision replacement SMTP credentials if needed. An AWS console password or raw AWS access key is unsuitable.
4. Set these fields in the private instance file. Substitute the real region, endpoint, sender and credentials. Keep the other production settings from `deploy/client.env.example`.

```dotenv
SMTP_HOST=email-smtp.eu-west-1.amazonaws.com
SMTP_PORT=587
SMTP_SECURITY=starttls
SMTP_USERNAME='replace-with-smtp-user'
SMTP_PASSWORD='replace-with-smtp-password'
EMAIL_FROM="Example newsletter <newsletter@example.com>"
EMAIL_REPLY_TO=hello@example.com
```

The region above is illustrative. Allow outbound TCP 587 and follow [deployment](deployment.md) to validate and recreate the API. Configuration validation does not authenticate to SES. Submit an authorized test address through the website, verify delivery and confirmation, then inspect the subscriber and queue. SMTP acceptance alone cannot establish inbox delivery. If sending fails, check the regional endpoint, SMTP credentials, identity, sending status, quotas and sandbox permissions before retrying.

AWS documents [SMTP credentials](https://docs.aws.amazon.com/ses/latest/dg/smtp-credentials.html), [connection settings](https://docs.aws.amazon.com/ses/latest/dg/smtp-connect.html) and [production access](https://docs.aws.amazon.com/ses/latest/dg/request-production-access.html).
