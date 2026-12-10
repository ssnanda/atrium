//! Instant-looking wake from hibernation: each time a service view is hidden its page is
//! snapshotted, and when a hibernated account is opened again its new view is covered with that
//! snapshot until the page is ready, so the account shows what it showed when it was left (old
//! mail, old chats) at once instead of a blank or loading page.
//!
//! The page counts as ready once its main frame finished loading and no new main-frame load
//! started for [`QUIET`] (sign-in redirects load several pages in a row); at the latest after
//! [`MAX_COVER`]. Snapshots live in memory only, as JPEG (see `platform_ffi::capture_snapshot`);
//! on platforms other than macOS nothing is captured or covered.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fs_util::lock_ignoring_poison;
use tauri::{Runtime, Webview};
use uuid::Uuid;

use crate::Logger;
use crate::logger::spawn_logged;
use crate::native;

/// A finished main-frame load with no new one within this time means the page is ready.
const QUIET: Duration = Duration::from_millis(800);
/// The cover goes after this time at the latest, ready or not.
const MAX_COVER: Duration = Duration::from_secs(15);

/// The snapshots per account and the covered views.
#[derive(Default)]
pub(crate) struct WakeCovers {
    snapshots: HashMap<Uuid, Arc<Vec<u8>>>,
    /// Covered accounts, with a count of their main-frame loads: a scheduled removal applies
    /// only if no load started since.
    covered: HashMap<Uuid, u64>,
}

pub(crate) type SharedWakeCovers = Arc<Mutex<WakeCovers>>;

impl WakeCovers {
    /// Ends the cover of `account` if it is still covered and, with `loads`, saw no other load.
    fn end(&mut self, account: Uuid, loads: Option<u64>) -> bool {
        match (self.covered.get(&account), loads) {
            (Some(current), Some(loads)) if *current != loads => false,
            (Some(_), _) => self.covered.remove(&account).is_some(),
            (None, _) => false,
        }
    }
}

/// Snapshots the page of `webview` (being hidden), replacing the account's earlier snapshot.
pub(crate) fn snapshot<R: Runtime>(covers: &SharedWakeCovers, webview: &Webview<R>, account: Uuid) {
    let covers = covers.clone();
    native::capture_snapshot(
        webview,
        Box::new(move |jpeg| {
            if let Some(jpeg) = jpeg {
                lock_ignoring_poison(&covers)
                    .snapshots
                    .insert(account, Arc::new(jpeg));
            }
        }),
    );
}

/// Covers the new, shown view of `account` with its last snapshot, if there is one.
pub(crate) fn cover<R: Runtime>(
    covers: &SharedWakeCovers,
    webview: &Webview<R>,
    account: Uuid,
    logger: &Logger,
) {
    let jpeg = {
        let mut state = lock_ignoring_poison(covers);
        let Some(jpeg) = state.snapshots.get(&account).cloned() else {
            return;
        };
        state.covered.insert(account, 0);
        jpeg
    };
    native::cover_view(webview, jpeg);
    let (covers, webview) = (covers.clone(), webview.clone());
    spawn_logged("wake-cover", logger, move || {
        std::thread::sleep(MAX_COVER);
        if lock_ignoring_poison(&covers).end(account, None) {
            native::uncover_view(&webview);
        }
    });
}

/// A main-frame load of `account`'s view started: a removal scheduled before no longer applies.
pub(crate) fn load_started(covers: &SharedWakeCovers, account: Uuid) {
    if let Some(loads) = lock_ignoring_poison(covers).covered.get_mut(&account) {
        *loads += 1;
    }
}

/// A main-frame load of `account`'s view finished: the cover goes after [`QUIET`] unless another
/// load starts meanwhile.
pub(crate) fn load_finished<R: Runtime>(
    covers: &SharedWakeCovers,
    webview: &Webview<R>,
    account: Uuid,
    logger: &Logger,
) {
    let Some(loads) = lock_ignoring_poison(covers).covered.get(&account).copied() else {
        return;
    };
    let (covers, webview) = (covers.clone(), webview.clone());
    spawn_logged("wake-uncover", logger, move || {
        std::thread::sleep(QUIET);
        if lock_ignoring_poison(&covers).end(account, Some(loads)) {
            native::uncover_view(&webview);
        }
    });
}

/// The view of `account` is gone: a cover still scheduled has nothing left to remove.
pub(crate) fn view_destroyed(covers: &SharedWakeCovers, account: Uuid) {
    lock_ignoring_poison(covers).covered.remove(&account);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_ends_once_and_not_after_a_newer_load() {
        let account = Uuid::from_u128(1);
        let mut covers = WakeCovers::default();
        assert!(!covers.end(account, None), "never covered");
        covers.covered.insert(account, 0);
        covers.covered.insert(account, 1);
        assert!(!covers.end(account, Some(0)), "a load started since");
        assert!(covers.end(account, Some(1)));
        assert!(!covers.end(account, Some(1)), "already ended");
        covers.covered.insert(account, 3);
        assert!(
            covers.end(account, None),
            "the time limit ends it regardless"
        );
    }
}
