CREATE TABLE subscribers (
    id INTEGER PRIMARY KEY,
    email TEXT NOT NULL,
    email_key TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL CHECK (status IN ('pending', 'subscribed', 'unsubscribed')),
    requested_at INTEGER NOT NULL,
    confirmed_at INTEGER,
    unsubscribed_at INTEGER,
    consent_version TEXT NOT NULL,
    last_email_at INTEGER,
    email_window_started_at INTEGER NOT NULL,
    email_count INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE subscription_tokens (
    id INTEGER PRIMARY KEY,
    subscriber_id INTEGER NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    purpose TEXT NOT NULL CHECK (purpose IN ('confirm', 'unsubscribe')),
    consent_version TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER,
    consumed_at INTEGER
);
CREATE INDEX tokens_subscriber ON subscription_tokens(subscriber_id, purpose);

CREATE TABLE email_outbox (
    id INTEGER PRIMARY KEY,
    subscriber_id INTEGER NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
    token_id INTEGER NOT NULL REFERENCES subscription_tokens(id) ON DELETE CASCADE,
    recipient TEXT,
    subject TEXT,
    html_body TEXT,
    text_body TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    next_attempt_at INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed', 'cancelled'))
);
CREATE INDEX outbox_due ON email_outbox(status, next_attempt_at);
