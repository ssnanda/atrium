//! Removal of Atrium's own notifications from Notification Center.
//!
//! The notification plugin shows each notification with `NSUserNotificationCenter` and waits
//! for the user's answer on a thread of its own, which also polls `deliveredNotifications` on
//! the main run loop twice a second, until the notification is clicked or leaves Notification
//! Center. A notification nobody clicks thus keeps a thread and a main-thread timer for good;
//! removing it ends both, as the plugin then treats it as dismissed.
#![expect(
    deprecated,
    reason = "the notification plugin shows notifications with NSUserNotificationCenter"
)]

use objc2_foundation::NSUserNotificationCenter;

/// Removes the delivered notifications whose title and body equal one of `shown`; returns how
/// many it removed. Each call to Notification Center is a synchronous message to the
/// notification daemon: call it off the main thread.
pub fn remove_delivered_notifications(shown: &[(String, String)]) -> usize {
    if shown.is_empty() {
        return 0;
    }
    let center = NSUserNotificationCenter::defaultUserNotificationCenter();
    let mut removed = 0;
    for notification in center.deliveredNotifications().iter() {
        let title = notification.title().map(|title| title.to_string());
        let body = notification.informativeText().map(|body| body.to_string());
        let matches = shown.iter().any(|(shown_title, shown_body)| {
            title.as_deref() == Some(shown_title.as_str())
                && body.as_deref().unwrap_or_default() == shown_body.as_str()
        });
        if matches {
            center.removeDeliveredNotification(&notification);
            removed += 1;
        }
    }
    removed
}
