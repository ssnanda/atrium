//! The state the backend sends the UI to render.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AccountSettings, AppSettings, CustomService};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// In sidebar order.
    pub accounts: Vec<AccountView>,
    pub active: Option<Uuid>,
    /// Services that can be added.
    pub services: Vec<ServiceInfo>,
    /// The user-defined services (also contained in `services`, with `custom: true`).
    pub custom_services: Vec<CustomService>,
    pub dialog_open: bool,
    /// Account menu "Settings…": the dialog shows this account's settings. Stays set until the
    /// dialog closes, so a snapshot that follows right after cannot hide it from the UI.
    pub edit_request: Option<EditRequest>,
    pub settings: AppSettings,
    pub app: AppInfo,
    /// Problems of the last load of `<config>/services/*.toml` (startup or reload).
    pub service_errors: Vec<String>,
    /// The Unified Mailbox covers the content area (see `AppSettings::unified_mailbox`).
    #[serde(default)]
    pub mailbox_open: bool,
    /// Mail of the Unified Mailbox's accounts, newest first: the folder each account's page
    /// shows.
    #[serde(default)]
    pub mailbox: Vec<MailItem>,
    /// The folders of the Unified Mailbox's accounts, as their pages list them.
    #[serde(default)]
    pub mailbox_folders: Vec<MailFolders>,
    /// The message in the mailbox's reading pane (see `UiCommand::ReadMail`).
    #[serde(default)]
    pub mailbox_reading: Option<Box<MailReading>>,
}

/// The message the Unified Mailbox's reading pane shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailReading {
    pub account: Uuid,
    /// The message's link, as in [`MailItem::url`].
    pub url: String,
    /// None until the account's page has opened the message and reported it.
    pub message: Option<MailMessage>,
}

/// A message as the account's page shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailMessage {
    pub from: String,
    pub to: String,
    pub subject: String,
    /// Milliseconds since the Unix epoch; None if the page gave no usable time.
    pub time_ms: Option<i64>,
    /// The body's HTML as the page has it: untrusted, the UI sanitizes it before showing it.
    pub html: String,
}

/// The folders of one account in the Unified Mailbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailFolders {
    pub account: Uuid,
    /// Id of the folder the account's page shows; None if the page is not in a folder.
    pub current: Option<String>,
    pub folders: Vec<MailFolder>,
    /// The account's email address, if its page shows it.
    #[serde(default)]
    pub address: Option<String>,
}

/// A view of an account's mail that spans its own folders (not shared mailboxes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailView {
    /// All its mail.
    All,
    /// All its unread mail.
    Unread,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailFolder {
    /// Unique within the account, e.g. `#inbox` or `#label/Work`.
    pub id: String,
    pub name: String,
    pub unread: u32,
    /// The account's inbox (shown in *All inboxes*).
    pub inbox: bool,
    /// A mailbox shared with others (listed last).
    #[serde(default)]
    pub shared: bool,
    /// Set if the folder is such a view (used by *All inboxes*, not listed).
    #[serde(default)]
    pub view: Option<MailView>,
    /// Where the account's page opens the folder (absolute or relative to the page).
    pub url: String,
}

/// One unread message of an account in the Unified Mailbox, as its page's poll reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailItem {
    pub account: Uuid,
    pub from: String,
    pub subject: String,
    pub snippet: String,
    /// Milliseconds since the Unix epoch; None if the page gave no usable time.
    pub time_ms: Option<i64>,
    /// Where the account's page opens the message: an absolute URL or one relative to the page,
    /// such as `#inbox/<id>`.
    pub url: String,
    #[serde(default)]
    pub unread: bool,
    /// Id of the folder the message was listed in (see [`MailFolder::id`]); empty if unknown.
    #[serde(default)]
    pub folder: String,
}

/// A request to show one account's settings. `seq` grows with each request, so asking again for
/// the same account is a new request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditRequest {
    pub account: Uuid,
    pub seq: u32,
}

/// Operating system the host runs on; the UI words the settings after it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OperatingSystem {
    #[default]
    MacOs,
    Linux,
    Windows,
}

/// Read-only information for the "About" section.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppInfo {
    pub os: OperatingSystem,
    pub version: String,
    pub config_dir: String,
    /// Folder of the user's service definition files (`<config_dir>/services`).
    pub services_dir: String,
    pub log_file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountView {
    pub id: Uuid,
    pub service: String,
    pub service_name: String,
    /// CSS color of the service, e.g. "#4A154B".
    pub color: String,
    /// One or two letters shown in the sidebar icon.
    pub initials: String,
    /// Direct unread count (mentions, DMs).
    pub unread: u32,
    /// Something unread without a count (channel activity) -> show a dot.
    pub indirect: bool,
    /// Label of the service's instance field, if the service has one (e.g. "Instance").
    pub instance_label: Option<String>,
    /// Image for the sidebar icon (custom icon, else cached favicon) as `data:`/https URL;
    /// None = draw `initials` on `color`.
    pub icon: Option<String>,
    /// `icon` is a monochrome glyph (Simple Icons, white): draw it padded on `color` instead of
    /// filling the icon box.
    pub icon_glyph: bool,
    /// The view is currently unloaded (hibernated or disabled).
    pub hibernated: bool,
    pub settings: AccountSettings,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServiceInfo {
    pub id: String,
    pub name: String,
    pub color: String,
    /// When set, the add dialog asks for a `instance` value with this label (e.g. "Instance").
    pub instance_label: Option<String>,
    /// Pre-filled value for the instance field.
    pub instance_default: Option<String>,
    /// User-defined (editable/removable in settings).
    pub custom: bool,
    /// Service default for camera/microphone/screen-capture (see `AccountSettings::allow_media`).
    pub allow_media: bool,
    /// Definition details, so a custom service can start from this one as a template.
    pub url: String,
    pub title_regex: Option<String>,
    pub user_agent: Option<String>,
}
