-- Store interval API-rate token cost in USD for one-factor-per-model fitting.
ALTER TABLE quota_samples ADD COLUMN api_cost_usd REAL;
