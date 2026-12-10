//! The Unified Mailbox: the mail of chosen accounts in one list with their folders, shown by
//! the UI over the content area (like the settings dialog, it hides the active view). Each
//! account's unread poll reports, next to its count, the messages its page lists (`items`), its
//! folders (`folders`) and the folder it shows (`folder`). Clicking a message selects its
//! account and opens the message there; choosing a folder opens it in the account's page.
//! Reading a message opens it in the account's hidden page, whose poll then reports it
//! (`message`); the UI shows it in its own reading pane.

use protocol::{MailFolder, MailFolders, MailItem, MailMessage, MailReading, MailView};
use serde_json::Value;
use uuid::Uuid;

use super::{Core, Effect, scripts};

/// Messages (of all the folders a page reports) and folders kept per account; longer lists are
/// cut.
const MAX_ITEMS: usize = 300;
const MAX_FOLDERS: usize = 100;
/// Longest sender, subject, snippet, folder id and name taken from a page, in characters.
const MAX_TEXT_CHARS: usize = 300;
const MAX_URL_CHARS: usize = 2048;
/// Longest message body taken from a page, in characters (longer ones are cut).
const MAX_HTML_CHARS: usize = 400_000;

/// One message as a poll reports it (`account` is filled in by the core).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PolledMail {
    from: String,
    subject: String,
    snippet: String,
    time_ms: Option<i64>,
    url: String,
    unread: bool,
    /// The folder it is listed in, if the page says (a page may report the lists it saw of
    /// other folders); else the page's current folder.
    folder: Option<String>,
}

/// What an account's page reported for the mailbox.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct PolledMailbox {
    items: Vec<PolledMail>,
    folders: Vec<MailFolder>,
    /// The folder the page shows (the folder of `items` that name none).
    current: Option<String>,
    /// The account's email address, if the page shows it.
    address: Option<String>,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(MAX_TEXT_CHARS)
        .collect()
}

fn link(value: &Value) -> Option<String> {
    let url = value.get("url").and_then(Value::as_str)?.trim();
    is_openable(url).then(|| url.to_string())
}

/// The mailbox part of an unread poll value: None without `items` and `folders` (the page gives
/// no list), else the usable entries (one without a link is dropped).
pub(super) fn polled_mail(unread: Option<&Value>) -> Option<PolledMailbox> {
    let unread = unread?;
    let items = unread.get("items").and_then(Value::as_array);
    let folders = unread.get("folders").and_then(Value::as_array);
    if items.is_none() && folders.is_none() {
        return None;
    }
    let items = items
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some(PolledMail {
                url: link(item)?,
                from: text(item, "from"),
                subject: text(item, "subject"),
                snippet: text(item, "snippet"),
                time_ms: polled_time(item),
                unread: item.get("unread").and_then(Value::as_bool).unwrap_or(false),
                folder: Some(text(item, "folder")).filter(|folder| !folder.is_empty()),
            })
        })
        .take(MAX_ITEMS)
        .collect();
    let folders = folders
        .into_iter()
        .flatten()
        .filter_map(polled_folder)
        .take(MAX_FOLDERS)
        .collect();
    let current = Some(text(unread, "folder")).filter(|folder| !folder.is_empty());
    let address = Some(text(unread, "address")).filter(|address| address.contains('@'));
    Some(PolledMailbox {
        items,
        folders,
        current,
        address,
    })
}

/// One folder of a poll's `folders`; None without an id or a usable link.
fn polled_folder(folder: &Value) -> Option<MailFolder> {
    let id = text(folder, "id");
    if id.is_empty() {
        return None;
    }
    let flag = |key: &str| folder.get(key).and_then(Value::as_bool).unwrap_or(false);
    Some(MailFolder {
        url: link(folder)?,
        name: Some(text(folder, "name"))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| id.clone()),
        unread: folder
            .get("unread")
            .and_then(Value::as_u64)
            .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX)),
        inbox: flag("inbox"),
        shared: flag("shared"),
        view: match folder.get("view").and_then(Value::as_str) {
            Some("all") => Some(MailView::All),
            Some("unread") => Some(MailView::Unread),
            _ => None,
        },
        id,
    })
}

/// The open message a poll reports (`message` of the unread value), for the link it was opened
/// with.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PolledMessage {
    url: String,
    message: MailMessage,
}

/// The `message` part of an unread poll value; None without one or without a link.
pub(super) fn polled_message(unread: Option<&Value>) -> Option<PolledMessage> {
    let message = unread?.get("message")?;
    Some(PolledMessage {
        url: link(message)?,
        message: MailMessage {
            from: text(message, "from"),
            to: text(message, "to"),
            subject: text(message, "subject"),
            time_ms: polled_time(message),
            html: message
                .get("html")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .chars()
                .take(MAX_HTML_CHARS)
                .collect(),
        },
    })
}

fn polled_time(value: &Value) -> Option<i64> {
    value
        .get("time")
        .and_then(Value::as_f64)
        .filter(|time| time.is_finite() && *time > 0.0)
        .map(millis)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a finite, positive millisecond time; the `as` cast saturates"
)]
fn millis(time: f64) -> i64 {
    time as i64
}

/// A link the core will load in an account's page: not empty, not too long, and no script.
fn is_openable(url: &str) -> bool {
    !url.is_empty()
        && url.chars().count() <= MAX_URL_CHARS
        && !url
            .trim_start()
            .get(..11)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("javascript:"))
}

impl Core {
    /// Stores what the account's page reported (None removes it); emits if a shown one changed.
    pub(super) fn mail_polled(
        &mut self,
        account_id: Uuid,
        mailbox: Option<PolledMailbox>,
    ) -> Vec<Effect> {
        let changed = match mailbox {
            Some(mailbox) => {
                self.mail.insert(account_id, mailbox.clone()).as_ref() != Some(&mailbox)
            }
            None => self.mail.remove(&account_id).is_some(),
        };
        if changed && self.settings().mailbox_accounts.contains(&account_id) {
            vec![self.emit()]
        } else {
            vec![]
        }
    }

    /// Whether the mailbox is on screen: open, and turned on in the settings.
    pub(super) fn mailbox_shown(&self) -> bool {
        self.mailbox_open && self.settings().unified_mailbox
    }

    pub(super) fn open_mailbox(&mut self) -> Vec<Effect> {
        if !self.settings().unified_mailbox {
            return self.rejected("open mailbox: the Unified Mailbox is off".into());
        }
        if self.mailbox_open && !self.dialog_open {
            return vec![self.emit()];
        }
        let mut effects = vec![];
        if let Some(active) = self.active.filter(|&id| self.is_loaded(id)) {
            effects.push(Effect::Hide(active));
        }
        self.mailbox_open = true;
        self.dialog_open = false;
        self.edit_request = None;
        effects.push(Effect::SetUiBounds(self.sidebar_bounds()));
        effects.push(self.emit());
        effects
    }

    /// Selects the account (closing the mailbox) and loads `url` in its page.
    pub(super) fn open_mail(&mut self, account_id: Uuid, url: &str) -> Vec<Effect> {
        let url = url.trim();
        if !is_openable(url) {
            return self.rejected(format!("open mail: unusable link for {account_id}"));
        }
        let was_loaded = self.is_loaded(account_id);
        let mut effects = self.select(account_id);
        if was_loaded && self.active == Some(account_id) {
            effects.push(Effect::Eval {
                account: account_id,
                script: scripts::open_url_script(url),
            });
        }
        effects
    }

    /// Loads a folder in the account's page, keeping the mailbox open.
    pub(super) fn open_mail_folder(&mut self, account_id: Uuid, url: &str) -> Vec<Effect> {
        let url = url.trim();
        if !is_openable(url) || !self.is_loaded(account_id) {
            return self.rejected(format!("open mail folder: not possible for {account_id}"));
        }
        vec![Effect::Eval {
            account: account_id,
            script: scripts::open_url_script(url),
        }]
    }

    /// Opens a message in the reading pane: the account's page (which stays hidden) opens
    /// `url`, and its poll then reports the message (see [`Core::message_polled`]).
    pub(super) fn read_mail(&mut self, account_id: Uuid, url: &str) -> Vec<Effect> {
        let url = url.trim();
        if !self.mailbox_shown() || !is_openable(url) || !self.is_loaded(account_id) {
            return self.rejected(format!("read mail: not possible for {account_id}"));
        }
        self.reading = Some(MailReading {
            account: account_id,
            url: url.to_string(),
            message: None,
        });
        vec![
            Effect::Eval {
                account: account_id,
                script: scripts::read_mail_script(url),
            },
            self.emit(),
        ]
    }

    /// Stores the message the account's page reported, if it is the one being read.
    pub(super) fn message_polled(
        &mut self,
        account_id: Uuid,
        message: Option<PolledMessage>,
    ) -> Vec<Effect> {
        let Some(PolledMessage { url, message }) = message else {
            return vec![];
        };
        match self.reading.as_mut() {
            Some(reading)
                if reading.account == account_id
                    && reading.url == url
                    && reading.message.as_ref() != Some(&message) =>
            {
                reading.message = Some(message);
                vec![self.emit()]
            }
            _ => vec![],
        }
    }

    pub(super) fn close_mail(&mut self) -> Vec<Effect> {
        self.reading = None;
        vec![self.emit()]
    }

    /// Opens a link of the message read in the browser: web and mail links only.
    pub(super) fn open_mail_link(&self, url: &str) -> Vec<Effect> {
        let url = url.trim();
        let lower = url.to_ascii_lowercase();
        let allowed = ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme));
        if self.reading.is_none() || !allowed || url.chars().count() > MAX_URL_CHARS {
            return self.rejected("open mail link: not a web or mail link".into());
        }
        vec![Effect::OpenExternal {
            url: url.to_string(),
            browser: self.settings().browser.clone(),
        }]
    }

    /// Closes the mailbox when the setting is turned off, showing the active view again.
    pub(super) fn mailbox_setting_changed(&mut self) -> Vec<Effect> {
        if !self.mailbox_open || self.settings().unified_mailbox {
            return vec![];
        }
        self.reading = None;
        self.mailbox_open = false;
        let mut effects = vec![Effect::SetUiBounds(self.sidebar_bounds())];
        effects.extend(self.show_active());
        effects
    }

    /// The chosen, enabled accounts, in sidebar order.
    fn mailbox_accounts(&self) -> impl Iterator<Item = &crate::model::Account> {
        let chosen = &self.settings().mailbox_accounts;
        self.persisted
            .accounts
            .iter()
            .filter(|account| account.settings.enabled && chosen.contains(&account.id))
    }

    /// The chosen accounts' mail, newest first (messages without a time last).
    pub(super) fn mailbox_items(&self) -> Vec<MailItem> {
        let mut items: Vec<MailItem> = self
            .mailbox_accounts()
            .flat_map(|account| {
                let mailbox = self.mail.get(&account.id);
                let current = mailbox
                    .and_then(|mailbox| mailbox.current.clone())
                    .unwrap_or_default();
                mailbox
                    .into_iter()
                    .flat_map(|mailbox| &mailbox.items)
                    .map(move |mail| MailItem {
                        account: account.id,
                        from: mail.from.clone(),
                        subject: mail.subject.clone(),
                        snippet: mail.snippet.clone(),
                        time_ms: mail.time_ms,
                        url: mail.url.clone(),
                        unread: mail.unread,
                        folder: mail.folder.clone().unwrap_or_else(|| current.clone()),
                    })
            })
            .collect();
        items.sort_by_key(|item| std::cmp::Reverse(item.time_ms));
        items
    }

    /// The chosen accounts' folders, for those whose page reported any.
    pub(super) fn mailbox_folders(&self) -> Vec<MailFolders> {
        self.mailbox_accounts()
            .filter_map(|account| {
                let mailbox = self.mail.get(&account.id)?;
                Some(MailFolders {
                    account: account.id,
                    current: mailbox.current.clone(),
                    folders: mailbox.folders.clone(),
                    address: mailbox.address.clone(),
                })
            })
            .collect()
    }
}
