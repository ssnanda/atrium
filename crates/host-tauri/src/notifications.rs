//! Native notifications and the routing of their clicks back to the page that sent them. On
//! Windows a guarded instance shows toasts of its own, whose clicks come as links (see
//! `native::windows::notification_links`); elsewhere the notification plugin shows them and
//! reports their clicks.
//!
//! An account's notifications are withdrawn from the desktop once the user looks at it: when
//! its view is shown, and when the window gains focus with its view shown. On macOS each
//! notification the plugin shows otherwise keeps a waiting thread and a main-thread timer
//! until the user clicks it or clears it (see `native::withdraw_notifications`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use domain::NotificationReq;
use domain::ports::{Notifier, PortResult};
use fs_util::lock_ignoring_poison;
use tauri::{Manager as _, Runtime, WindowEvent};
use tauri_plugin_notification::NotificationExt;
use uuid::Uuid;

use crate::{Feed, Input, TauriHost, native, port_err};

/// Native notifications remembered for click routing; older ones are forgotten.
const MAX_TRACKED_NOTIFICATIONS: u16 = 512;
/// Shown notifications remembered per account for withdrawing them; older ones are forgotten.
const MAX_SHOWN_PER_ACCOUNT: usize = 64;

/// Which page notification each native notification stands for.
#[derive(Default)]
pub(crate) struct NotificationTargets {
    last_id: i32,
    /// Native notification id -> (account, shim id if the page sent it).
    targets: HashMap<i32, (Uuid, Option<u64>)>,
    /// Title and body of the notifications the plugin showed per account and not yet withdrew.
    shown: HashMap<Uuid, Vec<(String, String)>>,
    /// The account whose view is shown, if any.
    visible: Option<Uuid>,
}

impl NotificationTargets {
    /// Assigns the next native id to the notification `shim_id` of `account`.
    fn track(&mut self, account: Uuid, shim_id: Option<u64>) -> i32 {
        self.last_id = self.last_id.checked_add(1).unwrap_or(1);
        let native_id = self.last_id;
        self.targets.insert(native_id, (account, shim_id));
        if self.targets.len() > usize::from(MAX_TRACKED_NOTIFICATIONS) {
            let oldest_kept = native_id.saturating_sub(i32::from(MAX_TRACKED_NOTIFICATIONS));
            self.targets.retain(|&tracked, _| tracked > oldest_kept);
        }
        native_id
    }

    fn target(&self, native_id: i32) -> Option<(Uuid, Option<u64>)> {
        self.targets.get(&native_id).copied()
    }

    /// Remembers a notification shown for `account`, to withdraw it later.
    fn remember_shown(&mut self, account: Uuid, title: &str, body: &str) {
        let shown = self.shown.entry(account).or_default();
        if shown.len() >= MAX_SHOWN_PER_ACCOUNT {
            shown.remove(0);
        }
        shown.push((title.to_string(), body.to_string()));
    }

    /// Takes the notifications shown for `account`, which are withdrawn now.
    fn take_shown(&mut self, account: Uuid) -> Vec<(String, String)> {
        self.shown.remove(&account).unwrap_or_default()
    }
}

/// Feeds clicks on tracked native notifications as [`Input::NotificationClicked`]; in the app
/// state for the notification links of Windows.
#[derive(Clone)]
pub(crate) struct NotificationClicks {
    feed: Feed,
    targets: Arc<Mutex<NotificationTargets>>,
}

impl NotificationClicks {
    /// Feeds the click on the native notification `native_id`; false if it is not tracked (never
    /// shown or forgotten).
    pub(crate) fn clicked(&self, native_id: i32) -> bool {
        let target = lock_ignoring_poison(&self.targets).target(native_id);
        target
            .map(|(account, shim_id)| (self.feed)(Input::NotificationClicked { account, shim_id }))
            .is_some()
    }
}

impl<R: Runtime> TauriHost<R> {
    /// Routes clicks on native notifications back as [`Input::NotificationClicked`].
    /// Called by [`TauriHost::new`]; notifications shown before registration report nothing.
    pub(crate) fn register_notification_clicks(&self) {
        let clicks = NotificationClicks {
            feed: self.feed.clone(),
            targets: self.notifications.clone(),
        };
        self.app.manage(clicks.clone());
        let result = self.app.notification().on_action(move |action| {
            if let Some(notification) = action.notification() {
                clicks.clicked(notification.id());
            }
        });
        if let Err(error) = result {
            self.logger.log(&format!(
                "cannot register notification click handler: {error}"
            ));
        }
    }
}

impl<R: Runtime> TauriHost<R> {
    /// The view of `account` is shown: its notifications are withdrawn.
    pub(crate) fn account_shown(&self, account: Uuid) {
        let shown = {
            let mut targets = lock_ignoring_poison(&self.notifications);
            targets.visible = Some(account);
            targets.take_shown(account)
        };
        native::withdraw_notifications(&shown, &self.logger);
    }

    /// The view of `account` is hidden or gone.
    pub(crate) fn account_hidden(&self, account: Uuid) {
        let mut targets = lock_ignoring_poison(&self.notifications);
        if targets.visible == Some(account) {
            targets.visible = None;
        }
    }

    /// Withdraws the notifications of the shown account whenever the main window gains focus.
    /// Call it once the main window exists.
    pub fn withdraw_notifications_on_focus(&self) {
        let window = match self.window() {
            Ok(window) => window,
            Err(error) => {
                self.logger.log(&format!(
                    "notifications are not withdrawn on focus: {error}"
                ));
                return;
            }
        };
        let (targets, logger) = (self.notifications.clone(), self.logger.clone());
        window.on_window_event(move |event| {
            if let WindowEvent::Focused(true) = event {
                let shown = {
                    let mut targets = lock_ignoring_poison(&targets);
                    match targets.visible {
                        Some(account) => targets.take_shown(account),
                        None => vec![],
                    }
                };
                native::withdraw_notifications(&shown, &logger);
            }
        });
    }
}

impl<R: Runtime> Notifier for TauriHost<R> {
    fn notify(&self, request: &NotificationReq) -> PortResult {
        let native_id =
            lock_ignoring_poison(&self.notifications).track(request.account, request.shim_id);
        #[cfg(windows)]
        if let Some(links) = self.app.try_state::<native::NotificationLinks>() {
            return native::show_linked_notification(&links, native_id, request);
        }
        let mut builder = self
            .app
            .notification()
            .builder()
            .id(native_id)
            .title(&request.title)
            .body(&request.body);
        if request.sound {
            builder = builder.sound(native::NOTIFICATION_SOUND);
        }
        builder.show().map_err(port_err)?;
        lock_ignoring_poison(&self.notifications).remember_shown(
            request.account,
            &request.title,
            &request.body,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_the_latest_notifications_only() {
        let mut targets = NotificationTargets::default();
        let account = Uuid::from_u128(1);
        let first = targets.track(account, Some(10));
        assert_eq!(targets.target(first), Some((account, Some(10))));
        for shim_id in 0..u64::from(MAX_TRACKED_NOTIFICATIONS) {
            targets.track(account, Some(shim_id));
        }
        assert_eq!(targets.target(first), None);
        assert_eq!(
            targets.targets.len(),
            usize::from(MAX_TRACKED_NOTIFICATIONS)
        );
    }

    #[test]
    fn shown_notifications_are_taken_once_and_bounded() {
        let mut targets = NotificationTargets::default();
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        targets.remember_shown(a, "A: hi", "there");
        targets.remember_shown(b, "B: yo", "");
        assert_eq!(
            targets.take_shown(a),
            vec![("A: hi".to_string(), "there".to_string())]
        );
        assert!(targets.take_shown(a).is_empty());
        for n in 0..=MAX_SHOWN_PER_ACCOUNT {
            targets.remember_shown(b, &n.to_string(), "");
        }
        let shown = targets.take_shown(b);
        assert_eq!(shown.len(), MAX_SHOWN_PER_ACCOUNT);
        assert_eq!(shown[0].0, "1");
    }

    #[test]
    fn native_ids_wrap_to_one() {
        let mut targets = NotificationTargets {
            last_id: i32::MAX,
            ..NotificationTargets::default()
        };
        assert_eq!(targets.track(Uuid::from_u128(1), None), 1);
    }
}
