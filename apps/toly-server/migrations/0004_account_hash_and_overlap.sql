-- Identify shared provider accounts via opaque hashes so multi-machine drops merge once
-- and overlapping intervals on the same account/window are excluded from fits.
ALTER TABLE quota_samples ADD COLUMN account_hash TEXT NOT NULL DEFAULT '';
ALTER TABLE quota_samples ADD COLUMN quota_before_hundredths INTEGER NOT NULL DEFAULT 0;
ALTER TABLE quota_samples ADD COLUMN quota_after_hundredths INTEGER NOT NULL DEFAULT 0;
ALTER TABLE quota_samples ADD COLUMN overlap_excluded INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_quota_samples_account_window
    ON quota_samples (account_hash, window_name);

CREATE TABLE IF NOT EXISTS merged_sample_hashes (
    sample_hash TEXT PRIMARY KEY,
    target_hash TEXT NOT NULL
);
