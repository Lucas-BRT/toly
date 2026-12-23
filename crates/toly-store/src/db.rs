//! SQLite storage for local telemetry (`telemetry.db`, beside where `telemetry.json` was).
//!
//! Two tables: `store_rows` holds the [`TelemetryStore`] one entity per row (a session, a
//! model, a checkpoint, ...) so a save writes only what changed, and `ledger` holds the
//! append-only history, where each turn can exist once. `PRAGMA user_version` records the
//! schema: a toly that finds a newer one still reads but never writes, so an old build left
//! running can't drop what a newer one recorded.

use crate::error::StoreError;
use crate::ledger::{LedgerEntry, TELEMETRY_LEDGER_DIR_NAME};
use crate::telemetry::TelemetryStore;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// File name of the telemetry database, beside the configured `telemetry.json` path.
pub const TELEMETRY_DB_FILE_NAME: &str = "telemetry.db";

/// Schema this build reads and writes.
const SCHEMA_VERSION: i32 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS store_rows (
    section TEXT NOT NULL,
    key     TEXT NOT NULL,
    json    TEXT NOT NULL,
    PRIMARY KEY (section, key)
);
CREATE TABLE IF NOT EXISTS ledger (
    id      INTEGER PRIMARY KEY,
    kind    TEXT NOT NULL,
    at      TEXT NOT NULL,
    account TEXT,
    session TEXT,
    turn    INTEGER,
    json    TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS ledger_one_turn ON ledger (account, session, turn) WHERE kind = 'turn';
CREATE INDEX IF NOT EXISTS ledger_at ON ledger (at);
";

/// Store sections, one row per map entry; lists are one row each under [`LISTS`].
const SESSIONS: &str = "session";
const MODELS: &str = "model";
const CHECKPOINTS: &str = "checkpoint";
const OVERHEADS: &str = "overhead";
const LISTS: &str = "list";
const COMPACTION_EVENTS: &str = "compaction_events";
const QUOTA_BURN_SAMPLES: &str = "quota_burn_samples";
const META: &str = "meta";
const UPLOADED_THROUGH: &str = "uploaded_through";

/// The database path for a configured `telemetry.json` path.
#[must_use]
pub fn db_path(telemetry_file: &Path) -> PathBuf {
    telemetry_file.with_file_name(TELEMETRY_DB_FILE_NAME)
}

fn sql_error(path: &Path) -> impl Fn(rusqlite::Error) -> StoreError + '_ {
    move |source| StoreError::Sqlite {
        path: path.to_path_buf(),
        source,
    }
}

/// Opens (creating and migrating when needed) the database for `telemetry_file`.
pub(crate) fn open(telemetry_file: &Path) -> Result<Db, StoreError> {
    let path = db_path(telemetry_file);
    let err = sql_error(&path);
    if let Some(parent) = path.parent() {
        crate::atomic::create_private_dir_all(parent).map_err(|source| StoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    create_private_file(&path)?;
    let mut conn = Connection::open(&path).map_err(&err)?;
    conn.busy_timeout(Duration::from_secs(15)).map_err(&err)?;
    set_wal(&conn).map_err(&err)?;
    let version: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(&err)?;
    if version == 0 {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(&err)?;
        // Another process may have migrated while this one waited for the lock.
        let again: i32 = tx
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(&err)?;
        if again == 0 {
            tx.execute_batch(SCHEMA).map_err(&err)?;
            import_legacy(&tx, telemetry_file, &path)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(&err)?;
        }
        tx.commit().map_err(&err)?;
    }
    let version = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(&err)?;
    drop(err);
    Ok(Db {
        conn,
        path,
        version,
    })
}

/// Switching to WAL can fail with BUSY at once, without waiting on the busy timeout,
/// while another connection opens the same new file; so it is retried here.
fn set_wal(conn: &Connection) -> rusqlite::Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        match conn.pragma_update(None, "journal_mode", "WAL") {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> Result<(), StoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    // SQLite gives its -wal and -shm files the database file's mode.
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .map(drop)
        .map_err(|source| StoreError::Io {
            path: path.to_path_buf(),
            source,
        })
}

#[cfg(not(unix))]
fn create_private_file(_path: &Path) -> Result<(), StoreError> {
    Ok(())
}

pub(crate) struct Db {
    conn: Connection,
    path: PathBuf,
    version: i32,
}

/// The store as read, with each row's JSON kept so a save can skip unchanged rows.
pub(crate) type Snapshot = BTreeMap<(String, String), String>;

impl Db {
    pub(crate) fn load(&self) -> Result<(TelemetryStore, Snapshot), StoreError> {
        read_store(&self.conn, &self.path)
    }

    /// Loads, applies `mutate` and saves in one write transaction.
    pub(crate) fn update<T>(
        &mut self,
        mutate: impl FnOnce(&mut TelemetryStore) -> T,
    ) -> Result<(TelemetryStore, T), StoreError> {
        if self.version > SCHEMA_VERSION {
            return Err(StoreError::NewerTelemetrySchema {
                path: self.path.clone(),
                found: self.version,
                supported: SCHEMA_VERSION,
            });
        }
        let err = sql_error(&self.path);
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(&err)?;
        let (mut store, before) = read_store(&tx, &self.path)?;
        let out = mutate(&mut store);
        let pending = std::mem::take(&mut store.pending_ledger_entries);
        insert_ledger(&tx, &self.path, &pending)?;
        write_store(&tx, &self.path, &store, &before)?;
        tx.commit().map_err(&err)?;
        Ok((store, out))
    }

    pub(crate) fn append_ledger(&mut self, entries: &[LedgerEntry]) -> Result<(), StoreError> {
        let err = sql_error(&self.path);
        let tx = self.conn.transaction().map_err(&err)?;
        insert_ledger(&tx, &self.path, entries)?;
        tx.commit().map_err(&err)
    }

    /// Ledger entries in insertion order, optionally only those whose time starts with `prefix`.
    pub(crate) fn read_ledger(&self, prefix: Option<&str>) -> Result<Vec<LedgerEntry>, StoreError> {
        let err = sql_error(&self.path);
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM ledger WHERE at LIKE ?1 ORDER BY id")
            .map_err(&err)?;
        let pattern = format!("{}%", prefix.unwrap_or(""));
        let rows = stmt
            .query_map([pattern], |row| row.get::<_, String>(0))
            .map_err(&err)?;
        let mut out = Vec::new();
        for json in rows {
            // A row this build can't read (a newer kind) is skipped, not fatal.
            if let Ok(entry) = serde_json::from_str(&json.map_err(&err)?) {
                out.push(entry);
            }
        }
        Ok(out)
    }
}

fn read_store(conn: &Connection, path: &Path) -> Result<(TelemetryStore, Snapshot), StoreError> {
    let err = sql_error(path);
    let mut stmt = conn
        .prepare("SELECT section, key, json FROM store_rows")
        .map_err(&err)?;
    let rows = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(&err)?;
    let mut store = TelemetryStore::default();
    let mut snapshot = Snapshot::new();
    for row in rows {
        let (section, key, json): (String, String, String) = row.map_err(&err)?;
        fill(&mut store, &section, &key, &json);
        snapshot.insert((section, key), json);
    }
    Ok((store, snapshot))
}

/// Puts one row into `store`; a row this build can't read is left out.
fn fill(store: &mut TelemetryStore, section: &str, key: &str, json: &str) {
    fn parse<T: DeserializeOwned>(json: &str) -> Option<T> {
        serde_json::from_str(json).ok()
    }
    match section {
        SESSIONS => {
            if let Some(v) = parse(json) {
                store.sessions.insert(key.to_owned(), v);
            }
        }
        MODELS => {
            if let Some(v) = parse(json) {
                store.models.insert(key.to_owned(), v);
            }
        }
        CHECKPOINTS => {
            if let Some(v) = parse(json) {
                store.quota_checkpoints.insert(key.to_owned(), v);
            }
        }
        OVERHEADS => {
            if let (Ok(account), Some(v)) = (key.parse(), parse(json)) {
                store.account_overheads.insert(account, v);
            }
        }
        LISTS if key == COMPACTION_EVENTS => {
            store.compaction_events = parse(json).unwrap_or_default();
        }
        LISTS if key == QUOTA_BURN_SAMPLES => {
            store.quota_burn_samples = parse(json).unwrap_or_default();
        }
        META if key == UPLOADED_THROUGH => {
            store.uploaded_through = parse(json);
        }
        _ => {}
    }
}

fn rows_of(store: &TelemetryStore) -> Result<Snapshot, StoreError> {
    fn put<T: Serialize>(
        rows: &mut Snapshot,
        section: &str,
        key: &str,
        value: &T,
    ) -> Result<(), StoreError> {
        rows.insert(
            (section.to_owned(), key.to_owned()),
            serde_json::to_string(value)?,
        );
        Ok(())
    }
    let mut rows = Snapshot::new();
    for (key, value) in &store.sessions {
        put(&mut rows, SESSIONS, key, value)?;
    }
    for (key, value) in &store.models {
        put(&mut rows, MODELS, key, value)?;
    }
    for (key, value) in &store.quota_checkpoints {
        put(&mut rows, CHECKPOINTS, key, value)?;
    }
    for (account, value) in &store.account_overheads {
        put(&mut rows, OVERHEADS, account.as_str(), value)?;
    }
    put(
        &mut rows,
        LISTS,
        COMPACTION_EVENTS,
        &store.compaction_events,
    )?;
    put(
        &mut rows,
        LISTS,
        QUOTA_BURN_SAMPLES,
        &store.quota_burn_samples,
    )?;
    if let Some(id) = &store.uploaded_through {
        put(&mut rows, META, UPLOADED_THROUGH, id)?;
    }
    Ok(rows)
}

fn write_store(
    tx: &Transaction<'_>,
    path: &Path,
    store: &TelemetryStore,
    before: &Snapshot,
) -> Result<(), StoreError> {
    let err = sql_error(path);
    let after = rows_of(store)?;
    for ((section, key), json) in &after {
        if before.get(&(section.clone(), key.clone())) != Some(json) {
            tx.execute(
                "INSERT INTO store_rows (section, key, json) VALUES (?1, ?2, ?3)
                 ON CONFLICT (section, key) DO UPDATE SET json = excluded.json",
                params![section, key, json],
            )
            .map_err(&err)?;
        }
    }
    for (section, key) in before.keys() {
        if !after.contains_key(&(section.clone(), key.clone())) {
            tx.execute(
                "DELETE FROM store_rows WHERE section = ?1 AND key = ?2",
                params![section, key],
            )
            .map_err(&err)?;
        }
    }
    Ok(())
}

fn insert_ledger(
    tx: &Transaction<'_>,
    path: &Path,
    entries: &[LedgerEntry],
) -> Result<(), StoreError> {
    let err = sql_error(path);
    let mut stmt = tx
        .prepare_cached(
            "INSERT OR IGNORE INTO ledger (kind, at, account, session, turn, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .map_err(&err)?;
    for entry in entries {
        let (kind, account, session, turn) = match entry {
            LedgerEntry::Turn(t) => (
                "turn",
                Some(t.account_id.as_str()),
                Some(t.session_id.as_str()),
                i64::try_from(t.turn).ok(),
            ),
            LedgerEntry::SessionSnapshot { .. } => ("session-snapshot", None, None, None),
            LedgerEntry::QuotaBurn(_) => ("quota-burn", None, None, None),
            LedgerEntry::CompactionEvent { .. } => ("compaction-event", None, None, None),
            LedgerEntry::OverheadSnapshot { .. } => ("overhead-snapshot", None, None, None),
        };
        stmt.execute(params![
            kind,
            entry.timestamp().to_rfc3339(),
            account,
            session,
            turn,
            serde_json::to_string(entry)?,
        ])
        .map_err(&err)?;
    }
    Ok(())
}

/// First open: brings in `telemetry.json` and the monthly `telemetry-ledger/*.jsonl` files.
/// Both are left in place (an older toly still running keeps using them).
fn import_legacy(
    tx: &Transaction<'_>,
    telemetry_file: &Path,
    path: &Path,
) -> Result<(), StoreError> {
    let legacy: TelemetryStore = fs::read(telemetry_file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    write_store(tx, path, &legacy, &Snapshot::new())?;

    let dir = telemetry_file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(TELEMETRY_LEDGER_DIR_NAME);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jsonl"))
                .collect()
        },
    );
    files.sort();
    let mut entries: Vec<LedgerEntry> = files
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok())
        .flat_map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str(line.trim()).ok())
                .collect::<Vec<_>>()
        })
        .collect();
    entries.extend(legacy.pending_ledger_entries);
    fix_claude_windows(&mut entries);
    insert_ledger(tx, path, &entries)
}

/// Turns recorded before the parser kept a session's 1M window across compactions.
fn fix_claude_windows(entries: &mut [LedgerEntry]) {
    const STANDARD: u64 = 200_000;
    const EXTENDED: u64 = 1_000_000;
    let extended: std::collections::BTreeSet<(String, String)> = entries
        .iter()
        .filter_map(|entry| match entry {
            LedgerEntry::Turn(t)
                if t.provider == toly_core::ProviderKind::Claude
                    && (t.context_window == Some(EXTENDED)
                        || t.context_tokens.is_some_and(|c| c > STANDARD)) =>
            {
                Some((t.account_id.as_str().to_owned(), t.session_id.clone()))
            }
            _ => None,
        })
        .collect();
    for entry in entries {
        if let LedgerEntry::Turn(t) = entry
            && t.context_window == Some(STANDARD)
            && extended.contains(&(t.account_id.as_str().to_owned(), t.session_id.clone()))
        {
            t.context_window = Some(EXTENDED);
        }
    }
}
