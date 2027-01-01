use super::*;
use hickory_resolver::proto::{
    op::Message,
    rr::{
        rdata::{A, CNAME, MX},
        RecordType,
    },
};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
};

const MAIL_EXCHANGER: &str = "mail.recipient.test.";
const CANONICAL_HOST: &str = "target.test.";
const PUBLIC_IP: Ipv4Addr = Ipv4Addr::new(93, 184, 216, 34);
const PRIVATE_IP: Ipv4Addr = Ipv4Addr::new(10, 1, 2, 3);

fn name(value: &str) -> Name {
    Name::from_ascii(value).unwrap()
}

fn answer(
    socket: &mut TcpStream,
    record_type: RecordType,
    records: impl FnOnce(&Name) -> Vec<Record>,
) {
    let mut size = [0; 2];
    socket.read_exact(&mut size).unwrap();
    let mut packet = vec![0; u16::from_be_bytes(size).into()];
    socket.read_exact(&mut packet).unwrap();
    let query = Message::from_vec(&packet).unwrap();
    let [question] = query.queries.as_slice() else {
        panic!("expected one DNS question");
    };
    assert_eq!(question.query_type, record_type);

    let mut response = Message::response(query.metadata.id, query.metadata.op_code);
    response.metadata.recursion_desired = query.metadata.recursion_desired;
    response.metadata.recursion_available = true;
    response.add_query(question.clone());
    response.add_answers(records(&question.name));

    let packet = response.to_vec().unwrap();
    let len = u16::try_from(packet.len()).unwrap();
    socket.write_all(&len.to_be_bytes()).unwrap();
    socket.write_all(&packet).unwrap();
}

fn address_records(host: &Name, alias: Option<Name>, ip: Ipv4Addr) -> Vec<Record> {
    match alias {
        Some(target) => vec![
            Record::from_rdata(host.clone(), 60, RData::CNAME(CNAME(target.clone()))),
            Record::from_rdata(target, 60, RData::A(A(ip))),
        ],
        None => vec![Record::from_rdata(host.clone(), 60, RData::A(A(ip)))],
    }
}

fn dns_fixture(
    exchange: Name,
    ip: Option<Ipv4Addr>,
    alias: Option<Name>,
) -> (SocketAddr, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dns = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || {
        let mut socket = super::super::accept_test_socket(listener);
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        answer(&mut socket, RecordType::MX, |domain| {
            let preference = if exchange.is_root() { 0 } else { 10 };
            vec![Record::from_rdata(
                domain.clone(),
                60,
                RData::MX(MX::new(preference, exchange)),
            )]
        });
        if let Some(ip) = ip {
            answer(&mut socket, RecordType::A, |host| {
                address_records(host, alias, ip)
            });
        }
    });
    (dns, worker)
}

fn route(
    exchange: Name,
    ip: Option<Ipv4Addr>,
    alias: Option<Name>,
    mode: Mode,
) -> Result<Option<Destination>, Error> {
    let (dns, worker) = dns_fixture(exchange, ip, alias);
    let config = Config {
        mode,
        dns,
        ehlo: "mail.sender.test".into(),
        tls: Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth(),
        ),
    };
    let result = config.route("recipient.test");
    worker.join().unwrap();
    result
}

#[test]
fn public_mail_exchanger_is_selected_at_port_25() {
    let (name, address) = route(name(MAIL_EXCHANGER), Some(PUBLIC_IP), None, Mode::Queued)
        .unwrap()
        .unwrap();
    assert_eq!(name.to_str(), "mail.recipient.test");
    assert_eq!(address, SocketAddr::from((PUBLIC_IP, 25)));
}

#[test]
fn private_mail_exchanger_is_rejected_before_connecting() {
    assert!(route(name(MAIL_EXCHANGER), Some(PRIVATE_IP), None, Mode::Queued).is_err());
}

#[test]
fn null_mail_exchanger_reports_nonacceptance() {
    assert!(route(Name::root(), None, None, Mode::Queued)
        .unwrap()
        .is_none());
}

#[test]
fn test_delivery_accepts_an_mx_alias_to_a_public_address() {
    let (name, address) = route(
        name(MAIL_EXCHANGER),
        Some(PUBLIC_IP),
        Some(name(CANONICAL_HOST)),
        Mode::OneShot,
    )
    .unwrap()
    .unwrap();
    assert_eq!(name.to_str(), "mail.recipient.test");
    assert_eq!(address, SocketAddr::from((PUBLIC_IP, 25)));
}

#[test]
fn mx_aliases_cannot_redirect_test_delivery_to_private_addresses() {
    assert!(route(
        name(MAIL_EXCHANGER),
        Some(PRIVATE_IP),
        Some(name(CANONICAL_HOST)),
        Mode::OneShot
    )
    .is_err());
}

#[test]
fn queued_delivery_still_rejects_mx_aliases() {
    assert!(route(
        name(MAIL_EXCHANGER),
        Some(PUBLIC_IP),
        Some(name(CANONICAL_HOST)),
        Mode::Queued
    )
    .is_err());
}

#[test]
fn test_delivery_rejects_conflicting_address_and_alias_records() {
    let host = name(MAIL_EXCHANGER);
    let target = name(CANONICAL_HOST);
    let records = [
        Record::from_rdata(host.clone(), 60, RData::CNAME(CNAME(target))),
        Record::from_rdata(host.clone(), 60, RData::A(A(PUBLIC_IP))),
    ];
    assert!(address_owner(&host, &records, Mode::OneShot).is_none());
}

#[test]
fn queued_delivery_to_resolved_exchange_handles_smtp_outcomes_locally() {
    use super::transport::direct_tests::{serve, tls_configs};

    for (reply, expected) in [
        (b"450 Try again\r\n".as_slice(), ("pending", Some(450))),
        (b"250 Recipient OK\r\n".as_slice(), ("delivered", Some(250))),
    ] {
        let (dns, resolver) = dns_fixture(name(MAIL_EXCHANGER), Some(PUBLIC_IP), None);
        let smtp = TcpListener::bind("127.0.0.1:0").unwrap();
        let local = smtp.local_addr().unwrap();
        let (tls, server) = tls_configs();
        let receiver = std::thread::spawn(move || {
            serve(super::super::accept_test_socket(smtp), server, reply);
        });
        let config = Config {
            mode: Mode::Queued,
            dns,
            ehlo: "mail.example.test".into(),
            tls,
        };

        let outcome = config.deliver_to(
            "one@example.test",
            "two@example.net",
            b"Subject: Test\r\n\r\n.first line\r\n",
            |tls, name, address, ehlo, sender, recipient, bytes| {
                assert_eq!(name.to_str(), "mail.recipient.test");
                assert_eq!(address, SocketAddr::from((PUBLIC_IP, 25)));
                // The loopback fixture certificate is issued to localhost.
                transport::direct(
                    tls,
                    "localhost".try_into().unwrap(),
                    local,
                    ehlo,
                    sender,
                    recipient,
                    bytes,
                )
            },
        );

        assert_eq!(outcome.stored(), expected);
        resolver.join().unwrap();
        receiver.join().unwrap();
    }
}
