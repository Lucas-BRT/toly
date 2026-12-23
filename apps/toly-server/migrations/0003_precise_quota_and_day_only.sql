-- Precise quota drops, reasoning tokens and plan tier; and only the day an upload arrived,
-- so stored rows no longer show when people work.
ALTER TABLE quota_samples ADD COLUMN quota_delta_hundredths INTEGER NOT NULL DEFAULT 0;
ALTER TABLE quota_samples ADD COLUMN reasoning_output INTEGER NOT NULL DEFAULT 0;
ALTER TABLE quota_samples ADD COLUMN plan_tier TEXT NOT NULL DEFAULT '';
UPDATE quota_samples SET quota_delta_hundredths = quota_delta_pct * 100 WHERE quota_delta_hundredths = 0;
UPDATE quota_samples SET received_at = substr(received_at, 1, 10);
