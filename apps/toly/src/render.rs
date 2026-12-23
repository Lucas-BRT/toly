use chrono::{DateTime, Utc};
use std::collections::BTreeSet;
use std::env;
use std::io::{self, IsTerminal, Write};
use toly_core::{AccountConfig, AccountStatus, ModelBucket, ProviderKind, StatusLookup};

pub use toly_core::format_countdown;

/// Maximum line width for explanatory prose across CLI terminal output.
const PROSE_WRAP_WIDTH: usize = 72;
/// Minimum terminal width threshold that switches CLI tables into wide column layout.
const WIDE_TTY_WIDTH: u16 = 120;
/// Fallback column width when terminal size cannot be queried.
const DEFAULT_TTY_WIDTH: u16 = 80;

/// Presentation mode selected at the CLI output boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    /// Non-TTY (piped or redirected) machine/script-compatible output.
    Redirected,
    /// Interactive terminal output formatted for `width` columns.
    Terminal { width: u16, no_color: bool },
}

impl OutputMode {
    /// Detects presentation mode at the `stdout` boundary.
    #[must_use]
    pub fn detect_stdout() -> Self {
        if !io::stdout().is_terminal() {
            return Self::Redirected;
        }
        let width = crossterm::terminal::size()
            .map(|(cols, _)| cols)
            .ok()
            .filter(|&cols| cols > 0)
            .unwrap_or(DEFAULT_TTY_WIDTH);
        let no_color = env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
            || env::var("TERM").is_ok_and(|term| term.eq_ignore_ascii_case("dumb"));
        Self::Terminal { width, no_color }
    }
}

/// Wraps explanatory prose on word boundaries capped at `72` cells and `max_width`.
#[must_use]
pub(crate) fn wrap_prose_72(text: &str, max_width: usize) -> Vec<String> {
    let limit = max_width.clamp(20, PROSE_WRAP_WIDTH);
    let mut out = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let word_len = word.chars().count();
            if current.is_empty() {
                current.push_str(word);
            } else if current.chars().count() + 1 + word_len <= limit {
                current.push(' ');
                current.push_str(word);
            } else {
                out.push(std::mem::take(&mut current));
                current.push_str(word);
            }
        }
        if !current.is_empty() || out.is_empty() {
            out.push(current);
        }
    }
    out
}

/// Writes `text` wrapped at `<= 72` cells (and `width`), indenting every line with `indent`.
pub(crate) fn write_wrapped_prose(
    writer: &mut (impl Write + ?Sized),
    indent: &str,
    text: &str,
    width: usize,
) -> io::Result<()> {
    let body_width = width.saturating_sub(indent.chars().count()).max(20);
    for line in wrap_prose_72(text, body_width) {
        writeln!(writer, "{indent}{line}")?;
    }
    Ok(())
}

/// Compact CLI table renderer for account availability and cooldowns.
pub struct StatusTable<'a> {
    accounts: &'a [AccountConfig],
    statuses: &'a [AccountStatus],
    provider_filter: Option<ProviderKind>,
    bucket_filter: Option<&'a ModelBucket>,
}

impl<'a> StatusTable<'a> {
    /// Creates a new status table view over `accounts` and `statuses`.
    #[must_use]
    pub const fn new(
        accounts: &'a [AccountConfig],
        statuses: &'a [AccountStatus],
        provider_filter: Option<ProviderKind>,
        bucket_filter: Option<&'a ModelBucket>,
    ) -> Self {
        Self {
            accounts,
            statuses,
            provider_filter,
            bucket_filter,
        }
    }

    /// Prints the provider model catalog with each model's applicable quota.
    pub fn write_models(&self, writer: &mut impl Write, now: DateTime<Utc>) -> io::Result<()> {
        let mut found = false;
        for account in self.accounts.iter().filter(|account| {
            self.provider_filter
                .is_none_or(|provider| provider == account.provider)
        }) {
            let Some(status) = self.statuses.status_for(&account.id) else {
                continue;
            };
            for (model, scope) in &status.model_buckets {
                if !found {
                    writeln!(writer, "ACCOUNT MODEL QUOTA SCOPE")?;
                    found = true;
                }
                let remaining = status
                    .lowest_remaining_percent(model, now)
                    .map_or_else(|| "unknown".to_owned(), |value| value.to_string());
                let tag = if status.last_probe_error.is_some() {
                    " (stale)"
                } else if !status.is_available(model, now) {
                    " (blocked)"
                } else {
                    ""
                };
                writeln!(writer, "{} {model} {remaining}{tag} {scope}", account.id)?;
            }
        }
        if !found {
            writeln!(
                writer,
                "No model catalog is available. Run toly probe first."
            )?;
        }
        Ok(())
    }

    /// Writes the formatted table to `writer` evaluated at `now` using `mode`.
    ///
    /// # Errors
    ///
    /// Returns any underlying I/O error from `writer`.
    pub fn write_for_mode(
        &self,
        writer: &mut impl Write,
        now: DateTime<Utc>,
        mode: OutputMode,
    ) -> io::Result<()> {
        match mode {
            OutputMode::Redirected => self.write_redirected(writer, now),
            OutputMode::Terminal { width, .. } => self.write_terminal(writer, now, width),
        }
    }

    fn write_terminal(
        &self,
        writer: &mut impl Write,
        now: DateTime<Utc>,
        width: u16,
    ) -> io::Result<()> {
        let cols = usize::from(width.max(40));
        let filtered: Vec<&AccountConfig> = self
            .accounts
            .iter()
            .filter(|account| {
                self.provider_filter
                    .is_none_or(|provider| account.provider == provider)
            })
            .collect();

        if filtered.is_empty() {
            if let Some(provider) = self.provider_filter {
                write_wrapped_prose(
                    writer,
                    "",
                    &format!("No accounts configured for {provider}."),
                    cols,
                )?;
                write_wrapped_prose(
                    writer,
                    "",
                    &format!(
                        "Import existing logins with: toly import --dry-run --provider {provider}"
                    ),
                    cols,
                )?;
                return write_wrapped_prose(
                    writer,
                    "",
                    &format!("Or add an account with: toly add {provider} [id]"),
                    cols,
                );
            }
            writeln!(writer, "No accounts configured.")?;
            write_wrapped_prose(
                writer,
                "",
                "Import existing logins with: toly import --dry-run",
                cols,
            )?;
            return write_wrapped_prose(
                writer,
                "",
                "Or add an account with: toly add <provider> [id]",
                cols,
            );
        }

        if width >= WIDE_TTY_WIDTH {
            self.write_terminal_wide(writer, &filtered, now, cols)
        } else {
            self.write_terminal_80(writer, &filtered, now, cols)
        }
    }

    fn write_terminal_80(
        &self,
        writer: &mut impl Write,
        filtered: &[&AccountConfig],
        now: DateTime<Utc>,
        cols: usize,
    ) -> io::Result<()> {
        writeln!(
            writer,
            "{:<18} {:<9} {:<17} {:<15} LAST CHECK",
            "ACCOUNT", "AGENT", "STATE", "QUOTA LEFT"
        )?;

        let default_bucket = ModelBucket::default_bucket();
        for account in filtered {
            let status = self.statuses.status_for(&account.id);
            let eval_bucket = self.bucket_filter.unwrap_or(&default_bucket);
            let state_text =
                AccountStatus::classify(account, status, eval_bucket, now).table_badge();
            let quota_text = concise_quota_left(status, self.bucket_filter, now);
            let last_check = concise_last_check(status, now);

            let row = format!(
                "{:<18} {:<9} {:<17} {:<15} {last_check}",
                account.id, account.provider, state_text, quota_text
            );
            if row.chars().count() <= cols {
                writeln!(writer, "{row}")?;
            } else {
                writeln!(writer, "{}", account.id)?;
                writeln!(
                    writer,
                    "  {:<9} {:<17} {:<15} {last_check}",
                    account.provider, state_text, quota_text
                )?;
            }

            let login = AccountStatus::login_label(status);
            let sessions = status.map_or(0, |st| st.sessions.count());
            let mut details = Vec::new();
            if !account.label.as_str().is_empty() {
                details.push(account.label.as_str().to_owned());
            }
            details.push(format!("priority {}", account.priority));
            details.push(format!("login {login}"));
            details.push(format!("sessions {sessions}"));
            write_wrapped_prose(writer, "  ", &details.join(" | "), cols)?;

            Self::write_terminal_continuations(writer, account, status, now, cols)?;
        }
        Ok(())
    }

    fn write_terminal_wide(
        &self,
        writer: &mut impl Write,
        filtered: &[&AccountConfig],
        now: DateTime<Utc>,
        cols: usize,
    ) -> io::Result<()> {
        writeln!(
            writer,
            "{:<18} {:<9} {:<4} {:<17} {:<11} {:<26} {:<22} {:<8} LABEL",
            "ACCOUNT",
            "AGENT",
            "PRI",
            "STATE",
            "LOGIN",
            "QUOTA LEFT",
            "LAST CHECK (UTC)",
            "SESSIONS"
        )?;

        let default_bucket = ModelBucket::default_bucket();
        for account in filtered {
            let status = self.statuses.status_for(&account.id);
            let eval_bucket = self.bucket_filter.unwrap_or(&default_bucket);
            let state_text =
                AccountStatus::classify(account, status, eval_bucket, now).table_badge();
            let mut quota_text = render_quota(status, self.bucket_filter, now);
            if status.is_some_and(|st| st.last_probe_error.is_some()) && quota_text.contains('%') {
                quota_text.push_str(" (stale)");
            }
            let login = AccountStatus::login_label(status);
            let last_probe = wide_last_check(status, now);
            let sessions = status.map_or(0, |st| st.sessions.count());

            writeln!(
                writer,
                "{:<18} {:<9} {:<4} {:<17} {:<11} {:<26} {:<22} {sessions:<8} {}",
                account.id,
                account.provider,
                account.priority,
                state_text,
                login,
                quota_text,
                last_probe,
                account.label
            )?;
            Self::write_terminal_continuations(writer, account, status, now, cols)?;
        }
        Ok(())
    }

    fn write_terminal_continuations(
        writer: &mut impl Write,
        account: &AccountConfig,
        status: Option<&AccountStatus>,
        now: DateTime<Utc>,
        cols: usize,
    ) -> io::Result<()> {
        let stale = status.is_some_and(|st| st.last_probe_error.is_some());
        if let Some(st) = status {
            for window in &st.windows {
                let pct = window
                    .remaining
                    .map_or_else(|| "unknown".to_owned(), |pct| pct.to_string());
                let reset = window.resets_at.map_or_else(
                    || "reset unknown".to_owned(),
                    |ts| format!("resets {} UTC", ts.format("%Y-%m-%d %H:%M")),
                );
                let stale_tag = if stale { " (stale)" } else { "" };
                write_wrapped_prose(
                    writer,
                    "  ",
                    &format!(
                        "{} {}: {pct}{stale_tag} ({reset})",
                        window.bucket, window.window_name
                    ),
                    cols,
                )?;
            }
            for cooldown in &st.cooldowns {
                if cooldown.is_active(now) {
                    let rem = cooldown
                        .remaining(now)
                        .map_or_else(|| "0m".to_owned(), format_countdown);
                    write_wrapped_prose(
                        writer,
                        "  ",
                        &format!(
                            "cooldown {}: {rem} remaining (resets {} UTC)",
                            cooldown.bucket,
                            cooldown.resets_at.format("%Y-%m-%d %H:%M")
                        ),
                        cols,
                    )?;
                }
            }
            if let Some(budget) = &st.key_budget {
                write_wrapped_prose(writer, "  ", &budget.summary_line(stale), cols)?;
            }
            for metric in &st.metrics {
                let m_stale = stale || metric.request_quota_expired_at(now);
                write_wrapped_prose(writer, "  ", &metric.summary_line(m_stale), cols)?;
            }
            if let Some(failure) = &st.last_probe_error {
                let id = &account.id;
                let reason = failure
                    .message
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let next = if failure.is_authentication() {
                    format!("toly login {id}")
                } else {
                    format!("toly doctor, then toly probe {id}")
                };
                write_wrapped_prose(writer, "  ", &format!("{reason}. Next: {next}"), cols)?;
            }
        }
        Ok(())
    }

    fn write_redirected(&self, writer: &mut impl Write, now: DateTime<Utc>) -> io::Result<()> {
        let filtered: Vec<&AccountConfig> = self
            .accounts
            .iter()
            .filter(|account| {
                self.provider_filter
                    .is_none_or(|provider| account.provider == provider)
            })
            .collect();

        if filtered.is_empty() {
            if let Some(provider) = self.provider_filter {
                return writeln!(
                    writer,
                    "No accounts configured for {provider}. Add one with: toly add {provider}"
                );
            }
            return writeln!(
                writer,
                "No accounts configured. Import existing credentials with: toly import\nOr add an account with: toly add <provider> [id]"
            );
        }

        writeln!(
            writer,
            "{:<18} {:<10} {:<4} {:<18} {:<13} {:<28} {:<20} {:<8} LABEL",
            "ACCOUNT", "PROVIDER", "PRI", "STATE", "LOGIN", "QUOTA", "LAST PROBE (UTC)", "SESSIONS"
        )?;

        let default_bucket = ModelBucket::default_bucket();

        for account in filtered {
            let status = self.statuses.status_for(&account.id);
            let eval_bucket = self.bucket_filter.unwrap_or(&default_bucket);
            let state_text =
                AccountStatus::classify(account, status, eval_bucket, now).table_badge();
            let mut quota_text = render_quota(status, self.bucket_filter, now);
            if status.is_some_and(|st| st.last_probe_error.is_some()) && quota_text.contains('%') {
                quota_text.push_str(" (stale)");
            }

            let login = AccountStatus::login_label(status);
            let last_probe = status.and_then(|st| st.last_probed_at).map_or_else(
                || "never".to_owned(),
                |time| time.format("%Y-%m-%d %H:%M:%S").to_string(),
            );
            let sessions = status.map_or(0, |st| st.sessions.count());

            writeln!(
                writer,
                "{:<18} {:<10} {:<4} {:<18} {:<13} {:<28} {:<20} {sessions:<8} {}",
                account.id,
                account.provider,
                account.priority,
                state_text,
                login,
                quota_text,
                last_probe,
                account.label
            )?;
            let stale = status.is_some_and(|st| st.last_probe_error.is_some());
            if let Some(budget) = status.and_then(|st| st.key_budget.as_ref()) {
                writeln!(writer, "  {}: {}", account.id, budget.summary_line(stale))?;
            }
            if let Some(st) = status {
                for metric in &st.metrics {
                    let stale = stale || metric.request_quota_expired_at(now);
                    writeln!(writer, "  {}: {}", account.id, metric.summary_line(stale))?;
                }
            }
            if let Some(failure) = status.and_then(|st| st.last_probe_error.as_ref()) {
                let id = &account.id;
                let reason = failure
                    .message
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let action = if failure.is_authentication() {
                    format!("toly login {id}")
                } else {
                    format!("toly doctor, then toly probe {id}")
                };
                writeln!(writer, "  {id}: {reason}. Next: {action}")?;
            }
        }

        Ok(())
    }
}

fn render_quota(
    status: Option<&AccountStatus>,
    bucket_filter: Option<&ModelBucket>,
    now: DateTime<Utc>,
) -> String {
    let Some(st) = status else {
        return "unknown".to_owned();
    };

    if let Some(bucket) = bucket_filter {
        return st
            .lowest_remaining_percent(bucket, now)
            .map_or_else(|| "unknown".to_owned(), |pct| pct.to_string());
    }

    let mut buckets = BTreeSet::new();
    for window in st
        .windows
        .iter()
        .filter(|window| window.remaining.is_some())
    {
        buckets.insert(window.bucket.clone());
    }
    for cooldown in &st.cooldowns {
        if cooldown.is_active(now) {
            buckets.insert(cooldown.bucket.clone());
        }
    }

    if buckets.is_empty() {
        return "unknown".to_owned();
    }

    let parts: Vec<String> = buckets
        .iter()
        .map(|bucket| {
            let pct = st.quota_label(bucket, now);
            if let Some(cd) = st.active_cooldown(bucket, now) {
                let rem = cd
                    .remaining(now)
                    .map_or_else(|| "0m".to_owned(), format_countdown);
                format!("{bucket}:{pct}({rem})")
            } else {
                format!("{bucket}:{pct}")
            }
        })
        .collect();

    parts.join(" ")
}

fn concise_quota_left(
    status: Option<&AccountStatus>,
    bucket_filter: Option<&ModelBucket>,
    now: DateTime<Utc>,
) -> String {
    let Some(st) = status else {
        return "unknown".to_owned();
    };
    let stale = st.last_probe_error.is_some();
    if let Some(bucket) = bucket_filter {
        let base = st
            .lowest_remaining_percent(bucket, now)
            .map_or_else(|| "unknown".to_owned(), |pct| pct.to_string());
        return if stale && base.contains('%') {
            format!("{base} (stale)")
        } else {
            base
        };
    }
    let lowest = st
        .windows
        .iter()
        .filter_map(|w| {
            let pct = st.lowest_remaining_percent(&w.bucket, now)?;
            Some((w.bucket.as_str(), pct.value()))
        })
        .min_by_key(|(_, pct)| *pct);
    match lowest {
        Some((_, pct)) if stale => format!("{pct}% (stale)"),
        Some((_, pct)) => format!("{pct}%"),
        None => "unknown".to_owned(),
    }
}

fn concise_last_check(status: Option<&AccountStatus>, now: DateTime<Utc>) -> String {
    let Some(ts) = status.and_then(|st| st.last_probed_at) else {
        return "never".to_owned();
    };
    format_relative_age(ts, now)
}

fn wide_last_check(status: Option<&AccountStatus>, now: DateTime<Utc>) -> String {
    let Some(ts) = status.and_then(|st| st.last_probed_at) else {
        return "never".to_owned();
    };
    format!(
        "{} ({})",
        ts.format("%Y-%m-%d %H:%M"),
        format_relative_age(ts, now)
    )
}

fn format_relative_age(ts: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let secs = (now - ts).num_seconds();
    if secs < 0 {
        return ts.format("%Y-%m-%d %H:%M").to_string();
    }
    if secs < 60 {
        return "just now".to_owned();
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m ago");
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{hours}h ago");
    }
    let days = hours / 24;
    format!("{days}d ago")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;
    use toly_core::{CooldownEntry, QuotaWindow, RemainingPercent};

    /// Cooldown duration in minutes used to verify countdown formatting.
    const TEST_COOLDOWN_MINUTES: i64 = 125;

    /// Gemini remaining quota percentage fixture.
    const GEMINI_PCT: u8 = 43;

    #[test]
    fn renders_auth_failure_state() {
        let now = Utc::now();
        let account = AccountConfig::new(
            "claude-work".parse().expect("id"),
            ProviderKind::Claude,
            "Work".parse().expect("label"),
        );
        let mut status = AccountStatus::empty(account.id.clone());
        status.last_probed_at = Some(now);
        status.set_probe_failure(toly_core::ProbeFailure::authentication("not logged in"));

        let accounts = [account];
        let statuses = [status];
        let table = StatusTable::new(&accounts, &statuses, None, None);

        let mut buf = Vec::new();
        table
            .write_for_mode(&mut buf, now, OutputMode::Redirected)
            .expect("render table");
        let output = String::from_utf8(buf).expect("utf8");

        assert!(output.contains("AUTH"));
    }

    #[test]
    fn renders_ready_and_cooldown_rows() {
        let now = Utc::now();
        let ready = AccountConfig::new(
            "agy-pro".parse().expect("id"),
            ProviderKind::Agy,
            "Personal Pro".parse().expect("label"),
        );
        let cooling = AccountConfig::new(
            "agy-student".parse().expect("id"),
            ProviderKind::Agy,
            "Student".parse().expect("label"),
        );

        let mut cooling_status = AccountStatus::empty(cooling.id.clone());

        cooling_status.last_probed_at = Some(now);
        cooling_status.windows.push(QuotaWindow {
            window_name: "weekly".to_owned(),
            bucket: "gemini".parse().expect("bucket"),
            remaining: Some(RemainingPercent::try_from(GEMINI_PCT).expect("pct")),
            resets_at: None,
            remaining_hundredths: None,
        });
        cooling_status.set_cooldown(CooldownEntry {
            bucket: ModelBucket::default_bucket(),
            resets_at: now + TimeDelta::minutes(TEST_COOLDOWN_MINUTES),
            reason: "manual".to_owned(),
            ran_model: None,
        });

        let accounts = [ready, cooling];
        let statuses = [cooling_status];
        let table = StatusTable::new(&accounts, &statuses, None, None);

        let mut buf = Vec::new();
        table
            .write_for_mode(&mut buf, now, OutputMode::Redirected)
            .expect("render table");
        let output = String::from_utf8(buf).expect("utf8");

        assert!(output.contains("agy-pro"));
        assert!(output.contains("READY"));
        assert!(output.contains("agy-student"));
        assert!(output.contains("COOLDOWN (2h05m)"));
        assert!(output.contains("gemini:43%"));
    }

    #[test]
    fn literal_before_after_terminal_and_redirected_fixtures() {
        let now = DateTime::parse_from_rfc3339("2026-04-01T12:00:00Z")
            .expect("timestamp")
            .with_timezone(&Utc);
        let mut codex = AccountConfig::new(
            "codex-work".parse().expect("id"),
            ProviderKind::Codex,
            "Work team account".parse().expect("label"),
        );
        codex.priority = toly_core::Priority::new(10);
        let claude = AccountConfig::new(
            "claude-spare".parse().expect("id"),
            ProviderKind::Claude,
            "Spare".parse().expect("label"),
        );

        let mut codex_status = AccountStatus::empty(codex.id.clone());
        codex_status.last_probed_at = Some(now - TimeDelta::minutes(15));
        codex_status.windows.push(QuotaWindow {
            window_name: "session".to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: Some(RemainingPercent::try_from(72).expect("pct")),
            resets_at: Some(now + TimeDelta::minutes(90)),
            remaining_hundredths: None,
        });
        codex_status.windows.push(QuotaWindow {
            window_name: "weekly".to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: Some(RemainingPercent::try_from(41).expect("pct")),
            resets_at: Some(now + TimeDelta::hours(24)),
            remaining_hundredths: None,
        });

        let accounts = [codex, claude];
        let statuses = [codex_status];
        let table = StatusTable::new(&accounts, &statuses, None, None);

        let mut redirected = Vec::new();
        table
            .write_for_mode(&mut redirected, now, OutputMode::Redirected)
            .expect("redirected");
        let redirected = String::from_utf8(redirected).expect("utf8");
        assert_eq!(
            redirected,
            concat!(
                "ACCOUNT            PROVIDER   PRI  STATE              LOGIN         QUOTA                        LAST PROBE (UTC)     SESSIONS LABEL\n",
                "codex-work         codex      10   READY              ok            default:~41%                 2026-04-01 11:45:00  0        Work team account\n",
                "claude-spare       claude     50   READY              unverified    unknown                      never                0        Spare\n",
            )
        );

        for width in [80_u16, 120, 200] {
            let mut out = Vec::new();
            table
                .write_for_mode(
                    &mut out,
                    now,
                    OutputMode::Terminal {
                        width,
                        no_color: true,
                    },
                )
                .expect("tty render");
            let rendered = String::from_utf8(out).expect("utf8");
            assert!(!rendered.contains('\x1b'), "width={width}: {rendered}");
            assert!(rendered.contains("ACCOUNT"), "{rendered}");
            assert!(rendered.contains("LAST CHECK"), "{rendered}");
            assert!(rendered.contains("Work team account"), "{rendered}");
            assert!(rendered.contains("41%"), "{rendered}");
            assert!(rendered.contains("15m ago"), "{rendered}");
            assert!(rendered.contains("unknown"), "{rendered}");
            assert!(
                !rendered.contains("claude-spare claude READY 0%"),
                "{rendered}"
            );
            if width >= WIDE_TTY_WIDTH {
                assert!(rendered.contains("QUOTA LEFT"), "{rendered}");
                assert!(rendered.contains("SESSIONS"), "{rendered}");
                assert!(rendered.contains("LAST CHECK (UTC)"), "{rendered}");
                assert!(
                    rendered.contains("default session: 72% (resets 2026-04-01 13:30 UTC)"),
                    "{rendered}"
                );
            } else {
                assert!(rendered.contains("QUOTA LEFT"), "{rendered}");
                assert!(rendered.contains("priority 10"), "{rendered}");
                assert!(
                    rendered.contains("resets 2026-04-01 13:30 UTC"),
                    "{rendered}"
                );
            }
        }
    }

    #[test]
    fn prose_wraps_at_72_cells() {
        let mut out = Vec::new();
        write_wrapped_prose(
            &mut out,
            "Why: ",
            "highest-ranked available account across a long explanation that must wrap cleanly without exceeding seventy-two display cells on wide terminals",
            200,
        )
        .expect("wrap");
        let rendered = String::from_utf8(out).expect("utf8");
        assert!(rendered.lines().count() >= 2, "{rendered}");
        for line in rendered.lines() {
            assert!(line.chars().count() <= 77, "line too long: {line}");
        }
    }
}
