#[path = "mailbox_support/mod.rs"]
mod support;

use justobox_server::mailbox::{Mailbox, MAX_MESSAGE_BYTES};
use support::{MailboxFixture, MESSAGE};

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_a_message_is_committed_its_attachment_bytes_remain_exact() {
    let mut fixture = MailboxFixture::given_accounts(1);
    let id = fixture.deliver(MESSAGE);
    let mut reopened = fixture.reconnect();
    assert_eq!(
        reopened.read(fixture.owner(), id).unwrap(),
        Some(MESSAGE.to_vec())
    );
    let inbox = reopened.list(fixture.owner(), None).unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].id, id);
    assert_eq!(inbox[0].size, MESSAGE.len() as i32);
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_another_account_guesses_a_message_identifier_content_is_unavailable() {
    let mut fixture = MailboxFixture::given_accounts(2);
    let id = fixture.deliver(MESSAGE);
    for stranger in [
        Mailbox::new(1, 102),
        Mailbox::new(2, 202),
        Mailbox::new(2, 2),
    ] {
        assert_eq!(fixture.store.read(stranger, id).unwrap(), None);
        assert!(fixture.store.list(stranger, None).unwrap().is_empty());
    }
    assert_eq!(
        fixture.store.read(fixture.owner(), id).unwrap(),
        Some(MESSAGE.to_vec())
    );
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_any_recipient_is_unknown_the_whole_delivery_is_rolled_back() {
    let mut fixture = MailboxFixture::given_accounts(3);
    let recipients = [fixture.address(), "missing@example.test".to_owned()];
    assert!(fixture.store.accept(&recipients, MESSAGE).is_err());
    assert!(fixture
        .store
        .list(fixture.owner(), None)
        .unwrap()
        .is_empty());
    fixture.deliver(MESSAGE);
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_a_recipient_is_repeated_only_one_mailbox_copy_is_committed() {
    let mut fixture = MailboxFixture::given_accounts(4);
    let address = fixture.address();
    let delivery = fixture
        .store
        .accept(&[address.clone(), address], MESSAGE)
        .unwrap();
    assert_eq!(delivery.len(), 1);
    assert_eq!(fixture.store.list(fixture.owner(), None).unwrap().len(), 1);
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_delivery_exceeds_resource_limits_no_message_is_stored() {
    let mut fixture = MailboxFixture::given_accounts(5);
    for bytes in [&[][..], &vec![0; MAX_MESSAGE_BYTES + 1]] {
        assert!(fixture.store.accept(&[fixture.address()], bytes).is_err());
    }
    assert!(fixture.store.accept(&[], MESSAGE).is_err());
    assert!(fixture
        .store
        .accept(&vec![fixture.address(); 101], MESSAGE)
        .is_err());
    assert!(fixture
        .store
        .list(fixture.owner(), None)
        .unwrap()
        .is_empty());
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_a_mailbox_has_many_messages_reads_use_bounded_stable_pages() {
    let mut fixture = MailboxFixture::given_accounts(6);
    let ids: Vec<_> = (0..102).map(|_| fixture.deliver(MESSAGE)).collect();
    let first = fixture.store.list(fixture.owner(), None).unwrap();
    let second = fixture
        .store
        .list(fixture.owner(), Some(first[99].id))
        .unwrap();
    assert_eq!(first.len(), 100);
    assert_eq!(
        second.iter().map(|message| message.id).collect::<Vec<_>>(),
        vec![ids[1], ids[0]]
    );
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_valid_recipients_span_tenants_each_receives_an_isolated_copy() {
    let mut fixture = MailboxFixture::given_accounts(7);
    let copies = fixture
        .store
        .accept(
            &[
                fixture.address(),
                "second-recipient@example.test".to_owned(),
            ],
            MESSAGE,
        )
        .unwrap();
    let other = Mailbox::new(2, 207);
    assert_eq!(copies.len(), 2);
    assert_eq!(
        fixture.store.read(fixture.owner(), copies[0]).unwrap(),
        Some(MESSAGE.to_vec())
    );
    assert_eq!(
        fixture.store.read(other, copies[1]).unwrap(),
        Some(MESSAGE.to_vec())
    );
    assert_eq!(fixture.store.read(other, copies[0]).unwrap(), None);
    assert_eq!(
        fixture.store.read(fixture.owner(), copies[1]).unwrap(),
        None
    );
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_fanout_exceeds_the_total_byte_budget_no_recipient_receives_mail() {
    let mut fixture = MailboxFixture::given_accounts(8);
    let recipients = [
        fixture.address(),
        "account9@example.test".to_owned(),
        "account10@example.test".to_owned(),
    ];
    assert!(fixture
        .store
        .accept(&recipients, &vec![0; MAX_MESSAGE_BYTES])
        .is_err());
    assert!(fixture
        .store
        .list(fixture.owner(), None)
        .unwrap()
        .is_empty());
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_a_recipient_is_disabled_or_contains_sql_no_message_is_accepted() {
    let mut fixture = MailboxFixture::given_accounts(9);
    for address in ["disabled@example.test", "' OR true --"] {
        assert!(fixture
            .store
            .accept(&[address.to_owned()], MESSAGE)
            .is_err());
    }
    assert!(fixture
        .store
        .list(fixture.owner(), None)
        .unwrap()
        .is_empty());
}

#[test]
#[ignore = "requires the isolated Compose mailbox fixture"]
fn when_a_message_reaches_the_size_limit_all_binary_bytes_are_preserved() {
    let mut fixture = MailboxFixture::given_accounts(10);
    let bytes = vec![0xff; MAX_MESSAGE_BYTES];
    let id = fixture.deliver(&bytes);
    assert_eq!(
        fixture.store.read(fixture.owner(), id).unwrap(),
        Some(bytes)
    );
}
