//! Quota measurement before handing the terminal to a child.

use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    widgets::{Clear, Paragraph},
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use toly_core::AccountId;

pub(super) type MeasuredResult = (
    crate::run::routing::measured::MeasuredQuery,
    crate::run::routing::measured::MeasuredReadings,
    crate::run::decision::RunPlan,
);

impl super::Interface {
    pub(super) fn launch_checked(
        &mut self,
        guard: &mut crate::tui::terminal::TerminalGuard,
        host: &mut impl super::Host,
        feed: &mut super::Feed<'_>,
        state: &mut toly_store::RuntimeState,
        mut handoff: crate::tui::launch::flow::Handoff,
    ) -> anyhow::Result<()> {
        if handoff.account.is_none() {
            return self.launch(guard, host, feed, state, handoff);
        }
        let request = handoff.request.clone();
        let look = crate::tui::launch::flow::Look {
            theme: self.theme,
            mascot: self.mascot,
        };
        let (end, changed) =
            crate::tui::launch::flow::run_checked_session(guard, look, host, handoff.clone())?;
        feed.reload(state);
        if let Some(account) = changed {
            handoff.account = Some(account);
            self.recheck_reason = host
                .plan(&handoff.request, state)
                .ok()
                .map(|plan| plan.decision.selection.reason.to_string());
            self.recheck = Some(handoff);
            return Ok(());
        }
        if let Some(account) = end.record.account() {
            feed.probe(host, Some(account), state);
        }
        self.status.clear();
        self.ended = Some(super::Ended {
            end,
            request,
            choice: crate::tui::launch::SummaryState::default(),
        });
        self.screen = super::Screen::Summary;
        Ok(())
    }
    pub(super) fn displayed_decision(
        &self,
        shown: super::Shown<'_>,
        elapsed: std::time::Duration,
    ) -> Option<(crate::run::routing::RunRequest, AccountId)> {
        match self.screen {
            super::Screen::Home => Some((
                shown.model.displayed_target()?.request(false),
                shown.model.displayed_account()?.clone(),
            )),
            super::Screen::Options => {
                let preview = shown.preview?;
                Some((
                    preview.request.as_ref().ok()?.clone(),
                    preview
                        .plan
                        .as_ref()
                        .ok()?
                        .decision
                        .selection
                        .account
                        .id
                        .clone(),
                ))
            }
            super::Screen::Summary => {
                let ended = self.ended.as_ref()?;
                let (_, account) =
                    super::keys::launch::summary(self, ended, shown, elapsed).next_run?;
                Some((ended.request.clone(), account))
            }
            _ => None,
        }
    }

    pub(super) fn receive_preflight(&mut self) {
        let Some((_, job)) = &mut self.preflight else {
            return;
        };
        let Some(result) = job.poll() else {
            return;
        };
        let (mut handoff, _) = self.preflight.take().expect("preflight exists");
        match result {
            Ok((query, readings, plan)) => {
                self.recheck_reason = Some(plan.decision.selection.reason.to_string());
                handoff.account = Some(plan.decision.selection.account.id);
                self.measured_ready = Some((handoff, query, readings));
            }
            Err(error) => self.status = format!("Quota check failed: {error}"),
        }
    }

    pub(super) fn preflight_key(
        &mut self,
        code: crossterm::event::KeyCode,
        modifiers: crossterm::event::KeyModifiers,
        guard: &mut crate::tui::terminal::TerminalGuard,
        host: &mut impl super::Host,
        feed: &mut super::Feed<'_>,
        state: &mut toly_store::RuntimeState,
    ) -> anyhow::Result<Option<bool>> {
        use crossterm::event::KeyCode;
        if self.preflight.is_none() && self.measured_ready.is_none() && self.recheck.is_none() {
            return Ok(None);
        }
        if code == KeyCode::Esc {
            if let Some((_, mut job)) = self.preflight.take() {
                job.cancel();
            }
            self.measured_ready = None;
            self.recheck = None;
            self.status.clear();
        } else if code == KeyCode::Enter
            && let Some(handoff) = self.recheck.take()
        {
            let current = crate::tui::launch::flow::Handoff::planned(
                host,
                state,
                handoff.asked.clone(),
                handoff.request.clone(),
            );
            if current.account.is_none() {
                "No launch target is currently available".clone_into(&mut self.status);
            } else if current.account == handoff.account {
                self.launch_checked(guard, host, feed, state, handoff)?;
            } else {
                self.recheck_reason = host
                    .plan(&current.request, state)
                    .ok()
                    .map(|plan| plan.decision.selection.reason.to_string());
                self.recheck = Some(current);
            }
        } else if code == KeyCode::Enter
            && let Some((handoff, query, readings)) = self.measured_ready.take()
        {
            let request = handoff.request.clone();
            let look = crate::tui::launch::flow::Look {
                theme: self.theme,
                mascot: self.mascot,
            };
            let (end, changed) = crate::tui::launch::flow::run_measured_session(
                guard,
                look,
                host,
                handoff.clone(),
                query,
                readings,
            )?;
            feed.reload(state);
            if let Some(account) = changed {
                let mut handoff = handoff;
                handoff.account = Some(account);
                if let Some(job) = host.measured_job(&request, state) {
                    self.preflight = Some((handoff, Preflight::start(job)));
                }
                return Ok(Some(false));
            }
            if let Some(account) = end.record.account() {
                feed.probe(host, Some(account), state);
            }
            self.status.clear();
            self.ended = Some(super::Ended {
                end,
                request,
                choice: crate::tui::launch::SummaryState::default(),
            });
            self.screen = super::Screen::Summary;
        } else if super::is_quit(code, modifiers) {
            return Ok(Some(true));
        }
        Ok(Some(false))
    }

    pub(super) fn render_preflight(&self, frame: &mut Frame<'_>) -> bool {
        if let Some((handoff, job)) = &self.preflight {
            render(
                frame,
                &handoff.asked,
                handoff.account.as_ref(),
                &job.completed,
                false,
                None,
            );
            true
        } else if let Some((handoff, _, readings)) = &self.measured_ready {
            render(
                frame,
                &handoff.asked,
                handoff.account.as_ref(),
                readings.probed_accounts(),
                true,
                self.recheck_reason.as_deref(),
            );
            true
        } else if let Some(handoff) = &self.recheck {
            render(
                frame,
                &handoff.asked,
                handoff.account.as_ref(),
                &[],
                true,
                self.recheck_reason.as_deref(),
            );
            true
        } else {
            false
        }
    }
}

enum Event<T> {
    Progress(AccountId),
    Finished(Result<T, String>),
}

/// One cancellable measurement; completion is consumed at most once.
pub(super) struct Preflight<T> {
    cancel: Arc<AtomicBool>,
    receiver: Option<Receiver<Event<T>>>,
    pub(super) completed: Vec<AccountId>,
}

impl<T> Drop for Preflight<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl<T: Send + 'static> Preflight<T> {
    pub(super) fn start(
        work: impl FnOnce(Arc<AtomicBool>, Box<dyn Fn(AccountId) + Send>) -> Result<T, String>
        + Send
        + 'static,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let progress_sender = sender.clone();
        std::thread::spawn(move || {
            let progress = Box::new(move |id| {
                let _ = progress_sender.send(Event::Progress(id));
            });
            let result = work(worker_cancel, progress);
            let _ = sender.send(Event::Finished(result));
        });
        Self {
            cancel,
            receiver: Some(receiver),
            completed: Vec::new(),
        }
    }

    pub(super) fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.receiver = None;
    }

    pub(super) fn poll(&mut self) -> Option<Result<T, String>> {
        let receiver = self.receiver.as_ref()?;
        loop {
            match receiver.try_recv() {
                Ok(Event::Progress(id)) => self.completed.push(id),
                Ok(Event::Finished(result)) => {
                    self.receiver = None;
                    return Some(result);
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.receiver = None;
                    return Some(Err("Quota check ended unexpectedly".to_owned()));
                }
            }
        }
    }
}

pub(super) fn render(
    frame: &mut Frame<'_>,
    asked: &str,
    owner: Option<&AccountId>,
    completed: &[AccountId],
    ready: bool,
    reason: Option<&str>,
) {
    let area = frame.area();
    frame.render_widget(Clear, area);
    let [body, footer] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
    let mut lines = if ready {
        vec![
            format!(
                "Run {asked} on {}",
                owner.map_or("unknown".to_owned(), ToString::to_string)
            ),
            "Review this selection before launching.".to_owned(),
        ]
    } else {
        vec!["Checking quota".to_owned()]
    };
    if let Some(reason) = reason {
        lines.push(format!("Why: {reason}"));
    }
    lines.extend(completed.iter().map(|id| format!("✓ {id}")));
    frame.render_widget(Paragraph::new(lines.join("\n")), body);
    frame.render_widget(
        Paragraph::new(if ready {
            "Enter Run    Esc Back"
        } else {
            "Esc Back"
        }),
        footer,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn stalled_measured_probe_accepts_back() {
        let (release, blocked) = mpsc::channel();
        let mut job = Preflight::start(move |_, _| {
            blocked.recv().expect("release worker");
            Ok::<_, String>(42)
        });
        let start = Instant::now();
        job.cancel();
        assert!(start.elapsed() < Duration::from_millis(100));
        release.send(()).expect("worker alive");
        assert!(job.poll().is_none());
    }

    #[test]
    fn late_and_duplicate_preflight_never_spawn() {
        let (release, blocked) = mpsc::channel();
        let mut job = Preflight::start(move |_, _| {
            blocked.recv().expect("release worker");
            Ok::<_, String>(42)
        });
        job.cancel();
        release.send(()).expect("worker alive");
        std::thread::sleep(Duration::from_millis(10));
        assert!(job.poll().is_none());
        assert!(job.poll().is_none());

        let mut completed = Preflight::start(|_, _| Ok::<_, String>(7));
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if let Some(result) = completed.poll() {
                assert_eq!(result.expect("completed"), 7);
                break;
            }
            assert!(Instant::now() < deadline, "worker did not finish");
            std::thread::yield_now();
        }
        assert!(
            completed.poll().is_none(),
            "completion must be consumed once"
        );
    }

    #[test]
    fn launch_recheck_responsive_and_snapshot() {
        use crate::tui::testing::{RenderedFrame, Viewport};
        let owner: AccountId = "codex-work".parse().expect("account");
        for (width, height) in [
            (80, 24),
            (100, 30),
            (120, 40),
            (140, 45),
            (200, 55),
            (235, 55),
            (300, 60),
        ] {
            let frame = RenderedFrame::draw(Viewport::new(width, height), |frame| {
                render(
                    frame,
                    "codex",
                    Some(&owner),
                    std::slice::from_ref(&owner),
                    true,
                    Some("highest-ranked available account"),
                );
            });
            frame.assert_bounds();
            frame.assert_footer_at(height - 1, &["Enter", "Esc"]);
            assert!(frame.text().contains("codex-work"));
            if (width, height) == (80, 24) {
                crate::tui::snapshots::assert_snapshot("launch-recheck", &frame.text());
            }
        }
    }
}
