-- Identify shared quota window periods via opaque per-window keys so multi-machine drops
-- within one reset period merge once and differing overlapping intervals in the same
-- window period are excluded from fits.
ALTER TABLE quota_samples ADD COLUMN window_key TEXT NOT NULL DEFAULT '';
ALTER TABLE quota_samples ADD COLUMN quota_before_hundredths INTEGER NOT NULL DEFAULT 0;
ALTER TABLE quota_samples ADD COLUMN quota_after_hundredths INTEGER NOT NULL DEFAULT 0;
ALTER TABLE quota_samples ADD COLUMN overlap_excluded INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_quota_samples_window_key
    ON quota_samples (window_key);

CREATE TABLE IF NOT EXISTS merged_sample_hashes (
    sample_hash TEXT PRIMARY KEY,
    target_hash TEXT NOT NULL
);
