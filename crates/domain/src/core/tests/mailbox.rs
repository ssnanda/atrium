use super::*;

fn mailbox_settings(core: &Core, on: bool, accounts: &[u128]) -> AppSettings {
    AppSettings {
        unified_mailbox: on,
        mailbox_accounts: accounts.iter().map(|n| id(*n)).collect(),
        ..core.settings().clone()
    }
}

fn set_mailbox(core: &mut Core, on: bool, accounts: &[u128]) -> Vec<Effect> {
    let settings = mailbox_settings(core, on, accounts);
    core.handle(Input::Ui(UiCommand::UpdateSettings { settings }))
}

fn poll_mail(core: &mut Core, n: u128, items: &str) -> Vec<Effect> {
    core.handle(Input::PollResult {
        account: id(n),
        raw: format!(r#"{{"n":[],"u":{{"direct":2,"items":{items}}},"c":false}}"#),
    })
}

fn ui_widths(effects: &[Effect]) -> Vec<f64> {
    effects_of!(effects, Effect::SetUiBounds(bounds) => bounds.width)
}

const TWO_MAILS: &str = r##"[
  {"from":"Alice","subject":"Lunch","snippet":"Tomorrow?","time":1000,"url":"#inbox/a"},
  {"from":"Bob","subject":"Bad","snippet":"","time":3000,"url":"javascript:alert(1)"},
  {"from":"Carol","subject":"Invoice","snippet":"Attached","time":2000,"url":"#inbox/c"}
]"##;

#[test]
fn the_mailbox_lists_the_chosen_accounts_mail_newest_first() {
    let (mut core, _) = started(vec![
        account(1, "gmail", "Home"),
        account(2, "gmail", "Work"),
    ]);
    let effects = poll_mail(&mut core, 1, TWO_MAILS);
    assert_eq!(last_snapshot(&effects).accounts[0].unread, 2);
    let effects = set_mailbox(&mut core, true, &[1]);
    let mailbox = last_snapshot(&effects).mailbox;
    let shown: Vec<(&str, Option<i64>, &str)> = mailbox
        .iter()
        .map(|mail| (mail.from.as_str(), mail.time_ms, mail.url.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![
            ("Carol", Some(2000), "#inbox/c"),
            ("Alice", Some(1000), "#inbox/a")
        ],
        "script link dropped, newest first"
    );
    assert!(mailbox.iter().all(|mail| mail.account == id(1)));
    let effects = poll_mail(&mut core, 2, TWO_MAILS);
    assert!(
        effects.iter().all(
            |effect| !matches!(effect, Effect::EmitSnapshot(snapshot) if snapshot.mailbox.len() > 2)
        ),
        "account 2 is not chosen"
    );
}

#[test]
fn a_poll_without_items_clears_the_list() {
    let (mut core, _) = started(vec![account(1, "gmail", "Home")]);
    set_mailbox(&mut core, true, &[1]);
    poll_mail(&mut core, 1, TWO_MAILS);
    let effects = core.handle(Input::PollResult {
        account: id(1),
        raw: r#"{"n":[],"u":3,"c":false}"#.into(),
    });
    assert!(last_snapshot(&effects).mailbox.is_empty());
}

#[test]
fn opening_the_mailbox_covers_the_content_until_an_account_is_selected() {
    let (mut core, _) = started(vec![account(1, "gmail", "Home"), account(2, "slack", "S")]);
    let effects = core.handle(Input::Ui(UiCommand::OpenMailbox));
    assert!(ui_widths(&effects).is_empty(), "off: rejected");
    set_mailbox(&mut core, true, &[1]);
    let effects = core.handle(Input::Ui(UiCommand::OpenMailbox));
    assert_eq!(ui_widths(&effects), vec![WINDOW_WIDTH]);
    assert!(effects.contains(&Effect::Hide(id(1))));
    assert!(last_snapshot(&effects).mailbox_open);
    let effects = core.handle(Input::Ui(UiCommand::Select { account: id(1) }));
    assert!(ui_widths(&effects)[0] < WINDOW_WIDTH);
    assert!(effects.contains(&Effect::Show(id(1))));
    assert!(!last_snapshot(&effects).mailbox_open);
}

#[test]
fn turning_the_mailbox_off_shows_the_active_account_again() {
    let (mut core, _) = started(vec![account(1, "gmail", "Home")]);
    set_mailbox(&mut core, true, &[1]);
    core.handle(Input::Ui(UiCommand::OpenMailbox));
    let effects = set_mailbox(&mut core, false, &[1]);
    assert!(effects.contains(&Effect::Show(id(1))));
    assert!(!last_snapshot(&effects).mailbox_open);
}

#[test]
fn opening_a_message_selects_its_account_and_loads_the_link() {
    let (mut core, _) = started(vec![account(1, "gmail", "Home")]);
    set_mailbox(&mut core, true, &[1]);
    core.handle(Input::Ui(UiCommand::OpenMailbox));
    let effects = core.handle(Input::Ui(UiCommand::OpenMail {
        account: id(1),
        url: "#inbox/c".into(),
    }));
    assert!(effects.contains(&Effect::Show(id(1))));
    assert!(effects.contains(&Effect::Eval {
        account: id(1),
        script: scripts::open_url_script("#inbox/c"),
    }));
    let effects = core.handle(Input::Ui(UiCommand::OpenMail {
        account: id(1),
        url: " JavaScript:alert(1)".into(),
    }));
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::Eval { .. }))
    );
}

#[test]
fn hibernating_an_account_drops_its_mail() {
    let (mut core, _) = started(vec![account(1, "slack", "S"), account(2, "gmail", "Home")]);
    set_mailbox(&mut core, true, &[2]);
    core.handle(Input::Ui(UiCommand::Select { account: id(2) }));
    poll_mail(&mut core, 2, TWO_MAILS);
    core.handle(Input::Ui(UiCommand::Select { account: id(1) }));
    let effects = core.handle(Input::Ui(UiCommand::Hibernate { account: id(2) }));
    assert!(last_snapshot(&effects).mailbox.is_empty());
}

#[test]
fn folders_and_read_state_come_from_the_poll() {
    let (mut core, _) = started(vec![account(1, "gmail", "Home")]);
    set_mailbox(&mut core, true, &[1]);
    let effects = core.handle(Input::PollResult {
        account: id(1),
        raw: r##"{"n":[],"c":false,"u":{"direct":1,"folder":"#inbox",
            "items":[{"from":"A","subject":"S","time":5,"url":"#inbox/a","unread":true},
                     {"from":"B","subject":"T","time":4,"url":"#inbox/b"}],
            "folders":[{"id":"#inbox","name":"Inbox","unread":1,"inbox":true,"url":"#inbox"},
                       {"id":"#label/X","name":"","url":"#label/X"},
                       {"id":"","name":"No id","url":"#nothing"},
                       {"id":"#bad","name":"Bad","url":"javascript:x"}]}}"##
            .into(),
    });
    let snapshot = last_snapshot(&effects);
    let read: Vec<(&str, bool, &str)> = snapshot
        .mailbox
        .iter()
        .map(|mail| (mail.from.as_str(), mail.unread, mail.folder.as_str()))
        .collect();
    assert_eq!(read, vec![("A", true, "#inbox"), ("B", false, "#inbox")]);
    let folders = &snapshot.mailbox_folders[0];
    assert_eq!(folders.current.as_deref(), Some("#inbox"));
    let shown: Vec<(&str, &str, u32, bool)> = folders
        .folders
        .iter()
        .map(|folder| {
            (
                folder.id.as_str(),
                folder.name.as_str(),
                folder.unread,
                folder.inbox,
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            ("#inbox", "Inbox", 1, true),
            ("#label/X", "#label/X", 0, false)
        ],
        "a folder without name is named by its id; without id or with a script link it is dropped"
    );
}

#[test]
fn a_poll_may_report_other_folders_lists_views_and_the_address() {
    let (mut core, _) = started(vec![account(1, "zohomail", "Work")]);
    set_mailbox(&mut core, true, &[1]);
    let effects = core.handle(Input::PollResult {
        account: id(1),
        raw: r#"{"n":[],"c":false,"u":{"direct":1,"folder":"folder:1","address":"me@example.com",
            "items":[{"from":"A","time":5,"url":"mail:a"},
                     {"from":"B","time":4,"url":"mail:b","folder":"folder:2"}],
            "folders":[{"id":"folder:1","url":"folder:1","view":"unread"},
                       {"id":"folder:2","url":"folder:2","shared":true,"view":"other"}]}}"#
            .into(),
    });
    let snapshot = last_snapshot(&effects);
    let listed: Vec<(&str, &str)> = snapshot
        .mailbox
        .iter()
        .map(|mail| (mail.from.as_str(), mail.folder.as_str()))
        .collect();
    assert_eq!(listed, vec![("A", "folder:1"), ("B", "folder:2")]);
    let folders = &snapshot.mailbox_folders[0];
    assert_eq!(folders.address.as_deref(), Some("me@example.com"));
    let views: Vec<Option<protocol::MailView>> =
        folders.folders.iter().map(|folder| folder.view).collect();
    assert_eq!(views, vec![Some(protocol::MailView::Unread), None]);
}

#[test]
fn choosing_a_folder_loads_it_in_the_page_and_keeps_the_mailbox_open() {
    let (mut core, _) = started(vec![account(1, "gmail", "Home")]);
    set_mailbox(&mut core, true, &[1]);
    core.handle(Input::Ui(UiCommand::OpenMailbox));
    let effects = core.handle(Input::Ui(UiCommand::OpenMailFolder {
        account: id(1),
        url: "#label/X".into(),
    }));
    assert_eq!(
        effects,
        vec![Effect::Eval {
            account: id(1),
            script: scripts::open_url_script("#label/X"),
        }]
    );
}

fn poll_message(core: &mut Core, n: u128, message: &str) -> Vec<Effect> {
    core.handle(Input::PollResult {
        account: id(n),
        raw: format!(r#"{{"n":[],"u":{{"direct":2,"message":{message}}},"c":false}}"#),
    })
}

#[test]
fn a_message_opens_in_the_reading_pane_inside_the_mailbox() {
    let (mut core, _) = started(vec![account(1, "slack", "S"), account(2, "gmail", "Home")]);
    core.handle(Input::Ui(UiCommand::Select { account: id(2) }));
    core.handle(Input::Ui(UiCommand::Select { account: id(1) }));
    set_mailbox(&mut core, true, &[2]);
    core.handle(Input::Ui(UiCommand::OpenMailbox));
    let effects = core.handle(Input::Ui(UiCommand::ReadMail {
        account: id(2),
        url: "#inbox/a".into(),
    }));
    assert!(effects.contains(&Effect::Eval {
        account: id(2),
        script: scripts::read_mail_script("#inbox/a"),
    }));
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::Show(_) | Effect::SetBounds { .. })),
        "the account's page stays hidden"
    );
    let reading = last_snapshot(&effects).mailbox_reading.expect("reading");
    assert_eq!((reading.account, reading.url.as_str()), (id(2), "#inbox/a"));
    assert_eq!(reading.message, None);

    let other = r##"{"url":"#inbox/b","from":"Bob","subject":"Old","html":"x"}"##;
    assert!(
        poll_message(&mut core, 2, other).iter().all(|effect| !matches!(
            effect,
            Effect::EmitSnapshot(snapshot)
                if snapshot.mailbox_reading.as_ref().is_some_and(|reading| reading.message.is_some())
        )),
        "another message is ignored"
    );
    let message = r##"{"url":"#inbox/a","from":"Alice","to":"me","subject":"Lunch","time":1000,"html":"<p>Tomorrow?</p>"}"##;
    let effects = poll_message(&mut core, 2, message);
    let message = last_snapshot(&effects)
        .mailbox_reading
        .and_then(|reading| reading.message)
        .expect("message");
    assert_eq!(
        (
            message.from.as_str(),
            message.to.as_str(),
            message.subject.as_str(),
            message.time_ms,
            message.html.as_str()
        ),
        ("Alice", "me", "Lunch", Some(1000), "<p>Tomorrow?</p>")
    );
    let effects = core.handle(Input::Ui(UiCommand::CloseMail));
    assert_eq!(last_snapshot(&effects).mailbox_reading, None);
}

#[test]
fn only_web_and_mail_links_of_a_message_open() {
    let (mut core, _) = started(vec![account(1, "slack", "S"), account(2, "gmail", "Home")]);
    core.handle(Input::Ui(UiCommand::Select { account: id(2) }));
    set_mailbox(&mut core, true, &[2]);
    core.handle(Input::Ui(UiCommand::OpenMailbox));
    core.handle(Input::Ui(UiCommand::ReadMail {
        account: id(2),
        url: "#inbox/a".into(),
    }));
    let effects = core.handle(Input::Ui(UiCommand::OpenMailLink {
        url: "https://example.com/x".into(),
    }));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::OpenExternal { url, .. } if url == "https://example.com/x"))
    );
    let effects = core.handle(Input::Ui(UiCommand::OpenMailLink {
        url: "file:///etc/passwd".into(),
    }));
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::OpenExternal { .. }))
    );
}

#[test]
fn selecting_an_account_ends_the_reading_pane() {
    let (mut core, _) = started(vec![account(1, "slack", "S"), account(2, "gmail", "Home")]);
    core.handle(Input::Ui(UiCommand::Select { account: id(2) }));
    core.handle(Input::Ui(UiCommand::Select { account: id(1) }));
    set_mailbox(&mut core, true, &[2]);
    core.handle(Input::Ui(UiCommand::OpenMailbox));
    core.handle(Input::Ui(UiCommand::ReadMail {
        account: id(2),
        url: "#inbox/a".into(),
    }));
    let effects = core.handle(Input::Ui(UiCommand::Select { account: id(1) }));
    assert!(effects.contains(&Effect::Show(id(1))));
    assert_eq!(last_snapshot(&effects).mailbox_reading, None);
    let effects = core.handle(Input::Ui(UiCommand::ReadMail {
        account: id(2),
        url: "#inbox/a".into(),
    }));
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::Eval { .. })),
        "outside the mailbox"
    );
}
