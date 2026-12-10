//! The one-second tick: sleep detection, the wake checks, hibernation of idle accounts and
//! unread polling. What a sleep means for the views is decided once the user is back (`wake`).

use uuid::Uuid;

use super::{Core, Effect, MS_PER_MINUTE, scripts};

/// A gap between two clock readings longer than this means the computer was asleep.
pub(super) const SLEEP_GAP_MS: u64 = 30_000;

/// Views in the background are polled this often; the shown one every tick. Each poll wakes the
/// page's web process, which the engine otherwise throttles while the view is hidden.
pub(super) const BACKGROUND_POLL_MS: u64 = 3_000;

/// Ticks arrive about a second apart, not exactly: a background poll is due this much early.
const TICK_SLACK_MS: u64 = 500;

impl Core {
    pub(super) fn tick(&mut self, now_ms: u64) -> Vec<Effect> {
        if !self.started {
            return vec![];
        }
        let mut effects: Vec<Effect> = self.read_clock(now_ms).into_iter().collect();
        effects.extend(self.reload_silent_after_wake(now_ms));
        if let Some(active) = self.active {
            self.last_activity_ms.insert(active, now_ms);
        }
        let hibernated = self.hibernate_idle_accounts(now_ms);
        let any_hibernated = !hibernated.is_empty();
        effects.extend(hibernated);
        effects.extend(self.poll_effects(now_ms));
        if any_hibernated {
            effects.push(self.emit());
        }
        effects
    }

    /// Records `now_ms` as the latest clock reading; a gap longer than [`SLEEP_GAP_MS`] since
    /// the previous one marks a sleep, logged here. A sleep ends the running wake checks: the
    /// next resume starts them again.
    pub(super) fn read_clock(&mut self, now_ms: u64) -> Option<Effect> {
        let since_last_ms = self
            .last_tick_ms
            .map_or(0, |last| now_ms.saturating_sub(last));
        self.last_tick_ms = Some(now_ms);
        if since_last_ms <= SLEEP_GAP_MS {
            return None;
        }
        self.slept = true;
        self.wake_checks.clear();
        Some(Effect::Log(format!(
            "sleep detected ({} s since the last tick)",
            since_last_ms / 1000
        )))
    }

    /// Unloads background accounts that were idle longer than their hibernation timeout.
    fn hibernate_idle_accounts(&mut self, now_ms: u64) -> Vec<Effect> {
        let mut effects = vec![];
        for (account_id, minutes) in self.idle_accounts(now_ms) {
            effects.extend(self.unload_view(account_id));
            effects.push(Effect::Log(format!(
                "hibernated account {account_id} after {minutes} min in the background"
            )));
        }
        effects
    }

    /// Loaded background accounts past their timeout, with the timeout in minutes.
    fn idle_accounts(&mut self, now_ms: u64) -> Vec<(Uuid, u32)> {
        let global_minutes = self.settings().hibernate_after_min;
        let mut idle = vec![];
        for account in &self.persisted.accounts {
            if Some(account.id) == self.active || !self.loaded_views.contains(&account.id) {
                continue;
            }
            // Tracked even without a timeout, so a later setting counts from the last activity.
            let last_activity = *self.last_activity_ms.entry(account.id).or_insert(now_ms);
            // The account's own timeout wins; 0, or none at all, means never.
            let Some(minutes) = account
                .settings
                .hibernate_after_min
                .or(global_minutes)
                .filter(|&minutes| minutes > 0)
            else {
                continue;
            };
            if now_ms.saturating_sub(last_activity) >= u64::from(minutes) * MS_PER_MINUTE {
                idle.push((account.id, minutes));
            }
        }
        idle
    }

    /// One poll per loaded view that is due (see [`Core::poll_due`]), which drains its
    /// notifications and reads its unread, preceded by the installation of the service's
    /// unread function where the page does not hold it yet.
    fn poll_effects(&mut self, now_ms: u64) -> Vec<Effect> {
        let mut effects = vec![];
        let mut polled = vec![];
        for account in &self.persisted.accounts {
            let Some(service) = self.registry.get(&account.service) else {
                continue;
            };
            if !self.is_loaded(account.id) || !self.poll_due(account.id, now_ms) {
                continue;
            }
            if let Some(expression) = &service.unread.poll
                && !self.unread.is_installed(account.id)
            {
                effects.push(Effect::Eval {
                    account: account.id,
                    script: scripts::unread_script(expression),
                });
            }
            effects.push(Effect::Poll {
                account: account.id,
                script: scripts::POLL_SCRIPT.into(),
            });
            polled.push(account.id);
        }
        for account_id in polled {
            self.unread.mark_installed(account_id);
            self.last_poll_ms.insert(account_id, now_ms);
        }
        effects
    }

    /// The shown account and accounts awaiting a wake check are polled every tick, the others
    /// every [`BACKGROUND_POLL_MS`]; a clock that went backwards makes a poll due.
    fn poll_due(&self, account_id: Uuid, now_ms: u64) -> bool {
        if self.active == Some(account_id) || self.wake_checks.contains_key(&account_id) {
            return true;
        }
        self.last_poll_ms.get(&account_id).is_none_or(|&last| {
            now_ms < last || now_ms - last + TICK_SLACK_MS >= BACKGROUND_POLL_MS
        })
    }
}
