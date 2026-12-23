UPDATE quota_samples SET window_name = '5h' WHERE lower(trim(window_name)) IN ('300m', '5hr', '5hours');
UPDATE quota_samples SET window_name = 'weekly' WHERE lower(trim(window_name)) IN ('10080m', '7d', 'week');
UPDATE quota_samples SET window_name = '5h'
    WHERE lower(trim(window_name)) = 'rolling' OR lower(trim(window_name)) LIKE 'current session%';
UPDATE quota_samples SET window_name = 'weekly'
    WHERE lower(trim(window_name)) IN ('current week', 'current week (all models)');
UPDATE quota_samples SET window_name = 'weekly-' || trim(substr(lower(trim(window_name)), 15), ' ()')
    WHERE lower(trim(window_name)) LIKE 'current week (%)';
