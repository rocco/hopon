-- A generation counter keeps old links separate even when unsubscribe and
-- resubscribe happen in the same second. Existing consumed links remain spent.
ALTER TABLE subscribers ADD COLUMN lifecycle INTEGER NOT NULL DEFAULT 0;
ALTER TABLE subscription_tokens ADD COLUMN lifecycle INTEGER NOT NULL DEFAULT 0;
ALTER TABLE subscription_tokens ADD COLUMN revoked_at INTEGER;
UPDATE subscription_tokens SET lifecycle = 1
WHERE purpose = 'confirm' AND consumed_at IS NULL;
