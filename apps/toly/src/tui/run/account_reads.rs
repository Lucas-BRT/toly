//! Generation-keyed background account discovery jobs for Welcome, Import, Add preview, and Remove.

use crate::ops::account::NewAccount;
use crate::ops::import::ImportCandidate;
use crate::tui::accounts::{AccountsState, AddPreview, FolderSize};
use crate::tui::run::host::Host;
use crate::tui::run::screen::Screen;
use crate::tui::welcome::WelcomeState;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use toly_core::{AccountId, ProviderKind};

struct ImportJob {
    generation: u64,
    cancelled: Arc<AtomicBool>,
    rx: Receiver<Vec<ImportCandidate>>,
}

struct ProfileSizeJob {
    generation: u64,
    account: AccountId,
    cancelled: Arc<AtomicBool>,
    rx: Receiver<Option<FolderSize>>,
}

struct AddPreviewJob {
    generation: u64,
    provider: ProviderKind,
    asked_id: Option<AccountId>,
    cancelled: Arc<AtomicBool>,
    rx: Receiver<AddPreview>,
}

#[derive(Debug, Clone)]
struct SettledAddPreview {
    provider: ProviderKind,
    asked_id: Option<AccountId>,
    preview: AddPreview,
}

/// Tracks in-flight read-only account discovery jobs and drops stale or cancelled results.
#[derive(Default)]
pub(in crate::tui::run) struct AccountReads {
    welcome_import_gen: u64,
    welcome_import_job: Option<ImportJob>,
    accounts_import_gen: u64,
    accounts_import_job: Option<ImportJob>,
    profile_size_gen: u64,
    profile_size_job: Option<ProfileSizeJob>,
    add_preview_gen: u64,
    add_preview_target: Option<(ProviderKind, Option<AccountId>)>,
    add_preview_settled: Option<SettledAddPreview>,
    add_preview_job: Option<AddPreviewJob>,
}

impl Drop for AccountReads {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl AccountReads {
    /// Whether any account discovery job is still running.
    pub(in crate::tui::run) fn has_pending(&self) -> bool {
        self.welcome_import_job.is_some()
            || self.accounts_import_job.is_some()
            || self.profile_size_job.is_some()
            || self.add_preview_job.is_some()
    }

    /// Starts (or supersedes) the first-run Welcome import scan off the input thread.
    pub(in crate::tui::run) fn start_welcome_import(&mut self, host: &impl Host) {
        self.cancel_welcome_import();
        self.welcome_import_gen = self.welcome_import_gen.wrapping_add(1);
        let generation = self.welcome_import_gen;
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let job = host.import_candidates_job();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let candidates = job();
            if !worker_cancelled.load(Ordering::Relaxed) {
                let _ = tx.send(candidates);
            }
        });
        self.welcome_import_job = Some(ImportJob {
            generation,
            cancelled,
            rx,
        });
    }

    /// Cancels any pending Welcome import scan and invalidates its generation.
    pub(in crate::tui::run) fn cancel_welcome_import(&mut self) {
        self.welcome_import_gen = self.welcome_import_gen.wrapping_add(1);
        if let Some(job) = self.welcome_import_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Starts (or supersedes) the manual Accounts import scan off the input thread.
    pub(in crate::tui::run) fn start_accounts_import(&mut self, host: &impl Host) {
        self.cancel_accounts_import();
        self.accounts_import_gen = self.accounts_import_gen.wrapping_add(1);
        let generation = self.accounts_import_gen;
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let job = host.import_candidates_job();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let candidates = job();
            if !worker_cancelled.load(Ordering::Relaxed) {
                let _ = tx.send(candidates);
            }
        });
        self.accounts_import_job = Some(ImportJob {
            generation,
            cancelled,
            rx,
        });
    }

    /// Cancels any pending manual Accounts import scan.
    pub(in crate::tui::run) fn cancel_accounts_import(&mut self) {
        self.accounts_import_gen = self.accounts_import_gen.wrapping_add(1);
        if let Some(job) = self.accounts_import_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Starts (or supersedes) an async profile directory size walk for `account`.
    pub(in crate::tui::run) fn start_profile_size(&mut self, host: &impl Host, account: AccountId) {
        self.cancel_profile_size();
        self.profile_size_gen = self.profile_size_gen.wrapping_add(1);
        let generation = self.profile_size_gen;
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let job = host.profile_size_job(&account);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let size = job();
            if !worker_cancelled.load(Ordering::Relaxed) {
                let _ = tx.send(size);
            }
        });
        self.profile_size_job = Some(ProfileSizeJob {
            generation,
            account,
            cancelled,
            rx,
        });
    }

    /// Cancels any pending profile size walk.
    pub(in crate::tui::run) fn cancel_profile_size(&mut self) {
        self.profile_size_gen = self.profile_size_gen.wrapping_add(1);
        if let Some(job) = self.profile_size_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Starts (or supersedes) an async saved-login preview for `(provider, id)`.
    pub(in crate::tui::run) fn start_add_preview(
        &mut self,
        host: &impl Host,
        provider: ProviderKind,
        id: Option<AccountId>,
    ) {
        self.cancel_add_preview();
        self.add_preview_gen = self.add_preview_gen.wrapping_add(1);
        let generation = self.add_preview_gen;
        self.add_preview_target = Some((provider, id.clone()));
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let job = host.add_preview_job(provider, id.as_ref());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let preview = job();
            if !worker_cancelled.load(Ordering::Relaxed) {
                let _ = tx.send(preview);
            }
        });
        self.add_preview_job = Some(AddPreviewJob {
            generation,
            provider,
            asked_id: id,
            cancelled,
            rx,
        });
    }

    /// Cancels any pending Add preview and forgets its settled authorization.
    pub(in crate::tui::run) fn cancel_add_preview(&mut self) {
        self.add_preview_gen = self.add_preview_gen.wrapping_add(1);
        self.add_preview_target = None;
        self.add_preview_settled = None;
        if let Some(job) = self.add_preview_job.take() {
            job.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Cancels every pending background discovery job (for example on dashboard exit).
    pub(in crate::tui::run) fn cancel_all(&mut self) {
        self.cancel_welcome_import();
        self.cancel_accounts_import();
        self.cancel_profile_size();
        self.cancel_add_preview();
    }

    /// Ensures a stale or pending preview cannot authorize `replace_login` on a different target.
    pub(in crate::tui::run) fn can_dispatch_add(
        &self,
        account: &NewAccount,
    ) -> Result<(), &'static str> {
        if !account.replace_login {
            return Ok(());
        }
        let Some(settled) = &self.add_preview_settled else {
            return Err(
                "Checking saved login for this account; wait for preview before replacing.",
            );
        };
        if settled.provider != account.provider
            || settled.asked_id != account.id
            || !settled.preview.saved_login
        {
            return Err(
                "Saved-login preview does not match this account; wait for the current preview.",
            );
        }
        Ok(())
    }

    /// Polls all in-flight discovery jobs, dropping stale results and applying current ones.
    pub(in crate::tui::run) fn poll(
        &mut self,
        screen: Screen,
        welcome: &mut WelcomeState,
        accounts: &mut AccountsState,
    ) {
        if screen == Screen::Welcome {
            self.poll_welcome_import(welcome);
        } else {
            self.cancel_welcome_import();
        }
        if screen == Screen::Accounts {
            self.poll_accounts_import(accounts);
            self.poll_profile_size(accounts);
            self.poll_add_preview(accounts);
        } else {
            self.cancel_accounts_import();
            self.cancel_profile_size();
            self.cancel_add_preview();
        }
    }

    fn poll_welcome_import(&mut self, welcome: &mut WelcomeState) {
        let Some(job) = &self.welcome_import_job else {
            return;
        };
        let generation = job.generation;
        match job.rx.try_recv() {
            Ok(candidates) => {
                self.welcome_import_job = None;
                if generation == self.welcome_import_gen {
                    welcome.found(candidates);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.welcome_import_job = None;
                welcome.scan_failed();
            }
        }
    }

    fn poll_accounts_import(&mut self, accounts: &mut AccountsState) {
        let Some(job) = &self.accounts_import_job else {
            return;
        };
        let generation = job.generation;
        match job.rx.try_recv() {
            Ok(candidates) => {
                self.accounts_import_job = None;
                if generation == self.accounts_import_gen {
                    accounts.set_import_candidates(candidates);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.accounts_import_job = None;
            }
        }
    }

    fn poll_profile_size(&mut self, accounts: &mut AccountsState) {
        let Some(job) = &self.profile_size_job else {
            return;
        };
        let generation = job.generation;
        match job.rx.try_recv() {
            Ok(size) => {
                let finished = self.profile_size_job.take().expect("checked");
                if generation == self.profile_size_gen
                    && let Some(size) = size
                {
                    accounts.set_profile_size(&finished.account, size);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.profile_size_job = None;
            }
        }
    }

    fn poll_add_preview(&mut self, accounts: &mut AccountsState) {
        let Some(job) = &self.add_preview_job else {
            return;
        };
        let generation = job.generation;
        match job.rx.try_recv() {
            Ok(preview) => {
                let finished = self.add_preview_job.take().expect("checked");
                if generation == self.add_preview_gen
                    && self.add_preview_target.as_ref()
                        == Some(&(finished.provider, finished.asked_id.clone()))
                {
                    self.add_preview_settled = Some(SettledAddPreview {
                        provider: finished.provider,
                        asked_id: finished.asked_id,
                        preview: preview.clone(),
                    });
                    accounts.set_add_preview(preview);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.add_preview_job = None;
            }
        }
    }
}
