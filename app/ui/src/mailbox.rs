//! The Unified Mailbox: the mail of the chosen accounts in one list, over the content area,
//! with their folders on the left. *All inboxes* shows every account's inbox; an account's
//! folder shows that folder. Choosing either opens the folder in the account's page, whose list
//! the poll then reports. A message opens in the reading pane, drawn here from what the
//! account's hidden page reports; an account whose page gives no list (only a count) gets one
//! row that opens the account.

use leptos::prelude::*;
use protocol::{
    AccountView, MailFolder, MailFolders, MailItem, MailReading, MailView, Snapshot, UiCommand,
};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::commands::{send_command, update_settings};
use crate::widgets::account_icon;

/// What the list shows.
#[derive(Clone, PartialEq, Eq)]
enum Selection {
    AllInboxes,
    AllShared,
    Folder { account: Uuid, id: String },
}

/// Total unread of the accounts in the mailbox (enabled ones only).
pub(crate) fn mailbox_unread(snapshot: &Snapshot) -> u32 {
    chosen_accounts(snapshot)
        .map(|account| account.unread)
        .fold(0, u32::saturating_add)
}

fn chosen_accounts(snapshot: &Snapshot) -> impl Iterator<Item = &AccountView> {
    snapshot.accounts.iter().filter(|account| {
        account.settings.enabled && snapshot.settings.mailbox_accounts.contains(&account.id)
    })
}

/// The account's email address if its page shows it, else its name.
fn mailbox_name(snapshot: &Snapshot, account: &AccountView) -> String {
    snapshot
        .mailbox_folders
        .iter()
        .find(|folders| folders.account == account.id)
        .and_then(|folders| folders.address.clone())
        .unwrap_or_else(|| account_name(account))
}

fn account_name(account: &AccountView) -> String {
    if account.settings.label == account.service_name {
        account.service_name.clone()
    } else {
        format!("{} ({})", account.service_name, account.settings.label)
    }
}

fn inbox_of(folders: &MailFolders) -> Option<&MailFolder> {
    folders.folders.iter().find(|folder| folder.inbox)
}

/// What *All inboxes* shows of an account: its view of all its own (unread) mail, else its
/// inbox.
fn all_inboxes_folder(folders: &MailFolders, unread_only: bool) -> Option<&MailFolder> {
    let view = if unread_only {
        MailView::Unread
    } else {
        MailView::All
    };
    folders
        .folders
        .iter()
        .find(|folder| folder.view == Some(view))
        .or_else(|| inbox_of(folders))
}

/// Opens that folder in every account whose page shows another one.
fn open_all_inboxes(snapshot: &Snapshot, unread_only: bool) {
    for folders in &snapshot.mailbox_folders {
        if let Some(folder) = all_inboxes_folder(folders, unread_only)
            && folders.current.as_deref() != Some(folder.id.as_str())
        {
            send_command(UiCommand::OpenMailFolder {
                account: folders.account,
                url: folder.url.clone(),
            });
        }
    }
}

/// The shared mailboxes *All shared mailboxes* visits (in unread mode those with unread mail).
fn shared_folders(folders: &MailFolders, unread_only: bool) -> Vec<&MailFolder> {
    folders
        .folders
        .iter()
        .filter(|folder| folder.shared && (!unread_only || folder.unread > 0))
        .collect()
}

/// Seconds between two shared mailboxes in *All shared mailboxes*.
const SHARED_VISIT_SECS: u64 = 4;

/// A page shows one folder at a time, so *All shared mailboxes* opens each account's shared
/// mailboxes in turn (the `round`th now); its poll keeps the lists it saw.
fn visit_shared(snapshot: &Snapshot, unread_only: bool, round: usize) {
    for folders in &snapshot.mailbox_folders {
        let shared = shared_folders(folders, unread_only);
        if shared.is_empty() {
            continue;
        }
        let folder = shared[round % shared.len()];
        if folders.current.as_deref() != Some(folder.id.as_str()) {
            send_command(UiCommand::OpenMailFolder {
                account: folders.account,
                url: folder.url.clone(),
            });
        }
    }
}

/// "14:05" for today, otherwise "Dec 9".
fn time_text(time_ms: Option<i64>) -> String {
    let Some(time_ms) = time_ms else {
        return String::new();
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "milliseconds fit an f64 exactly"
    )]
    let date = js_sys::Date::new(&(time_ms as f64).into());
    let today = js_sys::Date::new_0();
    let same_day = date.get_full_year() == today.get_full_year()
        && date.get_month() == today.get_month()
        && date.get_date() == today.get_date();
    if same_day {
        format!("{:02}:{:02}", date.get_hours(), date.get_minutes())
    } else {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let month = MONTHS.get(date.get_month() as usize).copied().unwrap_or("");
        if date.get_full_year() == today.get_full_year() {
            format!("{month} {}", date.get_date())
        } else {
            format!("{month} {}, {}", date.get_date(), date.get_full_year())
        }
    }
}

fn toggle_account(snapshot: ReadSignal<Snapshot>, account: Uuid, chosen: bool) {
    update_settings(snapshot, |settings| {
        settings.mailbox_accounts.retain(|id| *id != account);
        if chosen {
            settings.mailbox_accounts.push(account);
        }
    });
}

#[component]
pub(crate) fn MailboxPanel(snapshot: ReadSignal<Snapshot>) -> impl IntoView {
    let choosing = RwSignal::new(false);
    let unread_only = RwSignal::new(true);
    let selection = RwSignal::new(Selection::AllInboxes);
    let none_chosen = Memo::new(move |_| snapshot.with(|s| chosen_accounts(s).next().is_none()));
    let total = Memo::new(move |_| snapshot.with(mailbox_unread));
    let reading = Memo::new(move |_| snapshot.with(|s| s.mailbox_reading.as_deref().cloned()));
    snapshot.with_untracked(|s| open_all_inboxes(s, true));
    let round = StoredValue::new(0_usize);
    let visits = set_interval_with_handle(
        move || {
            if selection.get_untracked() != Selection::AllShared
                || reading.with_untracked(Option::is_some)
            {
                return;
            }
            round.update_value(|round| *round += 1);
            snapshot.with_untracked(|s| {
                visit_shared(s, unread_only.get_untracked(), round.get_value());
            });
        },
        std::time::Duration::from_secs(SHARED_VISIT_SECS),
    )
    .ok();
    on_cleanup(move || {
        if let Some(visits) = visits {
            visits.clear();
        }
    });
    view! {
        <section class="mailbox">
            <header class="mailbox-head">
                <h2>"Unified Mailbox"</h2>
                <span class="sub">{move || format!("{} unread", total.get())}</span>
                <button class="btn small" class:on=move || choosing.get() on:click=move |_| choosing.update(|on| *on = !*on)>
                    "Choose accounts"
                </button>
            </header>
            <Show when=move || choosing.get() || none_chosen.get()>
                <AccountChooser snapshot=snapshot />
            </Show>
            <div class="mail-body" class:reading=move || reading.get().is_some()>
                <FolderList snapshot=snapshot selection=selection unread_only=unread_only />
                <div class="mail-list">
                    <MailRows snapshot=snapshot selection=selection unread_only=unread_only />
                </div>
                <Show when=move || reading.with(Option::is_some)>
                    <MailReader snapshot=snapshot reading=reading />
                </Show>
            </div>
        </section>
    }
}

/// The reading pane: the message as the account's (hidden) page reported it, drawn here.
#[component]
fn MailReader(snapshot: ReadSignal<Snapshot>, reading: Memo<Option<MailReading>>) -> impl IntoView {
    let body = NodeRef::<leptos::html::Div>::new();
    let message = Memo::new(move |_| reading.get().and_then(|reading| reading.message));
    Effect::new(move || {
        let html = message.with(|message| message.as_ref().map(|m| m.html.clone()));
        if let Some(host) = body.get() {
            show_message_html(&host, html.as_deref().unwrap_or_default());
        }
    });
    let name = move || {
        let account = reading.get()?.account;
        snapshot.with(|s| {
            s.accounts
                .iter()
                .find(|a| a.id == account)
                .map(|a| mailbox_name(s, a))
        })
    };
    let open_in_account = move |_| {
        if let Some(reading) = reading.get_untracked() {
            send_command(UiCommand::OpenMail {
                account: reading.account,
                url: reading.url,
            });
        }
    };
    view! {
        <div class="mail-reader">
            <div class="mail-reader-head">
                <span class="name">{name}</span>
                <button class="btn small" on:click=open_in_account>"Open in account \u{2192}"</button>
                <button class="btn small" title="Close" on:click=|_| send_command(UiCommand::CloseMail)>"\u{2715}"</button>
            </div>
            {move || match message.get() {
                None => view! { <div class="mail-reader-wait">"Opening\u{2026}"</div> }.into_any(),
                Some(message) => view! {
                    <div class="mail-reader-meta">
                        <h3>{message.subject.clone()}</h3>
                        <div class="line"><span class="label">"From"</span><span>{message.from.clone()}</span></div>
                        <Show when={let to = message.to.clone(); move || !to.is_empty()}>
                            <div class="line"><span class="label">"To"</span><span>{message.to.clone()}</span></div>
                        </Show>
                        <div class="line"><span class="label">"Date"</span><span>{full_time_text(message.time_ms)}</span></div>
                    </div>
                }.into_any(),
            }}
            <div class="mail-reader-body" node_ref=body on:click=|event| on_body_click(&event) on:auxclick=|event| on_body_click(&event)></div>
        </div>
    }
}

fn full_time_text(time_ms: Option<i64>) -> String {
    let Some(time_ms) = time_ms else {
        return String::new();
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "milliseconds fit an f64 exactly"
    )]
    let date = js_sys::Date::new(&(time_ms as f64).into());
    date.to_locale_string("default", &wasm_bindgen::JsValue::UNDEFINED)
        .as_string()
        .unwrap_or_default()
}

/// A click in the message never navigates the UI: a web or mail link opens in the browser.
fn on_body_click(event: &web_sys::MouseEvent) {
    event.prevent_default();
    let link = event
        .composed_path()
        .get(0)
        .dyn_into::<web_sys::Element>()
        .ok()
        .and_then(|target| target.closest("a[href]").ok().flatten())
        .and_then(|link| link.get_attribute("href"));
    if let Some(url) = link {
        send_command(UiCommand::OpenMailLink { url });
    }
}

/// Styles of the message's shadow root: its own HTML's styles cannot reach the UI, nor the
/// UI's reach it.
const MESSAGE_STYLE: &str = ":host{display:block}.mail-html{font:14px/1.5 -apple-system,system-ui,sans-serif;color:#111;background:#fff;padding:16px;overflow-wrap:anywhere}.mail-html img{max-width:100%;height:auto}.mail-html table{max-width:100%}.mail-html a{color:#2563eb;cursor:pointer}";

/// Shows the message's HTML, sanitized, in `host`'s shadow root.
fn show_message_html(host: &web_sys::HtmlDivElement, html: &str) {
    let root = match host.shadow_root() {
        Some(root) => root,
        None => {
            match host.attach_shadow(&web_sys::ShadowRootInit::new(web_sys::ShadowRootMode::Open)) {
                Ok(root) => root,
                Err(_) => return,
            }
        }
    };
    let body = sanitized_html(html).unwrap_or_default();
    root.set_inner_html(&format!(
        "<style>{MESSAGE_STYLE}</style><div class=\"mail-html\">{body}</div>"
    ));
}

/// Elements dropped from a message: anything that runs, embeds, submits or redirects.
const UNSAFE_ELEMENTS: &str = "script,iframe,frame,frameset,object,embed,applet,form,input,button,select,textarea,meta,link,base,noscript,template,portal";

/// The message's HTML without scripts, frames, forms, event handlers and script links. It is
/// parsed inert (`DOMParser` runs nothing and loads nothing); the UI's content security policy
/// (no inline script) is the second guard.
fn sanitized_html(html: &str) -> Option<String> {
    let document = web_sys::DomParser::new()
        .ok()?
        .parse_from_string(html, web_sys::SupportedType::TextHtml)
        .ok()?;
    let dropped = document.query_selector_all(UNSAFE_ELEMENTS).ok()?;
    for index in 0..dropped.length() {
        if let Some(node) = dropped.item(index)
            && let Some(parent) = node.parent_node()
        {
            let _ = parent.remove_child(&node);
        }
    }
    let elements = document.query_selector_all("*").ok()?;
    for index in 0..elements.length() {
        let Some(element) = elements
            .item(index)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        else {
            continue;
        };
        for name in element
            .get_attribute_names()
            .iter()
            .filter_map(|name| name.as_string())
        {
            let value: String = element
                .get_attribute(&name)
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_whitespace() && !c.is_control())
                .collect::<String>()
                .to_ascii_lowercase();
            let lower = name.to_ascii_lowercase();
            let script_link = ["javascript:", "vbscript:", "data:text/html"]
                .iter()
                .any(|scheme| value.starts_with(scheme));
            if lower.starts_with("on") || lower == "srcdoc" || lower == "formaction" || script_link
            {
                let _ = element.remove_attribute(&name);
            }
        }
    }
    let styles = document.query_selector_all("head style").ok()?;
    let mut out = String::new();
    for index in 0..styles.length() {
        if let Some(style) = styles
            .item(index)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        {
            out.push_str(&style.outer_html());
        }
    }
    out.push_str(&document.body()?.inner_html());
    Some(out)
}

#[component]
fn AccountChooser(snapshot: ReadSignal<Snapshot>) -> impl IntoView {
    view! {
        <div class="mail-chooser">
            {move || snapshot.with(|s| s.accounts.iter().map(|account| {
                let id = account.id;
                let checked = s.settings.mailbox_accounts.contains(&id);
                view! {
                    <label class="mail-choice">
                        <input type="checkbox" prop:checked=checked
                            on:change=move |event| toggle_account(snapshot, id, event_target_checked(&event)) />
                        {account_icon(account, true)}
                        <span>{account_name(account)}</span>
                    </label>
                }
            }).collect_view())}
        </div>
    }
}

/// One folder of the folder column; `icon` shows the account (in the Inboxes part).
fn folder_button(
    selection: RwSignal<Selection>,
    account_id: Uuid,
    folder: &MailFolder,
    name: String,
    icon: Option<AnyView>,
) -> AnyView {
    let url = folder.url.clone();
    let selected = Selection::Folder {
        account: account_id,
        id: folder.id.clone(),
    };
    let is_on = selected.clone();
    let count = if folder.unread > 0 {
        folder.unread.to_string()
    } else {
        String::new()
    };
    let with_icon = icon.is_some();
    view! {
        <button class="mail-folder" class:with-icon=with_icon class:on=move || selection.get() == is_on
            on:click=move |_| {
                selection.set(selected.clone());
                send_command(UiCommand::OpenMailFolder { account: account_id, url: url.clone() });
            }>
            {icon}
            <span class="name">{name}</span>
            <span class="count">{count}</span>
        </button>
    }
    .into_any()
}

/// *All inboxes* and each account's inbox first, then each account's other folders, then the
/// shared mailboxes. In unread mode only folders with unread mail (inboxes always).
#[component]
fn FolderList(
    snapshot: ReadSignal<Snapshot>,
    selection: RwSignal<Selection>,
    unread_only: RwSignal<bool>,
) -> impl IntoView {
    let all = move |_| {
        selection.set(Selection::AllInboxes);
        snapshot.with_untracked(|s| open_all_inboxes(s, unread_only.get_untracked()));
    };
    let all_shared = move |_| {
        selection.set(Selection::AllShared);
        snapshot.with_untracked(|s| visit_shared(s, unread_only.get_untracked(), 0));
    };
    let set_unread_only = move |on: bool| {
        unread_only.set(on);
        match selection.get_untracked() {
            Selection::AllInboxes => snapshot.with_untracked(|s| open_all_inboxes(s, on)),
            Selection::AllShared => snapshot.with_untracked(|s| visit_shared(s, on, 0)),
            Selection::Folder { .. } => {}
        }
    };
    let shared_unread = move || {
        snapshot.with(|s| {
            s.mailbox_folders
                .iter()
                .flat_map(|folders| &folders.folders)
                .filter(|folder| folder.shared)
                .map(|folder| folder.unread)
                .fold(0, u32::saturating_add)
        })
    };
    let has_shared = move || {
        snapshot.with(|s| {
            s.mailbox_folders
                .iter()
                .any(|folders| folders.folders.iter().any(|folder| folder.shared))
        })
    };
    let accounts = move || {
        let unread_only = unread_only.get();
        snapshot.with(|s| {
            let listed: Vec<(&AccountView, &MailFolders)> = s
                .mailbox_folders
                .iter()
                .filter_map(|folders| {
                    Some((s.accounts.iter().find(|a| a.id == folders.account)?, folders))
                })
                .collect();
            let keep = |folder: &&MailFolder| !unread_only || folder.unread > 0;
            let inboxes: Vec<AnyView> = listed
                .iter()
                .filter_map(|(account, folders)| {
                    let inbox = inbox_of(folders)?;
                    Some(folder_button(
                        selection,
                        account.id,
                        inbox,
                        mailbox_name(s, account),
                        Some(account_icon(account, true)),
                    ))
                })
                .collect();
            let own: Vec<AnyView> = listed
                .iter()
                .filter_map(|(account, folders)| {
                    let rows: Vec<AnyView> = folders
                        .folders
                        .iter()
                        .filter(|folder| !folder.inbox && !folder.shared && folder.view.is_none())
                        .filter(keep)
                        .map(|folder| folder_button(selection, account.id, folder, folder.name.clone(), None))
                        .collect();
                    (!rows.is_empty()).then(|| {
                        view! {
                            <div class="mail-account">{account_icon(account, true)}<span>{mailbox_name(s, account)}</span></div>
                            {rows}
                        }
                        .into_any()
                    })
                })
                .collect();
            let shared: Vec<AnyView> = listed
                .iter()
                .flat_map(|(account, folders)| {
                    folders
                        .folders
                        .iter()
                        .filter(|folder| folder.shared)
                        .filter(keep)
                        .map(|folder| folder_button(selection, account.id, folder, folder.name.clone(), None))
                })
                .collect();
            let shared = (!shared.is_empty()).then(|| {
                view! { <div class="mail-account">"Shared mailboxes"</div> {shared} }
            });
            view! { {inboxes} {own} {shared} }
        })
    };
    view! {
        <nav class="mail-folders">
            <div class="btn-group seg mail-mode">
                <button class="btn small" class:on=move || unread_only.get() on:click=move |_| set_unread_only(true)>"Unread"</button>
                <button class="btn small" class:on=move || !unread_only.get() on:click=move |_| set_unread_only(false)>"All"</button>
            </div>
            <button class="mail-folder all" class:on=move || selection.get() == Selection::AllInboxes on:click=all>
                <span class="name">"All inboxes"</span>
                <span class="count">{move || snapshot.with(|s| match mailbox_unread(s) { 0 => String::new(), n => n.to_string() })}</span>
            </button>
            <Show when=has_shared>
                <button class="mail-folder all" class:on=move || selection.get() == Selection::AllShared on:click=all_shared>
                    <span class="name">"All shared mailboxes"</span>
                    <span class="count">{move || match shared_unread() { 0 => String::new(), n => n.to_string() }}</span>
                </button>
            </Show>
            {accounts}
        </nav>
    }
}

/// Whether `mail` belongs in the list for `selection`.
fn selected(
    snapshot: &Snapshot,
    selection: &Selection,
    unread_only: bool,
    mail: &MailItem,
) -> bool {
    let folders = snapshot
        .mailbox_folders
        .iter()
        .find(|folders| folders.account == mail.account);
    match selection {
        Selection::AllInboxes => folders
            .and_then(|folders| all_inboxes_folder(folders, unread_only))
            .is_none_or(|folder| folder.id == mail.folder),
        Selection::AllShared => folders.is_some_and(|folders| {
            folders
                .folders
                .iter()
                .any(|folder| folder.shared && folder.id == mail.folder)
        }),
        Selection::Folder { account, id } => mail.account == *account && mail.folder == *id,
    }
}

#[component]
fn MailRows(
    snapshot: ReadSignal<Snapshot>,
    selection: RwSignal<Selection>,
    unread_only: RwSignal<bool>,
) -> impl IntoView {
    move || {
        let selection = selection.get();
        let unread_only = unread_only.get();
        snapshot.with(|s| {
            let mail_rows: Vec<AnyView> = s
                .mailbox
                .iter()
                .filter(|mail| {
                    (!unread_only || mail.unread) && selected(s, &selection, unread_only, mail)
                })
                .filter_map(|mail| {
                    let account = s.accounts.iter().find(|a| a.id == mail.account)?;
                    Some(mail_row(&mailbox_name(s, account), account, mail))
                })
                .collect();
            // In All inboxes, accounts that report a count but no list: one row each.
            let count_rows: Vec<AnyView> = if selection == Selection::AllInboxes {
                chosen_accounts(s)
                    .filter(|account| {
                        account.unread > 0
                            && !s.mailbox.iter().any(|mail| mail.account == account.id)
                            && !s
                                .mailbox_folders
                                .iter()
                                .any(|folders| folders.account == account.id)
                    })
                    .map(count_row)
                    .collect()
            } else {
                vec![]
            };
            if mail_rows.is_empty() && count_rows.is_empty() {
                let text = if unread_only {
                    "No unread mail."
                } else {
                    "No mail."
                };
                view! { <p class="mail-empty">{text}</p> }.into_any()
            } else {
                view! { {count_rows} {mail_rows} }.into_any()
            }
        })
    }
}

fn mail_row(name: &str, account: &AccountView, mail: &MailItem) -> AnyView {
    let (id, url) = (mail.account, mail.url.clone());
    view! {
        <button class="mail-row" class:unread=mail.unread title=name.to_string()
            on:click=move |_| send_command(UiCommand::ReadMail { account: id, url: url.clone() })>
            {account_icon(account, true)}
            <span class="mail-from">{mail.from.clone()}</span>
            <span class="mail-text">
                <span class="mail-subject">{mail.subject.clone()}</span>
                <span class="mail-snippet">{mail.snippet.clone()}</span>
            </span>
            <span class="mail-time">{time_text(mail.time_ms)}</span>
        </button>
    }
    .into_any()
}

fn count_row(account: &AccountView) -> AnyView {
    let id = account.id;
    view! {
        <button class="mail-row count unread" on:click=move |_| send_command(UiCommand::Select { account: id })>
            {account_icon(account, true)}
            <span class="mail-from">{account_name(account)}</span>
            <span class="mail-text"><span class="mail-subject">{format!("{} unread", account.unread)}</span></span>
            <span class="mail-time">"Open \u{2192}"</span>
        </button>
    }
    .into_any()
}
